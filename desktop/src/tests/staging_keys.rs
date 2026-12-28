use super::*;

fn output(ui: &BranchUi, args: &[&str]) -> String {
    let result = git(ui._dir.path()).args(args).output().unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn space(ui: &mut BranchUi, pressed: bool, repeat: bool) {
    ui.frame(vec![Event::Key {
        key: Key::Space,
        physical_key: None,
        pressed,
        repeat,
        modifiers: Modifiers::NONE,
    }]);
}

fn assert_idle(ui: &BranchUi) {
    assert!(
        ui.app.operation.is_none(),
        "Unexpected repository operation"
    );
    assert!(
        ui.app.tabs[0].branches.request.is_none(),
        "Unexpected pending request"
    );
}

#[test]
fn collapsed_tree_keeps_staging_sides_independent_and_follows_keyboard_focus() {
    let mut ui = BranchUi::new();
    ui.size.y = 1000.;
    let root = ui._dir.path();
    std::fs::create_dir_all(root.join("src/nested")).unwrap();
    std::fs::write(root.join("src/first.txt"), "Staged\n").unwrap();
    output(&ui, &["add", "src/first.txt"]);
    std::fs::write(root.join("src/nested/second.txt"), "New\n").unwrap();
    std::fs::write(root.join("src/other.txt"), "Sibling\n").unwrap();
    std::fs::write(root.join("notes.md"), "Root\n").unwrap();
    ui.app.tabs[0] = Session::open(root.into()).unwrap();
    ui.click("4 files · 1 staged");
    ui.wait("second.txt");
    ui.wait("first.txt");
    ui.click_icon("Layout");
    ui.click("Collapse folders by default");
    ui.click("Apply");
    ui.wait("notes.md");
    assert_eq!(ui.labels.iter().filter(|(s, _)| s == "src").count(), 2);
    assert!(!ui.labels.iter().any(|(s, _)| s.ends_with(".txt")));

    ui.click("src");
    ui.click("nested");
    ui.wait("second.txt");
    assert!(!ui.labels.iter().any(|(s, _)| s == "first.txt"));
    ui.click("second.txt");
    ui.wait("Stage hunk");
    space(&mut ui, true, false);
    ui.wait_for_operation();
    ui.wait("Unstage hunk");
    ui.wait("second.txt");
    ui.wait("first.txt");
    space(&mut ui, false, false);
    space(&mut ui, true, false);
    ui.wait_for_operation();
    ui.wait("Stage hunk");
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "src/first.txt"
    );
}

#[test]
fn tree_stages_a_collapsed_parent_and_unstages_a_single_subfolder() {
    let mut ui = BranchUi::new();
    ui.size.y = 1000.;
    let dir = ui._dir.path();
    for path in ["app/one", "app/two", "app-old"] {
        std::fs::create_dir_all(dir.join(path)).unwrap();
        std::fs::write(dir.join(path).join("item.txt"), path).unwrap();
    }
    std::fs::write(dir.join("toolbar.toml"), "Already staged\n").unwrap();
    output(&ui, &["add", "toolbar.toml"]);
    ui.app.tabs[0] = Session::open(dir.into()).unwrap();
    ui.click("4 files · 1 staged");
    ui.wait("one");
    ui.wait("two");
    ui.click("app");
    ui.frame(vec![]);
    assert_idle(&ui);
    assert!(!ui.labels.iter().any(|(t, _)| t == "one" || t == "two"));
    ui.click("Stage folder");
    ui.wait_for_operation();
    ui.wait("Staged   3");
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "app/one/item.txt\napp/two/item.txt\ntoolbar.toml"
    );

    let row = ui.wait("two");
    let action = ui
        .labels
        .iter()
        .find(|(t, pos)| t == "Unstage folder" && (pos.y - row.y).abs() < 2.)
        .unwrap()
        .1;
    ui.click_at(action);
    ui.wait_for_operation();
    ui.wait("app/one");
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "app/one/item.txt\ntoolbar.toml"
    );
    assert_eq!(
        std::fs::read_to_string(ui._dir.path().join("app/two/item.txt")).unwrap(),
        "app/two"
    );
}

#[test]
fn tree_folder_drag_moves_the_reviewed_files_in_both_directions() {
    let mut ui = BranchUi::new();
    let dir = ui._dir.path();
    std::fs::create_dir_all(dir.join("src/nested")).unwrap();
    for path in ["src/direct", "src/nested/file"] {
        std::fs::write(dir.join(path), "new\n").unwrap();
    }
    ui.app.tabs[0] = Session::open(dir.into()).unwrap();
    ui.click("2 files · 0 staged");
    for (action, expected) in [("stage", "src/direct\nsrc/nested/file"), ("unstage", "")] {
        let from = ui.wait("src");
        let to = ui.wait(&format!("Drop files here to {action}"));
        ui.pointer(from, true);
        ui.frame(vec![Event::PointerMoved(to)]);
        ui.pointer(to, false);
        ui.wait_for_operation();
        assert_eq!(output(&ui, &["diff", "--cached", "--name-only"]), expected);
    }
}

#[test]
fn tree_folder_actions_cannot_move_files_hidden_by_a_filter() {
    let mut ui = BranchUi::new();
    let dir = ui._dir.path();
    std::fs::create_dir(dir.join("data")).unwrap();
    for n in 0..7 {
        std::fs::write(dir.join(format!("data/item{n}")), "new\n").unwrap();
    }
    ui.app.tabs[0] = Session::open(dir.into()).unwrap();
    ui.click("7 files · 0 staged");
    ui.click_icon("Filter");
    ui.click("Filter paths");
    ui.frame(vec![Event::Text("item2".into())]);
    ui.wait("Unstaged   1");
    ui.click("Stage folder");
    assert_idle(&ui);
    assert_eq!(output(&ui, &["diff", "--cached", "--name-only"]), "");
    ui.click_icon("List");
    ui.wait("data/item2");
    assert!(!ui.labels.iter().any(|(t, _)| t == "Stage folder"));
}

#[test]
fn space_moves_only_the_focused_file_and_ignores_repeats_after_refresh() {
    let mut ui = BranchUi::new();
    let dir = ui._dir.path();
    std::fs::write(dir.join("notes.md"), "Leave this file alone\n").unwrap();
    std::fs::write(dir.join("toolbar.toml"), "Print\nExport\n").unwrap();
    ui.app.tabs[0] = Session::open(dir.into()).unwrap();
    ui.click("2 files · 0 staged");
    ui.click("toolbar.toml");
    ui.wait("Stage hunk");

    // Hold Space across each Git operation. The second fresh press has no
    // intervening click, so it only succeeds if focus followed the file.
    for (action, expected) in [("Unstage hunk", "toolbar.toml"), ("Stage hunk", "")] {
        space(&mut ui, true, false);
        ui.wait_for_operation();
        ui.wait(action);
        ui.wait("+Export");
        for _ in 0..2 {
            space(&mut ui, true, true);
            assert_idle(&ui);
        }
        space(&mut ui, false, false);
        assert_idle(&ui);
        assert_eq!(output(&ui, &["diff", "--cached", "--name-only"]), expected);
    }
    assert_eq!(
        std::fs::read_to_string(ui._dir.path().join("toolbar.toml")).unwrap(),
        "Print\nExport\n"
    );
}

#[test]
fn ctrl_enter_in_commit_push_mode_never_submits_the_message() {
    let mut ui = BranchUi::new();
    // A real, valid tracked push with both branches in the temporary repo.
    output(&ui, &["config", "user.name", "Folio Tester"]);
    output(&ui, &["config", "user.email", "test@example.org"]);
    output(&ui, &["remote", "add", "origin", "."]);
    output(&ui, &["branch", "trunk"]);
    output(&ui, &["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    output(&ui, &["branch", "--set-upstream-to=origin/trunk"]);
    let head = output(&ui, &["rev-parse", "HEAD"]);
    std::fs::write(ui._dir.path().join("toolbar.toml"), "Print\nExport\n").unwrap();
    output(&ui, &["add", "toolbar.toml"]);
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    ui.click("1 file · 1 staged");
    let started = Instant::now();
    while ui.app.tabs[0].sync.commit_disabled().is_some() {
        assert!(started.elapsed() < Duration::from_secs(12));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    ui.app.tabs[0].sync.choose_commit_push();
    assert!(ui.app.tabs[0].sync.is_commit_push());
    for (field, text) in [
        ("Summary", "Add Export"),
        ("Description (optional)", "Toolbar action"),
    ] {
        ui.click(field);
        ui.frame(vec![Event::Text(text.into())]);
        ui.wait(text);
        ui.wait("1 file staged");
        assert!(ui.app.tabs[0].sync.is_commit_push());
        ui.key(Key::Enter, Modifiers::CTRL | Modifiers::COMMAND);
        assert_idle(&ui);
        assert!(ui.app.tabs[0].sync.is_commit_push());
    }
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), head);
    assert_eq!(output(&ui, &["rev-parse", "refs/heads/trunk"]), head);
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "toolbar.toml"
    );
}

#[test]
fn change_review_discard_line_preserves_staged_and_other_lines() {
    let mut ui = BranchUi::new();
    let path = ui._dir.path().join("toolbar.toml");
    std::fs::write(&path, "Print\nStaged\n").unwrap();
    output(&ui, &["add", "toolbar.toml"]);
    std::fs::write(&path, "Print\nStaged\nDiscard\nKeep\n").unwrap();
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    ui.click("1 file · 1 staged");
    ui.click("toolbar.toml");
    ui.wait("+Discard");
    ui.click("File ▾");
    ui.click("Discard hunks or lines…");
    ui.wait("Discard hunk");
    ui.click("+Discard");
    ui.wait("Discard line?");
    assert_idle(&ui);
    ui.click("Discard line");
    ui.wait_for_operation();
    ui.wait("+Keep");
    assert_eq!(output(&ui, &["show", ":toolbar.toml"]), "Print\nStaged");
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "Print\nStaged\nKeep\n"
    );
}

#[test]
fn change_review_undo_returns_tip_message_and_patch_to_composer() {
    let mut ui = BranchUi::new();
    let first = ui.commit_id("Start");
    ui.app.tabs[0].changes.open = true;
    ui.click("Actions ▾");
    ui.click("Undo last commit…");
    ui.wait(&format!("Proposed   {first}"));
    assert_idle(&ui);
    ui.click("Undo last commit");
    ui.wait_for_operation();
    ui.wait("1 file staged");
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some("Print")
    );
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), first);
}

#[test]
fn change_review_graph_reset_and_revert_wait_for_explicit_confirmation() {
    let mut ui = BranchUi::new();
    let first = ui.commit_id("Start");
    let tip = ui.commit_id("Print");
    let pos = ui.wait("Start");
    ui.context(pos);
    ui.click("Reset to commit…");
    ui.wait(&format!("Proposed   {first}"));
    ui.click("Hard");
    ui.wait("Working changes and obstructions at risk");
    ui.click("Reset to commit");
    assert_idle(&ui);
    ui.click("Cancel");
    ui.frame(vec![]);
    let pos = ui.wait("Print");
    ui.context(pos);
    ui.click("Revert commit…");
    ui.wait("No conflicts predicted");
    assert_idle(&ui);
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), tip);
}

#[test]
fn change_review_amend_preserves_unstaged_work_and_rechecks_after_edit() {
    let mut ui = BranchUi::new();
    output(&ui, &["config", "user.name", "Test"]);
    output(&ui, &["config", "user.email", "user@example.org"]);
    output(&ui, &["config", "commit.gpgsign", "false"]);
    let tip = ui.commit_id("Print");
    let path = ui._dir.path().join("toolbar.toml");
    std::fs::write(&path, "Staged\n").unwrap();
    output(&ui, &["add", "toolbar.toml"]);
    std::fs::write(&path, "Local\n").unwrap();
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    ui.click("1 file · 1 staged");
    ui.click("Actions ▾");
    ui.click("Amend commit…");
    ui.wait("Preview replacement");
    ui.click("Include 1 staged file(s)");
    ui.wait("Staged   toolbar.toml");
    ui.click("Preview replacement");
    ui.wait("Amend commit");
    assert_idle(&ui);
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), tip);
    ui.click("Amend commit");
    ui.wait_for_operation();
    assert_eq!(output(&ui, &["show", "HEAD:toolbar.toml"]), "Staged");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Local\n");
}

#[test]
fn change_review_ignore_and_untrack_are_independent() {
    let mut ui = BranchUi::new();
    let path = ui._dir.path().join("toolbar.toml");
    std::fs::write(&path, "Local\n").unwrap();
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    ui.click("1 file · 0 staged");
    ui.click("toolbar.toml");
    ui.wait("+Local");
    ui.click("File ▾");
    ui.click("Ignore file, folder or pattern…");
    ui.wait("/toolbar.toml");
    ui.click("Add rule");
    ui.wait_for_operation();
    assert_eq!(output(&ui, &["ls-files", "toolbar.toml"]), "toolbar.toml");
    ui.wait("+Local");
    ui.click("File ▾");
    ui.click("Stop tracking…");
    ui.wait("Stop tracking this file?");
    assert_idle(&ui);
    ui.click("Stop tracking");
    ui.wait_for_operation();
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-status"]),
        "D\ttoolbar.toml"
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Local\n");
}
