use super::*;
use std::fs;

fn saved_conflict(staged: bool) -> BranchUi {
    let mut ui = BranchUi::new();
    let dir = ui._dir.path();
    let merge = git(dir).args(["merge", "feature/share"]).output().unwrap();
    assert_eq!(merge.status.code(), Some(1));
    let repo = &ui.app.tabs[0].repo;
    let path = Path::new("toolbar.toml");
    let conflict = repo.resolution(path).unwrap();
    repo.save_resolution(&conflict, "Print\nShare\n").unwrap();
    if staged {
        repo.stage_file(
            &repo.working_changes().unwrap(),
            path,
            luxogit_core::ChangeSide::Unstaged,
        )
        .unwrap();
    }
    fs::write(dir.join("notes.txt"), "Private notes\n").unwrap();
    let mut session = Session::open(dir.into()).unwrap();
    session.changes.open = true;
    ui.app.tabs[0] = session;
    ui
}

#[test]
fn abort_lists_saved_and_untracked_paths_and_can_be_cancelled() {
    let mut ui = saved_conflict(false);
    let before = ui.app.tabs[0].repo.working_changes().unwrap();
    ui.size = vec2(760., 480.);
    ui.click("Abort merge…");
    ui.wait("Abort merge?");
    ui.wait("Saved · not staged");
    ui.wait("Untracked · excluded");
    ui.wait("Export work…");
    ui.click("Keep resolving");
    assert!(ui.app.operation.is_none());
    assert_eq!(ui.app.tabs[0].repo.working_changes().unwrap(), before);
    ui.click("Abort merge…");
    ui.click("Abort merge");
    ui.wait_for_operation("Abort merge");
    ui.wait("Operation aborted");
    assert_eq!(
        fs::read_to_string(ui._dir.path().join("notes.txt")).unwrap(),
        "Private notes\n"
    );
    assert_eq!(
        fs::read_to_string(ui._dir.path().join("toolbar.toml"))
            .unwrap()
            .trim(),
        "Print"
    );
}

#[test]
fn refreshing_a_review_never_retargets_its_abort() {
    let mut ui = saved_conflict(true);
    ui.click("Abort merge…");
    ui.wait("Staged resolution");
    fs::write(ui._dir.path().join("toolbar.toml"), "Newer edits\n").unwrap();
    let tab = &mut ui.app.tabs[0];
    tab.changes.refresh(&ui.ctx, &tab.repo);
    ui.wait("Changes refreshed. Close this review and check the new list before aborting.");
    ui.click("Abort merge");
    assert!(ui.app.operation.is_none());
    ui.click("Keep resolving");
    ui.click("Abort merge…");
    ui.wait("Resolution · partial");
    ui.click("Keep resolving");
    ui.frame(vec![]);
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| s.contains("saved awaiting staging"))
    );
    assert_eq!(
        fs::read_to_string(ui._dir.path().join("toolbar.toml")).unwrap(),
        "Newer edits\n"
    );
    // Saving a fresh decision after staging makes it a pending result again.
    let repo = &ui.app.tabs[0].repo;
    let conflict = repo.resolution(Path::new("toolbar.toml")).unwrap();
    repo.save_resolution(&conflict, "Reviewed again\n").unwrap();
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("0 unresolved · 1 saved awaiting staging");
    let index = git(ui._dir.path())
        .args(["show", ":toolbar.toml"])
        .output()
        .unwrap();
    assert!(index.status.success());
    assert_eq!(index.stdout, b"Print\nShare\n");
}

fn export_to(ui: &mut BranchUi, path: &Path) {
    ui.ctx
        .data_mut(|d| d.insert_temp(Id::new("test export work"), path.to_path_buf()));
    ui.click("Export work…");
    let started = Instant::now();
    while ui.app.tabs[0].changes.exporting() {
        assert!(started.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    ui.frame(vec![]);
}

#[test]
fn export_keeps_the_staged_deletion_but_excludes_an_untracked_replacement() {
    let mut ui = saved_conflict(true);
    let dir = ui._dir.path();
    let result = git(dir)
        .args(["rm", "--cached", "--", "toolbar.toml"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let path = dir.join("toolbar.toml");
    let private = "Private replacement text";
    fs::write(&path, private).unwrap();
    ui.app.tabs[0] = Session::open(dir.into()).unwrap();
    ui.app.tabs[0].changes.open = true;

    let outside = tempfile::tempdir().unwrap();
    let copy = outside.path().join("work.json");
    ui.click("Abort merge…");
    ui.wait("Deletion · new file excluded");
    export_to(&mut ui, &copy);
    let json = fs::read_to_string(&copy).unwrap();
    assert!(!json.contains(private));
    let data: serde_json::Value = serde_json::from_str(&json).unwrap();
    let files = data["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path"], "toolbar.toml");
    assert_eq!(files[0]["index_status"], "D");
    assert_eq!(files[0]["working_status"], "?");
    assert!(files[0]["working_copy"].is_null());
    assert_eq!(fs::read_to_string(&path).unwrap(), private);
}

#[test]
fn export_preserves_both_versions_and_refuses_to_replace_a_copy() {
    let mut ui = saved_conflict(true);
    let path = ui._dir.path().join("toolbar.toml");
    fs::write(&path, "Print\nShare\nExtra\n").unwrap();
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    ui.app.tabs[0].changes.open = true;
    let outside = tempfile::tempdir().unwrap();
    let copy = outside.path().join("work.json");
    ui.click("Abort merge…");
    ui.wait("Resolution · partial");
    export_to(&mut ui, &copy);
    let bytes = fs::read(&copy).unwrap();
    let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let files = data["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path"], "toolbar.toml");
    assert_eq!(files[0]["staged"], "Print\nShare\n");
    assert_eq!(files[0]["working_copy"], "Print\nShare\nExtra\n");
    fs::write(&copy, "Existing work").unwrap();
    export_to(&mut ui, &copy);
    assert_eq!(fs::read_to_string(&copy).unwrap(), "Existing work");
    ui.click("Abort merge");
    assert!(ui.app.operation.is_none());
    ui.click("Keep resolving");
    assert_eq!(fs::read_to_string(path).unwrap(), "Print\nShare\nExtra\n");
}
