//! Public-client authorization for self-managed GitLab. GCM's GitLab flow
//! only requests repository scopes, whereas we also have to verify /user.
use super::{
    Connection, Credential, GITHUB, GITLAB, SignIn, URL_SAFE_NO_PAD, curl, failed, response,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Error, Read, Result, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use url::{Url, form_urlencoded};

const SCOPES: &str = "read_user read_repository write_repository";

pub(super) fn namespace(host: &str, id: u64, client: &str) -> String {
    // Separate OAuth records from PATs and from other client registrations.
    let key = Sha256::digest(format!("{host}\n{client}"));
    format!("luxogit-oauth-{}-{id}", URL_SAFE_NO_PAD.encode(key))
}

// GitLab invalidates the previous refresh token when issuing its replacement.
// Serialize read/rotate/write with other tabs, background jobs and reconnects.
pub(super) fn lock() -> Result<MutexGuard<'static, ()>> {
    static REFRESH: Mutex<()> = Mutex::new(());
    REFRESH.lock().map_err(|_| failed())
}

impl Connection {
    pub fn application_id(&self) -> Option<&str> {
        self.application_id.as_deref()
    }

    pub fn with_gitlab_application(mut self, client: &str) -> Result<Self> {
        if matches!(self.host.as_str(), GITHUB | GITLAB)
            || client.is_empty()
            || client.len() > 128
            || !client
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        {
            return Err(Error::other(
                "Enter the Application ID for this self-hosted GitLab instance.",
            ));
        }
        self.application_id = Some(client.to_owned());
        Ok(self)
    }

    pub fn sign_in_gitlab(
        host: &str,
        login: &str,
        previous: Option<u64>,
        client: &str,
        cancelled: impl Fn() -> bool,
    ) -> Result<SignIn> {
        let account = Self::from_profile(host, login, 1)?.with_gitlab_application(client)?;
        account.browser(previous, &cancelled, |url| {
            webbrowser::open(url).map_err(|_| Error::other("Could not open your default browser."))
        })
    }

    fn browser(
        self,
        previous: Option<u64>,
        cancelled: &dyn Fn() -> bool,
        open: impl FnOnce(&str) -> Result<()>,
    ) -> Result<SignIn> {
        let client = self.application_id().ok_or_else(failed)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|_| Error::other("Could not open a local port for GitLab sign-in."))?;
        let addr = listener.local_addr()?;
        let redirect = format!("http://{addr}/");
        let state = random()?;
        let verifier = random()?;
        let mut url =
            Url::parse(&format!("{}/oauth/authorize", self.host)).map_err(|_| failed())?;
        url.query_pairs_mut()
            .append_pair("client_id", client)
            .append_pair("redirect_uri", &redirect)
            .append_pair("response_type", "code")
            .append_pair("scope", SCOPES)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge(&verifier))
            .append_pair("code_challenge_method", "S256");
        active(cancelled)?;
        open(url.as_str())?;
        let code = wait(listener, &addr.to_string(), &state, cancelled)?;
        active(cancelled)?;
        let pair = exchange(
            &self.host,
            client,
            addr.port(),
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("code_verifier", &verifier),
            ],
        )?;
        active(cancelled)?;
        let account = self.verify_sign_in(previous, &pair.access())?;
        active(cancelled)?;
        Ok(SignIn {
            account,
            secret: pair.encode()?,
        })
    }
}

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| failed())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn active(cancelled: &dyn Fn() -> bool) -> Result<()> {
    if cancelled() {
        return Err(Error::other("GitLab sign-in cancelled."));
    }
    Ok(())
}

enum Reply {
    Code(String),
    Denied,
}

fn callback(request: &str, addr: &str, expected: &str) -> Option<Reply> {
    let mut lines = request.split("\r\n");
    let mut first = lines.next()?.split(' ');
    if first.next()? != "GET" {
        return None;
    }
    let query = first.next()?.strip_prefix("/?")?;
    if first.next()? != "HTTP/1.1" || first.next().is_some() {
        return None;
    }
    let mut hosts = lines.filter_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case("host").then_some(value.trim())
    });
    if hosts.next()? != addr || hosts.next().is_some() {
        return None;
    }
    let mut state = None;
    let mut result = None;
    for (key, value) in form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "state" if state.is_none() => state = Some(value),
            "code" if result.is_none() && valid_secret(&value) => {
                result = Some(Reply::Code(value.into_owned()))
            }
            "error" if result.is_none() => result = Some(Reply::Denied),
            "code" | "error" | "state" => return None,
            _ => (),
        }
    }
    if state? != expected {
        return None;
    }
    result
}

fn read_callback(stream: &mut TcpStream, addr: &str, state: &str) -> Option<Reply> {
    let timeout = Some(Duration::from_millis(500));
    stream.set_read_timeout(timeout).ok()?;
    stream.set_write_timeout(timeout).ok()?;
    let start = Instant::now();
    let mut data = [0; 8192];
    let mut size = 0;
    while start.elapsed() < Duration::from_secs(1) {
        let count = stream.read(&mut data[size..]).ok()?;
        if count == 0 {
            break;
        }
        size += count;
        if let Some(end) = data[..size].windows(4).position(|w| w == b"\r\n\r\n") {
            return callback(std::str::from_utf8(&data[..end]).ok()?, addr, state);
        }
    }
    None
}

fn wait(
    listener: TcpListener,
    addr: &str,
    state: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<String> {
    listener.set_nonblocking(true)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(180) {
        active(cancelled)?;
        let mut stream = match listener.accept() {
            Ok((socket, _)) => socket,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(75));
                continue;
            }
            Err(_) => return Err(Error::other("GitLab callback listener stopped.")),
        };
        stream.set_nonblocking(false)?;
        let reply = read_callback(&mut stream, addr, state);
        let (status, message) = match reply {
            Some(Reply::Code(_)) => (
                "200 OK",
                "Return to LuXoGit to check your sign-in. You can close this tab.",
            ),
            Some(Reply::Denied) => ("200 OK", "GitLab sign-in declined. You can close this tab."),
            None => ("400 Bad Request", "Invalid sign-in callback."),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\r\n{message}"
        );
        match reply {
            Some(Reply::Code(code)) => return Ok(code),
            Some(Reply::Denied) => {
                return Err(Error::other(
                    "GitLab declined sign-in. Check the Application ID and allowed scopes.",
                ));
            }
            None => continue, // Ignore probes and callbacks from unrelated tabs.
        }
    }
    Err(Error::other(
        "GitLab sign-in timed out. Check the Application ID and registered redirect URI.",
    ))
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| failed())?
        .as_secs())
}

fn valid_secret(s: &str) -> bool {
    !s.is_empty() && s.len() <= 3072 && s.bytes().all(|b| b.is_ascii_graphic())
}

#[derive(Deserialize)]
struct TokenResponse {
    token_type: String,
    access_token: String,
    refresh_token: String,
    expires_in: u64,
}

// This record is serialized exclusively for one entry in the OS vault, so
// rotating a refresh token cannot leave a mix of old and new credentials.
#[derive(Serialize, Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    expires_at: u64,
    redirect_port: u16,
}

impl Tokens {
    fn access(&self) -> Credential {
        Credential {
            password: self.access_token.clone(),
        }
    }

    fn validate(&self) -> Result<()> {
        if !valid_secret(&self.access_token)
            || !valid_secret(&self.refresh_token)
            || self.expires_at == 0
            || self.redirect_port == 0
        {
            return Err(failed());
        }
        Ok(())
    }

    fn encode(&self) -> Result<String> {
        self.validate()?;
        let secret = URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).map_err(|_| failed())?);
        if !valid_secret(&secret) {
            return Err(failed());
        }
        Ok(secret)
    }

    fn decode(secret: &str) -> Result<Self> {
        let bytes = URL_SAFE_NO_PAD.decode(secret).map_err(|_| failed())?;
        let tokens: Self = serde_json::from_slice(&bytes).map_err(|_| failed())?;
        tokens.validate()?;
        Ok(tokens)
    }
}

fn exchange(
    host: &str,
    client: &str,
    redirect_port: u16,
    fields: &[(&str, &str)],
) -> Result<Tokens> {
    // No client secret. Send the code, verifier and refresh token via stdin,
    // never through command line arguments, debug logs or a temporary file.
    let form = form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client)
        .append_pair(
            "redirect_uri",
            &format!("http://127.0.0.1:{redirect_port}/"),
        )
        .extend_pairs(fields.iter().copied())
        .finish();
    let dir = tempfile::tempdir()?;
    let mut cmd = curl(dir.path(), &format!("{host}/oauth/token"));
    cmd.args(["--data-binary", "@-"]);
    let issued = now()?;
    let data = response(&mut cmd, form.as_bytes(), false)?;
    let response: TokenResponse = serde_json::from_slice(&data).map_err(|_| failed())?;
    if !response.token_type.eq_ignore_ascii_case("bearer") || response.expires_in == 0 {
        return Err(failed());
    }
    let tokens = Tokens {
        access_token: response.access_token,
        refresh_token: response.refresh_token,
        expires_at: issued.checked_add(response.expires_in).ok_or_else(failed)?,
        redirect_port,
    };
    tokens.validate()?;
    Ok(tokens)
}

pub(super) fn credentials(account: &Connection, client: &str) -> Result<Credential> {
    let _guard = lock()?;
    let tokens = Tokens::decode(&account.stored()?.password)?;
    if tokens.expires_at > now()?.saturating_add(60) {
        match account.verified(tokens.access()) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => (),
            result => return result,
        }
    }
    // Retry only the identity lookup. Never replay a Git transfer or API write.
    let renewed = exchange(
        &account.host,
        client,
        tokens.redirect_port,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &tokens.refresh_token),
        ],
    )?;
    let verified = account.verified(renewed.access())?;
    account.persist(&renewed.encode()?)?;
    Ok(verified)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::hosting::tests::expect;
    use std::{cell::RefCell, collections::HashMap, net::SocketAddr};

    const HOST: &str = "https://team.example:8443/work";
    const TOKEN: &str = "https://team.example:8443/work/oauth/token";
    const USER: &str = "https://team.example:8443/work/api/v4/user";
    const PROFILE: (&str, &str) = (USER, r#"{"username":"sam","id":9}200"#);
    const FIRST: (&str, &str) = (
        TOKEN,
        r#"{"token_type":"Bearer","access_token":"only-for-tests","refresh_token":"refresh-only-for-tests","expires_in":7200}200"#,
    );
    const ROTATED: (&str, &str) = (
        TOKEN,
        r#"{"token_type":"bearer","access_token":"only-for-tests","refresh_token":"new-only-for-tests","expires_in":7200}200"#,
    );
    const GET: (&str, &str) = ("generic get", "");
    const STORE: (&str, &str) = ("generic store", "");

    thread_local! {
        static REQUEST: RefCell<Option<(String,String)>> = const {RefCell::new(None)};
        static VAULT: RefCell<String> = const {RefCell::new(String::new())};
    }

    pub(in crate::hosting) fn vault(target: &str, input: &str) -> Vec<u8> {
        assert!(
            input.starts_with("protocol=https\nhost=team.example:8443\nusername=sam\npath=work\n")
        );
        VAULT.with_borrow_mut(|record| {
            if target == "generic store" {
                *record = input
                    .lines()
                    .find_map(|s| s.strip_prefix("password="))
                    .unwrap()
                    .into();
                Tokens::decode(record).unwrap();
                vec![]
            } else {
                assert_eq!(target, "generic get");
                format!("password={record}\n\n").into_bytes()
            }
        })
    }

    pub(in crate::hosting) fn exchange_form(input: &str) {
        let form: HashMap<_, _> = form_urlencoded::parse(input.as_bytes()).collect();
        assert_eq!(form["client_id"], "demo");
        assert!(!form.contains_key("client_secret"));
        match form["grant_type"].as_ref() {
            "authorization_code" => {
                let (redirect, expected) = REQUEST.take().unwrap();
                assert_eq!(form["code"], "only-for-tests");
                assert_eq!(form["redirect_uri"], redirect);
                assert_eq!(challenge(&form["code_verifier"]), expected);
            }
            "refresh_token" => {
                assert_eq!(form["refresh_token"], "refresh-only-for-tests");
                let port =
                    VAULT.with_borrow(|record| Tokens::decode(record).unwrap().redirect_port);
                assert_eq!(form["redirect_uri"], format!("http://127.0.0.1:{port}/"));
                assert_eq!(form.len(), 4);
            }
            _ => panic!("unexpected grant"),
        }
    }

    fn account() -> Connection {
        Connection::from_profile(HOST, "sam", 9)
            .unwrap()
            .with_gitlab_application("demo")
            .unwrap()
    }

    #[test]
    fn native_browser_checks_pkce_and_rotates_the_saved_pair_before_fetch() {
        expect(&[FIRST, PROFILE, STORE, GET]);
        let pending = account()
            .browser(Some(9), &|| false, |raw| {
                let url = Url::parse(raw).unwrap();
                assert!(raw.starts_with(&format!("{HOST}/oauth/authorize?")));
                let query: HashMap<_, _> = url.query_pairs().collect();
                assert_eq!(query["client_id"], "demo");
                assert_eq!(query["scope"], "read_user read_repository write_repository");
                assert_eq!(query["response_type"], "code");
                assert_eq!(query["code_challenge_method"], "S256");
                assert_eq!(query["state"].len(), 43);
                assert_ne!(query["state"], query["code_challenge"]);
                assert!(
                    !query.contains_key("code_verifier") && !query.contains_key("client_secret")
                );
                let redirect = query["redirect_uri"].to_string();
                let addr: SocketAddr = redirect
                    .strip_prefix("http://127.0.0.1:")
                    .and_then(|s| s.strip_suffix('/'))
                    .map(|s| format!("127.0.0.1:{s}").parse().unwrap())
                    .unwrap();
                REQUEST.set(Some((redirect, query["code_challenge"].to_string())));
                // A stray request must not consume this one-shot listener.
                for state in ["wrong", &query["state"]] {
                    let mut stream = TcpStream::connect(addr)?;
                    write!(
                        stream,
                        "GET /?code=only-for-tests&state={state} HTTP/1.1\r\nHost: {addr}\r\n\r\n"
                    )?;
                }
                Ok(())
            })
            .unwrap();
        assert!(VAULT.with_borrow(|record| record.is_empty()));
        let linked = pending.save().unwrap();
        assert_eq!(linked.application_id(), Some("demo"));
        expect(&[GET, PROFILE]);
        linked.credentials().unwrap();
        VAULT.with_borrow_mut(|record| {
            let mut pair = Tokens::decode(record).unwrap();
            pair.expires_at = now().unwrap() + 15;
            *record = pair.encode().unwrap();
        });
        expect(&[GET, ROTATED, PROFILE, STORE, GET]);
        linked
            .authorize(&format!("{HOST}/group/repo.git"), Some("sam"))
            .unwrap();
        assert_eq!(
            VAULT.with_borrow(|s| Tokens::decode(s).unwrap().refresh_token),
            "new-only-for-tests"
        );
        expect(&[GET, PROFILE]);
        linked.credentials().unwrap();
        expect(&[]);
    }

    fn seed() {
        VAULT.set(
            Tokens {
                access_token: "only-for-tests".into(),
                refresh_token: "refresh-only-for-tests".into(),
                expires_at: now().unwrap() + 3600,
                redirect_port: 4321,
            }
            .encode()
            .unwrap(),
        );
    }

    #[test]
    fn pkce_matches_rfc_7636_appendix_b_and_invalid_refresh_is_private() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        seed();
        expect(&[
            GET,
            (USER, "unauthorized401"),
            (TOKEN, r#"{"error":"only-for-tests"}400"#),
        ]);
        let error = account().credentials().err().unwrap().to_string();
        assert!(!error.contains("only-for-tests"));
        assert!(error.contains("Reconnect"));
        expect(&[]);
    }

    #[test]
    fn early_unauthorized_refreshes_once_and_a_different_identity_is_rejected() {
        seed();
        expect(&[GET, (USER, "unauthorized401"), ROTATED, PROFILE, STORE, GET]);
        account().credentials().unwrap();
        seed();
        expect(&[
            GET,
            (USER, "unauthorized401"),
            ROTATED,
            (USER, r#"{"username":"sam","id":12}200"#),
        ]);
        assert!(account().credentials().is_err());
        assert_eq!(
            VAULT.with_borrow(|s| Tokens::decode(s).unwrap().refresh_token),
            "refresh-only-for-tests"
        );
        expect(&[GET, (USER, "only-for-tests403")]);
        assert!(
            !account()
                .credentials()
                .err()
                .unwrap()
                .to_string()
                .contains("only-for-tests")
        );
        expect(&[]);
    }

    #[test]
    fn callback_checks_origin_shape_state_denial_and_cancellation() {
        let addr = "127.0.0.1:4321";
        let parse = |query: &str| {
            callback(
                &format!("GET /?{query} HTTP/1.1\r\nHost: {addr}"),
                addr,
                "ok",
            )
        };
        for bad in [
            "code=a",
            "state=other&code=a",
            "state=ok&state=ok&code=a",
            "state=ok&code=a&code=b",
            "state=ok&error=a&code=b",
            "state=ok&code=%0A",
            "state=ok&code=",
        ] {
            assert!(parse(bad).is_none());
        }
        assert!(matches!(
            parse("state=ok&error=access_denied"),
            Some(Reply::Denied)
        ));
        assert!(callback("GET /?state=ok&code=a HTTP/1.1\r\nHost: other", addr, "ok").is_none());
        let cancelled = std::cell::Cell::new(false);
        let result = account().browser(None, &|| cancelled.get(), |_| {
            cancelled.set(true);
            Ok(())
        });
        assert!(result.err().unwrap().to_string().contains("cancelled"));
        assert_ne!(
            account().namespace(),
            Connection::from_profile(HOST, "sam", 9)
                .unwrap()
                .namespace()
        );
        assert_ne!(
            account().namespace(),
            account()
                .with_gitlab_application("other")
                .unwrap()
                .namespace()
        );
        for client in ["", "a&b", "id\nkey"] {
            assert!(account().with_gitlab_application(client).is_err());
        }
    }
}
