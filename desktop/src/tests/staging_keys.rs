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
