use super::*;
use crate::{resume::Resume, workspace::View};
use std::fs;

fn enable(ui: &mut BranchUi, file: &Path) {
    (ui.app.resume, ui.app.closed, ui.app.error) = Resume::load(Some(file.to_owned()));
}

fn restart(ui: &mut BranchUi, file: &Path, path: Option<&Path>) {
    ui.app.tabs.clear();
    ui.app.active = 0;
    ui.app.exit = Default::default();
    ui.app.opening = path.map(|path| Opening::read(None, path.to_owned()));
    enable(ui, file);
    let start = Instant::now();
    while ui.app.resume.restoring() || ui.app.opening.is_some() {
        assert!(start.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(6));
    }
}

fn roots(ui: &BranchUi) -> Vec<&Path> {
    ui.app
        .tabs
        .iter()
        .map(|tab| tab.repo.root.as_path())
        .collect()
}

#[test]
fn tab_changes_survive_a_restart_without_a_window_close_event() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prefs/session.json");
    let mut ui = BranchUi::new();
    let first = ui.app.tabs[0].repo.root.clone();
    let other = dir.path().join("second");
    fs::create_dir(&other).unwrap();
    fixture(&other);

    // Drop the app state without running the quit handler, as on SIGTERM.
    restart(&mut ui, &file, Some(&first));
    restart(&mut ui, &file, Some(&other));
    assert_eq!(ui.app.tabs.len(), 2);
    let second = ui.app.tabs[1].repo.root.clone();
    restart(&mut ui, &file, None);
    assert_eq!(roots(&ui), [first.as_path(), &second]);
    assert_eq!(ui.app.active, 1);

    ui.key(Key::Tab, Modifiers::CTRL);
    restart(&mut ui, &file, None);
    assert_eq!(ui.app.active, 0);
    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&first)));
    ui.key(Key::ArrowRight, Modifiers::SHIFT);
    restart(&mut ui, &file, None);
    assert_eq!(roots(&ui), [second.as_path(), &first]);
    assert_eq!(ui.app.active, 1);

    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&first)));
    ui.key(Key::Delete, Modifiers::NONE);
    restart(&mut ui, &file, None);
    assert_eq!(roots(&ui), [second.as_path()]);
    assert_eq!(ui.app.closed[0].root(), first);
}

#[test]
fn restores_order_active_worktree_and_views_without_replaying_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prefs/session.json");
    let mut ui = BranchUi::new();
    enable(&mut ui, &file);
    assert!(ui.app.error.is_none());
    let root = ui.app.tabs[0].repo.root.clone();
    let linked = dir.path().join("linked café");
    assert!(
        git(&root)
            .args(["worktree", "add", "-q"])
            .arg(&linked)
            .arg("feature/share")
            .status()
            .unwrap()
            .success()
    );
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    fixture(&other);
    let first = Session::open(other).unwrap();
    let last = Session::open(linked).unwrap();
    let a = first.repo.root.clone();
    let b = last.repo.root.clone();
    ui.app.tabs.insert(0, first);
    ui.app.tabs.push(last);
    ui.app.active = 1;
    let active = &mut ui.app.tabs[1];
    active.choose_scope(&ui.ctx, Some("refs/heads/main".into()));
    wait_for_page(active, &ui.ctx);
    active.select(&ui.ctx, 1, true);
    active.workspace.view = View::Files;
    let selected = active.entries[1].commit.id.clone();
    ui.app.tabs[2].changes.open = true;
    assert!(!ui.close_cancelled());
    // Simulate quitting again before the first read finishes.
    ui.app.tabs.clear();
    enable(&mut ui, &file);
    ui.frame(vec![]);
    assert!(ui.app.resume.restoring());
    assert!(!ui.close_cancelled());

    assert!(
        git(&root)
            .args(["switch", "-q", "--detach", "HEAD"])
            .status()
            .unwrap()
            .success()
    );
    fs::write(b.join("toolbar.toml"), "external edit").unwrap();
    restart(&mut ui, &file, None);
    assert!(ui.app.error.is_none(), "{:?}", ui.app.error);
    assert_eq!(roots(&ui), [a.as_path(), &root, &b]);
    assert_eq!(ui.app.active, 1);
    let tab = &mut ui.app.tabs[1];
    wait_for_page(tab, &ui.ctx);
    assert_eq!(tab.find.scope.as_deref(), Some("refs/heads/main"));
    assert_eq!(tab.workspace.view, View::Files);
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, selected);
    assert!(tab.inspector.is_some());
    assert!(tab.repo.branch.is_none());
    assert!(
        luxogit_core::Repository::open(&root)
            .unwrap()
            .branch
            .is_none()
    );
    assert!(ui.app.tabs[2].changes.open);
    assert_eq!(
        fs::read_to_string(b.join("toolbar.toml")).unwrap(),
        "external edit"
    );

    // A command-line subdirectory activates its saved tab, without duplication.
    let nested = b.join("directory");
    fs::create_dir(&nested).unwrap();
    restart(&mut ui, &file, Some(&nested));
    assert_eq!(roots(&ui), [a.as_path(), &root, &b]);
    assert_eq!(ui.app.active, 2);
    assert!(ui.app.tabs[2].changes.open);
}

#[test]
fn deep_selection_and_scroll_follow_a_commit_after_new_history() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = BranchUi::new();
    enable(&mut ui, &file);
    let repo = dir.path().join("history");
    fs::create_dir(&repo).unwrap();
    fixture(&repo);
    let mut tab = Session::open(repo.clone()).unwrap();
    tab.load_more(&ui.ctx);
    wait_for_page(&mut tab, &ui.ctx);
    let id = tab.entries[257].commit.id.clone();
    tab.select(&ui.ctx, 257, true);
    tab.workspace.view = View::Files;
    tab.top = 231.5;
    ui.app.tabs[0] = tab;
    assert!(!ui.close_cancelled());
    assert!(
        git(&repo)
            .args(["commit", "-q", "--allow-empty", "-m", "New tip"])
            .status()
            .unwrap()
            .success()
    );
    restart(&mut ui, &file, None);
    let tab = &mut ui.app.tabs[0];
    wait_for_page(tab, &ui.ctx);
    assert_eq!(tab.selected, Some(258));
    assert_eq!(tab.entries[258].commit.id, id);
    assert_eq!(tab.top, 232.5);
    assert_eq!(tab.workspace.view, View::Files);
}

#[test]
fn closing_last_tab_and_discarding_a_draft_keeps_only_recent_navigation() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = BranchUi::new();
    enable(&mut ui, &file);
    let root = ui.app.tabs[0].repo.root.clone();
    ui.app.tabs[0].select(&ui.ctx, 1, false);
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Never persist this message".into())]);
    ui.wait("Never persist this message");
    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&root)));
    ui.key(Key::Delete, Modifiers::NONE);
    assert!(ui.app.tabs.is_empty());
    let before_quit = fs::read_to_string(&file).unwrap();
    assert!(!before_quit.contains("Never persist"));
    assert!(ui.close_cancelled());
    ui.click("Keep working");
    assert_eq!(fs::read_to_string(&file).unwrap(), before_quit);
    assert!(ui.close_cancelled());
    ui.click("Discard and quit");
    assert!(!fs::read_to_string(&file).unwrap().contains("Never persist"));
    restart(&mut ui, &file, None);
    ui.wait("Recently closed");
    assert!(ui.app.tabs.is_empty());
    ui.key(Key::T, Modifiers::CTRL | Modifiers::SHIFT);
    ui.wait("Summary");
    assert_eq!(roots(&ui), [root.as_path()]);
    assert_eq!(ui.app.tabs[0].selected, Some(1));
    assert!(ui.app.tabs[0].changes.message_draft().is_none());
    assert!(ui.app.closed.is_empty());
}

#[test]
fn missing_nested_duplicate_and_invalid_tabs_do_not_block_other_worktrees() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let root = ui.app.tabs[0].repo.root.clone();
    let nested = root.join("former repo");
    fs::create_dir(&nested).unwrap();
    let data = serde_json::json!({
        "tabs": [
            {"root": nested}, {"root": dir.path().join("missing")},
            {"root": "."}, {"root": root}, {"root": root}
        ],
        "recent": [{"root": root}],
        "active": 100
    });
    fs::write(&file, data.to_string()).unwrap();
    restart(&mut ui, &file, None);
    assert_eq!(roots(&ui), [root.as_path()]);
    assert_eq!(ui.app.active, 0);
    assert!(ui.app.closed.is_empty());
    let warning = ui.app.error.as_deref().unwrap();
    assert!(warning.contains("former repo") && warning.contains("missing"));
    fs::write(&file, "{").unwrap();
    restart(&mut ui, &file, None);
    assert!(ui.app.tabs.is_empty());
    assert!(ui.app.error.as_deref().unwrap().contains("last session"));
}

#[test]
fn working_changes_reopens_the_staged_side_from_fresh_git_data() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    enable(&mut ui, &file);
    let root = ui.app.tabs[0].repo.root.clone();
    fs::write(root.join("toolbar.toml"), "Print\nExport\n").unwrap();
    assert!(
        git(&root)
            .args(["add", "toolbar.toml"])
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("1 file · 1 staged");
    ui.click("toolbar.toml");
    ui.wait("Unstage hunk");
    assert!(!ui.close_cancelled());
    assert!(!fs::read_to_string(&file).unwrap().contains("Export"));
    fs::write(root.join("toolbar.toml"), "Print\nExport\nNew edit\n").unwrap();
    restart(&mut ui, &file, None);
    ui.wait("Unstage hunk");
    ui.wait("+Export");
    assert_eq!(ui.app.tabs[0].changes.counts(), Some((1, 1)));
    assert!(
        fs::read_to_string(root.join("toolbar.toml"))
            .unwrap()
            .contains("New edit")
    );
}

#[test]
fn restores_sidebar_and_back_navigation_and_skips_bad_commit_ids() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    enable(&mut ui, &file);
    ui.click("Tags");
    ui.wait("      No tags");
    let start = ui.commit_id("Start");
    let share = ui.commit_id("Share");
    let tab = &mut ui.app.tabs[0];
    tab.seek(&ui.ctx, start.clone(), true);
    tab.follow(&ui.ctx, share.clone());
    assert!(!ui.close_cancelled());
    restart(&mut ui, &file, None);
    ui.wait("      No tags");
    assert!(ui.app.tabs[0].workspace.toggled.contains("Tags"));
    ui.click("← Back");
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, start);

    let data = fs::read_to_string(&file)
        .unwrap()
        .replace(&start, "bad")
        .replace(&share, "bad");
    fs::write(&file, data).unwrap();
    restart(&mut ui, &file, None);
    assert!(ui.app.tabs[0].find.trail.is_empty());
    assert!(ui.app.tabs[0].selected.is_none());
}

#[test]
fn maximized_window_keeps_its_normal_size_across_restarts() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    enable(&mut ui, &file);
    for (maximized, size) in [(false, vec2(1040., 625.)), (true, vec2(1580., 940.))] {
        let mut input = RawInput::default();
        let viewport = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
        viewport.maximized = Some(maximized);
        viewport.inner_rect = Some(Rect::from_min_size(Pos2::ZERO, size));
        let _ = ui.ctx.run(input, |ctx| ui.app.resume.observe_window(ctx));
    }
    assert!(!ui.close_cancelled());
    enable(&mut ui, &file);
    let viewport = ui.app.resume.viewport(ViewportBuilder::default());
    assert_eq!(viewport.inner_size, Some(vec2(1040., 625.)));
    assert_eq!(viewport.maximized, Some(true));
}

#[test]
fn failed_save_allows_staying_or_quitting_without_overwriting_existing_data() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("file");
    fs::write(&blocked, "untouched").unwrap();
    enable(&mut ui, &blocked.join("session.json"));
    assert!(ui.close_cancelled());
    ui.click("Keep working");
    assert!(ui.app.exit == crate::exit::State::Idle);
    assert!(ui.close_cancelled());
    ui.click("Quit without saving session");
    assert!(ui.app.exit == crate::exit::State::Approved);
    assert_eq!(fs::read_to_string(blocked).unwrap(), "untouched");
}
