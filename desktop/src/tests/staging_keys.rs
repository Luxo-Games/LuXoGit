use super::*;

pub(super) fn output(ui: &BranchUi, args: &[&str]) -> String {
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
fn stage_all_reviews_nested_repositories_and_leaves_their_changes_alone() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    let child = "PCB/libraries/MX_V2";
    output(&ui, &["init", "-q", child]);
    output(
        &ui,
        &["-C", child, "commit", "-qm", "Initial", "--allow-empty"],
    );
    output(&ui, &["add", child]);
    output(&ui, &["commit", "-qm", "Track library"]);
    let before = output(&ui, &["write-tree"]);
    std::fs::write(root.join(child).join("footprint"), "local").unwrap();
    std::fs::write(root.join("PCB/board.kicad_pcb"), "layout").unwrap();
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.click("2 files · 0 staged");
    ui.click("Stage all");
    ui.wait("Nested repositories excluded (1)");
    ui.wait(child);
    ui.wait("Stage remaining paths (1)");
    ui.click("Cancel");
    assert_idle(&ui);
    assert_eq!(output(&ui, &["write-tree"]), before);
    ui.click("Stage folder");
    ui.wait(child);
    ui.click("Stage remaining paths (1)");
    ui.wait_for_operation("Stage remaining paths (1)");
    ui.wait("Staged   1");
    ui.wait("Unstaged   1");
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "PCB/board.kicad_pcb"
    );
    ui.click("Stage all");
    ui.wait("No other paths to stage.");
    ui.wait(child);
    assert_idle(&ui);
    assert_eq!(
        output(&ui, &["-C", child, "status", "--short"]),
        "?? footprint"
    );
}

#[test]
fn local_commit_shortcut_preserves_unstaged_line_and_unrelated_modes() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let toolbar = root.join("toolbar.toml");
    output(&ui, &["config", "user.name", "Folio Tester"]);
    output(&ui, &["config", "user.email", "folio@example.org"]);
    output(&ui, &["config", "core.autocrlf", "false"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let script = root.join("run.sh");
        std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        symlink("toolbar.toml", root.join("current")).unwrap();
        output(&ui, &["add", "run.sh", "current"]);
        output(&ui, &["commit", "-qm", "Add executable and symlink"]);
    }
    let before = output(&ui, &["rev-parse", "HEAD"]);
    let other = output(&ui, &["rev-parse", "feature/share"]);
    let work = "Print\nShare\nExport\n";
    std::fs::write(&toolbar, work).unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("1 file · 0 staged");
    ui.click("toolbar.toml");
    ui.click("+Share");
    ui.wait_for_operation("Stage line");
    ui.wait("Partial");
    assert_eq!(output(&ui, &["show", ":toolbar.toml"]), "Print\nShare");
    ui.click("Summary");
    ui.frame(vec![Event::Text("Add Share only".into())]);
    ui.key(Key::Enter, Modifiers::COMMAND);
    ui.wait_for_operation("Local commit");
    assert_eq!(output(&ui, &["rev-parse", "HEAD^"]), before);
    assert_eq!(output(&ui, &["rev-parse", "feature/share"]), other);
    assert_eq!(output(&ui, &["show", "HEAD:toolbar.toml"]), "Print\nShare");
    assert_eq!(output(&ui, &["diff", "--cached"]), "");
    assert_eq!(output(&ui, &["diff", "--numstat"]), "1\t0\ttoolbar.toml");
    assert_eq!(std::fs::read_to_string(toolbar).unwrap(), work);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert!(output(&ui, &["ls-tree", "HEAD", "run.sh"]).starts_with("100755 "));
        assert!(output(&ui, &["ls-tree", "HEAD", "current"]).starts_with("120000 "));
        assert_ne!(
            root.join("run.sh").metadata().unwrap().permissions().mode() & 0o111,
            0
        );
        assert_eq!(
            root.join("current").read_link().unwrap(),
            Path::new("toolbar.toml")
        );
    }
}

#[test]
fn explicit_line_buttons_leave_clicks_and_drag_selection_read_only_in_both_patches() {
    let mut ui = BranchUi::new();
    ui.size.y = 1000.;
    let root = ui.app.tabs[0].repo.root.clone();
    let file = root.join("toolbar.toml");
    let work = "Share\nExport\n";
    std::fs::write(&file, work).unwrap();
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.click("1 file · 0 staged");
    ui.click_icon("Layout");
    ui.click("Use buttons for line staging");
    ui.click("Apply");
    ui.click("toolbar.toml");
    for large in [false, true] {
        if large {
            ui.click("toolbar.toml");
            ui.key(Key::Enter, Modifiers::NONE);
            ui.wait("Full file");
        }
        ui.wait("Stage hunk");
        ui.click("+Share");
        let start = ui.wait("-Print") - vec2(29., 0.);
        let end = ui.wait("+Share") + vec2(65., 0.);
        ui.pointer(start, true);
        ui.frame(vec![Event::PointerMoved(end)]);
        ui.pointer(end, false);
        ui.frame(vec![Event::Copy]);
        assert_eq!(ui.copied.take().as_deref(), Some("-Print\n+Share"));
        ui.click("-Print");
        assert_idle(&ui);
        assert_eq!(output(&ui, &["diff", "--cached"]), "");
    }
    let text = ui.wait("+Share");
    let button = ui
        .labels
        .iter()
        .find(|(t, p)| t == "Stage line" && (p.y - text.y).abs() < 2.)
        .unwrap()
        .1;
    ui.click_at(button);
    ui.wait_for_operation("Stage line");
    ui.wait("Partial");
    assert_eq!(output(&ui, &["show", ":toolbar.toml"]), "Print\nShare");
    ui.click("Show staged");
    ui.click("Unstage line");
    ui.wait_for_operation("Unstage line");
    assert_eq!(output(&ui, &["diff", "--cached"]), "");
    assert_eq!(std::fs::read_to_string(file).unwrap(), work);
}

#[test]
fn wrapped_line_has_one_keyboard_action_and_held_space_cannot_stage_the_next() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let wrapped = "long line ".repeat(10);
    std::fs::write(
        root.join("toolbar.toml"),
        format!("Print\n{wrapped}\nExport\n"),
    )
    .unwrap();
    let mut tab = Session::open(root).unwrap();
    tab.workspace.prefs.explicit_line_actions = true;
    ui.app.tabs[0] = tab;
    ui.size = vec2(760., 680.);
    ui.click("1 file · 0 staged");
    ui.click("toolbar.toml");
    let target = ui.wait("Stage line");
    ui.wait("+Export");
    assert_eq!(
        ui.labels.iter().filter(|(t, _)| t == "Stage line").count(),
        2
    );
    ui.click(" Print");
    for _ in 0..5 {
        ui.key(Key::Tab, Modifiers::NONE);
        let focused = ui
            .ctx
            .memory(|m| m.focused())
            .and_then(|id| ui.ctx.read_response(id));
        if focused.is_some_and(|hit| hit.rect.contains(target)) {
            break;
        }
    }
    let id = ui.ctx.memory(|m| m.focused()).unwrap();
    assert!(ui.ctx.read_response(id).unwrap().rect.contains(target));
    space(&mut ui, true, false);
    ui.wait_for_operation("Space to stage line");
    ui.wait("+Export");
    space(&mut ui, true, true);
    space(&mut ui, false, false);
    assert_idle(&ui);
    assert_eq!(
        output(&ui, &["show", ":toolbar.toml"]),
        format!("Print\n{wrapped}").trim()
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
    ui.wait_for_operation("Space to stage file");
    ui.wait("Unstage hunk");
    ui.wait("second.txt");
    ui.wait("first.txt");
    space(&mut ui, false, false);
    space(&mut ui, true, false);
    ui.wait_for_operation("Space to unstage file");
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
    ui.wait_for_operation("Stage folder");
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
    ui.wait_for_operation("Unstage folder");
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
        ui.wait_for_operation(action);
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
    ui.wait("Unstaged   1 of 7 visible");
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
        ui.wait_for_operation(if expected.is_empty() {
            "Space to unstage file"
        } else {
            "Space to stage file"
        });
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
fn filtering_never_limits_commit_scope_or_drops_the_draft() {
    let mut ui = BranchUi::new();
    ui.ctx.set_os(os::OperatingSystem::Mac);
    ui.size.y = 960.;
    let dir = ui._dir.path().to_owned();
    for i in 0..7 {
        std::fs::write(dir.join(format!("item{i}")), "new\n").unwrap();
    }
    output(&ui, &["config", "user.name", "Test"]);
    output(&ui, &["config", "user.email", "test@example.org"]);
    output(&ui, &["add", "item0", "item1"]);
    ui.app.tabs[0] = Session::open(dir.clone()).unwrap();
    ui.click("7 files · 2 staged");
    let filter = |ui: &mut BranchUi| {
        ui.click_icon("Filter");
        ui.click("Filter paths");
        ui.frame(vec![Event::Text("item2".into())]);
        ui.wait("Unstaged   1 of 5 visible");
        ui.wait("Staged   0 of 2 visible");
        ui.wait("Commit includes 2 staged · 2 hidden");
    };
    filter(&mut ui);
    ui.click_icon("List");
    ui.wait("Staged   0 of 2 visible");
    ui.click("item2");
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("item0".into())]);
    ui.wait("Staged   1 of 2 visible");
    ui.wait("Commit includes 2 staged · 1 hidden");
    ui.click("Summary");
    ui.frame(vec![Event::Text("Both files".into())]);
    ui.click("Review all");
    ui.wait("Staged   2");
    ui.wait("item1");
    ui.wait("Both files");
    assert!(!ui.labels.iter().any(|(s, _)| s.contains("hidden")));
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "item0\nitem1"
    );
    filter(&mut ui);
    output(&ui, &["restore", "--staged", "item1"]);
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("Staged   0 of 1 visible");
    ui.wait("Commit includes 1 staged · 1 hidden");
    output(&ui, &["add", "item1"]);
    ui.wait("Commit includes 2 staged · 2 hidden");
    ui.click("Both files");
    let command = Modifiers::MAC_CMD | Modifiers::COMMAND;
    ui.key(Key::Enter, command | Modifiers::SHIFT);
    assert_idle(&ui);
    ui.click("Both files");
    ui.key(Key::Enter, command);
    ui.wait_for_operation("Command+Enter to commit");
    assert_eq!(
        output(
            &ui,
            &["diff-tree", "--no-commit-id", "--name-only", "-r", "HEAD"]
        ),
        "item0\nitem1"
    );
    assert_eq!(std::fs::read_to_string(dir.join("item2")).unwrap(), "new\n");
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
    for i in 0..6 {
        std::fs::write(ui._dir.path().join(format!("untracked-{i}")), "other").unwrap();
    }
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    ui.click("7 files · 1 staged");
    ui.click_icon("Filter");
    ui.click("Filter paths");
    ui.frame(vec![Event::Text("untracked".into())]);
    ui.wait("Commit includes 1 staged · 1 hidden");
    let started = Instant::now();
    while ui.app.tabs[0].sync.commit_disabled().is_some() {
        assert!(started.elapsed() < Duration::from_secs(12));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    ui.app.tabs[0].sync.choose_commit_push();
    assert!(ui.app.tabs[0].sync.is_commit_push());
    ui.wait("Commit includes 1 staged · 1 hidden");
    for (field, text) in [
        ("Summary", "Add Export"),
        ("Description (optional)", "Toolbar action"),
    ] {
        ui.click(field);
        ui.frame(vec![Event::Text(text.into())]);
        ui.wait(text);
        ui.wait("1 file staged");
        assert!(ui.app.tabs[0].sync.is_commit_push());
        for modifier in [Modifiers::CTRL, Modifiers::MAC_CMD] {
            ui.click(text);
            ui.key(Key::Enter, modifier | Modifiers::COMMAND);
            assert_idle(&ui);
            assert!(ui.app.tabs[0].sync.is_commit_push());
        }
    }
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), head);
    assert_eq!(output(&ui, &["rev-parse", "refs/heads/trunk"]), head);
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "toolbar.toml"
    );
}

fn pick(ui: &mut BranchUi, name: &str, modifiers: Modifiers) {
    let pos = ui.wait(name);
    for pressed in [true, false] {
        ui.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            },
        ]);
    }
}

fn many_paths() -> BranchUi {
    let mut ui = BranchUi::new();
    ui.size.y = 960.;
    let root = ui._dir.path();
    for folder in 0..3 {
        let dir = root.join(format!("dir{folder}"));
        std::fs::create_dir(&dir).unwrap();
        for i in 0..24 {
            let name = format!("path-{:02}.txt", folder * 24 + i);
            std::fs::write(dir.join(&name), &name).unwrap();
        }
    }
    ui.app.tabs[0] = Session::open(root.into()).unwrap();
    ui.click("72 files · 0 staged");
    ui.wait("path-00.txt");
    ui
}

fn scroll_paths(ui: &mut BranchUi, at: Pos2, points: f32) {
    ui.frame(vec![
        Event::PointerMoved(at),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., points),
            modifiers: Modifiers::NONE,
        },
    ]);
    // Let wheel smoothing finish before clicking or checking the final positions.
    for _ in 0..30 {
        ui.frame(vec![]);
    }
}

#[test]
fn scrolled_tree_range_skips_a_folded_middle_folder_and_reviews_only_expanded_files() {
    let mut ui = many_paths();
    let index = output(&ui, &["write-tree"]);
    let first = ui.wait("path-00.txt");
    assert!(!ui.labels.iter().any(|(s, _)| s == "dir2"));
    pick(
        &mut ui,
        "path-00.txt",
        Modifiers::MAC_CMD | Modifiers::COMMAND,
    );
    scroll_paths(&mut ui, first, -(26. + 24. * 32.));
    let middle = ui.wait("path-24.txt");
    assert!((middle.y - first.y).abs() < 1.);
    ui.click("dir1");
    ui.wait("path-48.txt");
    assert!(!ui.labels.iter().any(|(s, _)| s == "path-24.txt"));
    scroll_paths(&mut ui, middle, -3000.);
    pick(&mut ui, "path-71.txt", Modifiers::SHIFT);
    ui.wait("Stage selected (48)");
    let end = ui.wait("path-71.txt");
    ui.context(end);
    ui.wait("48 files selected");
    ui.click("Delete untracked files…");
    ui.wait("Permanently delete from disk (48)");
    ui.wait("dir0/path-00.txt");
    assert!(!ui.labels.iter().any(|(s, _)| s.starts_with("dir1/")));
    ui.click("Cancel");

    ui.click_icon("Filter");
    ui.click("Filter paths");
    ui.frame(vec![Event::Text("PATH-24".into())]);
    ui.wait("Unstaged   1 of 72 visible");
    ui.wait("path-24.txt");
    assert!(!ui.labels.iter().any(|(s, _)| s.contains("selected (")));
    ui.click_icon("Filter");
    ui.wait("path-00.txt");
    scroll_paths(&mut ui, first, -(26. + 24. * 32.));
    ui.wait("path-48.txt");
    assert!(!ui.labels.iter().any(|(s, _)| s == "path-24.txt"));
    ui.click("dir1");
    ui.wait("path-24.txt");
    assert_idle(&ui);
    assert_eq!(output(&ui, &["write-tree"]), index);
}

#[test]
fn scrolled_list_uses_display_order_across_pages_and_drag_targets_the_refreshed_path() {
    let mut ui = many_paths();
    let index = output(&ui, &["write-tree"]);
    ui.click_icon("List");
    ui.click("Path ↑");
    let first = ui.wait("dir2/path-71.txt");
    pick(&mut ui, "dir2/path-71.txt", Modifiers::CTRL);
    scroll_paths(&mut ui, first, -36. * 32.);
    pick(&mut ui, "dir1/path-35.txt", Modifiers::SHIFT);
    ui.wait("Stage selected (37)");
    scroll_paths(&mut ui, first, -3000.);
    pick(&mut ui, "dir0/path-00.txt", Modifiers::SHIFT);
    ui.wait("Stage selected (72)");
    assert_idle(&ui);
    assert_eq!(output(&ui, &["write-tree"]), index);

    let root = ui._dir.path();
    std::fs::rename(root.join("dir0/path-00.txt"), root.join("dir2/path-72.txt")).unwrap();
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("Stage all");
    let last = ui.wait("dir0/path-01.txt");
    scroll_paths(&mut ui, last, 3000.);
    let from = ui.wait("dir2/path-72.txt");
    assert!(from.y < ui.wait("dir2/path-71.txt").y);
    let to = ui.wait("Drop files here to stage");
    ui.pointer(from, true);
    ui.frame(vec![Event::PointerMoved(to)]);
    ui.pointer(to, false);
    ui.wait_for_operation("Drag file to stage");
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "dir2/path-72.txt"
    );
}

#[test]
fn keyboard_stage_scrolls_to_an_offscreen_destination_and_preserves_focus() {
    let mut ui = many_paths();
    output(&ui, &["add", "dir0", "dir1"]);
    let index = output(&ui, &["write-tree"]);
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("Staged   48");
    ui.click("path-48.txt");
    ui.wait("Stage hunk");
    ui.key(Key::Space, Modifiers::NONE);
    ui.wait_for_operation("Space to stage file");
    ui.wait("Staged   49");
    ui.wait("Unstage hunk");
    for _ in 0..30 {
        ui.frame(vec![]);
    }
    let file = ui.wait("path-48.txt");
    assert!(file.y > ui.wait("Staged   49").y && file.y < ui.wait("Summary").y);
    let focus = ui.ctx.memory(|m| m.focused()).unwrap();
    assert!(ui.ctx.read_response(focus).unwrap().rect.contains(file));
    ui.key(Key::Space, Modifiers::NONE);
    ui.wait_for_operation("Space to unstage file");
    ui.wait("Staged   48");
    assert_eq!(output(&ui, &["write-tree"]), index);
}

#[test]
fn reviewing_a_saved_conflict_reveals_its_stage_button_without_writing_the_index() {
    let mut ui = many_paths();
    let root = ui._dir.path();
    let merge = git(root).args(["merge", "feature/share"]).output().unwrap();
    assert_eq!(merge.status.code(), Some(1));
    let index = output(&ui, &["ls-files", "--stage"]);
    let repo = &ui.app.tabs[0].repo;
    let conflict = repo.resolution(Path::new("toolbar.toml")).unwrap();
    repo.save_resolution(&conflict, "Print\nShare\n").unwrap();
    ui.app.tabs[0] = Session::open(root.into()).unwrap();
    ui.app.tabs[0].changes.open = true;
    ui.wait("0 unresolved · 1 saved awaiting staging");
    ui.wait("path-00.txt");
    assert!(!ui.labels.iter().any(|(s, _)| s == "toolbar.toml"));
    ui.click("Review saved results");
    ui.wait("Edit result");
    for _ in 0..30 {
        ui.frame(vec![]);
    }
    let focus = ui.ctx.memory(|m| m.focused()).unwrap();
    let action = ui.ctx.read_response(focus).unwrap().rect;
    assert!(
        ui.labels
            .iter()
            .any(|(s, p)| s == "Stage" && action.contains(*p))
    );
    assert!(
        ui.labels
            .iter()
            .any(|(s, p)| s == "toolbar.toml" && (p.y - action.center().y).abs() < 2.)
    );
    assert!(action.bottom() < ui.wait("Staged   0").y);
    assert_idle(&ui);
    assert_eq!(output(&ui, &["ls-files", "--stage"]), index);
}

#[test]
fn discard_from_unstaged_reviews_mixed_selection_and_refreshes_partial_diff() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    let tracked = root.join("toolbar.toml");
    let scratch = root.join("scratch");
    std::fs::write(&tracked, "Print\nStaged\n").unwrap();
    output(&ui, &["add", "toolbar.toml"]);
    // A CRLF restore changes the size compared with the LF file Git staged.
    output(&ui, &["config", "core.autocrlf", "true"]);
    std::fs::write(&tracked, "Print\nStaged\nLocal\n").unwrap();
    std::fs::write(&scratch, "unsaved").unwrap();
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.click("2 files · 1 staged");
    ui.click("toolbar.toml");
    ui.wait("+Local");
    pick(&mut ui, "scratch", Modifiers::CTRL | Modifiers::COMMAND);
    for cancel in [true, false] {
        let pos = ui.wait("scratch");
        ui.context(pos);
        ui.wait("2 files selected");
        ui.click("Discard changes and delete untracked files…");
        ui.wait("Restore from the index (1)");
        ui.wait("Permanently delete from disk (1)");
        ui.click("Discard changes and delete files");
        assert_idle(&ui);
        ui.click("Delete this untracked file permanently");
        if cancel {
            ui.click("Cancel");
            ui.wait("+Local");
            assert_idle(&ui);
            assert_eq!(std::fs::read(&tracked).unwrap(), b"Print\nStaged\nLocal\n");
            assert_eq!(std::fs::read(&scratch).unwrap(), b"unsaved");
        } else {
            ui.click("Discard changes and delete files");
            ui.wait_for_operation("Discard changes and delete files");
        }
    }
    ui.wait("Unstaged   0");
    ui.wait("Staged   1");
    ui.wait("+Staged");
    assert!(!ui.labels.iter().any(|(s, _)| s == "+Local"));
    assert_eq!(output(&ui, &["show", ":toolbar.toml"]), "Print\nStaged");
    assert_eq!(output(&ui, &["diff", "--name-only"]), "");
    assert!(!scratch.exists());
}

#[test]
fn discard_from_list_right_click_outside_a_range_targets_only_that_file() {
    let mut ui = BranchUi::new();
    output(&ui, &["config", "core.autocrlf", "false"]);
    let root = ui._dir.path().to_owned();
    for path in ["a.txt", "b.txt", "c.txt", "toolbar.toml"] {
        std::fs::write(root.join(path), "local").unwrap();
    }
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("4 files · 0 staged");
    ui.click_icon("List");
    pick(&mut ui, "c.txt", Modifiers::CTRL);
    pick(&mut ui, "a.txt", Modifiers::SHIFT);
    let pos = ui.wait("b.txt");
    ui.context(pos);
    ui.wait("3 files selected");
    ui.click("Delete untracked files…");
    ui.wait("Permanently delete from disk (3)");
    ui.click("Cancel");
    let pos = ui.wait("toolbar.toml");
    ui.context(pos);
    ui.click("Discard changes…");
    ui.wait("Restore from the index (1)");
    assert!(!ui.labels.iter().any(|(s, _)| s == "← Graph"));
    ui.click("Discard changes");
    ui.wait_for_operation("Discard changes");
    ui.wait("Unstaged   3");
    assert_eq!(output(&ui, &["diff", "--name-only"]), "");
    for path in ["a.txt", "b.txt", "c.txt"] {
        assert_eq!(std::fs::read(root.join(path)).unwrap(), b"local");
    }
}

#[test]
fn discard_from_tree_excludes_files_hidden_by_collapsed_folders() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/hidden.txt"), "keep").unwrap();
    std::fs::write(root.join("scratch.txt"), "delete").unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("2 files · 0 staged");
    ui.click("src");
    ui.click_icon("List");
    pick(&mut ui, "src/hidden.txt", Modifiers::CTRL);
    pick(&mut ui, "scratch.txt", Modifiers::CTRL);
    ui.click_icon("Tree");
    let pos = ui.wait("scratch.txt");
    ui.context(pos);
    ui.click("Delete untracked file…");
    ui.wait("Permanently delete from disk (1)");
    ui.click("Delete this untracked file permanently");
    ui.click("Delete untracked file");
    ui.wait_for_operation("Delete untracked file");
    ui.wait("Unstaged   1");
    assert!(!root.join("scratch.txt").exists());
    assert_eq!(std::fs::read(root.join("src/hidden.txt")).unwrap(), b"keep");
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
    ui.wait_for_operation("Discard line");
    ui.wait("+Keep");
    assert_eq!(output(&ui, &["show", ":toolbar.toml"]), "Print\nStaged");
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "Print\nStaged\nKeep\n"
    );
}

#[track_caller]
pub(super) fn undo_last(ui: &mut BranchUi, first: &str, action: &'static str) {
    ui.app.tabs[0].changes.open = true;
    ui.click("Actions ▾");
    ui.click("Undo last commit…");
    ui.wait(&format!("Proposed   {first}"));
    assert_idle(ui);
    ui.click("Undo last commit");
    ui.wait_for_operation(action);
    assert_eq!(output(ui, &["rev-parse", "HEAD"]), first);
}

#[test]
fn change_review_undo_returns_tip_message_and_patch_to_composer() {
    let mut ui = BranchUi::new();
    let first = ui.commit_id("Start");
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Separate draft".into())]);
    undo_last(&mut ui, &first, "Undo last commit");
    ui.wait("1 file staged");
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some("Print")
    );
    assert_eq!(
        ui.app.tabs[0].changes.paused_draft().as_deref(),
        Some("Separate draft")
    );
    assert_eq!(output(&ui, &["show", ":toolbar.toml"]), "Print");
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
fn change_review_scrolls_wrapped_reset_paths_and_rechecks_mode() {
    let mut ui = BranchUi::new();
    let target = ui.commit_id("Print");
    let root = ui._dir.path().to_owned();
    output(&ui, &["rm", "toolbar.toml"]);
    std::fs::write(root.join("other"), "base").unwrap();
    output(&ui, &["add", "other"]);
    output(&ui, &["commit", "-qm", "Remove toolbar"]);
    let long = format!("path-36-{}", "w".repeat(110));
    for i in 0..72 {
        let name = if i == 36 {
            long.clone()
        } else {
            format!("path-{i:02}")
        };
        std::fs::write(root.join(name), "staged").unwrap();
    }
    output(&ui, &["add", "."]);
    for name in ["path-00", "other", "toolbar.toml"] {
        std::fs::write(root.join(name), "local").unwrap();
    }
    let head = output(&ui, &["rev-parse", "HEAD"]);
    let index = output(&ui, &["write-tree"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    let pos = ui.wait("Print");
    ui.context(pos);
    ui.click("Reset to commit…");
    ui.click("Mixed");
    // The modal recenters when the async review replaces its spinner.
    ui.wait("Staged paths");
    ui.frame(vec![]);
    let first = ui.wait("Staged   path-00");
    let step = ui.wait("Staged   path-01").y - first.y;
    assert!(step > 0.);
    assert!(!ui.labels.iter().any(|(s, _)| s.contains("path-71")));
    scroll_paths(&mut ui, first, -36. * step);
    let middle = ui.wait(&format!("Staged   {long}"));
    assert!(ui.wait("Staged   path-37").y - middle.y > step);
    assert!(!ui.labels.iter().any(|(s, _)| s.contains("path-00")));
    // Narrow the dialog while scrolled so cached wrapping must adjust.
    ui.size = vec2(460., 720.);
    let center = Rect::from_min_size(Pos2::ZERO, ui.size).center();
    for _ in 0..4 {
        ui.frame(vec![]);
    }
    let middle = ui.wait(&format!("Staged   {long}"));
    assert!(ui.wait("Staged   path-37").y - middle.y > step);
    scroll_paths(&mut ui, center, -3000.);
    let last = ui.wait("Staged   path-71");
    let confirm = ui.wait("Reset to commit");
    assert!(last.y < confirm.y && confirm.y < ui.size.y);
    scroll_paths(&mut ui, center, 3000.);
    ui.click("Soft");
    ui.wait(&format!("Proposed   {target}"));
    ui.wait("Reset to commit");
    assert!(!ui.labels.iter().any(|(s, _)| s.starts_with("Staged")));
    ui.click("Hard");
    ui.wait("Working changes and obstructions at risk");
    ui.frame(vec![]);
    ui.wait("Unstaged   other");
    ui.wait("Staged and unstaged   path-00");
    scroll_paths(&mut ui, center, -3000.);
    ui.wait("Staged   path-71");
    ui.wait("Untracked obstruction   toolbar.toml");
    ui.click("I understand these edits and obstructions may be lost.");
    scroll_paths(&mut ui, center, 3000.);
    ui.click("Mixed");
    ui.wait("Staged   path-00");
    ui.click("Hard");
    ui.wait("Working changes and obstructions at risk");
    ui.frame(vec![]);
    ui.wait("Staged and unstaged   path-00");
    scroll_paths(&mut ui, center, -3000.);
    ui.click("Reset to commit");
    assert_idle(&ui);
    ui.click("Cancel");
    assert_idle(&ui);
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), head);
    assert_eq!(output(&ui, &["write-tree"]), index);
    for name in ["path-00", "other", "toolbar.toml"] {
        assert_eq!(std::fs::read(root.join(name)).unwrap(), b"local");
    }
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
    ui.wait_for_operation("Amend commit");
    assert_eq!(output(&ui, &["show", "HEAD:toolbar.toml"]), "Staged");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Local\n");
}

#[test]
fn right_click_ignore_reports_the_nested_rule_that_keeps_a_file_visible() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    std::fs::create_dir(root.join("logs")).unwrap();
    std::fs::write(root.join(".gitignore"), "# existing\n*.tmp\n").unwrap();
    std::fs::write(root.join("logs/.gitignore"), "# keep traces\n!trace.log\n").unwrap();
    output(&ui, &["add", ".gitignore", "logs/.gitignore"]);
    output(&ui, &["commit", "-qm", "Ignore rules"]);
    std::fs::write(root.join("logs/trace.log"), "keep").unwrap();
    let index = output(&ui, &["write-tree"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("1 file · 0 staged");
    let pos = ui.wait("trace.log");
    ui.context(pos);
    ui.click("Ignore file…");
    ui.wait("/logs/trace.log");
    ui.click("Add rule");
    ui.wait_for_operation("Ignore file with nested exception");
    let receipt = ui.app.tabs[0].branches.receipt.clone().unwrap();
    assert!(
        receipt.contains("still visible")
            && receipt.contains("logs/trace.log")
            && receipt.contains("logs/.gitignore:2")
            && receipt.contains("!trace.log"),
        "{receipt}"
    );
    ui.wait(&receipt);
    assert_eq!(
        output(&ui, &["ls-files", "--others", "--exclude-standard"]),
        "logs/trace.log"
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".gitignore")).unwrap(),
        "# existing\n*.tmp\n/logs/trace.log\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("logs/.gitignore")).unwrap(),
        "# keep traces\n!trace.log\n"
    );
    assert_eq!(std::fs::read(root.join("logs/trace.log")).unwrap(), b"keep");
    assert_eq!(output(&ui, &["write-tree"]), index);
}

#[test]
fn right_click_ignore_targets_the_selected_file_or_its_containing_folder() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    std::fs::create_dir(root.join("logs [1]")).unwrap();
    for path in ["logs [1]/a[1].log", "logs [1]/a1.log", "other.log"] {
        std::fs::write(root.join(path), "keep").unwrap();
    }
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("3 files · 0 staged");
    let pos = ui.wait("a[1].log");
    ui.context(pos);
    ui.click("Ignore file…");
    ui.wait(r"/logs\ \[1\]/a\[1\].log");
    ui.click("Add rule");
    ui.wait_for_operation("Ignore file");
    ui.wait(r"Added /logs\ \[1\]/a\[1\].log to .gitignore");
    assert_eq!(
        output(
            &ui,
            &["ls-files", "--others", "--exclude-standard", "logs [1]"]
        ),
        "logs [1]/a1.log"
    );
    let pos = ui.wait("a1.log");
    ui.context(pos);
    ui.click("Ignore containing folder…");
    ui.wait(r"/logs\ \[1\]/");
    ui.click("Add rule");
    ui.wait_for_operation("Ignore containing folder");
    assert_eq!(
        output(&ui, &["ls-files", "--others", "--exclude-standard"]),
        ".gitignore\nother.log"
    );
    assert!(root.join("logs [1]/a[1].log").exists() && root.join("logs [1]/a1.log").exists());
}

#[test]
fn right_click_delete_and_ignore_requires_confirmation_and_preserves_siblings() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    let file = root.join("trace[1].log");
    std::fs::write(&file, "remove").unwrap();
    std::fs::write(root.join("trace1.log"), "keep").unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("2 files · 0 staged");
    for cancel in [true, false] {
        let pos = ui.wait("trace[1].log");
        ui.context(pos);
        assert!(
            !ui.labels
                .iter()
                .any(|(s, _)| s == "Ignore containing folder…")
        );
        ui.click("Delete and ignore…");
        ui.wait(r"/trace\[1\].log");
        ui.click("Delete and ignore");
        assert_idle(&ui);
        ui.click("Delete this untracked file permanently");
        if cancel {
            ui.click("Cancel");
            assert!(file.exists() && !root.join(".gitignore").exists());
        } else {
            ui.click("Delete and ignore");
            ui.wait_for_operation("Delete and ignore");
        }
    }
    assert!(!file.exists());
    assert_eq!(std::fs::read(root.join("trace1.log")).unwrap(), b"keep");
    assert_eq!(
        std::fs::read_to_string(root.join(".gitignore")).unwrap(),
        "/trace\\[1\\].log\n"
    );
    assert_eq!(output(&ui, &["diff", "--cached"]), "");
}

#[test]
fn right_click_stop_tracking_preserves_disk_and_does_not_change_ignore_rules() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    std::fs::write(root.join("toolbar.toml"), "local").unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("1 file · 0 staged");
    let pos = ui.wait("toolbar.toml");
    ui.context(pos);
    ui.wait("Stop tracking…");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Delete and ignore…"));
    ui.click("Stop tracking…");
    ui.click("Stop tracking");
    ui.wait_for_operation("Stop tracking");
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-status"]),
        "D\ttoolbar.toml"
    );
    assert_eq!(std::fs::read(root.join("toolbar.toml")).unwrap(), b"local");
    assert!(!root.join(".gitignore").exists());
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
    ui.wait_for_operation("Add rule");
    ui.wait("Added /toolbar.toml to .gitignore");
    assert_eq!(output(&ui, &["ls-files", "toolbar.toml"]), "toolbar.toml");
    ui.wait("+Local");
    ui.click("File ▾");
    ui.click("Stop tracking…");
    ui.wait("Stop tracking this file?");
    assert_idle(&ui);
    ui.click("Stop tracking");
    ui.wait_for_operation("Stop tracking");
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-status"]),
        "D\ttoolbar.toml"
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Local\n");
}

#[test]
fn tree_stages_nonadjacent_rows_and_keyboard_unstages_the_reviewed_selection() {
    let mut ui = BranchUi::new();
    ui.size.y = 1100.;
    let root = ui._dir.path().to_owned();
    for folder in ["left", "right"] {
        std::fs::create_dir(root.join(folder)).unwrap();
    }
    for path in ["left/a.txt", "left/b.txt", "right/c.txt", "right/d.txt"] {
        std::fs::write(root.join(path), path).unwrap();
    }
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.click("4 files · 0 staged");
    ui.click("a.txt");
    ui.wait("+left/a.txt");
    pick(&mut ui, "d.txt", Modifiers::CTRL);
    ui.click("Stage selected (2)");
    ui.wait_for_operation("Stage selected (2)");
    ui.wait("Staged   2");
    ui.wait("Unstage hunk");
    ui.wait("+left/a.txt");
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "left/a.txt\nright/d.txt"
    );
    pick(&mut ui, "d.txt", Modifiers::CTRL);
    ui.wait("Unstage selected (2)");
    for (pressed, repeat) in [(true, false), (true, true), (false, false)] {
        ui.frame(vec![Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed,
            repeat,
            modifiers: Modifiers::CTRL,
        }]);
    }
    ui.wait("Unstage all");
    ui.key(Key::Space, Modifiers::CTRL);
    ui.wait("Unstage selected (2)");
    space(&mut ui, true, false);
    ui.wait_for_operation("Space to unstage selection");
    ui.wait("Staged   0");
    ui.wait("Stage hunk");
    assert_eq!(output(&ui, &["diff", "--cached", "--name-only"]), "");
}

#[test]
fn filtered_batch_unstage_preserves_hidden_commit_scope_and_draft() {
    let mut ui = BranchUi::new();
    ui.size.y = 1100.;
    let root = ui._dir.path().to_owned();
    for name in ["a.txt", "b.md", "c.txt", "d.md", "e.md", "f.md", "g.md"] {
        std::fs::write(root.join(name), name).unwrap();
    }
    output(&ui, &["add", "a.txt", "b.md", "c.txt"]);
    std::fs::write(root.join("b.md"), "later edit\n").unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("7 files · 3 staged");
    ui.click_icon("List");
    ui.click_icon("Filter");
    ui.click("Filter paths");
    ui.frame(vec![Event::Text(".txt".into())]);
    ui.wait("Commit includes 3 staged · 1 hidden");
    ui.click("Summary");
    ui.frame(vec![Event::Text("Keep the staged version".into())]);
    pick(&mut ui, "a.txt", Modifiers::CTRL);
    pick(&mut ui, "c.txt", Modifiers::SHIFT);
    ui.click("Unstage selected (2)");
    ui.wait_for_operation("Unstage selected (2)");
    ui.wait("Staged   0 of 1 visible");
    ui.wait("Commit includes 1 staged · 1 hidden");
    ui.click("Review all");
    ui.wait("Staged   1");
    ui.wait("Keep the staged version");
    assert_eq!(output(&ui, &["diff", "--cached", "--name-only"]), "b.md");
    assert_eq!(output(&ui, &["show", ":b.md"]), "b.md");
    assert_eq!(
        std::fs::read_to_string(root.join("b.md")).unwrap(),
        "later edit\n"
    );
}

#[test]
fn list_range_uses_only_filtered_rows_and_context_click_outside_targets_one() {
    let mut ui = BranchUi::new();
    ui.size.y = 1100.;
    let root = ui._dir.path().to_owned();
    for name in ["a.txt", "b.md", "c.txt", "d.md", "e.txt", "f.md", "g.txt"] {
        std::fs::write(root.join(name), name).unwrap();
    }
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.click("7 files · 0 staged");
    ui.click_icon("List");
    ui.click_icon("Filter");
    ui.click("Filter paths");
    ui.frame(vec![Event::Text(".txt".into())]);
    ui.wait("Unstaged   4 of 7 visible");
    pick(&mut ui, "a.txt", Modifiers::CTRL);
    pick(&mut ui, "e.txt", Modifiers::SHIFT);
    ui.wait("Stage selected (3)");
    let pos = ui.wait("g.txt");
    ui.context(pos);
    ui.click("Stage selected (1)");
    ui.wait_for_operation("Stage selected (1)");
    assert_eq!(output(&ui, &["diff", "--cached", "--name-only"]), "g.txt");
    pick(&mut ui, "a.txt", Modifiers::CTRL);
    pick(&mut ui, "e.txt", Modifiers::SHIFT);
    ui.click("Stage selected (3)");
    ui.wait_for_operation("Stage selected (3)");
    assert_eq!(
        output(&ui, &["diff", "--cached", "--name-only"]),
        "a.txt\nc.txt\ne.txt\ng.txt"
    );
}
