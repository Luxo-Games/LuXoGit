use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;

fn signing_key() -> SigningKey {
    SigningKey::from_bytes(&[13; 32])
}

fn feed() -> Feed {
    Feed {
        base: "https://updates.example.org/desktop/",
        key: signing_key().verifying_key(),
        installed: "0.1.0-alpha.9".parse().unwrap(),
        default_channel: Channel::Preview,
    }
}

fn signed(version: &str, channel: Channel, now: i64) -> String {
    let payload = serde_json::to_vec(&json!({
        "schema": 1, "version": version, "channel": channel, "published": now,
        "expires": now + 7 * DAY, "notes": "Restore the active worktree.",
        "win64": {"bytes": 1024, "sha256": "a".repeat(64)},
        "linux_x86_64": {"bytes": 4096, "sha256": "b".repeat(64)}
    }))
    .unwrap();
    let signature = signing_key().sign(&payload);
    json!({"payload": STANDARD.encode(payload), "signature": STANDARD.encode(signature.to_bytes())})
        .to_string()
}

pub(crate) fn example() -> Updates {
    let now = Utc::now().timestamp();
    let mut updates = Updates::open(Some(feed()), None, now);
    updates.prefs.last_attempt = Some(now);
    updates.finish(Ok(signed("0.1.0-alpha.10", Channel::Preview, now)), now);
    updates
}

#[test]
fn signed_preview_orders_numeric_versions_and_selects_both_archives() {
    let state = example();
    let release = state.available().unwrap();
    let (windows, win_name) = release.archive(true);
    assert_eq!(windows.bytes, 1024);
    assert_eq!(win_name, "LuXoGit-v0.1.0-alpha.10-win64.zip");
    let (linux, linux_name) = release.archive(false);
    assert_eq!(linux.bytes, 4096);
    assert_eq!(linux_name, "LuXoGit-v0.1.0-alpha.10-linux-x86_64.tar.gz");
    let mut stable = feed();
    stable.installed = "0.1.0".parse().unwrap();
    stable.default_channel = Channel::Stable;
    let mut state = Updates::open(Some(stable), None, DAY);
    assert_eq!(state.channel(), Channel::Stable);
    for v in ["0.0.9", "0.1.0", "0.1.1"] {
        state.finish(Ok(signed(v, Channel::Stable, DAY)), DAY);
        assert_eq!(state.reminder(DAY), v == "0.1.1");
    }
    state.finish(Ok(signed("0.1.0", Channel::Stable, DAY)), DAY);
    assert!(state.error.is_some());
    assert_eq!(state.available().unwrap().version.to_string(), "0.1.1");
}

#[test]
fn invalid_untrusted_expired_and_wrong_channel_metadata_cannot_offer_a_download() {
    let now = DAY;
    let valid = signed("1.2.3", Channel::Stable, now);
    let mut tampered: serde_json::Value = serde_json::from_str(&valid).unwrap();
    tampered["payload"] = json!(STANDARD.encode(b"{}"));
    for data in [
        tampered.to_string(),
        String::from("{}"),
        " ".repeat(65537),
        signed("1.2.3-alpha.1", Channel::Stable, now),
        signed("1.2.3", Channel::Preview, now),
        signed("1.2.3+build", Channel::Stable, now),
        signed("../unexpected", Channel::Stable, now),
    ] {
        assert!(feed().verify(&data, Channel::Stable, now).is_err());
    }
    assert!(
        feed()
            .verify(&valid, Channel::Stable, now + 7 * DAY)
            .is_err()
    );
    assert!(feed().verify(&valid, Channel::Stable, now - 301).is_err());
    let mut other = feed();
    other.key = SigningKey::from_bytes(&[99; 32]).verifying_key();
    assert!(other.verify(&valid, Channel::Stable, now).is_err());
}

#[test]
fn preferences_survive_restart_and_cached_information_is_reverified() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("updates.json");
    let open = || Updates::open(Some(feed()), Some(path.clone()), DAY);
    let mut state = open();
    state.prefs.last_attempt = Some(DAY);
    state.prefs.disabled = true;
    state.prefs.later = Some(("1.0.0".parse().unwrap(), 2 * DAY));
    state.finish(Ok(signed("1.0.0", Channel::Preview, DAY)), DAY);
    let mut restored = open();
    assert!(restored.prefs.disabled);
    assert_eq!(restored.delay(DAY + 1), DAY - 1);
    assert_eq!(restored.delay(2 * DAY), 0);
    assert_eq!(restored.delay(DAY - 1), 0);
    assert!(!restored.reminder(DAY));
    assert!(restored.reminder(2 * DAY));
    restored.prefs.skipped = Some("1.0.0".parse().unwrap());
    restored.save();
    let mut restored = open();
    assert!(!restored.reminder(2 * DAY));
    restored.finish(Ok(signed("1.0.1", Channel::Preview, DAY)), DAY);
    assert!(restored.reminder(DAY));
    restored.prefs.signed_release = Some("invalid".to_string());
    restored.save();
    assert!(open().available().is_none());
    restored.select(Channel::Stable);
    assert_eq!(open().channel(), Channel::Stable);
    assert!(open().prefs.disabled);
    fs::write(&path, "broken").unwrap();
    assert!(open().prefs.disabled);
}

#[test]
fn single_background_job_manual_check_while_disabled_and_channel_change() {
    let ctx = Context::default();
    let now = Utc::now().timestamp();
    let mut state = Updates::open(Some(feed()), None, now);
    state.prefs.disabled = true;
    state.poll(&ctx);
    assert!(state.pending.is_none());
    state.start(&ctx, now, |_, _| Err(io::Error::other("offline")));
    state.start(&ctx, now, |_, _| panic!("overlapping check"));
    let start = std::time::Instant::now();
    while state.pending.is_some() {
        assert!(start.elapsed() < Duration::from_secs(3));
        state.poll(&ctx);
        std::thread::yield_now();
    }
    assert_eq!(state.error.as_deref(), Some("offline"));
    state.start(&ctx, now, move |_, c| Ok(signed("1.0.0", c, now)));
    state.select(Channel::Stable);
    state.poll(&ctx);
    assert!(state.pending.is_none() && state.available().is_none());
}

#[test]
#[ignore = "release integration test requires Python 3.11+ and OpenSSL 3"]
fn publisher_and_client_agree_on_signed_bytes() {
    use std::process::Command;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let key = dir.join("test.pem");
    assert!(
        Command::new("openssl")
            .args(["genpkey", "-algorithm", "ED25519", "-out"])
            .arg(&key)
            .status()
            .unwrap()
            .success()
    );
    let public = Command::new("openssl")
        .args(["pkey", "-pubout", "-outform", "DER", "-in"])
        .arg(&key)
        .output()
        .unwrap();
    assert!(public.status.success());
    let raw = &public.stdout[public.stdout.len() - 32..];
    let mut source = feed();
    source.key = ed25519_dalek::VerifyingKey::from_bytes(&raw.try_into().unwrap()).unwrap();
    fs::write(dir.join("LuXoGit-v0.1.1-win64.zip"), b"windows").unwrap();
    fs::write(dir.join("LuXoGit-v0.1.1-linux-x86_64.tar.gz"), b"linux").unwrap();
    let python = std::env::var_os("PYTHON").unwrap_or_else(|| "python3".into());
    for channel in [Channel::Preview, Channel::Stable] {
        let name = channel.name().to_ascii_lowercase();
        assert!(
            Command::new(&python)
                .args(["-I", "-B", "../tools/update-feed.py"])
                .arg(dir)
                .args(["v0.1.1", "--channel", &name])
                .env(
                    "LUXOGIT_UPDATE_SIGNING_KEY",
                    fs::read_to_string(&key).unwrap()
                )
                .env("LUXOGIT_UPDATE_KEY", STANDARD.encode(raw))
                .env("LUXOGIT_UPDATE_NOTES", "Line one\nLine two · café")
                .status()
                .unwrap()
                .success()
        );
        let envelope = fs::read_to_string(dir.join(format!("{name}.json"))).unwrap();
        let release = source
            .verify(&envelope, channel, Utc::now().timestamp())
            .unwrap();
        assert_eq!(release.archive(true).0.bytes, 7);
        assert_eq!(release.archive(false).0.bytes, 5);
        assert_eq!(release.notes, "Line one\nLine two · café");
    }
}
