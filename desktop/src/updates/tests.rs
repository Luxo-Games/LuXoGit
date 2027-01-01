use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer, SigningKey};
use feed::Platform;
use serde_json::json;
use std::{fs, sync::atomic::AtomicBool};

#[test]
fn selected_package_must_still_match_signature_channel_size_and_hash() {
    let state = example();
    let raw = state.prefs.signed_release.as_deref().unwrap();
    let release = state.available().unwrap();
    let valid = |r| transfer::recheck(&feed(), Channel::Preview, raw, r).is_ok();
    assert!(valid(release));
    let mut stale = release.clone();
    stale.version = Version::new(1, 0, 0);
    assert!(!valid(&stale));
    let mut stale = release.clone();
    stale.notes.push('!');
    assert!(!valid(&stale));
    let mut item = feed::Archive {
        bytes: 4,
        sha256: package::digest(b"test"),
    };
    assert!(package::verify(b"test", &item).is_ok());
    assert!(package::verify(b"rest", &item).is_err());
    assert!(package::verify(b"tes", &item).is_err());
    item.bytes = 3;
    assert!(package::verify(b"test", &item).is_err());
    assert!(package::check_space(100, 101).is_err());
    assert!(package::check_space(128 << 20, 32 << 20).is_ok());
}

#[test]
#[ignore = "provide LUXOGIT_PACKAGE_DIR with the signed Preview and all its packages"]
fn extract_published_packages_without_executing_them() {
    let dir = PathBuf::from(std::env::var_os("LUXOGIT_PACKAGE_DIR").unwrap());
    let raw = fs::read_to_string(dir.join("preview.json")).unwrap();
    let mut source = feed();
    let public = STANDARD
        .decode(std::env::var("LUXOGIT_UPDATE_KEY").unwrap())
        .unwrap();
    source.key = ed25519_dalek::VerifyingKey::from_bytes(&public.try_into().unwrap()).unwrap();
    let release = source
        .verify(&raw, Channel::Preview, Utc::now().timestamp())
        .unwrap();
    for platform in [Platform::WindowsX64, Platform::LinuxX64, Platform::MacArm64] {
        let Some((archive, suffix)) = release.archive(platform) else {
            assert_eq!(platform, Platform::MacArm64);
            continue;
        };
        let data = fs::read(dir.join(format!("LuXoGit-v{}-{suffix}", release.version))).unwrap();
        package::verify(&data, archive).unwrap();
        if !platform.portable() {
            continue;
        }
        let windows = platform == Platform::WindowsX64;
        let tmp = tempfile::tempdir().unwrap();
        let hashes = package::extract(
            &data,
            windows,
            &release.version,
            tmp.path(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(package::intact(tmp.path(), &hashes, windows));
        assert!(!tmp.path().join("SampleRepository").exists());
    }
}

#[test]
#[ignore = "requires a configured preview build and public network access"]
fn download_preview_without_installing() {
    let mut source = Feed::configured().unwrap();
    source.installed = Version::new(0, 0, 0);
    let now = Utc::now().timestamp();
    let raw = source.check(Channel::Preview).unwrap();
    let selected = source.verify(&raw, Channel::Preview, now).unwrap();
    if !source.platform.portable() {
        // The user downloads the Mac release in their browser.
        assert!(
            source
                .download(&selected)
                .unwrap()
                .1
                .ends_with("-macos-arm64.dmg")
        );
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let transfer = transfer::Transfer::start(
        &Context::default(),
        source,
        Channel::Preview,
        selected,
        tmp.path(),
    );
    let start = std::time::Instant::now();
    loop {
        if let Some(result) = transfer.job.poll() {
            let staged = result.unwrap();
            assert!(package::intact(
                staged.dir.path(),
                &staged.hashes,
                cfg!(windows)
            ));
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(180));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
}

fn signing_key() -> SigningKey {
    SigningKey::from_bytes(&[13; 32])
}

pub(super) fn feed() -> Feed {
    Feed {
        platform: Platform::WindowsX64,
        base: "https://updates.example.org/desktop/",
        key: signing_key().verifying_key(),
        installed: "0.1.0-alpha.9".parse().unwrap(),
        default_channel: Channel::Preview,
    }
}

fn signed(version: &str, channel: Channel, now: i64) -> String {
    sign(&fixture(version, channel, now))
}

fn listing(tag: &str, name: &str) -> serde_json::Value {
    json!({
        "tag_name": tag, "draft": false, "prerelease": tag.contains('-'),
        "assets": [{"name": name, "state": "uploaded", "browser_download_url": "https://invalid.example/"}]
    })
}

#[test]
fn github_preview_skips_unsigned_drafts_and_partial_uploads_and_orders_semver() {
    let mut draft = listing("v2.0.0", "preview.json");
    draft["draft"] = json!(true);
    let mut partial = listing("v1.0.0", "preview.json");
    partial["assets"][0]["state"] = json!("starter");
    let page = json!([
        listing("v0.1.0-alpha.9", "preview.json"),
        listing("v0.1.0-alpha.11", "preview.json"),
        listing("v0.1.0-alpha.10", "preview.json"),
        listing("v0.1.0-alpha.12", "package.zip"),
        listing("v3.0.0", "stable.json"),
        listing("v4.0.0+build", "preview.json"),
        listing("v5.0.0/../../", "preview.json"),
        draft,
        partial
    ]);
    let source = Feed {
        base: feed::GITHUB,
        ..feed()
    };
    let raw = signed("0.1.0-alpha.11", Channel::Preview, Utc::now().timestamp());
    let mut requests = Vec::new();
    let checked = source
        .check_with(Channel::Preview, |url, limit| {
            requests.push((url.to_owned(), limit));
            Ok(if requests.len() == 1 {
                page.to_string()
            } else {
                raw.clone()
            })
        })
        .unwrap();
    assert_eq!(checked, raw);
    assert_eq!(requests, [
        ("https://api.github.com/repos/Luxo-Games/LuXoGit/releases?per_page=30&page=1".into(), 2 << 20),
        ("https://github.com/Luxo-Games/LuXoGit/releases/download/v0.1.0-alpha.11/preview.json".into(), 65536),
    ]);
}

#[test]
fn github_checks_channel_signature_and_tag_before_accepting_a_feed() {
    let source = Feed {
        base: feed::GITHUB,
        ..feed()
    };
    let mut prerelease = listing("v3.0.0", "stable.json");
    prerelease["prerelease"] = json!(true);
    let page = json!([
        prerelease,
        listing("v2.0.0-alpha", "stable.json"),
        listing("v2.0.0", "preview.json"),
        listing("v1.0.0", "stable.json")
    ]);
    let check = |raw: String| {
        source.check_with(Channel::Stable, |url, _| {
            if url.starts_with("https://api.github.com/") {
                return Ok(page.to_string());
            }
            assert_eq!(url, format!("{}v1.0.0/stable.json", feed::GITHUB));
            Ok(raw.clone())
        })
    };
    let now = Utc::now().timestamp();
    assert!(check(signed("1.0.0", Channel::Stable, now)).is_ok());
    assert!(check(signed("1.0.1", Channel::Stable, now)).is_err());
    assert!(check(signed("1.0.0", Channel::Preview, now)).is_err());
    assert!(check(signed("1.0.0", Channel::Stable, now - 8 * DAY)).is_err());
    assert!(check("{}".into()).is_err());
    let mut calls = 0;
    let absent = source.check_with(Channel::Stable, |_, _| {
        calls += 1;
        Ok(json!(vec![listing("v1.0.0", "preview.json"); 30]).to_string())
    });
    assert!(absent.is_err());
    assert_eq!(calls, 3);

    let newer = signed("1.1.0", Channel::Stable, now);
    let found = source
        .check_with(Channel::Stable, |url, _| {
            if url.ends_with("page=1") {
                return Ok(json!(vec![listing("v1.0.0", "stable.json"); 30]).to_string());
            }
            if url.ends_with("page=2") {
                return Ok(json!([listing("v1.1.0", "stable.json")]).to_string());
            }
            assert_eq!(url, format!("{}v1.1.0/stable.json", feed::GITHUB));
            Ok(newer.clone())
        })
        .unwrap();
    assert_eq!(found, newer);
}

#[test]
fn bridge_uses_identical_signed_packages_but_the_next_check_and_download_use_github() {
    let now = Utc::now().timestamp();
    let mut data = fixture("0.1.0-alpha.12", Channel::Preview, now);
    data["macos_arm64"] = json!({"bytes": 8192, "sha256": "c".repeat(64)});
    let bridge = sign(&data);
    let old = Feed {
        base: "https://downloads.luxo.games/luxogit/",
        ..feed()
    };
    let raw = old
        .check_with(Channel::Preview, |url, _| {
            assert_eq!(url, "https://downloads.luxo.games/luxogit/preview.json");
            assert!(feed::redirect_args(url).is_empty());
            Ok(bridge.clone())
        })
        .unwrap();
    let release = old.verify(&raw, Channel::Preview, now).unwrap();
    for (platform, suffix) in [
        (Platform::WindowsX64, "win64.zip"),
        (Platform::LinuxX64, "linux-x86_64.tar.gz"),
        (Platform::MacArm64, "macos-arm64.dmg"),
    ] {
        let legacy = Feed {
            platform,
            ..old.clone()
        };
        let next = Feed {
            base: feed::GITHUB,
            installed: release.version.clone(),
            ..legacy.clone()
        };
        let (archive, current_url) = legacy.download(&release).unwrap();
        let (same, github_url) = next.download(&release).unwrap();
        assert!(archive == same);
        assert_eq!(
            current_url,
            format!("{}LuXoGit-v0.1.0-alpha.12-{suffix}", old.base)
        );
        assert_eq!(
            github_url,
            format!(
                "{}v0.1.0-alpha.12/LuXoGit-v0.1.0-alpha.12-{suffix}",
                feed::GITHUB
            )
        );
        assert!(feed::redirect_args(&current_url).is_empty());
        assert_eq!(
            feed::redirect_args(&github_url),
            ["--location", "--proto-redir", "=https", "--max-redirs", "2"]
        );
        let fresh = next
            .check_with(Channel::Preview, |url, _| {
                if url.starts_with("https://api.github.com/") {
                    assert!(feed::redirect_args(url).is_empty());
                    return Ok(json!([listing("v0.1.0-alpha.13", "preview.json")]).to_string());
                }
                assert_eq!(url, format!("{}v0.1.0-alpha.13/preview.json", feed::GITHUB));
                data["version"] = json!("0.1.0-alpha.13");
                Ok(sign(&data))
            })
            .unwrap();
        let update = next.verify(&fresh, Channel::Preview, now).unwrap();
        transfer::recheck(&next, Channel::Preview, &fresh, &update).unwrap();
        assert_eq!(
            next.download(&update).unwrap().1,
            format!(
                "{}v0.1.0-alpha.13/LuXoGit-v0.1.0-alpha.13-{suffix}",
                feed::GITHUB
            )
        );
    }
}

pub(super) fn fixture(version: &str, channel: Channel, now: i64) -> serde_json::Value {
    json!({
        "schema": 1, "version": version, "channel": channel, "published": now,
        "expires": now + 7 * DAY, "notes": "Restore the active worktree.",
        "win64": {"bytes": 1024, "sha256": "a".repeat(64)},
        "linux_x86_64": {"bytes": 4096, "sha256": "b".repeat(64)}
    })
}

pub(super) fn sign(data: &serde_json::Value) -> String {
    let payload = serde_json::to_vec(data).unwrap();
    let signature = signing_key().sign(&payload);
    json!({"payload": STANDARD.encode(payload), "signature": STANDARD.encode(signature.to_bytes())})
        .to_string()
}

pub(crate) fn example() -> Updates {
    example_for(Platform::WindowsX64, false)
}

pub(crate) fn browser_examples() -> [(Updates, &'static str, &'static str); 3] {
    [
        (example_for(Platform::WindowsX64, true), "win64.zip", "a"),
        (
            example_for(Platform::LinuxX64, true),
            "linux-x86_64.tar.gz",
            "b",
        ),
        (
            example_for(Platform::MacArm64, true),
            "macos-arm64.dmg",
            "c",
        ),
    ]
}

pub(crate) fn missing_mac_example() -> Updates {
    example_for(Platform::MacArm64, false)
}

fn example_for(platform: Platform, has_dmg: bool) -> Updates {
    let now = Utc::now().timestamp();
    let mut source = Feed { platform, ..feed() };
    if platform == Platform::MacArm64 {
        source.base = feed::GITHUB;
    }
    let mut updates = Updates::load_with(Some(source.clone()), None, false)
        .unwrap()
        .unwrap();
    updates.prefs.last_attempt = Some(now);
    let mut data = fixture("0.1.0-alpha.10", Channel::Preview, now);
    if has_dmg {
        data["macos_arm64"] = json!({"bytes": 8192, "sha256": "c".repeat(64)});
    }
    let raw = source.check_with(Channel::Preview, |url, _| {
        if url.starts_with("https://api.github.com/") {
            return Ok(json!([listing("v0.1.0-alpha.10", "preview.json")]).to_string());
        }
        Ok(sign(&data))
    });
    updates.finish(raw, now);
    updates
}

#[test]
fn platform_detection_and_builds_without_a_feed_do_not_default_to_linux() {
    assert_eq!(
        Platform::detect("windows", "x86_64"),
        Some(Platform::WindowsX64)
    );
    assert_eq!(
        Platform::detect("linux", "x86_64"),
        Some(Platform::LinuxX64)
    );
    assert_eq!(
        Platform::detect("macos", "aarch64"),
        Some(Platform::MacArm64)
    );
    for (os, arch) in [
        ("macos", "x86_64"),
        ("windows", "aarch64"),
        ("linux", "aarch64"),
        ("other", "x86_64"),
    ] {
        assert!(Platform::detect(os, arch).is_none());
    }

    let ctx = Context::default();
    let mut development = Updates::load_with(None, None, false).unwrap().unwrap();
    development.poll(&ctx);
    for automatic in [false, true] {
        development.start(&ctx, DAY, automatic, |_, _| {
            panic!("checked without a feed")
        });
        assert!(development.pending.is_none());
        assert!(development.prefs.last_attempt.is_none());
    }
}

#[test]
fn mac_download_is_preview_only_and_never_uses_a_portable_installation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("updates.json");
    let source = Feed {
        platform: Platform::MacArm64,
        ..feed()
    };
    let load = |probe| Updates::load_with(Some(source.clone()), Some(path.clone()), probe);
    assert!(load(true).is_err());
    let mut state = load(false).unwrap().unwrap();
    assert!(state.runtime.is_none());
    assert!(!dir.path().join("versions").exists());
    let now = Utc::now().timestamp();
    let ctx = Context::default();
    state.set_automatic(false, now);
    state.start(&ctx, now, true, |_, _| panic!("checked after opt-out"));
    assert!(state.pending.is_none());
    let mut data = fixture("1.2.3", Channel::Preview, now);
    data["macos_arm64"] = json!({"bytes": 8192, "sha256": "c".repeat(64)});
    state.start(&ctx, now, false, move |_, _| Ok(sign(&data)));
    let start = std::time::Instant::now();
    while state.pending.is_some() {
        assert!(start.elapsed() < Duration::from_secs(5));
        state.poll(&ctx);
        std::thread::yield_now();
    }
    assert!(state.notify());
    state.download(&ctx);
    assert!(state.transfer.is_none());
    assert!(!dir.path().join("versions").exists());
    let mut cached = load(false).unwrap().unwrap();
    cached.finish(Err(io::Error::other("offline")), now);
    assert!(cached.notify());
    cached.finish(Ok(signed("1.2.2", Channel::Preview, now)), now);
    assert!(cached.error.is_some());
    assert!(cached.notify());
    cached.finish(Ok(signed("1.2.4", Channel::Preview, now)), now);
    assert!(!cached.notify());
    assert!(source.download(cached.release.as_ref().unwrap()).is_none());
    assert!(!load(false).unwrap().unwrap().notify());
}

#[test]
fn invalid_or_expired_mac_metadata_cannot_offer_a_download() {
    let source = Feed {
        platform: Platform::MacArm64,
        ..feed()
    };
    let now = DAY;
    let mut data = fixture("1.2.3", Channel::Preview, now);
    for invalid in [
        json!({"bytes":0, "sha256":"a".repeat(64)}),
        json!({"bytes":1, "sha256":"z".repeat(64)}),
        json!({"bytes":1}),
    ] {
        data["macos_arm64"] = invalid;
        assert!(source.verify(&sign(&data), Channel::Preview, now).is_err());
    }
    data["macos_arm64"] = json!({"bytes":1, "sha256":"c".repeat(64)});
    let raw = sign(&data);
    assert!(source.verify(&raw, Channel::Stable, now).is_err());
    assert!(
        source
            .verify(&raw, Channel::Preview, now + 7 * DAY)
            .is_err()
    );
    let mut tampered: serde_json::Value = serde_json::from_str(&raw).unwrap();
    data["macos_arm64"]["bytes"] = json!(2);
    tampered["payload"] = json!(STANDARD.encode(serde_json::to_vec(&data).unwrap()));
    assert!(
        source
            .verify(&tampered.to_string(), Channel::Preview, now)
            .is_err()
    );
    data["channel"] = json!(Channel::Stable);
    assert!(source.verify(&sign(&data), Channel::Stable, now).is_err());
}

pub(crate) fn staged_example(dir: &std::path::Path) -> Updates {
    let mut state = example();
    let store = dir.join("versions");
    let root = store.join("install");
    let release = state.release.clone().unwrap();
    state.file = Some(dir.join("updates.json"));
    state.save();
    state.runtime = Some(launcher::Runtime::register(&store, root.clone(), None).unwrap());
    // Missing files simulate a package removed between download and restart.
    state.staged = Some(launcher::Staged {
        dir: launcher::stage(&root, &release.version).unwrap(),
        release,
        hashes: vec![],
    });
    state
}

#[test]
fn cancelled_transfer_drops_late_results_and_retry_does_not_restart() {
    let ctx = Context::default();
    let mut state = example();
    let cancelled = std::sync::Arc::new(transfer::Progress::default());
    cancelled.cancel();
    state.transfer = Some(transfer::Transfer {
        progress: cancelled,
        job: Job::spawn(&ctx, || Err(io::Error::other("connection closed"))),
    });
    let poll = |state: &mut Updates| {
        let start = std::time::Instant::now();
        while state.transfer.is_some() {
            state.poll_download(&ctx);
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
    };
    poll(&mut state);
    assert!(state.error.is_none());
    state.transfer = Some(transfer::Transfer {
        progress: Default::default(),
        job: Job::spawn(&ctx, || Err(io::Error::other("interrupted"))),
    });
    poll(&mut state);
    assert!(state.retry);
    let release = state.available().unwrap().clone();
    state.transfer = Some(transfer::Transfer {
        progress: Default::default(),
        job: Job::spawn(&ctx, move || {
            Ok(launcher::Staged {
                dir: tempfile::tempdir()?,
                release,
                hashes: vec![],
            })
        }),
    });
    poll(&mut state);
    assert!(state.staged.is_some() && !state.restart_requested && !state.retry);
    state.select(Channel::Stable);
    assert!(state.staged.is_none());
}

#[test]
fn signed_preview_orders_numeric_versions_and_selects_both_archives() {
    let state = example();
    let release = state.available().unwrap();
    let mut source = feed();
    let (windows, win_name) = source.download(release).unwrap();
    assert_eq!(windows.bytes, 1024);
    assert_eq!(
        win_name,
        "https://updates.example.org/desktop/LuXoGit-v0.1.0-alpha.10-win64.zip"
    );
    source.platform = Platform::LinuxX64;
    let (linux, linux_name) = source.download(release).unwrap();
    assert_eq!(linux.bytes, 4096);
    assert_eq!(
        linux_name,
        "https://updates.example.org/desktop/LuXoGit-v0.1.0-alpha.10-linux-x86_64.tar.gz"
    );
    source.platform = Platform::MacArm64;
    assert!(source.download(release).is_none());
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
fn stale_update_checks_keep_the_latest_preferences_and_channel() {
    let ctx = Context::default();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("updates.json");
    let now = Utc::now().timestamp();
    let open = || Updates::open(Some(feed()), Some(path.clone()), now);
    let mut stale = open();
    let mut manual = open();
    let mut current = open();
    current.select(Channel::Stable);
    current.set_automatic(false, now);
    current.finish(Ok(signed("1.0.0", Channel::Stable, now)), now);
    assert!(current.edit_reminder(now, |prefs| prefs.skipped = Some(Version::new(1, 0, 0))));
    let before = fs::read(&path).unwrap();
    stale.start(&ctx, now, true, |_, _| panic!("checked after opt-out"));
    assert!(stale.pending.is_none());
    assert_eq!(fs::read(&path).unwrap(), before);
    manual.start(&ctx, now, false, |_, _| Err(io::Error::other("offline")));
    assert!(manual.pending.is_some());
    assert_eq!(manual.channel(), Channel::Stable);
    assert!(open().prefs.disabled);
    assert_eq!(open().prefs.skipped, current.prefs.skipped);

    for success in [true, false] {
        current.set_automatic(true, now);
        assert!(current.edit_reminder(now, |prefs| prefs.skipped = None));
        let mut stale = open();
        stale.start(&ctx, now, false, |_, _| Err(io::Error::other("offline")));
        current.set_automatic(false, now);
        let version = current.available().unwrap().version.clone();
        assert!(current.edit_reminder(now, |prefs| prefs.skipped = Some(version)));
        let result = if success {
            Ok(signed("1.1.1", Channel::Stable, now))
        } else {
            Err(io::Error::other("offline"))
        };
        stale.finish(result, now + 1);
        assert_eq!(open().prefs.skipped, current.prefs.skipped);
        assert!(open().prefs.disabled);
        assert_eq!(stale.error.is_none(), success);
        assert_eq!(open().prefs.last_success, Some(now + 1));
    }
}

#[test]
fn late_results_from_another_channel_leave_the_new_choice_intact() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    for success in [true, false] {
        let path = dir.path().join(format!("updates-{success}.json"));
        let open = || Updates::open(Some(feed()), Some(path.clone()), DAY);
        let mut stale = open();
        let mut current = open();
        stale.start(&ctx, DAY, false, |_, _| Err(io::Error::other("offline")));
        current.select(Channel::Stable);
        current.set_automatic(false, DAY);
        current.finish(Ok(signed("1.0.0", Channel::Stable, DAY)), DAY);
        assert!(current.edit_reminder(DAY, |prefs| prefs.skipped = Some(Version::new(1, 0, 0))));
        let before = fs::read(&path).unwrap();
        let result = if success {
            Ok(signed("1.1.0", Channel::Preview, DAY))
        } else {
            Err(io::Error::other("offline"))
        };
        stale.finish(result, DAY + 1);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(stale.channel(), Channel::Stable);
        assert!(stale.prefs.disabled && !stale.reminder(DAY));
        assert!(stale.error.is_none());
    }
}

#[test]
fn expired_cache_does_not_erase_a_new_check_in_another_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("updates.json");
    let ctx = Context::default();
    let now = 9 * DAY;
    let open = || Updates::open(Some(feed()), Some(path.clone()), now);
    let mut previous = open();
    previous.finish(Ok(signed("1.0.0", Channel::Preview, DAY)), DAY);

    let mut checking = open();
    assert!(checking.available().is_none());
    checking.start(&ctx, now, true, |_, _| Err(io::Error::other("offline")));
    assert!(checking.pending.is_some());
    let mut other = open();
    assert_eq!(other.prefs.last_attempt, Some(now));
    other.set_automatic(false, now);
    checking.finish(Ok(signed("1.1.0", Channel::Preview, now)), now);
    let saved = open();
    assert!(saved.prefs.disabled);
    assert_eq!(saved.available().unwrap().version, Version::new(1, 1, 0));
}

#[test]
fn automatic_checks_honor_another_windows_schedule_and_writer_lock() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let path = dir.path().join("updates.json");
    let open = || Updates::open(Some(feed()), Some(path.clone()), DAY);
    let mut stale = open();
    let mut current = open();
    current.start(&ctx, DAY, true, |_, _| Err(io::Error::other("offline")));
    assert!(current.pending.is_some());
    stale.start(&ctx, DAY + 1, true, |_, _| panic!("already checked"));
    assert!(stale.pending.is_none());
    assert_eq!(stale.delay(DAY + 1), DAY - 1);
    let lock = fs::File::options()
        .write(true)
        .open(path.with_extension("lock"))
        .unwrap();
    lock.try_lock().unwrap();
    stale.start(&ctx, 2 * DAY, true, |_, _| panic!("writer busy"));
    assert!(stale.pending.is_none() && stale.storage_error.is_some());
    assert_eq!(open().prefs.last_attempt, Some(DAY));
    assert_eq!(stale.delay(2 * DAY), RETRY_AFTER);
    drop(lock);
    stale.start(&ctx, 2 * DAY + RETRY_AFTER, true, |_, _| {
        Err(io::Error::other("offline"))
    });
    assert!(stale.pending.is_some() && stale.storage_error.is_none());
}

#[test]
fn editing_preferences_during_a_check_cannot_adopt_another_windows_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("updates.json");
    let ctx = Context::default();
    let open = || Updates::open(Some(feed()), Some(path.clone()), DAY);
    let mut stale = open();
    let mut current = open();
    stale.start(&ctx, DAY, false, |_, _| Err(io::Error::other("offline")));
    current.start(&ctx, DAY + 1, false, |_, _| {
        Err(io::Error::other("offline"))
    });
    stale.set_automatic(false, DAY + 2);
    assert_eq!(stale.prefs.last_attempt, Some(DAY + 1));
    let before = fs::read(&path).unwrap();
    stale.finish(Ok(signed("1.1.0", Channel::Preview, DAY)), DAY + 3);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(stale.available().is_none() && stale.prefs.disabled);
}

#[test]
fn unreadable_update_preferences_survive_a_manual_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("updates.json");
    fs::write(&path, "broken").unwrap();
    let mut stale = Updates::open(Some(feed()), Some(path.clone()), DAY);
    stale.start(&Context::default(), DAY, false, |_, _| {
        Err(io::Error::other("offline"))
    });
    assert!(stale.pending.is_some());
    stale.finish(Ok(signed("1.0.0", Channel::Preview, DAY)), DAY);
    assert!(stale.available().is_some());
    assert!(stale.storage_error.is_some());
    assert_eq!(fs::read(&path).unwrap(), b"broken");
}

#[test]
fn single_background_job_manual_check_while_disabled_and_channel_change() {
    let ctx = Context::default();
    let now = Utc::now().timestamp();
    let mut state = Updates::open(Some(feed()), None, now);
    state.prefs.disabled = true;
    state.poll(&ctx);
    assert!(state.pending.is_none());
    state.start(&ctx, now, false, |_, _| Err(io::Error::other("offline")));
    state.start(&ctx, now, false, |_, _| panic!("overlapping check"));
    let start = std::time::Instant::now();
    while state.pending.is_some() {
        assert!(start.elapsed() < Duration::from_secs(3));
        state.poll(&ctx);
        std::thread::yield_now();
    }
    assert_eq!(state.error.as_deref(), Some("offline"));
    state.start(&ctx, now, false, move |_, c| Ok(signed("1.0.0", c, now)));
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
    fs::write(dir.join("LuXoGit-v0.1.1-macos-arm64.dmg"), b"mac").unwrap();
    let python = std::env::var_os("PYTHON").unwrap_or_else(|| "python3".into());
    for (channel, mac) in [
        (Channel::Preview, false),
        (Channel::Preview, true),
        (Channel::Stable, false),
    ] {
        let name = channel.name().to_ascii_lowercase();
        assert!(
            Command::new(&python)
                .args(["-I", "-B", "../tools/update-feed.py"])
                .arg(dir)
                .args(["v0.1.1", "--channel", &name])
                .args(mac.then_some("--macos-arm64"))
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
        assert_eq!(release.archive(Platform::WindowsX64).unwrap().0.bytes, 7);
        assert_eq!(release.archive(Platform::LinuxX64).unwrap().0.bytes, 5);
        let dmg = release.archive(Platform::MacArm64);
        assert_eq!(dmg.is_some(), mac);
        if let Some((archive, suffix)) = dmg {
            assert_eq!(suffix, "macos-arm64.dmg");
            package::verify(b"mac", archive).unwrap();
        }
        assert_eq!(release.notes, "Line one\nLine two · café");
    }
}
