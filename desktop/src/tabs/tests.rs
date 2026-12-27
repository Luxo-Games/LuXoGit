//! Exercise the same keyboard and pointer paths as the desktop.
use super::*;

fn add_tab(ui: &mut BranchUi, parent: &Path, team: &str) -> PathBuf {
    let path = parent.join(team).join("work").join("Folio");
    std::fs::create_dir_all(&path).unwrap();
    fixture(&path);
    let mut tab = Session::open(path).unwrap();
    tab.select(&ui.ctx, 3, false);
    let root = tab.repo.root.clone();
    ui.app.tabs.push(tab);
    ui.frame(vec![]);
    root
}

fn close(ui: &mut BranchUi, root: &Path) {
    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(root)));
    ui.key(Key::Delete, Modifiers::NONE);
}

fn opened(ui: &mut BranchUi, root: &Path) {
    let start = Instant::now();
    while ui.app.opening.is_some() {
        assert!(start.elapsed() < Duration::from_secs(10));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(6));
    }
    assert!(ui.app.error.is_none(), "{:?}", ui.app.error);
    assert_eq!(ui.app.tabs[ui.app.active].repo.root, root);
}

#[test]
fn cycling_wraps_and_reopen_restores_in_reverse_close_order() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let a = add_tab(&mut ui, dir.path(), "alpha");
    let b = add_tab(&mut ui, dir.path(), "beta");
    ui.key(Key::Tab, Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(ui.app.active, 2);
    ui.key(Key::Tab, Modifiers::CTRL);
    assert_eq!(ui.app.active, 0);
    ui.key(Key::Tab, Modifiers::COMMAND);
    assert_eq!(ui.app.active, 1);
    close(&mut ui, &a);
    close(&mut ui, &b);
    assert_eq!(ui.app.tabs.len(), 1);
    ui.app.manage_accounts(false);
    ui.frame(vec![]);
    ui.key(Key::T, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(ui.app.opening.is_none());
    ui.key(Key::Escape, Modifiers::NONE);
    ui.frame(vec![]);
    ui.key(Key::T, Modifiers::CTRL | Modifiers::SHIFT);
    opened(&mut ui, &b);
    assert_eq!(ui.app.tabs[ui.app.active].selected, Some(3));
    ui.click_icon("Plus");
    ui.wait("Recently closed");
    ui.click("Folio · alpha/work");
    opened(&mut ui, &a);
    assert!(ui.app.closed.is_empty());
    assert_eq!(ui.app.tabs.len(), 3);
    ui.key(Key::T, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(ui.app.opening.is_none());
}

#[test]
fn welcome_reopens_the_last_tab_with_its_commit_draft() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Keep this draft".into())]);
    ui.wait("Keep this draft");
    close(&mut ui, &root);
    assert!(ui.app.tabs.is_empty());
    ui.size = vec2(760., 480.);
    ui.wait("Recently closed");
    ui.click(&root.file_name().unwrap().to_string_lossy());
    ui.size = vec2(1280., 720.);
    opened(&mut ui, &root);
    ui.wait("Keep this draft");
    assert_eq!(ui.app.tabs.len(), 1);
    assert!(ui.app.closed.is_empty());
}
