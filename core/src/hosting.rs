//! Opt-in HTTPS connections. Keep secrets in the platform credential store.
//! Recheck the exact secret used for a transfer every time.
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde_json::Value;
mod gitlab;
pub(crate) mod reviews;
use std::{
    io::{self, Error, Result},
    path::Path,
    process::Command,
};

const GITHUB: &str = "https://github.com";
const GITLAB: &str = "https://gitlab.com";
const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Connection {
    host: String,
    login: String,
    id: u64,
    application_id: Option<String>,
}

// Deliberately neither Debug, Clone nor serializable.
pub(crate) struct Credential {
    password: String,
}

/// A successful credential exchange. Dropping this value cancels the link
/// without replacing the OS credential of a previously connected account.
pub struct SignIn {
    account: Connection,
    secret: String,
}

impl SignIn {
    pub fn save(self) -> Result<Connection> {
        let Self { account, secret } = self;
        // Don't race a refresh of the same OAuth login.
        let _guard = account
            .application_id
            .as_ref()
            .map(|_| gitlab::lock())
            .transpose()?;
        account.persist(&secret).map_err(|_| Error::other(
            "Sign-in verified, but the login could not be saved. Check Git Credential Manager and unlock your OS credential store."
        ))?;
        Ok(account)
    }
}

fn failed() -> Error {
    Error::other(
        "Could not verify this login. Reconnect in Settings → Accounts. Check access to your profile and repositories.",
    )
}

fn valid_part(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.starts_with(['.', '-'])
        && !value.ends_with('.')
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

fn valid_host(host: &str) -> bool {
    let Some(rest) = host.strip_prefix("https://") else {
        return false;
    };
    let mut parts = rest.split('/');
    let authority = parts.next().unwrap();
    let name = match authority.split_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok_and(|p| p != 0) => name,
        Some(_) => return false,
        None => authority,
    };
    if matches!(name, "github.com" | "gitlab.com") && rest != name {
        return false;
    }
    name == name.to_ascii_lowercase()
        && name
            .split('.')
            .all(|part| valid_part(part) && !part.contains('_') && !part.ends_with('-'))
        && parts.all(valid_part)
}

fn project(path: &str) -> bool {
    path.contains('/') && path.split('/').all(valid_part)
}

fn hidden(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    for (name, _) in std::env::vars_os() {
        let k = name.to_string_lossy().to_ascii_uppercase();
        if k.starts_with("GIT_TRACE")
            || k.starts_with("GCM_TRACE")
            || matches!(
                k.as_str(),
                "GIT_CURL_VERBOSE"
                    | "GIT_ASKPASS"
                    | "SSH_ASKPASS"
                    | "GIT_SSL_NO_VERIFY"
                    | "SSLKEYLOGFILE"
            )
        {
            command.env_remove(name);
        }
    }
}

#[cfg(test)]
use tests::pipe;

// Git can start successfully but fail before launching its credential helper.
// Recognize only that specific diagnostic. Never put stderr in UI errors, log
// it, or retain unbounded helper output (it may contain sensitive details).
fn missing_manager(mut stderr: impl io::Read) -> bool {
    const PREFIX: &[u8] = b"git: 'credential-manager' is not a git command.";
    let mut buffer = [0; PREFIX.len()];
    let missing = stderr.read_exact(&mut buffer).is_ok() && buffer == PREFIX;
    let _ = io::copy(&mut stderr, &mut io::sink());
    missing
}

#[cfg(not(test))]
fn pipe(cmd: &mut Command, input: &[u8]) -> Result<Vec<u8>> {
    use std::{
        io::{Read, Write},
        process::Stdio,
    };
    hidden(cmd);
    let through_git = cmd.get_args().any(|arg| arg == "credential-manager");
    let mut child = cmd
        .stdin(Stdio::piped())
        .stderr(if through_git {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .spawn()?;
    let diagnostic = child
        .stderr
        .take()
        .map(|stderr| std::thread::spawn(move || missing_manager(stderr)));
    if let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(input).is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(pipe_failure(diagnostic));
    }
    let mut bytes = Vec::new();
    if child
        .stdout
        .take()
        .unwrap()
        .take(LIMIT as u64 + 4)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > LIMIT + 3
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(failed());
    }
    if !child.wait()?.success() {
        return Err(pipe_failure(diagnostic));
    }
    Ok(bytes)
}

fn pipe_failure(diagnostic: Option<std::thread::JoinHandle<bool>>) -> Error {
    if diagnostic.is_some_and(|job| job.join().unwrap_or(false)) {
        Error::other(crate::dependency::MANAGER_PATH)
    } else {
        failed()
    }
}

// Only account operations use the per-user helper. Leave PATH and Git config alone.
fn manager_command(isolated: &Path, tools: Option<&Path>) -> Result<Command> {
    if let Some(dir) = tools {
        let managed = dir.join("gcm/3.0.2");
        if managed.try_exists()? {
            let helper = managed.join("git-credential-manager");
            if !helper.is_file() {
                return Err(Error::other(crate::dependency::MANAGER));
            }
            return Ok(crate::git::git_process(helper));
        }
    }
    let mut command = crate::git::git(isolated);
    command.env("LC_MESSAGES", "C").arg("credential-manager");
    Ok(command)
}

fn manager(
    host: &str,
    user: &str,
    namespace: &str,
    operation: &str,
    interactive: bool,
    password: Option<&str>,
) -> Result<Vec<u8>> {
    // Use a clean working directory so project-local config cannot influence
    // interactive authorization or intercept a credential helper exchange.
    let isolated = tempfile::tempdir()?;
    let instance = &host["https://".len()..];
    let (authority, prefix) = instance.split_once('/').unwrap_or((instance, ""));
    // Private instances use native PKCE. The interactive GCM path there
    // is only for personal access tokens.
    let gitlab_modes = if host == GITLAB { "browser,pat" } else { "pat" };
    let mut input = format!("protocol=https\nhost={authority}\nusername={user}\n");
    if !prefix.is_empty() {
        input.push_str(&format!("path={prefix}\n"));
    }
    if let Some(secret) = password {
        input.push_str(&format!("password={secret}\n"));
    }
    input.push('\n');
    let provider = if !interactive {
        "generic"
    } else if host == GITHUB {
        "github"
    } else {
        "gitlab"
    };
    let tools = if cfg!(all(target_os = "linux", not(test))) {
        crate::dependency::tools_dir()
    } else {
        None
    };
    let mut cmd = manager_command(isolated.path(), tools.as_deref())?;
    cmd.current_dir(isolated.path())
        .env("GIT_CEILING_DIRECTORIES", isolated.path().parent().unwrap())
        .env("GCM_NAMESPACE", namespace)
        .env("GCM_INTERACTIVE", if interactive { "1" } else { "0" })
        .env("GCM_GUI_PROMPT", "1")
        .env("GIT_TERMINAL_PROMPT", if interactive { "1" } else { "0" })
        .env("GCM_PROVIDER", provider)
        .env("GCM_GITHUB_AUTHMODES", "browser")
        .env("GCM_GITLAB_AUTHMODES", gitlab_modes)
        .env_remove("GCM_TRACE_SECRETS")
        .arg(operation);
    #[cfg(windows)]
    cmd.env("GCM_CREDENTIAL_STORE", "wincredman");
    #[cfg(target_os = "macos")]
    cmd.env("GCM_CREDENTIAL_STORE", "keychain");
    #[cfg(target_os = "linux")]
    cmd.env("GCM_CREDENTIAL_STORE", "secretservice");
    pipe(&mut cmd, input.as_bytes()).map_err(|e| {
        if e.to_string() == crate::dependency::MANAGER_PATH {
            return e;
        }
        if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied) {
            if cmd.get_args().any(|arg| arg == "credential-manager") {
                crate::dependency::launch_error(e)
            } else {
                Error::other(crate::dependency::MANAGER_START)
            }
        } else if interactive {
            Error::other("Sign-in was cancelled or failed. Check Git Credential Manager and the provider settings.")
        } else {
            failed()
        }
    })
}

impl Credential {
    fn parse(raw: &[u8]) -> Result<Self> {
        let response = std::str::from_utf8(raw).map_err(|_| failed())?;
        let mut values = response
            .lines()
            .filter_map(|line| line.strip_prefix("password="));
        let password = values.next().ok_or_else(failed)?;
        if values.next().is_some()
            || password.is_empty()
            || password.len() > 3072
            || !password.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(failed());
        }
        Ok(Self {
            password: password.into(),
        })
    }

    fn json(&self, url: &str) -> Result<Value> {
        let header = format!("Authorization: Bearer {}\n", self.password);
        let bytes = request(url, header.as_bytes())?;
        serde_json::from_slice(&bytes).map_err(|_| failed())
    }

    /// Keep the password out of argv and repository config. Match only the
    /// validated HTTPS endpoint. Disable fallback helpers and redirects.
    pub(crate) fn configure(&self, cmd: &mut Command, source: &str, user: &str) {
        hidden(cmd);
        let key = "LUXOGIT_HTTPS_HEADER";
        let value = STANDARD.encode(format!("{user}:{}", self.password));
        cmd.env(key, format!("Authorization: Basic {value}"))
            .args([
                "-c",
                "credential.helper=",
                "-c",
                "core.askPass=",
                "-c",
                "credential.interactive=false",
                "-c",
                "http.followRedirects=false",
                "-c",
                "http.sslVerify=true",
                "-c",
                "http.extraHeader=",
            ])
            .arg("-c")
            .arg(format!("http.{source}.sslVerify=true"))
            .arg("-c")
            .arg(format!("http.{source}.followRedirects=false"))
            .arg("-c")
            .arg(format!("http.{source}.extraHeader="))
            .arg(format!("--config-env=http.{source}.extraHeader={key}"));
    }
}

fn request(url: &str, header: &[u8]) -> Result<Vec<u8>> {
    api_request(url, header, "GET", None)
}

fn api_request(url: &str, header: &[u8], method: &str, body: Option<&Value>) -> Result<Vec<u8>> {
    let isolated = tempfile::tempdir()?;
    let mut cmd = curl(isolated.path(), url);
    if !header.is_empty() {
        cmd.args(["--header", "@-"]);
    }
    if method != "GET" {
        cmd.args(["--request", method]);
    }
    if let Some(body) = body {
        let payload = isolated.path().join("request.json");
        std::fs::write(&payload, serde_json::to_vec(body)?)?;
        cmd.args([
            "--header",
            "Content-Type: application/json",
            "--data-binary",
            "@request.json",
        ]);
    }
    response(&mut cmd, header, method != "GET")
}

// Keep TLS verification on, ignore user curl configuration and never follow
// redirects. OAuth exchanges use this same transport with the form on stdin.
fn curl(dir: &Path, url: &str) -> Command {
    let mut cmd = Command::new(if cfg!(target_os = "macos") {
        "/usr/bin/curl"
    } else {
        "curl"
    });
    cmd.current_dir(dir);
    cmd.args([
        "--disable",
        "--silent",
        "--globoff",
        "--proto",
        "=https",
        "--connect-timeout",
        "8",
        "--max-time",
        "25",
        "--max-filesize",
        "4194304",
        "--user-agent",
        "LuXoGit",
        "--write-out",
        "%{http_code}",
    ]);
    cmd.args(["--url", url]);
    cmd
}

fn response(cmd: &mut Command, input: &[u8], allow_created: bool) -> Result<Vec<u8>> {
    let mut data = pipe(cmd, input).map_err(|e| {
        if matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
        ) {
            Error::other(crate::dependency::CURL)
        } else {
            failed()
        }
    })?;
    if data.ends_with(b"401") {
        return Err(Error::new(io::ErrorKind::PermissionDenied, failed()));
    }
    if !(data.ends_with(b"200")
        || (allow_created && (data.ends_with(b"201") || data.ends_with(b"204"))))
        || data.len() > LIMIT + 3
    {
        return Err(failed());
    }
    data.truncate(data.len() - 3);
    Ok(data)
}

fn identity(profile: &Value, github: bool, expected: &str) -> Result<u64> {
    let field = if github { "login" } else { "username" };
    if !profile[field]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case(expected))
    {
        return Err(Error::other(
            "The provider signed in a different user. Check the username and try again.",
        ));
    }
    profile["id"]
        .as_u64()
        .filter(|id| *id != 0)
        .ok_or_else(failed)
}

impl Connection {
    pub fn from_profile(host: &str, login: &str, id: u64) -> Result<Self> {
        if id == 0 || !valid_host(host) || !valid_part(login) {
            return Err(failed());
        }
        Ok(Self {
            host: host.into(),
            login: login.into(),
            id,
            application_id: None,
        })
    }
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn login(&self) -> &str {
        &self.login
    }
    fn namespace(&self) -> String {
        if let Some(client) = &self.application_id {
            return gitlab::namespace(&self.host, self.id, client);
        }
        format!("luxogit-{}-{}", URL_SAFE_NO_PAD.encode(&self.host), self.id)
    }
    fn api(&self, path: &str) -> String {
        if self.host == GITHUB {
            format!("https://api.github.com/{path}")
        } else {
            format!("{}/api/v4/{path}", self.host)
        }
    }

    pub fn sign_in(host: &str, login: &str, previous: Option<u64>) -> Result<SignIn> {
        let account = Self::from_profile(host, login, 1)?;
        // A fresh exchange cannot accidentally reuse the active Git CLI user.
        let temp = tempfile::tempdir()?;
        let key = format!(
            "luxogit-signin-{}",
            temp.path().file_name().unwrap().to_string_lossy()
        );
        let credential = Credential::parse(&manager(host, login, &key, "get", true, None)?)?;
        account
            .verify_sign_in(previous, &credential)
            .map(|account| SignIn {
                account,
                secret: credential.password,
            })
    }

    fn verify_sign_in(mut self, previous: Option<u64>, credential: &Credential) -> Result<Self> {
        self.id = self.user_id(credential)?;
        if previous.is_some_and(|old| old != self.id) {
            return Err(Error::other(
                "This username now belongs to a different account. Unlink the old account and review your checkouts.",
            ));
        }
        Ok(self)
    }

    fn user_id(&self, secret: &Credential) -> Result<u64> {
        identity(
            &secret.json(&self.api("user"))?,
            self.host == GITHUB,
            &self.login,
        )
    }

    fn persist(&self, secret: &str) -> Result<()> {
        manager(
            &self.host,
            &self.login,
            &self.namespace(),
            "store",
            false,
            Some(secret),
        )?;
        // A store may accept the request but fail to persist it.
        if self.stored()?.password != secret {
            return Err(failed());
        }
        Ok(())
    }

    fn stored(&self) -> Result<Credential> {
        Credential::parse(&manager(
            &self.host,
            &self.login,
            &self.namespace(),
            "get",
            false,
            None,
        )?)
    }

    fn verified(&self, credential: Credential) -> Result<Credential> {
        if self.user_id(&credential)? != self.id {
            return Err(failed());
        }
        Ok(credential)
    }

    fn credentials(&self) -> Result<Credential> {
        if let Some(client) = &self.application_id {
            return gitlab::credentials(self, client);
        }
        self.verified(self.stored()?)
    }

    fn path<'a>(&self, source: &'a str) -> Result<&'a str> {
        // DNS names are case insensitive. Keep the installation prefix and
        // namespace exact, including case, and require a complete path segment.
        let (actual, rest) = source
            .strip_prefix("https://")
            .and_then(|s| s.split_once('/'))
            .ok_or_else(failed)?;
        let host = &self.host["https://".len()..];
        let (expected, prefix) = host.split_once('/').unwrap_or((host, ""));
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(failed());
        }
        let path = if prefix.is_empty() {
            rest
        } else {
            rest.strip_prefix(prefix)
                .and_then(|s| s.strip_prefix('/'))
                .ok_or_else(failed)?
        };
        let path = path
            .trim_end_matches('/')
            .strip_suffix(".git")
            .unwrap_or(path.trim_end_matches('/'));
        if !project(path) || (self.host == GITHUB && path.matches('/').count() != 1) {
            return Err(failed());
        }
        Ok(path)
    }
    pub fn matches(&self, source: &str, user: Option<&str>) -> bool {
        user == Some(self.login.as_str()) && self.path(source).is_ok()
    }
    pub(crate) fn authorize(&self, source: &str, user: Option<&str>) -> Result<Credential> {
        if !self.matches(source, user) {
            return Err(failed());
        }
        self.credentials()
    }
}

impl Connection {
    /// Fetch at most 2,000 projects on demand. A late response is discarded
    /// by the owning browser if the selected account or host changes.
    pub fn projects(&self) -> Result<Vec<String>> {
        let access = self.credentials()?;
        let mut paths = Vec::new();
        let (route, field) = if self.host == GITHUB {
            ("user/repos?sort=updated", "full_name")
        } else {
            (
                "projects?membership=true&simple=true",
                "path_with_namespace",
            )
        };
        for page in 1..=20 {
            let response = access.json(&self.api(&format!("{route}&per_page=100&page={page}")))?;
            let list = response.as_array().ok_or_else(failed)?;
            for repo in list {
                if let Some(path) = repo[field].as_str().filter(|p| project(p)) {
                    paths.push(path.to_owned());
                }
            }
            if list.len() < 100 {
                break;
            }
        }
        paths.sort_unstable();
        paths.dedup();
        Ok(paths)
    }

    /// Look up the actual namespace owner, independently of the signed-in
    /// account. Download the image without any credentials.
    pub fn owner_image(&self, source: &str) -> Result<(String, Vec<u8>)> {
        let project = self.path(source)?;
        let access = self.credentials()?;
        let missing = || {
            Error::other(
                "No public owner picture was available. Choose an image from the remote menu instead.",
            )
        };
        let (name, url) = if self.host == GITHUB {
            let info = access.json(&self.api(&format!("repos/{project}")))?;
            let owner = &info["owner"];
            let name = owner["login"]
                .as_str()
                .filter(|v| valid_part(v))
                .ok_or_else(missing)?;
            if !project
                .split('/')
                .next()
                .unwrap()
                .eq_ignore_ascii_case(name)
            {
                return Err(missing());
            }
            let id = owner["id"].as_u64().ok_or_else(missing)?;
            (
                name.to_owned(),
                format!("https://avatars.githubusercontent.com/u/{id}?s=80"),
            )
        } else {
            let path = project.replace('/', "%2F");
            let info = access.json(&self.api(&format!("projects/{path}")))?;
            let namespace = &info["namespace"];
            let name = namespace["full_path"].as_str().ok_or_else(missing)?;
            if !project
                .rsplit_once('/')
                .unwrap()
                .0
                .eq_ignore_ascii_case(name)
            {
                return Err(missing());
            }
            let avatar = namespace["avatar_url"]
                .as_str()
                .or_else(|| info["owner"]["avatar_url"].as_str())
                .ok_or_else(missing)?;
            let url = if avatar.starts_with('/') {
                format!("{}{}", self.host, avatar)
            } else {
                avatar.to_owned()
            };
            if !url.strip_prefix(&self.host).is_some_and(|s| {
                s.starts_with("/uploads/")
                    && !s.contains("..")
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"/_-.".contains(&c))
            }) {
                return Err(missing());
            }
            (name.to_owned(), url)
        };
        Ok((name, request(&url, b"").map_err(|_| missing())?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    use std::{cell::RefCell, collections::VecDeque};
    type Reply = (&'static str, &'static str);
    thread_local! {
        static REPLIES: RefCell<VecDeque<Reply>> = const { RefCell::new(VecDeque::new()) };
    }
    pub(super) fn expect(requests: &[Reply]) {
        REPLIES.with_borrow_mut(|calls| {
            assert!(calls.is_empty(), "expected more calls");
            calls.extend(requests);
        });
    }

    // These end-to-end account tests must never launch a real credential
    // helper, access a keychain or contact a remote server.
    pub(super) fn pipe(cmd: &mut Command, input: &[u8]) -> Result<Vec<u8>> {
        let (target, reply) =
            REPLIES.with_borrow_mut(|calls| calls.pop_front().expect("unexpected request"));
        let args = cmd
            .get_args()
            .map(|s| s.to_str().unwrap())
            .collect::<Vec<_>>();
        let input = std::str::from_utf8(input).unwrap();
        assert!(!args.iter().any(|arg| arg.contains("only-for-tests")));
        if Path::new(cmd.get_program()).ends_with("curl") {
            assert!(args.windows(2).any(|pair| pair == ["--url", target]));
            assert!(!args.contains(&"--location"));
            if target.ends_with("/oauth/token") {
                assert!(args.windows(2).any(|p| p == ["--data-binary", "@-"]));
                gitlab::tests::exchange_form(input);
            } else if target.starts_with("https://avatars.") || target.contains("/uploads/") {
                assert!(input.is_empty());
                assert!(!args.contains(&"--header"));
            } else {
                assert_eq!(input, "Authorization: Bearer only-for-tests\n");
            }
        } else {
            assert_eq!(args[args.len() - 2], "credential-manager");
            let env = |name: &str| {
                cmd.get_envs()
                    .find(|(k, _)| *k == name)
                    .unwrap()
                    .1
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned()
            };
            #[cfg(target_os = "macos")]
            assert_eq!(env("GCM_CREDENTIAL_STORE"), "keychain");
            let provider = env("GCM_PROVIDER");
            let mut request = format!("{provider} {}", args.last().unwrap());
            if provider == "gitlab" {
                request.push(' ');
                request.push_str(&env("GCM_GITLAB_AUTHMODES"));
            } else if provider == "github" {
                assert_eq!(env("GCM_GITHUB_AUTHMODES"), "browser");
            }
            assert_eq!(request, target);
            let fresh = provider != "generic";
            assert_eq!(env("GCM_NAMESPACE").starts_with("luxogit-signin-"), fresh);
            assert_eq!(env("GCM_INTERACTIVE"), if fresh { "1" } else { "0" });
            if env("GCM_NAMESPACE").starts_with("luxogit-oauth-") {
                assert!(!fresh);
                return Ok(gitlab::tests::vault(target, input));
            }
            assert_eq!(
                input.contains("password=only-for-tests\n"),
                target == "generic store"
            );
            assert!(input.contains("username=sam\n"));
        }
        Ok(reply.as_bytes().to_vec())
    }

    const SECRET: &str = "username=sam\npassword=only-for-tests\n\n";
    const USER: Reply = (
        "https://api.github.com/user",
        r#"{"login":"sam","id":9}200"#,
    );
    const GET: Reply = ("generic get", SECRET);

    #[test]
    fn setup_detects_missing_git_subcommand_without_exposing_provider_diagnostics() {
        let absent = b"git: 'credential-manager' is not a git command. See 'git --help'.\n";
        let report = super::pipe_failure(Some(std::thread::spawn(move || {
            super::missing_manager(&absent[..])
        })));
        assert_eq!(report.to_string(), crate::dependency::MANAGER_PATH);
        assert!(crate::dependency::diagnosed(&report.to_string()));
        for error in [
            "Sign-in cancelled",
            "fatal: unable to access https://example.invalid/credential-manager",
            "git: 'other' is not a git command. See 'git --help'.",
            "secret=only-for-tests",
        ] {
            let report = super::pipe_failure(Some(std::thread::spawn(move || {
                super::missing_manager(error.as_bytes())
            })));
            assert!(!crate::dependency::diagnosed(&report.to_string()));
            assert!(!report.to_string().contains("only-for-tests"));
        }
    }

    #[test]
    fn per_user_manager_prefers_the_pinned_version_and_never_changes_path() {
        let package = tempfile::Builder::new()
            .prefix("LuXoGit test ")
            .tempdir()
            .unwrap();
        let isolated = tempfile::tempdir().unwrap();
        let install = Some(package.path());
        let fallback = manager_command(isolated.path(), install).unwrap();
        let git = crate::git::git(isolated.path());
        assert_eq!(fallback.get_program(), git.get_program());
        assert_eq!(fallback.get_args().last().unwrap(), "credential-manager");

        let managed = package.path().join("gcm/3.0.2");
        std::fs::create_dir_all(&managed).unwrap();
        assert!(manager_command(isolated.path(), install).is_err());
        let helper = managed.join("git-credential-manager");
        std::fs::write(&helper, b"fixture").unwrap();
        let cmd = manager_command(isolated.path(), install).unwrap();
        assert_eq!(cmd.get_program(), helper.as_os_str());
        assert_eq!(cmd.get_args().count(), 0);
        assert!(!cmd.get_envs().any(|(key, _)| key == "PATH"));
        assert!(
            cmd.get_envs()
                .any(|(key, value)| key == "GIT_DIR" && value.is_none())
        );
        assert_eq!(
            manager_command(isolated.path(), None)
                .unwrap()
                .get_program(),
            git.get_program()
        );
    }

    #[test]
    fn browse_open_requests_then_read_only_the_selected_diff() {
        for (host, project_path, profile, list, detail, files) in [
            (
                GITHUB,
                "studio/Folio",
                USER,
                (
                    "https://api.github.com/repos/studio/Folio/pulls?state=open&per_page=20&page=2",
                    r#"[{"number":42,"title":"Migrate","user":{"login":"dev"},"head":{"ref":"new"},"base":{"ref":"main"}}]200"#,
                ),
                (
                    "https://api.github.com/repos/studio/Folio/pulls/42",
                    r#"{"head":{"ref":"new","sha":"abc"},"base":{"ref":"main"},"title":"Migrate"}200"#,
                ),
                (
                    "https://api.github.com/repos/studio/Folio/pulls/42/files?per_page=100&page=1",
                    r#"[{"filename":"file","patch":"+migration"}]200"#,
                ),
            ),
            (
                GITLAB,
                "group/studio/Folio",
                (
                    "https://gitlab.com/api/v4/user",
                    r#"{"username":"sam","id":9}200"#,
                ),
                (
                    "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio/merge_requests?state=opened&scope=all&per_page=20&page=2",
                    r#"[{"id":999,"iid":42,"title":"Migrate","author":{"username":"dev"},"source_branch":"new","target_branch":"main"}]200"#,
                ),
                (
                    "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio/merge_requests/42",
                    r#"{"source_branch":"new","target_branch":"main","sha":"abc","title":"Migrate"}200"#,
                ),
                (
                    "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio/merge_requests/42/diffs?per_page=100&page=1",
                    r#"[{"new_path":"file","diff":"+migration"}]200"#,
                ),
            ),
        ] {
            expect(&[GET, profile, list, detail, files]);
            let account = Connection::from_profile(host, "sam", 9).unwrap();
            let project =
                reviews::Project::new(&account, &format!("{host}/{project_path}"), Some("sam"))
                    .unwrap();
            let rows = project.open_requests(2).unwrap();
            assert_eq!(
                rows,
                [reviews::OpenRequest {
                    number: 42,
                    title: "Migrate".into(),
                    author: "dev".into(),
                    source: "new".into(),
                    target: "main".into()
                }]
            );
            let (diff, _) = project.inspect(rows[0].number).unwrap();
            assert!(diff.starts_with("#42") && diff.contains("+migration"));
            expect(&[]);
        }
    }

    #[test]
    fn published_requests_use_project_ids_default_and_full_branch_for_both_hosts() {
        for (host, profile, metadata, list) in [
            (
                GITHUB,
                USER,
                (
                    "https://api.github.com/repos/studio/Folio",
                    r#"{"id":11,"owner":{"login":"studio"},"default_branch":"trunk"}200"#,
                ),
                (
                    "https://api.github.com/repos/studio/Folio/pulls?state=open&head=studio%3Apublished%2Ftopic&per_page=20&page=1",
                    r#"[
                        {"number":1,"title":"Fork","head":{"repo":{"id":12},"ref":"published/topic"},"base":{"repo":{"id":11},"ref":"trunk"}},
                        {"number":2,"title":"Other target","head":{"repo":{"id":11},"ref":"published/topic"},"base":{"repo":{"id":11},"ref":"release"}},
                        {"number":3,"title":"Exact","head":{"repo":{"id":11},"ref":"published/topic"},"base":{"repo":{"id":11},"ref":"trunk"}}
                    ]200"#,
                ),
            ),
            (
                GITLAB,
                (
                    "https://gitlab.com/api/v4/user",
                    r#"{"username":"sam","id":9}200"#,
                ),
                (
                    "https://gitlab.com/api/v4/projects/studio%2FFolio",
                    r#"{"id":11,"default_branch":null}200"#,
                ),
                (
                    "https://gitlab.com/api/v4/projects/studio%2FFolio/merge_requests?state=opened&scope=all&source_branch=published%2Ftopic&per_page=20&page=1",
                    r#"[
                        {"iid":1,"title":"Fork","source_project_id":12,"target_project_id":11,"source_branch":"published/topic","target_branch":"trunk"},
                        {"iid":2,"title":"Other target","source_project_id":11,"target_project_id":11,"source_branch":"published/topic","target_branch":"release"},
                        {"iid":3,"title":"Exact","source_project_id":11,"target_project_id":11,"source_branch":"published/topic","target_branch":"trunk"}
                    ]200"#,
                ),
            ),
        ] {
            expect(&[GET, profile, metadata, (list.0, "[]503"), metadata, list]);
            let account = Connection::from_profile(host, "sam", 9).unwrap();
            let project =
                reviews::Project::new(&account, &format!("{host}/studio/Folio"), Some("sam"))
                    .unwrap();
            assert!(project.published_requests("published/topic").is_err());
            let result = project.published_requests("published/topic").unwrap();
            assert_eq!(
                result.default_branch.as_deref(),
                (host == GITHUB).then_some("trunk")
            );
            assert_eq!(
                result
                    .requests
                    .iter()
                    .map(|r| (r.number, r.target.as_str()))
                    .collect::<Vec<_>>(),
                [(2, "release"), (3, "trunk")]
            );
            expect(&[]);
        }
    }

    #[test]
    fn open_requests_distinguish_errors_from_empty_results_and_allow_retry() {
        let url = "https://api.github.com/repos/studio/Folio/pulls?state=open&per_page=20&page=1";
        expect(&[GET, USER, (url, "{}403"), (url, "[{}]200"), (url, "[]200")]);
        let account = Connection::from_profile(GITHUB, "sam", 9).unwrap();
        let project =
            reviews::Project::new(&account, "https://github.com/studio/Folio", Some("sam"))
                .unwrap();
        assert!(project.open_requests(0).is_err());
        assert!(project.open_requests(1).is_err());
        assert!(project.open_requests(1).is_err());
        assert!(project.open_requests(1).unwrap().is_empty());
        expect(&[]);
    }

    #[test]
    fn provider_reviews_and_protection_use_the_bound_project_and_reread_the_rules() {
        let account = Connection::from_profile(GITHUB, "sam", 9).unwrap();
        let info = (
            "https://api.github.com/repos/studio/Folio",
            r#"{"permissions":{"admin":true}}200"#,
        );
        let rules = "https://api.github.com/repos/studio/Folio/branches/feature%2Fshare/protection";
        expect(&[
            GET,
            USER,
            (
                "https://api.github.com/repos/studio/Folio/pulls",
                r#"{"number":12,"html_url":"https://github.com/studio/Folio/pull/12"}201"#,
            ),
            (
                "https://api.github.com/repos/studio/Folio/pulls/12",
                r#"{"head":{"ref":"share","sha":"abc"},"base":{"ref":"main"},"title":"Share"}200"#,
            ),
            (
                "https://api.github.com/repos/studio/Folio/pulls/12/files?per_page=100&page=1",
                r#"[{"filename":"file","patch":"+one"}]200"#,
            ),
            (
                "https://api.github.com/repos/studio/Folio/pulls/12/reviews",
                "{}200",
            ),
            info,
            (rules, r#"{"enforce_admins":{"enabled":false}}200"#),
            (
                "https://api.github.com/repos/studio/Folio/branches/feature%2Fshare/protection/enforce_admins",
                "{}200",
            ),
            info,
            (rules, r#"{"enforce_admins":{"enabled":true}}200"#),
        ]);
        let project =
            reviews::Project::new(&account, "https://github.com/studio/Folio.git", Some("sam"))
                .unwrap();
        assert!(
            project
                .create("share", "main", "Share")
                .unwrap()
                .contains("#12")
        );
        let (diff, tip) = project.inspect(12).unwrap();
        assert!(diff.contains("+one"));
        project.comment(12, &tip, "Looks good").unwrap();
        assert!(project.rules("feature/share").unwrap().1);
        assert!(
            project
                .protect("feature/share", true)
                .unwrap()
                .contains("Admin enforcement   true")
        );
        expect(&[]);
    }

    #[test]
    fn gitlab_reviews_use_nested_namespace_and_restrict_protection_controls() {
        let account = Connection::from_profile("https://gitlab.com", "sam", 9).unwrap();
        expect(&[
            GET,
            (
                "https://gitlab.com/api/v4/user",
                r#"{"username":"sam","id":9}200"#,
            ),
            (
                "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio/merge_requests",
                r#"{"iid":5,"web_url":"https://gitlab.com/group/studio/Folio/-/merge_requests/5"}201"#,
            ),
            (
                "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio/merge_requests/5",
                r#"{"source_branch":"share","target_branch":"main","sha":"abc","title":"Share"}200"#,
            ),
            (
                "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio/merge_requests/5/diffs?per_page=100&page=1",
                r#"[{"new_path":"toolbar","diff":"+share"}]200"#,
            ),
            (
                "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio/merge_requests/5/notes",
                "{}201",
            ),
            (
                "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio",
                r#"{"permissions":{"project_access":{"access_level":30}}}200"#,
            ),
            (
                "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio/protected_branches/main",
                r#"{"allow_force_push":false}200"#,
            ),
        ]);
        let project = reviews::Project::new(
            &account,
            "https://gitlab.com/group/studio/Folio",
            Some("sam"),
        )
        .unwrap();
        assert!(
            project
                .create("share", "main", "Share")
                .unwrap()
                .contains("#5")
        );
        let (diff, tip) = project.inspect(5).unwrap();
        assert!(diff.contains("+share"));
        project.comment(5, &tip, "Review").unwrap();
        let (rules, can_edit) = project.rules("main").unwrap();
        assert!(!can_edit);
        assert!(rules.contains("blocks force pushes"));
        expect(&[]);
    }

    #[test]
    fn sign_in_projects_and_owner_use_the_bound_identity_and_public_image_request() {
        expect(&[("github get", SECRET), USER, ("generic store", ""), GET]);
        let account = Connection::sign_in(GITHUB, "sam", None)
            .and_then(SignIn::save)
            .unwrap();
        assert_eq!(account.id(), 9);
        expect(&[
            GET,
            USER,
            (
                "https://api.github.com/user/repos?sort=updated&per_page=100&page=1",
                r#"[{"full_name":"studio/Folio"},{"full_name":"bad/../path"},{"full_name":"studio/Folio"}]200"#,
            ),
        ]);
        assert_eq!(account.projects().unwrap(), ["studio/Folio"]);
        expect(&[
            GET,
            USER,
            (
                "https://api.github.com/repos/studio/Folio",
                r#"{"owner":{"login":"studio","id":77}}200"#,
            ),
            (
                "https://avatars.githubusercontent.com/u/77?s=80",
                "image200",
            ),
        ]);
        assert_eq!(
            account
                .owner_image("https://github.com/studio/Folio.git")
                .unwrap(),
            ("studio".to_owned(), b"image".to_vec())
        );
        expect(&[]);
    }

    #[test]
    fn cancelled_reconnect_never_overwrites_the_active_credential() {
        expect(&[("github get", SECRET), USER]);
        let pending = Connection::sign_in(GITHUB, "sam", Some(9)).unwrap();
        drop(pending);
        expect(&[]);
    }

    #[test]
    fn refused_or_reassigned_accounts_stop_before_a_transfer() {
        expect(&[("github get", SECRET), USER]);
        assert!(Connection::sign_in(GITHUB, "sam", Some(6)).is_err());
        let account = Connection::from_profile(GITHUB, "sam", 6).unwrap();
        for response in [
            USER.1,
            "only-for-tests401",
            r#"{"login":"someone","id":6}200"#,
        ] {
            expect(&[GET, (USER.0, response)]);
            let err = account
                .authorize("https://github.com/studio/Folio.git", Some("sam"))
                .err()
                .unwrap();
            assert!(!err.to_string().contains("only-for-tests"));
        }
        expect(&[
            ("github get", SECRET),
            USER,
            ("generic store", ""),
            ("generic get", ""),
        ]);
        assert!(
            Connection::sign_in(GITHUB, "sam", None)
                .and_then(SignIn::save)
                .is_err()
        );
        expect(&[]);
    }

    #[test]
    fn self_hosted_gitlab_manager_prompts_only_for_tokens() {
        let host = "https://team.example:8443";
        let profile = r#"{"username":"sam","id":9}200"#;
        let user = ("https://team.example:8443/api/v4/user", profile);
        expect(&[("gitlab get pat", SECRET), user, ("generic store", ""), GET]);
        let account = Connection::sign_in(host, "sam", None)
            .and_then(SignIn::save)
            .unwrap();
        assert_eq!(account.id(), 9);
        expect(&[
            ("gitlab get browser,pat", SECRET),
            ("https://gitlab.com/api/v4/user", profile),
        ]);
        Connection::sign_in(GITLAB, "sam", None).unwrap();
        expect(&[]);
    }

    #[test]
    fn self_hosted_gitlab_preserves_the_prefix_and_nested_namespace() {
        let host = "https://team.example/work";
        let user = (
            "https://team.example/work/api/v4/user",
            r#"{"username":"sam","id":9}200"#,
        );
        expect(&[("gitlab get pat", SECRET), user, ("generic store", ""), GET]);
        let account = Connection::sign_in(host, "sam", None)
            .and_then(SignIn::save)
            .unwrap();
        expect(&[
            GET,
            user,
            (
                "https://team.example/work/api/v4/projects?membership=true&simple=true&per_page=100&page=1",
                r#"[{"path_with_namespace":"studio/team/Folio"}]200"#,
            ),
        ]);
        assert_eq!(account.projects().unwrap(), ["studio/team/Folio"]);
        expect(&[
            GET,
            user,
            (
                "https://team.example/work/api/v4/projects/studio%2Fteam%2FFolio",
                r#"{"namespace":{"full_path":"studio/team","avatar_url":"/uploads/group.png"}}200"#,
            ),
            ("https://team.example/work/uploads/group.png", "image200"),
        ]);
        assert_eq!(
            account
                .owner_image("https://team.example/work/studio/team/Folio.git")
                .unwrap()
                .0,
            "studio/team"
        );
        expect(&[]);
    }

    #[test]
    fn exact_origin_and_project_are_required_for_a_connection() {
        let connection =
            Connection::from_profile("https://team.example:8443/work", "sam", 71).unwrap();
        assert!(connection.matches(
            "https://team.example:8443/work/team/nested/Notes.git",
            Some("sam")
        ));
        assert!(!connection.matches(
            "https://team.example:8443/work/team/Notes.git",
            Some("other")
        ));
        for source in [
            "https://team.example:8443/other/team/Notes.git",
            "https://team.example:8443/workshop/a/b",
            "https://team.example/work/x/y",
            "https://team.example:8443/work/../x/y",
            "https://team.example:8443/work/a%2Fb/c",
            "ssh://team.example:8443/work/team/Notes.git",
        ] {
            assert!(!connection.matches(source, Some("sam")));
        }
        for host in [
            "http://team.example",
            "https://team.example/#",
            "https://github.com/x",
            "https://evil@example.org",
            "https://team.example:0",
            "https://team.example/../../",
        ] {
            assert!(Connection::from_profile(host, "sam", 71).is_err());
        }
        let other = Connection::from_profile("https://team.example:8443/work", "sam", 72).unwrap();
        assert_ne!(other.namespace(), connection.namespace());
        assert_eq!(
            connection.api("user"),
            "https://team.example:8443/work/api/v4/user"
        );
        assert_eq!(
            Connection::from_profile(GITHUB, "sam", 71)
                .unwrap()
                .api("user"),
            "https://api.github.com/user"
        );
    }

    #[test]
    fn provider_identity_is_required_and_refusals_do_not_echo_the_response() {
        let response = json!({"login":"Alex","username":"other","id":123,"private":"never-echo"});
        assert_eq!(identity(&response, true, "alex").unwrap(), 123);
        assert!(identity(&response, false, "alex").is_err());
        assert!(identity(&response, true, "sam").is_err());
        assert!(identity(&json!({"login":"alex","id":0}), true, "alex").is_err());
        assert!(
            !identity(&response, false, "sam")
                .unwrap_err()
                .to_string()
                .contains("never-echo")
        );
        for raw in [
            "username=sam\n",
            "password=\n",
            "password=one\npassword=two\n",
            "password=never-echo\rmore\n",
        ] {
            assert!(
                !Credential::parse(raw.as_bytes())
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("never-echo")
            );
        }
    }

    #[test]
    fn git_receives_one_scoped_header_and_no_secret_in_arguments() {
        // This only asks Git to read a config value. No transport is opened.
        let dir = tempfile::tempdir().unwrap();
        let credential =
            Credential::parse(b"username=sam\r\npassword=fixture-not-a-token\r\n\r\n").unwrap();
        let source = "https://git.example/work/a/b.git";
        let value = STANDARD.encode("sam:fixture-not-a-token");
        for (endpoint, matches) in [
            (source, true),
            ("https://git.example/work/a/b.git/info/refs", true),
            ("https://git.example/work/a/b.git-other", false),
            ("https://else.example/work/a/b.git", false),
        ] {
            let mut git = crate::git::git(dir.path());
            credential.configure(&mut git, source, "sam");
            for arg in git.get_args() {
                assert!(!arg.to_string_lossy().contains(&value));
                assert!(!arg.to_string_lossy().contains("fixture-not-a-token"));
            }
            let out = git
                .args(["config", "--get-urlmatch", "http.extraheader", endpoint])
                .output()
                .unwrap();
            assert!(out.status.success());
            let header = String::from_utf8(out.stdout).unwrap();
            if matches {
                assert_eq!(header.trim(), format!("Authorization: Basic {value}"));
            } else {
                assert!(header.trim().is_empty());
            }
        }
    }
}
