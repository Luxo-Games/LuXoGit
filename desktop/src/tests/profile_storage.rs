use super::*;
use crate::profile::Profile;
use std::{fs, sync::Barrier};

fn load(path: &Path) -> Settings {
    Settings::load_from(Some(path.to_owned()))
}

#[test]
fn stale_contrast_edit_cannot_revert_another_windows_zoom() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs/graph.json");
    let ctx = Context::default();
    let mut first = load(&path);
    let mut second = load(&path);
    first.view.zoom = 155;
    first.persist(&ctx);
    assert!(first.profile_error().is_none());
    second.view.high_contrast = true;
    second.persist(&ctx);
    assert!(second.profile_error().unwrap().contains("changed on disk"));
    assert!(second.flush_for_restart(&path).is_err());
    assert!(second.view.high_contrast);
    assert_eq!(Profile::load(&path).unwrap(), first.view);
    first.view.row = 36.;
    first.persist(&ctx);
    first.flush_for_restart(&path).unwrap();
    assert_eq!(Profile::load(&path).unwrap(), first.view);
}

#[test]
fn restart_and_autosave_distinguish_missing_normalized_and_unreadable_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.json");
    let ctx = Context::default();
    let mut missing = load(&path);
    fs::write(&path, "{}").unwrap();
    assert!(missing.flush_for_restart(&path).is_err());
    let mut normalized = load(&path);
    let changed = br#"{"zoom":900,"future":1}"#;
    fs::write(&path, changed).unwrap();
    assert_eq!(Profile::load(&path).unwrap(), normalized.view);
    normalized.view.zoom = 110;
    normalized.persist(&ctx);
    assert!(normalized.profile_error().is_some());
    assert!(normalized.flush_for_restart(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), changed);

    let mut removed = load(&path);
    fs::remove_file(&path).unwrap();
    removed.view.zoom = 125;
    removed.persist(&ctx);
    assert!(removed.profile_error().is_some());
    assert!(removed.flush_for_restart(&path).is_err());
    assert!(!path.exists());

    fs::create_dir(&path).unwrap();
    let mut failed = load(&path);
    assert!(failed.profile_error().is_some());
    fs::remove_dir(&path).unwrap();
    failed.view.zoom = 150;
    failed.persist(&ctx);
    assert!(failed.flush_for_restart(&path).is_err());
    assert!(!path.exists());
}

#[test]
fn simultaneous_save_and_restart_have_one_winner_and_retain_the_other_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.json");
    fs::write(&path, "{}").unwrap();
    let start = Barrier::new(2);
    let mut edit = load(&path);
    let mut update = load(&path);
    edit.view.zoom = 150;
    update.view.zoom = 175;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let ctx = Context::default();
            start.wait();
            edit.persist(&ctx);
        });
        start.wait();
        let _ = update.flush_for_restart(&path);
    });
    let won = edit.profile_error().is_none();
    assert_ne!(won, update.profile_error().is_none());
    assert_eq!(edit.view.zoom, 150);
    assert_eq!(update.view.zoom, 175);
    let (winner, loser) = if won { (edit, update) } else { (update, edit) };
    assert_eq!(Profile::load(&path).unwrap(), winner.view);
    assert!(loser.profile_error().is_some());
}

#[test]
fn both_save_paths_respect_an_existing_writer_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.json");
    let mut settings = load(&path);
    let guard = fs::File::create(path.with_extension("lock")).unwrap();
    guard.try_lock().unwrap();
    settings.view.zoom = 140;
    settings.persist(&Context::default());
    assert!(settings.profile_error().is_some());
    assert!(settings.flush_for_restart(&path).is_err());
    assert!(!path.exists());
    drop(guard);
    settings.flush_for_restart(&path).unwrap();
    assert_eq!(Profile::load(&path).unwrap().zoom, 140);
}

#[cfg(windows)]
#[test]
fn failed_replacement_preserves_the_original_and_retry_saves_the_pending_edit() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.json");
    let original = br#"{"zoom":110}"#;
    fs::write(&path, original).unwrap();
    ui.app.settings = load(&path);
    // Let the disk check read the original but deny the final rename.
    let held = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    ui.app.settings.view.zoom = 135;
    ui.frame(vec![]);
    ui.wait("Retry save");
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    assert_eq!(ui.app.settings.view.zoom, 135);
    drop(held);
    ui.click("Retry save");
    assert!(ui.app.settings.profile_error().is_none());
    assert_eq!(Profile::load(&path).unwrap().zoom, 135);
}

#[test]
fn invalid_load_is_read_only_until_explicit_recovery_on_the_welcome_screen() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760., 480.);
    ui.app.tabs.clear();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.json");
    let original = br#"{"row":"bad","zoom":130}"#;
    fs::write(&path, original).unwrap();
    ui.app.settings = load(&path);
    assert!(ui.app.settings.profile_error().is_some());
    ui.app.settings.view.zoom = 125;
    ui.frame(vec![]);
    assert!(ui.app.settings.flush_for_restart(&path).is_err());
    ui.click("Review profile…");
    ui.wait("Back up and replace");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Load disk copy"));
    ui.click("Cancel");
    ui.wait("Review profile…");
    assert_eq!(fs::read(&path).unwrap(), original);
    ui.click("Review profile…");
    ui.click("Back up and replace");
    assert!(ui.app.settings.profile_error().is_none());
    assert_eq!(Profile::load(&path).unwrap().zoom, 125);
    let backup = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().starts_with("graph-backup-"))
        .unwrap();
    assert_eq!(fs::read(backup.path()).unwrap(), original);
    ui.app.settings.flush_for_restart(&path).unwrap();
}

#[test]
fn conflict_choices_revalidate_the_reviewed_copy_and_reload_live_layouts() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.json");
    ui.app.settings = load(&path);
    let mut other = load(&path);
    other.view.zoom = 120;
    other.view.workspaces.entry(root).or_default().sidebar = false;
    other.persist(&ui.ctx);
    ui.app.settings.view.zoom = 155;
    ui.frame(vec![]);
    for action in ["Load disk copy", "Back up and replace"] {
        ui.click("Review profile…");
        ui.wait("Different settings include workspaces, zoom.");
        ui.wait(action);
        other.view.zoom += 5;
        other.persist(&ui.ctx);
        ui.click(action);
        ui.wait("Review profile…");
        assert_eq!(ui.app.settings.view.zoom, 155);
        assert_eq!(Profile::load(&path).unwrap(), other.view);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
    ui.click("Review profile…");
    ui.click("Load disk copy");
    ui.frame(vec![]);
    assert!(ui.app.settings.profile_error().is_none());
    assert!(!ui.app.tabs[0].workspace.prefs.sidebar);
    assert_eq!(ui.app.settings.view, other.view);
    assert_eq!(Profile::load(&path).unwrap(), other.view);
}

#[test]
fn profile_reload_rebuilds_comparison_marks_and_unreviewed_filter_across_tabs() {
    let mut ui = BranchUi::new();
    ui.size = vec2(1380., 960.);
    let root = ui.app.tabs[0].repo.root.clone();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.json");
    ui.app.settings = load(&path);
    let mut other = load(&path);
    ui.wait("feature/share");
    let source = ui.pill("feature/share");
    let target = ui.pill("main");
    ui.drag(source, target);
    ui.click("Compare branches");
    ui.wait("Tip diff");
    ui.wait("0 of 1 reviewed");
    ui.click("toolbar.toml");
    ui.click("Unreviewed only");
    other.view.high_contrast = true;
    other.persist(&ui.ctx);
    ui.click("Mark reviewed");
    ui.wait("1 of 1 reviewed");
    ui.wait("No files match.");
    let marked = ui.app.tabs[0].workspace.prefs.clone();
    ui.click("Review profile…");
    ui.click("Load disk copy");
    let visible = |ui: &mut BranchUi| {
        ui.wait("0 of 1 reviewed");
        ui.wait("Mark reviewed");
        ui.wait("toolbar.toml");
        assert!(!ui.labels.iter().any(|(s, _)| s == "No files match."));
    };
    visible(&mut ui);
    assert_eq!(Profile::load(&path).unwrap(), other.view);

    // Load the opposite change while the comparison is in the background.
    let second = tempfile::tempdir().unwrap();
    fixture(second.path());
    ui.app
        .tabs
        .push(Session::open(second.path().into()).unwrap());
    ui.app.active = 1;
    other.view.workspaces.insert(root, marked);
    other.persist(&ui.ctx);
    ui.app.settings.view.zoom = 110;
    ui.click("Review profile…");
    ui.click("Load disk copy");
    ui.app.active = 0;
    ui.wait("1 of 1 reviewed");
    ui.wait("Mark unreviewed");
    ui.wait("No files match.");
    assert_eq!(Profile::load(&path).unwrap(), other.view);

    fs::remove_file(&path).unwrap();
    ui.app.settings.view.zoom = 120;
    ui.click("Review profile…");
    ui.click("Use defaults");
    visible(&mut ui);
    assert!(!path.exists());
}

#[test]
fn repaired_profile_resumes_saving_and_a_deleted_file_requires_confirmation() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.json");
    fs::write(&path, "{").unwrap();
    ui.app.settings = load(&path);
    ui.app.settings.view.zoom = 120;
    fs::write(&path, br#"{"zoom":130}"#).unwrap();
    ui.click("Review profile…");
    ui.click("Load disk copy");
    assert_eq!(ui.app.settings.view.zoom, 130);
    assert!(ui.app.settings.profile_error().is_none());
    ui.app.settings.view.zoom = 140;
    ui.frame(vec![]);
    assert_eq!(Profile::load(&path).unwrap().zoom, 140);
    fs::remove_file(&path).unwrap();
    ui.app.settings.view.zoom = 150;
    ui.frame(vec![]);
    ui.click("Review profile…");
    assert!(!path.exists());
    ui.click("Create profile");
    assert_eq!(Profile::load(&path).unwrap().zoom, 150);
}
