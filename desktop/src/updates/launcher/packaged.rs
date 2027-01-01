//! Native smoke test driven by tools/test-update-startup.py in a disposable profile.
use super::*;
use crate::updates::{Channel, feed::Platform, tests as fixtures, transfer};
use chrono::Utc;
use std::{sync::atomic::AtomicBool, thread};

fn export(program: &Path, file: &Path) {
    let status = Command::new(program)
        .arg("--third-party-notices")
        .arg(file)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(file.is_file());
}

#[test]
#[ignore = "requires the isolated native package and session from tools/test-update-startup.py"]
fn offline_notices_survive_trial_and_fallback() {
    let home = PathBuf::from(env::var_os("LUXOGIT_TRIAL_HOME").unwrap());
    let profile = home.join("LuXoGit");
    assert_eq!(crate::profile::path().unwrap(), profile.join("graph.json"));
    let store = profile.join("versions");
    let root = store.join("test");
    let previous = root.join("candidate").join(package::PROGRAM);
    let expected = fs::read_to_string(home.join("fingerprint")).unwrap();
    let input = fs::read(env::var_os("LUXOGIT_TRIAL_PACKAGE").unwrap()).unwrap();
    let version = "0.1.0-alpha.10";
    let mut feed = fixtures::feed();
    feed.platform = Platform::current().unwrap();
    let now = Utc::now().timestamp();
    let mut payload = fixtures::fixture(version, Channel::Preview, now);
    let field = if cfg!(windows) {
        "win64"
    } else {
        "linux_x86_64"
    };
    payload[field] = serde_json::json!({
        "bytes": input.len(), "sha256": package::digest(&input)
    });
    let signed = fixtures::sign(&payload);
    let release = feed.verify(&signed, Channel::Preview, now).unwrap();
    let (archive, _) = release.archive(feed.platform).unwrap();
    package::verify(&input, archive).unwrap();
    let dir = stage(&root, &release.version).unwrap();
    let hashes = package::extract(
        &input,
        cfg!(windows),
        &release.version,
        dir.path(),
        &AtomicBool::new(false),
    )
    .unwrap();
    // Both slots must contain the local test build. Never run a downloaded release.
    let hash = package::digest(&fs::read(&previous).unwrap());
    assert_eq!(hashes, std::slice::from_ref(&hash));
    let current = dir.path().join(package::PROGRAM);
    export(&current, &home.join("fresh.txt"));

    let old = root.join("v0.1.0-alpha.9-old");
    fs::create_dir(&old).unwrap();
    let fallback = old.join(package::PROGRAM);
    fs::copy(&previous, &fallback).unwrap();
    let pointer = root.join("current.json");
    assert!(!pointer.exists());
    atomic(
        &pointer,
        &Pointer {
            current: Slot {
                version: feed.installed.clone(),
                folder: "v0.1.0-alpha.9-old".into(),
                hashes: vec![hash],
            },
            previous: None,
        },
    )
    .unwrap();
    transfer::recheck(&feed, Channel::Preview, &signed, &release).unwrap();
    let runtime = Runtime::register(&store, root.clone(), None).unwrap();
    let staged = Staged {
        dir,
        hashes,
        release,
    };
    let mut trial = Trial::begin(runtime.exclusive().unwrap(), staged, &root, expected).unwrap();
    while !trial.poll().unwrap() {
        thread::sleep(Duration::from_millis(50));
    }
    trial.child.kill().unwrap();
    trial.child.wait().unwrap();
    drop(trial);

    let launcher = "0.1.0-alpha.8".parse().unwrap();
    let check = |path: &Path, output: &str| {
        let slots = read_pointer(&root).unwrap();
        let selected = slots.programs(&root, &launcher).next().unwrap();
        assert_eq!(selected, path);
        export(&selected, &home.join(output));
    };
    check(&current, "installed.txt");
    let displaced = home.join("unavailable");
    fs::rename(&current, &displaced).unwrap();
    check(&fallback, "fallback.txt");
    fs::rename(displaced, &current).unwrap();
    check(&current, "restored.txt");
}
