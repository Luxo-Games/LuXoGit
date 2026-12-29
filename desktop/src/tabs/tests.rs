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

fn delayed_f5(ui: &mut BranchUi) -> (Session, std::sync::mpsc::Sender<std::io::Result<Session>>) {
    let f5 = |pressed| Event::Key {
        key: Key::F5,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    ui.frame(vec![f5(true)]);
    let pending = ui.app.opening.as_mut().unwrap().job.hold_result();
    ui.frame(vec![f5(false)]);
    ui.wait("Reading repository…");
    pending
}

#[test]
fn delayed_refresh_updates_the_requesting_tab_without_stealing_focus() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let first = ui.app.tabs[0].repo.root.clone();
    let second = add_tab(&mut ui, dir.path(), "other");
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Before".into())]);
    let (fresh, release) = delayed_f5(&mut ui);
    let refreshed = fresh.repo.clone();
    ui.frame(vec![Event::Text(" and after F5".into())]);
    ui.app.tabs[0].select(&ui.ctx, 1, false);
    ui.click("Folio");
    assert_eq!(ui.app.active, 1);
    ui.key(Key::ArrowLeft, Modifiers::SHIFT);
    assert_eq!(ui.app.tabs[0].repo.root, second);
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Keep typing".into())]);
    let focus = ui.ctx.memory(|m| m.focused()).unwrap();

    release.send(Ok(fresh)).unwrap();
    opened(&mut ui, &second);
    assert_eq!(ui.app.active, 0);
    assert_eq!(ui.app.tabs.len(), 2);
    assert_eq!(ui.app.tabs[0].selected, Some(3));
    assert_eq!(ui.app.tabs[1].selected, Some(1));
    assert!(std::sync::Arc::ptr_eq(&ui.app.tabs[1].repo, &refreshed));
    assert_eq!(
        ui.app.tabs[1].changes.message_draft().as_deref(),
        Some("Before and after F5")
    );
    assert!(ui.ctx.memory(|m| m.has_focus(focus)));
    ui.frame(vec![Event::Text(" here".into())]);
    ui.wait("Keep typing here");

    ui.app.open(&ui.ctx, first.clone());
    opened(&mut ui, &first);
    assert_eq!(ui.app.tabs.len(), 2);
    assert!(std::sync::Arc::ptr_eq(&ui.app.tabs[1].repo, &refreshed));
    let (fresh, release) = delayed_f5(&mut ui);
    close(&mut ui, &second);
    release.send(Ok(fresh)).unwrap();
    opened(&mut ui, &first);
    assert_eq!(ui.app.tabs.len(), 1);
    assert!(!std::sync::Arc::ptr_eq(&ui.app.tabs[0].repo, &refreshed));
    ui.app.tabs[0].changes.open = true;
    ui.wait("Before and after F5");
}

#[test]
fn delayed_refresh_cannot_reopen_a_closed_tab_or_reach_a_reopened_session() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let first = ui.app.tabs[0].repo.root.clone();
    let second = add_tab(&mut ui, dir.path(), "other");
    let reopen = |ui: &mut BranchUi| {
        ui.key(Key::T, Modifiers::CTRL | Modifiers::SHIFT);
        opened(ui, &first);
    };
    for (reopen_first, late_error) in [(false, false), (true, false), (true, true)] {
        let (fresh, release) = delayed_f5(&mut ui);
        let id = Id::new("worktree tab").with(&first);
        let pos = ui.ctx.read_response(id).unwrap().rect.center();
        for pressed in [true, false] {
            ui.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Middle,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        assert_eq!(ui.app.tabs.len(), 1);
        assert_eq!(ui.app.tabs[0].repo.root, second);
        assert!(ui.app.opening.is_none());
        if reopen_first {
            reopen(&mut ui);
        }
        let result = if late_error {
            Err(std::io::Error::other("Old refresh"))
        } else {
            Ok(fresh)
        };
        assert!(release.send(result).is_err());
        ui.frame(vec![]);
        assert!(ui.app.error.is_none());
        if !reopen_first {
            assert_eq!(ui.app.tabs.len(), 1);
            reopen(&mut ui);
        }
        assert_eq!(ui.app.tabs.len(), 2);
        assert_eq!(ui.app.active, 1);
    }
}

#[test]
fn delayed_refresh_error_belongs_to_the_inactive_tab() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let first = ui.app.tabs[0].repo.root.clone();
    let second = add_tab(&mut ui, dir.path(), "other");
    let (_, release) = delayed_f5(&mut ui);
    ui.click("Folio");
    release
        .send(Err(std::io::Error::other("Refresh failed")))
        .unwrap();
    opened(&mut ui, &second);
    ui.click(&first.file_name().unwrap().to_string_lossy());
    ui.wait("Refresh failed");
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
