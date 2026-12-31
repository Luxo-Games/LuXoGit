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
fn repeated_f5_waits_for_one_follow_up_on_the_original_tab() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let second = add_tab(&mut ui, dir.path(), "other");
    let (fresh, release) = delayed_f5(&mut ui);
    for _ in 0..5 {
        ui.key(Key::F5, Modifiers::NONE);
    }
    ui.click("Folio");
    assert_eq!(ui.app.active, 1);
    let focus = ui.ctx.memory(|m| m.focused()).unwrap();
    ui.key(Key::F5, Modifiers::NONE);
    assert!(
        release.send(Ok(fresh)).is_ok(),
        "F5 discarded the running read"
    );
    ui.frame(vec![]);
    let (latest, release) = ui.app.opening.as_mut().unwrap().job.hold_result();
    let refreshed = latest.repo.clone();
    assert_eq!(refreshed.root, ui.app.tabs[0].repo.root);
    release.send(Ok(latest)).unwrap();
    ui.frame(vec![]);
    assert!(ui.app.opening.is_none());
    assert!(std::sync::Arc::ptr_eq(&ui.app.tabs[0].repo, &refreshed));
    assert_eq!(ui.app.tabs[ui.app.active].repo.root, second);
    assert!(ui.ctx.memory(|m| m.has_focus(focus)));
}

#[test]
fn repeated_f5_does_not_replace_an_unrelated_open() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    for cancel in [true, false] {
        ui.app.open(&ui.ctx, dir.path().to_owned());
        let (new_tab, release) = ui.app.opening.as_mut().unwrap().job.hold_result();
        let target = new_tab.repo.root.clone();
        for _ in 0..3 {
            ui.key(Key::F5, Modifiers::NONE);
        }
        if cancel {
            ui.click("Cancel");
            assert!(release.send(Ok(new_tab)).is_err());
            ui.frame(vec![]);
            assert!(ui.app.opening.is_none());
            assert_eq!(ui.app.tabs.len(), 1);
        } else {
            assert!(release.send(Ok(new_tab)).is_ok(), "F5 discarded Open");
            opened(&mut ui, &target);
            assert_eq!(ui.app.tabs.len(), 2);
        }
    }
}

#[test]
fn cancelling_f5_discards_the_queued_refresh_too() {
    let mut ui = BranchUi::new();
    let original = ui.app.tabs[0].repo.clone();
    let (fresh, release) = delayed_f5(&mut ui);
    ui.key(Key::F5, Modifiers::NONE);
    ui.click("Cancel");
    assert!(release.send(Ok(fresh)).is_err());
    ui.frame(vec![]);
    assert!(ui.app.opening.is_none());
    assert!(std::sync::Arc::ptr_eq(&ui.app.tabs[0].repo, &original));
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
        if reopen_first {
            ui.key(Key::F5, Modifiers::NONE);
        }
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
fn narrow_strip_reuses_even_the_offscreen_worktree_titles_on_repaint() {
    let mut ui = BranchUi::new();
    ui.size.x = 320.;
    let dir = tempfile::tempdir().unwrap();
    add_tab(&mut ui, dir.path(), "alpha");
    add_tab(&mut ui, dir.path(), "beta");
    let last = add_tab(&mut ui, dir.path(), "gamma");
    let hit = ui
        .ctx
        .read_response(Id::new("worktree tab").with(&last))
        .unwrap();
    assert!(!hit.interact_rect.is_positive());
    let cached = |ui: &BranchUi| {
        ui.ctx.data(|data| {
            data.get_temp::<std::sync::Arc<[(PathBuf, String)]>>(
                Id::new("worktree tab").with("titles"),
            )
            .unwrap()
        })
    };
    let first = cached(&ui);
    assert_eq!(first.len(), ui.app.tabs.len());
    assert_eq!(first[1].1, "Folio · alpha/work");
    assert_eq!(first[3], (last, "Folio · gamma/work".into()));
    ui.frame(vec![]);
    assert!(std::sync::Arc::ptr_eq(&first, &cached(&ui)));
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
fn closing_releases_snapshots_and_bounds_recent_tabs_without_evicting_drafts() {
    let mut ui = BranchUi::new();
    let draft = ui.app.tabs[0].repo.root.clone();
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Still needed".into())]);
    ui.wait("Still needed");
    close(&mut ui, &draft);

    let dir = tempfile::tempdir().unwrap();
    let mut roots = vec![];
    for i in 0..7 {
        let root = dir.path().join(i.to_string());
        std::fs::create_dir(&root).unwrap();
        fixture(&root);
        let mut tab = Session::open(root).unwrap();
        roots.push(tab.repo.root.clone());
        tab.select(&ui.ctx, 3, false);
        let status = changes::Changes::read(&tab.repo, None).unwrap();
        let weak = std::sync::Arc::downgrade(&status.0);
        tab.changes.update(&ui.ctx, &tab.repo, status);
        ui.app.tabs.push(tab);
        ui.app.remove_tab(0);
        assert!(weak.upgrade().is_none(), "retained snapshot for tab {i}");
    }
    let recent: Vec<_> = ui.app.closed.iter().map(|tab| tab.root()).collect();
    assert_eq!(recent[0], draft);
    assert_eq!(recent[1..], roots[2..]);
    assert!(ui.close_cancelled());
    ui.wait("Commit message · Still needed");
    ui.click("Reopen");
    opened(&mut ui, &draft);
    ui.wait("Still needed");
    ui.key(Key::T, Modifiers::CTRL | Modifiers::SHIFT);
    opened(&mut ui, roots.last().unwrap());
    assert_eq!(ui.app.tabs[ui.app.active].selected, Some(3));
}

#[test]
fn closing_releases_history_but_restores_a_viewer_on_a_later_page() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let mut tab = Session::open(dir.path().into()).unwrap();
    tab.select(&ui.ctx, 255, true);
    let id = tab.entries[255].commit.id.clone();
    ui.app.tabs[0] = tab;
    let pos = ui.wait("other.toml");
    ui.click_at(pos);
    ui.click_at(pos);
    ui.click("Full file");
    ui.wait("abc");
    ui.app.remove_tab(0);
    let resume::Closed::Live(closed) = &ui.app.closed[0] else {
        panic!("Expected a live tab");
    };
    assert!(closed.entries.is_empty() && closed.inspector.is_none());
    assert!(
        git(dir.path())
            .args(["commit", "-q", "--allow-empty", "-m", "New tip"])
            .status()
            .unwrap()
            .success()
    );
    let mut fresh = Session::open(dir.path().into()).unwrap();
    ui.app.prepare_tab(&ui.ctx, &mut fresh);
    assert!(fresh.seeking());
    crate::viewer::follow_selection(&ui.ctx, &mut fresh);
    ui.app.tabs.push(fresh);
    ui.wait("abc");
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, id);
    assert_eq!(
        tab.viewer.as_ref().unwrap().path(),
        Path::new("config/other.toml")
    );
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

fn reopen_expanded_files(ui: &mut BranchUi, root: &Path) -> impl FnOnce() -> bool + use<> {
    fixture(root);
    for subject in ["New tip", "Empty tip"] {
        assert!(
            git(root)
                .args(["commit", "-q", "--allow-empty", "-m", subject])
                .status()
                .unwrap()
                .success()
        );
    }
    let mut tab = Session::open(root.into()).unwrap();
    tab.load_more(&ui.ctx);
    wait_for_page(&mut tab, &ui.ctx);
    assert_eq!(tab.entries[257].commit.subject, "Revision 4");
    tab.select(&ui.ctx, 257, true);
    ui.app.tabs[0] = tab;
    ui.wait("toolbar.toml");
    ui.click_icon("Expand");
    assert_eq!(ui.app.tabs[0].workspace.view, workspace::View::Files);
    close(ui, root);
    assert!(ui.app.tabs.is_empty());

    // Hold the real page before the first frame can deliver it.
    let mut fresh = Session::open(root.into()).unwrap();
    ui.app.prepare_tab(&ui.ctx, &mut fresh);
    assert!(fresh.seeking());
    let deliver = fresh.hold_history_page();
    ui.app.tabs.push(fresh);
    ui.frame(vec![]);
    deliver
}

fn inspect_first_page(ui: &mut BranchUi) {
    let tab = &ui.app.tabs[0];
    assert!(!tab.seeking() && tab.selected.is_none() && tab.inspector.is_none());
    assert_eq!(tab.workspace.view, workspace::View::History);
    ui.click("Revision 259");
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.selected, Some(2));
    assert_eq!(
        tab.inspector.as_ref().unwrap().commit_id(),
        tab.entries[2].commit.id
    );
}

#[test]
fn expanded_files_restore_keeps_history_interactive_after_escape_and_late_page() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let deliver = reopen_expanded_files(&mut ui, dir.path());
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.tabs[0].seeking());
    assert!(deliver());
    ui.frame(vec![]);
    assert_eq!(ui.app.tabs[0].entries.len(), 261);
    ui.key(Key::Escape, Modifiers::NONE);
    inspect_first_page(&mut ui);
}

#[test]
fn expanded_files_restore_keeps_history_interactive_if_page_read_fails() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let deliver = reopen_expanded_files(&mut ui, dir.path());
    // Disconnect the reader before it can return the second page.
    drop(deliver);
    ui.wait("Reader stopped.");
    assert_eq!(ui.app.tabs[0].entries.len(), 256);
    inspect_first_page(&mut ui);
}

#[test]
fn expanded_files_restore_reopens_the_inspected_merge_on_success() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let deliver = reopen_expanded_files(&mut ui, dir.path());
    assert!(deliver());
    ui.wait("toolbar.toml");
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.workspace.view, workspace::View::Files);
    assert_eq!(tab.selected, Some(257));
    assert_eq!(
        tab.inspector.as_ref().unwrap().commit_id(),
        tab.entries[257].commit.id
    );
}

#[test]
fn cancelling_back_preserves_a_live_expanded_files_inspector() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let mut tab = Session::open(dir.path().into()).unwrap();
    tab.load_more(&ui.ctx);
    wait_for_page(&mut tab, &ui.ctx);
    tab.select(&ui.ctx, 257, true);
    tab.follow(&ui.ctx, tab.entries[255].commit.id.clone());
    let mut fresh = Session::open(dir.path().into()).unwrap();
    fresh.restore(&ui.ctx, &mut tab);
    ui.app.tabs[0] = fresh;
    ui.wait("toolbar.toml");
    ui.click_icon("Expand");
    let tab = &mut ui.app.tabs[0];
    tab.back(&ui.ctx);
    let deliver = tab.hold_history_page();
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(deliver());
    ui.frame(vec![]);
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.workspace.view, workspace::View::Files);
    assert_eq!(tab.selected, Some(255));
    assert_eq!(
        tab.inspector.as_ref().unwrap().commit_id(),
        tab.entries[255].commit.id
    );
    ui.wait("toolbar.toml");
}
