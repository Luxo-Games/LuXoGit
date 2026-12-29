use super::*;

fn press(ui: &mut BranchUi, text: &str) {
    ui.wait(text);
    ui.frame(vec![]);
    ui.frame(vec![]);
    ui.click(text);
}

fn enter(ui: &mut BranchUi, label: &str, value: &str) {
    ui.wait(label);
    ui.frame(vec![]);
    let at = ui.wait(label);
    ui.click_at(at + vec2(12., 24.));
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text(value.into())]);
}

#[test]
fn terminal_inline_prompt_keeps_focus_and_recalls_edits_by_session() {
    let mut ui = BranchUi::new();
    let open = |ui: &mut BranchUi| {
        ui.click_icon("More");
        press(ui, "Terminal");
        ui.wait(">");
        let id = Id::new("terminal command").with(&ui.app.tabs[ui.app.active].repo.root);
        assert!(
            ui.ctx.memory(|m| m.has_focus(id)),
            "Expected {id:?}, found {:?}",
            ui.ctx.memory(|m| m.focused())
        );
        id
    };
    let id = open(&mut ui);
    ui.frame(vec![Event::Text("git statux".into())]);
    ui.key(Key::Backspace, Modifiers::NONE);
    ui.frame(vec![Event::Text("s".into())]);
    let input = ui.wait("git status");
    let prompt = ui.wait(">");
    assert!(input.x > prompt.x && (input.y - prompt.y).abs() < 2.);
    for next in ["git branch", "partial"] {
        ui.key(Key::Enter, Modifiers::NONE);
        assert!(ui.ctx.memory(|m| m.has_focus(id)));
        ui.frame(vec![Event::Text(next.into())]);
        ui.wait(next);
    }
    for (key, line) in [
        (Key::ArrowUp, "git branch"),
        (Key::ArrowUp, "git status"),
        (Key::ArrowDown, "git branch"),
        (Key::ArrowDown, "partial"),
        (Key::ArrowUp, "git branch"),
    ] {
        ui.key(key, Modifiers::NONE);
        ui.wait(line);
    }
    ui.frame(vec![Event::Text(" --show-current".into())]);
    ui.wait("git branch --show-current");
    ui.key(Key::Enter, Modifiers::NONE);
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        ui.frame(vec![]);
        if let Some((transcript, _)) = ui
            .labels
            .iter()
            .find(|(text, _)| text.starts_with("> git status") && text.ends_with("main"))
        {
            for command in ["git status", "git branch", "git branch --show-current"] {
                assert_eq!(
                    transcript
                        .lines()
                        .filter(|line| *line == format!("> {command}"))
                        .count(),
                    1
                );
            }
            break;
        }
        assert!(Instant::now() < deadline, "{:?}", ui.labels);
    }
    ui.click("Hide");
    open(&mut ui);
    ui.key(Key::ArrowUp, Modifiers::NONE);
    ui.wait("git branch --show-current");

    let other = tempfile::tempdir().unwrap();
    fixture(other.path());
    ui.app
        .tabs
        .push(Session::open(other.path().into()).unwrap());
    ui.app.active = 1;
    ui.frame(vec![]);
    let other_id = open(&mut ui);
    assert_ne!(other_id, id);
    ui.key(Key::ArrowUp, Modifiers::NONE);
    ui.frame(vec![Event::Text("other".into())]);
    ui.wait("other");
    ui.app.active = 0;
    ui.wait("git branch --show-current");
    ui.click("End session");
    open(&mut ui);
    ui.key(Key::ArrowUp, Modifiers::NONE);
    ui.frame(vec![Event::Text("fresh".into())]);
    ui.wait("fresh");
}

#[test]
fn terminal_keeps_dragged_height_across_repaints_and_reopening() {
    let mut ui = BranchUi::new();
    let id = Id::new("terminal").with(&ui.app.tabs[0].repo.root);
    let panel = |ui: &BranchUi| {
        containers::panel::PanelState::load(&ui.ctx, id)
            .unwrap()
            .rect
    };
    ui.click_icon("More");
    press(&mut ui, "Terminal");
    ui.wait("Hide");
    for height in [310., 108.] {
        let rect = panel(&ui);
        let target = rect.center_bottom() - vec2(0., height);
        ui.pointer(rect.center_top(), true);
        ui.frame(vec![Event::PointerMoved(target)]);
        ui.pointer(target, false);
        for _ in 0..10 {
            ui.frame(vec![]);
        }
        assert_eq!(panel(&ui).height(), height);
        ui.click("Hide");
        ui.click_icon("More");
        press(&mut ui, "Terminal");
        ui.wait("Hide");
        assert_eq!(panel(&ui).height(), height);
    }
}

#[test]
fn repository_tools_preview_cancel_confirm_and_inspect() {
    let mut ui = BranchUi::new();
    ui.click_icon("More");
    press(&mut ui, "Repository tools…");
    ui.wait("Review remote");
    ui.frame(vec![]);
    let tags_button = ui
        .labels
        .iter()
        .find(|(s, p)| s == "Tags" && p.x > 200.)
        .unwrap()
        .1;
    ui.click_at(tags_button);
    enter(&mut ui, "Tag name", "demo-tag");
    press(&mut ui, "Review tag");
    press(&mut ui, "Back");
    let tags = || git(ui._dir.path()).arg("tag").output().unwrap().stdout;
    assert!(tags().is_empty());
    press(&mut ui, "Review tag");
    press(&mut ui, "Create tag");
    ui.wait_for_operation();
    ui.wait("Completed. The repository has been refreshed.");
    assert!(
        ui.app.tabs[0]
            .repo
            .refs
            .iter()
            .any(|r| r.name == "refs/tags/demo-tag")
    );
    press(&mut ui, "Advanced");
    press(&mut ui, "Interactive rebase");
    ui.wait("Load commits");
    press(&mut ui, "Integrations");
    press(&mut ui, "Branch protection");
    ui.wait("Read protection rules");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.tools.busy());
}

#[test]
fn remembers_worktree_flow_settings_and_distinct_external_tools() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("settings.json");
    let diff = dir.path().join("example-diff");
    let merge = dir.path().join("example-merge");
    ui.click_icon("More");
    press(&mut ui, "Repository tools…");
    press(&mut ui, "Advanced");
    press(&mut ui, "Git Flow");
    enter(&mut ui, "Development branch", "next");
    press(&mut ui, "Remember these branches and prefix");
    press(&mut ui, "Integrations");
    press(&mut ui, "Diff and merge tools");
    let label = "Trusted executable that waits until closed";
    enter(&mut ui, label, diff.to_str().unwrap());
    press(&mut ui, "Remember tool");
    press(&mut ui, "Resolve conflict");
    enter(&mut ui, label, merge.to_str().unwrap());
    press(&mut ui, "Remember tool");
    ui.app.settings.view.save(&profile).unwrap();
    let saved = crate::profile::Profile::load(&profile).unwrap();
    assert_eq!(saved.diff_tool.as_deref(), diff.to_str());
    assert_eq!(saved.merge_tool.as_deref(), merge.to_str());
    assert_eq!(saved.flow.len(), 1);
    assert!(saved.flow.contains_key(&ui.app.tabs[0].repo.root));
    ui.app.settings.view = saved;
    press(&mut ui, "Advanced");
    press(&mut ui, "Git Flow");
    ui.wait("next");
}

#[test]
fn new_folder_keeps_existing_files_and_opens_a_tab() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("draft.txt"), "draft").unwrap();
    ui.click_icon("Plus");
    press(&mut ui, "Create repository…");
    enter(&mut ui, "Folder", dir.path().to_str().unwrap());
    enter(&mut ui, "Initial branch", "trunk");
    press(&mut ui, "Create and open");
    ui.wait_for_branch("trunk");
    assert_eq!(ui.app.tabs.len(), 2);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("draft.txt")).unwrap(),
        "draft"
    );
    assert_eq!(
        git(dir.path())
            .args(["status", "--short"])
            .output()
            .unwrap()
            .stdout,
        b"?? draft.txt\n"
    );
}

#[test]
fn automatic_fetch_can_be_enabled_and_paused_per_worktree() {
    let mut ui = BranchUi::new();
    let path = ui.app.tabs[0].repo.root.clone();
    let server = tempfile::tempdir().unwrap();
    assert!(
        git(server.path())
            .args(["init", "--bare", "-q"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        git(&path)
            .args(["remote", "add", "origin"])
            .arg(server.path())
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(path.clone()).unwrap();
    let start = Instant::now();
    while ui.app.tabs[0].sync.routes().is_none() {
        assert!(start.elapsed() < Duration::from_secs(8));
        ui.frame(vec![]);
    }
    ui.click_icon("More");
    press(&mut ui, "Repository tools…");
    press(&mut ui, "Automatic fetch");
    press(&mut ui, "Enable automatic fetch");
    assert!(ui.app.settings.view.fetch_schedules.contains_key(&path));
    ui.key(Key::Escape, Modifiers::NONE);
    let old = ui.app.tabs[0].repo.head.clone();
    assert!(
        git(&path)
            .arg("push")
            .arg(server.path())
            .arg("feature/share:main")
            .status()
            .unwrap()
            .success()
    );
    ui.app.tools.fetch_now(path.clone());
    ui.frame(vec![]);
    ui.frame(vec![]);
    ui.wait_for_operation();
    assert!(
        ui.app.tabs[0]
            .repo
            .refs
            .iter()
            .any(|r| r.name == "refs/remotes/origin/main")
    );
    assert_eq!(ui.app.tabs[0].repo.head, old);
    assert_eq!(
        std::fs::read_to_string(path.join("toolbar.toml")).unwrap(),
        "Print\n"
    );
    ui.click_icon("More");
    press(&mut ui, "Repository tools…");
    press(&mut ui, "Automatic fetch");
    press(&mut ui, "Pause");
    assert!(!ui.app.settings.view.fetch_schedules.contains_key(&path));
    ui.key(Key::Escape, Modifiers::NONE);
    ui.app.tools.fetch_now(path);
    ui.frame(vec![]);
    ui.frame(vec![]);
    assert!(ui.app.operation.is_none());
}

#[test]
fn browse_open_requests_pages_and_keeps_comments_with_their_request_and_account() {
    let mut ui = BranchUi::new();
    ui.size = vec2(1280., 1120.);
    let root = ui.app.tabs[0].repo.root.clone();
    let endpoint = "https://git.example/studio/Folio.git";
    assert!(
        git(&root)
            .args(["remote", "add", "origin", endpoint])
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.app.settings.view.accounts = serde_json::from_value(serde_json::json!({
        "hosts": {"https://git.example": ["sam", "alex"]},
        "connected": {"https://git.example@sam": 7, "https://git.example@alex": 8},
        "checkouts": {}, "projects": {}
    }))
    .unwrap();
    ui.app.settings.view.accounts.assign(&root, endpoint, "sam");
    let open = |ui: &mut BranchUi| {
        ui.click_icon("More");
        press(ui, "Repository tools…");
        press(ui, "Integrations");
        press(ui, "Pull / merge requests");
        press(ui, "Inspect and review");
        ui.wait("Browse open requests");
    };
    open(&mut ui);
    press(&mut ui, "Browse open requests");
    ui.wait("Page 1");
    press(&mut ui, "Next");
    press(&mut ui, "#21   Change 21\ndev   ·   work → main");
    ui.wait("+diff for sam #21");
    press(&mut ui, "Browse open requests");
    press(&mut ui, "Previous");
    press(&mut ui, "#1   Change 1\ndev   ·   work → main");
    ui.wait("+diff for sam #1");
    enter(&mut ui, "Review comment", "For one");
    ui.wait("For one");

    enter(&mut ui, "Request number", "42");
    press(&mut ui, "Load request and diff");
    ui.wait("+diff for sam #42");
    assert!(!ui.labels.iter().any(|(s, _)| s == "For one"));
    enter(&mut ui, "Review comment", "For forty-two");
    press(&mut ui, "Browse open requests");
    press(&mut ui, "#1   Change 1\ndev   ·   work → main");
    ui.wait("+diff for sam #1");
    ui.wait("For one");
    enter(&mut ui, "Request number", "42");
    ui.wait("For forty-two");

    ui.app
        .settings
        .view
        .accounts
        .assign(&root, endpoint, "alex");
    ui.wait("alex");
    enter(&mut ui, "Request number", "42");
    press(&mut ui, "Load request and diff");
    ui.wait("+diff for alex #42");
    assert!(!ui.labels.iter().any(|(s, _)| s == "For forty-two"));
    ui.app.settings.view.accounts.assign(&root, endpoint, "sam");
    ui.wait("sam");
    enter(&mut ui, "Request number", "42");
    ui.wait("For forty-two");
    assert!(ui.app.operation.is_none());

    press(&mut ui, "Close");
    open(&mut ui);
    enter(&mut ui, "Request number", "42");
    ui.wait("Review comment");
    assert!(!ui.labels.iter().any(|(s, _)| s == "For forty-two"));
}
