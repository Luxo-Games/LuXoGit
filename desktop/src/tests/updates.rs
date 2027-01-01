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
fn source_and_license_are_available_offline() {
    let mut ui = BranchUi::new();
    ui.app.tabs.clear();
    ui.size = vec2(760., 480.);
    press(&mut ui, "Updates…");
    press(&mut ui, "LuXoGit source and license");
    if let Some(rev) = option_env!("LUXOGIT_BUILD") {
        press(&mut ui, "Copy source URL");
        assert_eq!(
            ui.copied.take().unwrap(),
            format!("https://github.com/Luxo-Games/LuXoGit/tree/{rev}")
        );
    } else {
        ui.wait("Ask your distributor for the source code that matches this build.");
    }
    press(&mut ui, "Copy license");
    assert_eq!(ui.copied.take().unwrap(), include_str!("../../../LICENSE"));
    assert!(ui.opened_url.is_none());
}

#[test]
fn notices_are_available_without_a_feed_or_repository() {
    let mut ui = BranchUi::new();
    ui.app.tabs.clear();
    ui.size = vec2(760., 480.);
    press(&mut ui, "Updates…");
    press(&mut ui, "Third-party notices");
    ui.wait("LuXoGit third-party notices");
    press(&mut ui, "Copy all notices");
    assert!(
        ui.copied.take().unwrap()
            == include_str!("../../THIRD_PARTY_NOTICES.txt").replace("\r\n", "\n")
    );
    assert!(ui.opened_url.is_none());
}

#[test]
fn updates_open_from_both_views_and_download_only_on_request() {
    for (updates, suffix, hash) in crate::updates::tests::browser_examples() {
        let mut ui = BranchUi::new();
        ui.app.updates = updates;
        ui.size = vec2(760., 480.);
        press(&mut ui, "Update available");
        ui.wait("Restore the active worktree.");
        assert!(ui.opened_url.is_none());
        if suffix.ends_with(".dmg") {
            assert!(ui.labels.iter().any(|(s, _)| s.contains("macOS arm64")));
            assert!(
                ui.labels
                    .iter()
                    .any(|(s, _)| s.contains("replace LuXoGit.app"))
            );
            assert!(
                !ui.labels
                    .iter()
                    .any(|(s, _)| matches!(s.as_str(), "Download update" | "Install and restart"))
            );
        }
        press(&mut ui, "Download in browser");
        let base = if suffix.ends_with(".dmg") {
            "https://github.com/Luxo-Games/LuXoGit/releases/download/v0.1.0-alpha.10/"
        } else {
            "https://updates.example.org/desktop/"
        };
        assert_eq!(
            ui.opened_url.take().unwrap(),
            format!("{base}LuXoGit-v0.1.0-alpha.10-{suffix}")
        );
        press(&mut ui, "Copy SHA-256");
        assert_eq!(ui.copied.take().unwrap(), hash.repeat(64));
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
}

#[test]
fn mac_without_a_package_does_not_offer_an_update_or_a_linux_link() {
    let mut ui = BranchUi::new();
    ui.app.updates = crate::updates::tests::missing_mac_example();
    ui.app.tabs.clear();
    assert!(!ui.app.updates.notify());
    press(&mut ui, "Updates…");
    ui.wait("No Apple silicon download is available for this release.");
    assert!(!ui.labels.iter().any(|(s, _)| matches!(
        s.as_str(),
        "Download in browser" | "Copy SHA-256" | "Download update" | "Install and restart"
    )));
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
