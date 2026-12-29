use super::*;

fn external(root: &Path, args: &[&str]) {
    let output = git(root).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn activate(ui: &mut BranchUi, index: usize) {
    let root = ui.app.tabs[index].repo.root.clone();
    ui.click(&root.file_name().unwrap().to_string_lossy());
    assert_eq!(ui.app.active, index);
    let start = Instant::now();
    loop {
        ui.frame(vec![]);
        let watch = ui.app.watch.as_ref().unwrap();
        if watch.caught_up() && !ui.app.tabs[index].sync.loading_routes() {
            assert!(watch.error.is_none(), "{:?}", watch.error);
            // The profile binds to the newly selected endpoint on the next frame.
            ui.frame(vec![]);
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(25), "{:?}", ui.labels);
        std::thread::sleep(Duration::from_millis(12));
    }
}

fn publishing(endpoint: &str) -> (BranchUi, tempfile::TempDir) {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let other = tempfile::tempdir().unwrap();
    external(other.path(), &["init", "-q", "-b", "other"]);
    ui.app
        .tabs
        .push(Session::open(other.path().into()).unwrap());
    activate(&mut ui, 1);
    external(&root, &["remote", "add", "origin", endpoint]);
    external(&root, &["remote", "add", "mirror", "."]);
    external(&root, &["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    external(&root, &["branch", "--set-upstream-to=origin/trunk"]);
    if endpoint.starts_with("https://") {
        let accounts = &mut ui.app.settings.view.accounts;
        *accounts = serde_json::from_value(serde_json::json!({
            "hosts": {"https://git.example": ["alex"]},
            "connected": {"https://git.example@alex": 42},
            "checkouts": {}, "projects": {}
        }))
        .unwrap();
        accounts.assign(&root, endpoint, "alex");
    }
    activate(&mut ui, 0);
    ui.app.tabs[0].sync.choose_commit_push();
    if endpoint.starts_with("https://") {
        ui.wait("Connected @alex");
        ui.click("Use destination");
    }
    assert!(ui.app.tabs[0].sync.is_commit_push());
    (ui, other)
}

fn stash_while_away(ui: &mut BranchUi, change: impl FnOnce(&mut BranchUi, &Path)) {
    let before = ui.app.tabs[0].repo.clone();
    let count = watch::graph_stashes(&ui.app.tabs[0]).len();
    activate(ui, 1);
    // Two identical stashes in one second can produce the same object and
    // no second reflog entry. Exercise that timing with distinct edits.
    std::fs::write(before.root.join("toolbar.toml"), format!("edit {count}")).unwrap();
    let stash = git(&before.root)
        .env("GIT_AUTHOR_DATE", "2025-01-02T03:04:05Z")
        .env("GIT_COMMITTER_DATE", "2025-01-02T03:04:05Z")
        .args(["stash", "push", "-q"])
        .output()
        .unwrap();
    assert!(
        stash.status.success(),
        "{}",
        String::from_utf8_lossy(&stash.stderr)
    );
    let tip = staging_keys::output(ui, &["rev-parse", "refs/stash"]);
    change(ui, &before.root);
    activate(ui, 0);
    assert!(!Arc::ptr_eq(&before, &ui.app.tabs[0].repo));
    assert_eq!(before.head, ui.app.tabs[0].repo.head);
    let rows = watch::graph_stashes(&ui.app.tabs[0]);
    assert_eq!(rows.len(), count + 1);
    assert!(rows.contains(&(0, tip)));
    assert!(ui.app.operation.is_none());
}

#[test]
fn returning_after_a_stash_uses_the_fresh_preferred_remote() {
    for (change, expected) in [
        (&["remote", "rename", "origin", "team"][..], "team"),
        (&["remote", "remove", "origin"][..], "mirror"),
        (
            &["config", "branch.main.pushRemote", "mirror"][..],
            "mirror",
        ),
    ] {
        let (mut ui, _other) = publishing(".");
        stash_while_away(&mut ui, |_, root| external(root, change));
        let sync = &ui.app.tabs[0].sync;
        assert_eq!(sync.routes().unwrap().preferred.as_deref(), Some(expected));
        assert_eq!(sync.account_remote_name(), Some(expected));
        assert!(!sync.is_commit_push());
    }
}

#[test]
fn restoring_a_superseded_url_does_not_restore_commit_and_push() {
    let (mut ui, _other) = publishing(".");
    for endpoint in ["../other", "."] {
        stash_while_away(&mut ui, |_, root| {
            external(root, &["remote", "set-url", "origin", endpoint])
        });
        let sync = &ui.app.tabs[0].sync;
        assert_eq!(sync.account_endpoint(), Some(endpoint));
        assert!(!sync.is_commit_push());
    }
}

#[test]
fn returning_after_a_stash_keeps_an_unchanged_connected_destination() {
    let (mut ui, _other) = publishing("https://git.example/team/notes.git");
    let saved = ui.app.tabs[0].sync.commit_route().unwrap();
    assert!(saved.connected());
    stash_while_away(&mut ui, |_, _| {});
    assert_eq!(ui.app.tabs[0].sync.commit_route(), Some(saved));

    let profile = ui.app.settings.view.accounts.clone();
    stash_while_away(&mut ui, |ui, _| {
        ui.app.settings.view.accounts = Default::default()
    });
    assert!(!ui.app.tabs[0].sync.is_commit_push());
    ui.app.settings.view.accounts = profile;
    ui.frame(vec![]);
    assert!(!ui.app.tabs[0].sync.is_commit_push());
}
