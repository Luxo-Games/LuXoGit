use super::*;

fn press(ui: &mut BranchUi, label: &str) {
    for _ in 0..4 {
        ui.frame(vec![]);
    }
    let pos = ui.wait(label);
    assert!(Rect::from_min_size(Pos2::ZERO, ui.size).contains(pos));
    ui.click_at(pos);
}

#[test]
fn updates_open_from_both_views_and_download_only_on_request() {
    let mut ui = BranchUi::new();
    ui.app.updates = crate::updates::tests::example();
    ui.size = vec2(760., 480.);
    press(&mut ui, "Update available");
    ui.wait("Restore the active worktree.");
    assert!(ui.opened_url.is_none());
    press(&mut ui, "Download in browser");
    let suffix = if cfg!(windows) {
        "win64.zip"
    } else {
        "linux-x86_64.tar.gz"
    };
    assert_eq!(
        ui.opened_url.take().unwrap(),
        format!("https://updates.example.org/desktop/LuXoGit-v0.1.0-alpha.10-{suffix}")
    );
    press(&mut ui, "Copy SHA-256");
    assert_eq!(
        ui.copied.take().unwrap(),
        if cfg!(windows) { "a" } else { "b" }.repeat(64)
    );
    ui.size = vec2(1280., 720.);
    press(&mut ui, "Later");
    assert!(!ui.app.updates.notify());
    assert!(!ui.app.accounts.open);
    assert_eq!(ui.app.tabs.len(), 1);
    ui.app.tabs.clear();
    press(&mut ui, "Updates…");
    press(&mut ui, "Resume reminder");
    press(&mut ui, "Done");
    press(&mut ui, "Update available");
    press(&mut ui, "Skip this version");
    assert!(!ui.app.updates.notify());
    press(&mut ui, "Updates…");
    press(&mut ui, "Undo skip");
    press(&mut ui, "Check automatically every day");
    press(&mut ui, "Stable");
    assert!(!ui.app.updates.notify());
    assert!(ui.opened_url.is_none());
}

#[test]
fn updates_keep_accounts_tabs_and_git_changes_when_staged_files_disappear() {
    use std::fs;
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let graph = dir.path().join("graph.json");
    let file = dir.path().join("session.json");
    ui.app.resume = crate::resume::Resume::load(Some(file.clone())).0;
    ui.app.updates = crate::updates::tests::staged_example(dir.path());
    let first = ui.app.tabs[0].repo.root.clone();
    let second = dir.path().join("sample");
    fs::create_dir(&second).unwrap();
    fixture(&second);
    ui.app.tabs.push(Session::open(second).unwrap());
    ui.app.active = 1;
    let second = ui.app.tabs[1].repo.root.clone();
    let remote = "https://github.com/tester/project.git";
    ui.app.settings.view.accounts = serde_json::from_value(serde_json::json!({
        "hosts": {"https://github.com": ["tester"]},
        "connected": {"https://github.com@tester": 57},
        "projects": {"https://github.com@tester": ["tester/project"]},
        "checkouts": {}
    }))
    .unwrap();
    ui.app
        .settings
        .view
        .accounts
        .assign(&first, remote, "tester");
    ui.app.settings.view.zoom = 110;
    fs::write(first.join("toolbar.toml"), "staged").unwrap();
    assert!(
        git(&first)
            .args(["add", "toolbar.toml"])
            .status()
            .unwrap()
            .success()
    );
    fs::write(first.join("toolbar.toml"), "unstaged").unwrap();
    let index = fs::read(first.join(".git/index")).unwrap();
    let version = semver::Version::parse("0.1.0-alpha.10").unwrap();
    press(&mut ui, "Update available");
    ui.wait("Install and restart");
    assert!(!file.exists());
    press(&mut ui, "Install and restart");
    ui.wait("Couldn’t restart. Staged files changed. Download again.");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Check dependencies"));
    assert!(ui.app.exit == crate::exit::State::Idle);
    let restored = crate::profile::Profile::load(&graph).unwrap();
    assert_eq!(restored, ui.app.settings.view);
    assert_eq!(
        restored.accounts.selection(&first, remote).0.as_deref(),
        Some("tester")
    );
    assert_eq!(fs::read(first.join(".git/index")).unwrap(), index);
    assert_eq!(
        fs::read_to_string(first.join("toolbar.toml")).unwrap(),
        "unstaged"
    );
    let fingerprint = ui.app.restart_fingerprint(&version).unwrap();
    ui.app.tabs.clear();
    ui.app.active = 0;
    ui.app.resume = crate::resume::Resume::load(Some(file)).0;
    let start = Instant::now();
    while ui.app.resume.restoring() {
        ui.app.poll_restore(&ui.ctx);
        assert!(start.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(ui.app.tabs[0].repo.root, first);
    assert_eq!(ui.app.tabs[1].repo.root, second);
    assert_eq!(ui.app.active, 1);
    assert_eq!(ui.app.restart_fingerprint(&version).unwrap(), fingerprint);
    ui.app.settings.view.accounts = Default::default();
    assert_ne!(ui.app.restart_fingerprint(&version).unwrap(), fingerprint);
}

#[test]
fn updates_recover_missing_tabs_only_after_reviewing_the_saved_session() {
    use std::fs;
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let root = ui.app.tabs[0].repo.root.clone();
    let original = serde_json::json!({
        "tabs": [{"root": root}, {"root": dir.path().join("missing")}]
    })
    .to_string();
    fs::write(&file, &original).unwrap();
    super::restart::restart(&mut ui, &file, None);
    assert!(ui.app.error.take().unwrap().contains("missing"));
    assert_eq!(ui.app.tabs.len(), 1);
    ui.app.updates = crate::updates::tests::staged_example(dir.path());
    let backups = || {
        fs::read_dir(dir.path())
            .unwrap()
            .map(Result::unwrap)
            .filter(|f| {
                f.file_name()
                    .to_string_lossy()
                    .starts_with("session-backup-")
            })
            .map(|f| fs::read(f.path()).unwrap())
            .collect::<Vec<_>>()
    };

    press(&mut ui, "Update available");
    press(&mut ui, "Install and restart");
    press(&mut ui, "Keep working");
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    assert!(backups().is_empty());
    assert!(!ui.app.resume.can_restart());

    press(&mut ui, "Install and restart");
    ui.wait("Back up and restart");
    // A second writer changes the session while the question is open.
    let newer = format!("{original}\n");
    fs::write(&file, &newer).unwrap();
    press(&mut ui, "Back up and restart");
    ui.wait("Couldn’t restart. The saved session changed on disk. This window's tabs have not been saved.");
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);
    assert!(backups().is_empty());

    press(&mut ui, "Install and restart");
    press(&mut ui, "Back up and restart");
    // The test package has no executable. Reach the usual integrity check
    // without launching anything and keep the repaired session on failure.
    ui.wait("Couldn’t restart. Staged files changed. Download again.");
    assert_eq!(backups(), [newer.into_bytes()]);
    assert!(ui.app.resume.can_restart());
    assert!(ui.app.exit == crate::exit::State::Idle);
    super::restart::restart(&mut ui, &file, None);
    assert!(ui.app.error.is_none());
    assert_eq!(ui.app.tabs.len(), 1);
    assert_eq!(ui.app.tabs[0].repo.root, root);
}

#[test]
fn updates_recheck_session_access_and_require_explicit_creation() {
    use std::fs;
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    fs::create_dir(&file).unwrap();
    ui.app.resume = crate::resume::Resume::load(Some(file.clone())).0;
    ui.app.updates = crate::updates::tests::staged_example(dir.path());
    press(&mut ui, "Update available");
    press(&mut ui, "Install and restart");
    ui.wait(
        "Couldn’t restart. Can’t read the saved session. Check access to session.json and retry.",
    );
    assert!(file.is_dir());

    fs::remove_dir(&file).unwrap();
    press(&mut ui, "Install and restart");
    ui.wait("Create session and restart");
    assert!(ui.close_cancelled());
    assert!(!file.exists());
    press(&mut ui, "Install and restart");
    press(&mut ui, "Create session and restart");
    ui.wait("Couldn’t restart. Staged files changed. Download again.");
    assert!(file.is_file());
    assert!(ui.app.resume.can_restart());
}

#[test]
fn updates_block_save_errors_foreign_settings_and_hidden_terminals() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    ui.app.resume = crate::resume::Resume::load(Some(file.clone())).0;
    ui.app.updates = crate::updates::tests::staged_example(dir.path());
    std::fs::create_dir(&file).unwrap();
    press(&mut ui, "Update available");
    press(&mut ui, "Install and restart");
    for _ in 0..4 {
        ui.frame(vec![]);
    }
    assert!(
        ui.labels
            .iter()
            .any(|(s, _)| s.starts_with("Couldn’t restart."))
    );
    assert!(ui.app.exit == crate::exit::State::Idle);
    ui.wait("Install and restart");
    let graph = dir.path().join("graph.json");
    std::fs::write(&graph, r#"{"zoom":150}"#).unwrap();
    press(&mut ui, "Install and restart");
    ui.wait("Couldn’t restart. Settings changed on disk. Reopen LuXoGit before updating.");
    assert_eq!(std::fs::read_to_string(graph).unwrap(), r#"{"zoom":150}"#);
    press(&mut ui, "Done");
    ui.app.tools.toggle_terminal(&ui.app.tabs[0]);
    ui.wait("End session");
    ui.app.tools.toggle_terminal(&ui.app.tabs[0]);
    assert!(
        ui.app
            .check_restart()
            .unwrap_err()
            .to_string()
            .contains("End session")
    );
}

#[test]
fn updates_cannot_discard_open_or_recent_commit_drafts() {
    let mut ui = BranchUi::new();
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("keep my draft".into())]);
    ui.wait("keep my draft");
    assert!(ui.app.check_restart().is_err());
    let tab = ui.app.tabs.pop().unwrap();
    ui.app
        .closed
        .push(crate::resume::Closed::Live(Box::new(tab)));
    assert!(
        ui.app
            .check_restart()
            .unwrap_err()
            .to_string()
            .contains("keep my draft")
    );
    assert!(ui.app.exit == crate::exit::State::Idle);
}
