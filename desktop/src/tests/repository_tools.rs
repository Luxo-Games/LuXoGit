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

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn terminal_cancel_preserves_both_jobs_and_end_session_only_stops_the_selected_one() {
    use rustix::process::{Pid, test_kill_process};

    fn wait_until(mut ready: impl FnMut() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn start_job(ui: &mut BranchUi) -> Pid {
        let tab = &ui.app.tabs[ui.app.active];
        let pid_file = tab.repo.root.join(".git/job-pid");
        ui.app.tools.toggle_terminal(tab);
        ui.wait(">");
        ui.frame(vec![Event::Text(
            "sh -c 'echo $$ > .git/job-pid; exec sleep 120'".into(),
        )]);
        ui.key(Key::Enter, Modifiers::NONE);
        let pid = || {
            let value = std::fs::read_to_string(&pid_file).ok()?;
            Pid::from_raw(value.trim().parse().ok()?)
        };
        wait_until(|| pid().is_some());
        pid().unwrap()
    }

    let interrupt = |ui: &mut BranchUi| {
        if cfg!(target_os = "macos") {
            ui.key(Key::C, Modifiers::CTRL);
        } else {
            ui.frame(vec![Event::Copy]);
        }
    };
    let other = tempfile::tempdir().unwrap();
    fixture(other.path());
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    ui.app
        .tabs
        .push(Session::open(other.path().into()).unwrap());
    let first = start_job(&mut ui);
    let unsent = "echo replayed > .git/replayed";
    ui.frame(vec![Event::Text(unsent.into())]);
    ui.click("Hide");
    interrupt(&mut ui);
    ui.app.active = 1;
    let second = start_job(&mut ui);
    ui.app.active = 0;
    ui.frame(vec![]);
    let tab = Id::new("worktree tab").with(&root);
    ui.ctx.memory_mut(|m| m.request_focus(tab));
    ui.key(Key::Delete, Modifiers::NONE);
    ui.wait("End this terminal session?");
    ui.click("Cancel");
    assert!(ui.close_cancelled());
    ui.wait("End terminal sessions?");
    interrupt(&mut ui);
    ui.click("Cancel");
    ui.app.tools.review_terminal(&root);
    ui.wait(unsent);
    if cfg!(target_os = "macos") {
        ui.frame(vec![Event::Copy]);
    }
    assert!(test_kill_process(first).is_ok() && test_kill_process(second).is_ok());

    ui.click("End session");
    wait_until(|| test_kill_process(first) == Err(rustix::io::Errno::SRCH));
    assert!(test_kill_process(second).is_ok());
    ui.app.tools.toggle_terminal(&ui.app.tabs[0]);
    ui.wait(">");
    ui.key(Key::ArrowUp, Modifiers::NONE);
    assert!(!ui.labels.iter().any(|(line, _)| line.contains(unsent)));
    ui.frame(vec![Event::Text("echo fresh > .git/fresh".into())]);
    ui.key(Key::Enter, Modifiers::NONE);
    wait_until(|| root.join(".git/fresh").is_file());
    assert!(!root.join(".git/replayed").exists());
    ui.app.active = 1;
    ui.app.tools.review_terminal(&ui.app.tabs[1].repo.root);
    ui.wait(">");
    interrupt(&mut ui);
    wait_until(|| test_kill_process(second) == Err(rustix::io::Errno::SRCH));
}

#[test]
fn force_push_pages_keep_the_total_visible_and_back_never_publishes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fixture(root);
    let run = |args: &[&str]| {
        let out = git(root).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        out.stdout
    };
    let original = run(&["rev-parse", "main"]);
    run(&["switch", "-c", "replacement", "main~65"]);
    run(&["remote", "add", "origin", root.to_str().unwrap()]);
    let mut ui = BranchUi::new();
    ui.app.tabs[0] = Session::open(root.to_owned()).unwrap();
    ui.click_icon("More");
    press(&mut ui, "Repository tools…");
    press(&mut ui, "Advanced");
    // The form can open before the remote lookup selects the fixture's origin.
    ui.wait("origin");
    enter(
        &mut ui,
        "Server branch to replace with the current local tip",
        "main",
    );
    press(&mut ui, "Review displaced commits");
    ui.wait("Page 1 of 2");
    ui.wait("Confirming displaces all 65 commits.");
    press(&mut ui, "Next page");
    ui.wait("Page 2 of 2");
    ui.wait("Confirming displaces all 65 commits.");
    press(&mut ui, "Previous page");
    ui.wait("Page 1 of 2");
    press(&mut ui, "Back");
    ui.wait("Review displaced commits");
    assert_eq!(run(&["rev-parse", "main"]), original);
}

#[test]
fn empty_cherry_pick_requires_a_separate_skip_review_after_reopen() {
    use luxogit_core::tools::{Action, Sequence};
    let mut ui = BranchUi::new();
    ui.size = vec2(1500., 960.);
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| {
        let out = git(&root).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
    };
    run(&["config", "user.name", "Folio Tester"]);
    run(&["config", "user.email", "test@example.org"]);
    run(&["config", "commit.gpgSign", "false"]);
    let already = run(&["rev-parse", "HEAD"]);
    run(&["switch", "-c", "extra"]);
    std::fs::write(root.join("extra.txt"), "extra\n").unwrap();
    run(&["add", "extra.txt"]);
    run(&["commit", "-m", "extra"]);
    run(&["switch", "main"]);
    let repo = Repository::open(&root).unwrap();
    let pause = Action::Sequence(Sequence::CherryPick(vec![already.clone(), "extra".into()]))
        .review(&repo)
        .unwrap()
        .apply(&repo)
        .unwrap();
    assert!(pause.contains("Skip empty pick"), "{pause}");
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click_icon("More");
    for label in [
        "Repository tools…",
        "Advanced",
        "Cherry-pick sequence",
        "Skip empty pick",
        "Review skip",
    ] {
        press(&mut ui, label);
    }
    ui.wait_with_timeout("Review before continuing", Duration::from_secs(60));
    assert_eq!(run(&["rev-parse", "CHERRY_PICK_HEAD"]), already);
    assert!(!root.join("extra.txt").exists());
    press(&mut ui, "Skip empty pick");
    ui.wait_for_operation_with_timeout("Skip empty pick", Duration::from_secs(90));
    assert_eq!(run(&["rev-parse", "HEAD~"]), already);
    assert!(root.join("extra.txt").exists());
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
    ui.wait_for_operation("Create tag");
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
    ui.wait_for_operation("Automatic fetch");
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
fn published_request_follows_push_destination_and_requires_confirmation() {
    let mut ui = BranchUi::new();
    ui.size = vec2(1280., 1120.);
    let root = ui.app.tabs[0].repo.root.clone();
    let endpoint = "https://git.example/studio/Folio.git";
    assert!(
        git(&root)
            .args(["remote", "add", "studio", endpoint])
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    let accounts = &mut ui.app.settings.view.accounts;
    *accounts = serde_json::from_value(serde_json::json!({
        "hosts": {"https://git.example": ["sam", "alex"]},
        "connected": {"https://git.example@sam": 7, "https://git.example@alex": 8},
        "checkouts": {}, "projects": {}
    }))
    .unwrap();
    accounts.assign(&root, endpoint, "sam");
    let tab = &mut ui.app.tabs[0];
    let source = tab
        .repo
        .refs
        .iter()
        .find(|r| r.short() == "feature/share")
        .unwrap();
    let routes = luxogit_core::sync::Routes::read(&tab.repo).unwrap();
    let route = routes
        .branch_destination(
            &tab.repo,
            source,
            "studio",
            "published/topic",
            Some("sam".into()),
        )
        .unwrap();
    assert!(route.request_access().is_none());
    let route = route.with_connection(accounts.connection(endpoint, Some("sam")).as_ref());
    let branch_push = |receipt| {
        crate::branches::admin::Command::completed_push(source.clone(), route.clone(), receipt)
    };
    for reason in ["Push rejected", "Push unconfirmed"] {
        let mut failed = Session::open(root.clone()).unwrap();
        branch_push(None).apply(&mut failed, Err(std::io::Error::other(reason)));
        assert_eq!(failed.warning.as_deref(), Some(reason));
        assert!(failed.branches.published.is_none() && failed.branches.receipt.is_none());
    }
    branch_push(Some("Pushed".into())).apply(tab, Ok(()));
    assert_eq!(tab.repo.branch.as_deref(), Some("refs/heads/main"));
    press(&mut ui, "Create or view request…");
    let matching = "Inspect matching request #16   ·   published/topic → trunk\nChanges";
    ui.wait(matching);
    // Reselecting the current page or section must retain the push receipt.
    for label in ["Pull / merge requests", "Integrations"] {
        press(&mut ui, label);
        ui.wait("@sam   ·   studio / published/topic");
    }
    press(&mut ui, matching);
    ui.wait("+diff for sam #16");
    press(&mut ui, "Open new request");
    enter(&mut ui, "Target branch", "release");
    ui.wait("No open request for this source and target.");
    enter(&mut ui, "Title", "Publish topic");
    press(&mut ui, "Review request");
    ui.wait("Review before continuing");
    ui.wait("https://git.example/studio/Folio.git   sam\nOpen request   published/topic → release\nPublish topic\nBoth branches must already exist on this project.");
    press(&mut ui, "Close");
    assert!(ui.app.operation.is_none());
    press(&mut ui, "Dismiss");
    // Simulate the completion of a Commit & Push to a differently named
    // remote branch. A local commit alone is never a successful publication.
    let tab = &mut ui.app.tabs[0];
    let route = routes
        .destination(&tab.repo, "studio", "published/topic", Some("sam".into()))
        .unwrap()
        .with_connection(
            ui.app
                .settings
                .view
                .accounts
                .connection(endpoint, Some("sam"))
                .as_ref(),
        );
    let commit = |tab: &Session, receipt| crate::changes::Write::Commit {
        snapshot: std::sync::Arc::new(tab.repo.working_changes().unwrap()),
        summary: "Publish".into(),
        description: String::new(),
        context: String::new(),
        route: Some(Box::new(route.clone())),
        created: tab.repo.head.clone(),
        receipt,
    };
    commit(tab, Some("Pushed".into())).apply(tab, Ok(()));
    press(&mut ui, "Create or view request…");
    ui.wait("Target branch");
    enter(&mut ui, "Target branch", "old-target");
    ui.app
        .settings
        .view
        .accounts
        .assign(&root, endpoint, "alex");
    ui.frame(vec![]);
    assert!(!ui.app.tools.busy());
    assert!(ui.app.operation.is_none());
    ui.app.settings.view.accounts.assign(&root, endpoint, "sam");
    ui.wait("The project or account changed. Open requests again.");
    press(&mut ui, "Create or view request…");
    ui.wait("Inspect matching request #16   ·   published/topic → trunk\nChanges");
    assert!(!ui.labels.iter().any(|(s, _)| s == "old-target"));
    // Replace the selected remote while its form is open. Returning to the
    // same worktree and endpoint must not resurrect the previous lookup.
    for url in ["https://git.example/studio/Other.git", endpoint] {
        assert!(
            git(&root)
                .args(["remote", "set-url", "studio", url])
                .status()
                .unwrap()
                .success()
        );
        ui.app.tabs[0] = Session::open(root.clone()).unwrap();
        let start = Instant::now();
        while ui.app.tabs[0].sync.loading_routes() {
            ui.frame(vec![]);
            assert!(start.elapsed() < Duration::from_secs(10));
        }
        ui.frame(vec![]);
        assert!(!ui.app.tools.busy());
    }
    let mut tab = Session::open(root).unwrap();
    commit(&tab, None).apply(&mut tab, Err(std::io::Error::other("Push unconfirmed")));
    assert!(tab.branches.published.is_none());
}

#[test]
fn browse_open_requests_pages_and_keeps_comments_with_their_request_and_account() {
    let mut ui = BranchUi::new();
    // Reopening the list moves the focused editor below a nested scroll
    // area. Finish that scroll before pressing the first request again.
    ui.ctx
        .style_mut(|style| style.scroll_animation = style::ScrollAnimation::none());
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
        // The asynchronous remote picker replaces a one-line note and
        // moves the mode buttons. Wait for the intended route before aiming.
        ui.wait(endpoint);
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
