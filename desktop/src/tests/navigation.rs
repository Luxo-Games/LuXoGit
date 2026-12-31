use super::*;

#[test]
fn mac_open_cancellation_and_failed_open_keep_the_current_worktree_and_draft() {
    let mut ui = BranchUi::new();
    ui.ctx.set_os(os::OperatingSystem::Mac);
    let command = Modifiers::MAC_CMD | Modifiers::COMMAND;
    for key in [Key::O, Key::F, Key::S, Key::Enter] {
        let label = key_hint(&ui.ctx, Modifiers::COMMAND, key);
        assert!(label.contains('⌘') || label.contains("Cmd"), "{label}");
    }
    let original = ui.app.tabs[0].repo.root.clone();
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Draft".into())]);
    let focus = ui.ctx.memory(|m| m.focused()).unwrap();

    let open = |ui: &mut BranchUi, path: Option<PathBuf>| {
        let picker = Id::new("folder picker");
        ui.ctx.data_mut(|d| d.insert_temp(picker, path));
        ui.key(Key::O, command);
        assert!(
            ui.ctx
                .data(|d| d.get_temp::<Option<PathBuf>>(picker))
                .is_none()
        );
        let started = Instant::now();
        while ui.app.opening.is_some() {
            assert!(started.elapsed() < Duration::from_secs(15));
            ui.frame(vec![]);
            std::thread::sleep(Duration::from_millis(8));
        }
    };

    open(&mut ui, None);
    assert!(ui.ctx.memory(|m| m.has_focus(focus)));
    ui.frame(vec![Event::Text(" preserved".into())]);
    ui.wait("Draft preserved");
    let dir = tempfile::tempdir().unwrap();
    let linked = dir.path().join("Café linked worktree");
    open(&mut ui, Some(linked.clone()));
    assert!(ui.app.error.is_some());
    assert_eq!(ui.app.tabs.len(), 1);
    assert_eq!(ui.app.tabs[0].repo.root, original);
    assert!(ui.app.tabs[0].changes.has_commit_draft());

    super::staging_keys::output(
        &ui,
        &[
            "worktree",
            "add",
            "--detach",
            linked.to_str().unwrap(),
            "HEAD",
        ],
    );
    open(&mut ui, Some(linked.clone()));
    assert!(ui.app.error.is_none());
    assert_eq!(ui.app.active, 1);
    assert_eq!(
        ui.app.tabs[1].repo.root.canonicalize().unwrap(),
        linked.canonicalize().unwrap()
    );
    assert!(ui.app.tabs[0].changes.has_commit_draft());
    ui.key(Key::F, command);
    ui.wait("Find in history");
}

fn find_in_graph(ui: &mut BranchUi) {
    ui.app.tabs[ui.app.active].workspace.focus_graph = true;
    ui.frame(vec![]);
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in history");
}

#[test]
fn find_navigates_to_the_displayed_stash_base_until_refresh() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| {
        let out = git(&root).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    run(&["switch", "-q", "--detach", "HEAD"]);
    std::fs::write(root.join("toolbar.toml"), "stash base content\n").unwrap();
    run(&["commit", "-qam", "Unique detached revision"]);
    let id = run(&["rev-parse", "HEAD"]);
    std::fs::write(root.join("toolbar.toml"), "later edit\n").unwrap();
    run(&["stash", "push", "-qm", "held changes"]);
    run(&["switch", "-q", "main"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.wait("Unique detached revision");
    run(&["stash", "drop"]);
    find_in_graph(&mut ui);
    ui.wait(&id[..8]);
    ui.frame(vec![Event::Text(id.clone())]);
    ui.wait("1 match");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("+stash base content");
    ui.app.tabs[0] = Session::open(root).unwrap();
    find_in_graph(&mut ui);
    ui.frame(vec![Event::Text(id)]);
    ui.wait("No matching commits");
}

#[test]
fn history_search_keeps_unicode_subjects_and_full_ids_in_result_tooltips() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let subject = "Überprüfung   差分";
    assert!(
        git(&root)
            .args(["commit", "--allow-empty", "-qm", subject])
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.wait(subject);
    let commit = ui.app.tabs[0].entries[0].commit.clone();
    let short = &commit.id[..8];
    find_in_graph(&mut ui);
    ui.frame(vec![Event::Text(short.into())]);
    ui.wait("1 match");
    ui.frame(vec![]);
    let result = |label: &str| ui.labels.iter().rev().find(|(s, _)| s == label).unwrap().1;
    let row = result(subject);
    assert!((result(short).y - row.y).abs() < 2.);
    ui.frame(vec![Event::PointerMoved(row)]);
    ui.wait(&format!("{subject}\n{}\n{}", commit.author, commit.id));
    ui.click_at(row);
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, commit.id);
    assert!(tab.showing_details());
}

#[test]
fn history_search_resumes_filtered_selection_scroll_and_back_after_new_commits() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let commit = |i| {
        std::fs::write(root.join("work.txt"), format!("content {i:02}\n")).unwrap();
        assert!(
            git(&root)
                .args(["add", "work.txt"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            git(&root)
                .args(["commit", "-qm", &format!("Patch {i:02}")])
                .status()
                .unwrap()
                .success()
        );
    };
    for i in 1..=25 {
        commit(i);
    }
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in history");
    ui.frame(vec![Event::Text("Patch".into())]);
    ui.click("Filters");
    ui.click("File or folder from repository root");
    ui.frame(vec![Event::Text("work.txt".into())]);
    ui.wait("25 matches");
    for _ in 0..16 {
        ui.key(Key::ArrowDown, Modifiers::NONE);
    }
    for _ in 0..12 {
        ui.frame(vec![]);
    }
    // The modal recenters while the refreshed page arrives. Measure the row
    // relative to the list rather than the top of the desktop.
    let result_y = |ui: &BranchUi| {
        let id = &ui.app.tabs[0].entries[16].commit.id[..8];
        let origin = ui.labels.iter().find(|(s, _)| s == "25 matches").unwrap().1;
        ui.labels
            .iter()
            .rev()
            .find(|(s, _)| s == id)
            .expect("The selected result is outside the viewport")
            .1
            .y
            - origin.y
    };
    let y = result_y(&ui);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("+content 09");
    find_in_graph(&mut ui);
    ui.wait("25 matches");
    ui.wait("Patch");
    ui.wait("work.txt");
    let restored = result_y(&ui);
    assert!((restored - y).abs() < 3., "expected {y}, got {restored}");
    ui.key(Key::ArrowDown, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("+content 08");
    ui.key(Key::ArrowLeft, Modifiers::ALT);
    ui.wait("+content 09");
    commit(26);
    ui.key(Key::F5, Modifiers::NONE);
    let start = Instant::now();
    while ui.app.opening.is_some() {
        assert!(start.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    assert_eq!(ui.app.tabs[0].entries[0].commit.subject, "Patch 26");
    find_in_graph(&mut ui);
    ui.wait("26 matches");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("+content 08");
    find_in_graph(&mut ui);
    ui.wait("26 matches");
    ui.click("Clear search");
    ui.wait("Subject, branch, author or ID");
    ui.wait("Filters");
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| s == "26 matches" || s == "Filters applied")
    );
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("+content 26");
}

#[test]
fn history_search_is_per_worktree_and_a_missing_result_cannot_open_another_row() {
    let mut ui = BranchUi::new();
    for i in 0..8 {
        assert!(
            git(ui._dir.path())
                .args(["branch", &format!("local-{i}")])
                .status()
                .unwrap()
                .success()
        );
    }
    ui.app.tabs[0] = Session::open(ui._dir.path().to_owned()).unwrap();
    let second = tempfile::tempdir().unwrap();
    fixture(second.path());
    ui.app
        .tabs
        .push(Session::open(second.path().to_owned()).unwrap());
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in history");
    ui.frame(vec![Event::Text("lio Test".into())]);
    ui.wait("3 matches");
    let pos = ui
        .labels
        .iter()
        .rev()
        .find(|(s, _)| s == "Share")
        .unwrap()
        .1;
    ui.click_at(pos);
    ui.wait("+Share");
    ui.app.active = 1;
    ui.frame(vec![]);
    ui.click_icon("Find");
    ui.wait("Subject, branch, author or ID");
    ui.frame(vec![Event::Text("Revision 259".into())]);
    ui.wait("1 match");
    ui.click("Done");
    ui.app.active = 0;
    ui.frame(vec![]);
    ui.click_icon("Branches");
    ui.wait("Filter branches…");
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| s == "lio Test" || s == "Revision 259")
    );
    ui.key(Key::Escape, Modifiers::NONE);
    ui.click("All branches");
    ui.wait("Filter local branches");
    ui.wait("✓  All branches");
    assert!(!ui.labels.iter().any(|(s, _)| s == "lio Test"));
    ui.frame(vec![Event::Text("main".into())]);
    ui.frame(vec![]);
    let main = ui.labels.iter().rev().find(|(s, _)| s == "main").unwrap().1;
    ui.click_at(main);
    wait_for_page(&mut ui.app.tabs[0], &ui.ctx);
    assert_eq!(
        ui.app.tabs[0].find.scope.as_deref(),
        Some("refs/heads/main")
    );
    find_in_graph(&mut ui);
    ui.wait("lio Test");
    let missing = "The previous result is no longer in these matches.";
    ui.wait(missing);
    let selected = ui.app.tabs[0].selected;
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait(missing);
    assert_eq!(ui.app.tabs[0].selected, selected);
    ui.key(Key::ArrowDown, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("+Print");
    ui.app.active = 1;
    ui.frame(vec![]);
    ui.click_icon("Find");
    ui.wait("Revision 259");
    ui.wait("1 match");
}

#[test]
fn cancel_after_preview_checkout_can_return_through_normal_checkout() {
    let mut ui = BranchUi::forward(false);
    let original = ui.app.tabs[0].repo.head.clone();
    ui.click("Checkout main");
    ui.wait_for_operation("Checkout main");
    ui.wait("Fast-forward main");
    ui.click("Cancel");
    ui.wait("Checked out main");
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
    ui.click("Return to feature/share");
    ui.wait_for_operation("Return to feature/share");
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/feature/share")
    );
    assert_eq!(ui.app.tabs[0].repo.head, original);
}

#[test]
fn successful_fast_forward_links_both_actual_revisions() {
    let mut ui = BranchUi::forward(true);
    let before = ui.commit_id("Start");
    let after = ui.commit_id("Share");
    ui.click("Fast-forward main");
    ui.wait_for_operation("Fast-forward main");
    ui.click("Compare changes");
    ui.wait(&format!(
        "Compare Commit {} → Commit {}",
        &before[..8],
        &after[..8]
    ));
    ui.key(Key::Escape, Modifiers::NONE);
    ui.click("Inspect commit");
    let tab = &ui.app.tabs[0];
    assert!(tab.showing_details());
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, after);
    assert_eq!(tab.repo.head.as_ref(), Some(&after));
}

#[test]
fn missing_selection_keeps_id_and_explicit_recovery() {
    let mut ui = BranchUi::new();
    let missing = ui.commit_id("Share");
    let index = (0..ui.app.tabs[0].entries.len())
        .find(|&i| ui.app.tabs[0].entries[i].commit.id == missing)
        .unwrap();
    ui.app.tabs[0].select(&ui.ctx, index, true);
    assert!(
        git(ui._dir.path())
            .args(["branch", "-D", "feature/share"])
            .output()
            .unwrap()
            .status
            .success()
    );
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait(&format!("{} is no longer in this history.", &missing[..8]));
    assert!(ui.app.tabs[0].selected.is_none());
    ui.click("Copy ID");
    assert_eq!(ui.copied.take(), Some(missing));
    ui.click("Go to HEAD");
    let tab = &ui.app.tabs[0];
    assert!(tab.missing.is_none());
    assert_eq!(
        Some(&tab.entries[tab.selected.unwrap()].commit.id),
        tab.repo.head.as_ref()
    );
}

#[test]
fn back_restores_the_scrolled_graph_anchor() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    ui.app.tabs[0] = Session::open(dir.path().into()).unwrap();
    let start = Instant::now();
    while ui.app.tabs[0].changes.counts().is_none() {
        assert!(start.elapsed() < Duration::from_secs(10));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    let tab = &mut ui.app.tabs[0];
    tab.select(&ui.ctx, 70, true);
    tab.top = 60.25;
    ui.frame(vec![]);
    let tab = &mut ui.app.tabs[0];
    let top = tab.top;
    tab.follow(&ui.ctx, tab.entries[0].commit.id.clone());
    ui.wait("← Back");
    assert_eq!(ui.app.tabs[0].selected, Some(0));
    ui.click("← Back");
    ui.frame(vec![]);
    assert_eq!(ui.app.tabs[0].selected, Some(70));
    assert!((ui.app.tabs[0].top - top).abs() < 0.05);
}

#[test]
fn blocked_checkout_stash_offer_only_opens_a_review() {
    let mut ui = BranchUi::new();
    let file = ui._dir.path().join("toolbar.toml");
    std::fs::write(&file, "keep this edit").unwrap();
    ui.size = vec2(760., 480.);
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    ui.wait("1 file · 0 staged");
    ui.frame(vec![]);
    let pill = ui.pill("feature/share");
    ui.click_at(pill);
    ui.click_at(pill);
    ui.wait_for_operation("Checkout branch with local edits");
    ui.wait("Could not check out feature/share");
    ui.click("Stash…");
    ui.wait("Stash changes");
    ui.click("Cancel");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "keep this edit");
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
    assert!(ui.app.tabs[0].repo.stashes().unwrap().is_empty());
}

#[test]
fn follow_returns_to_the_previous_selection_without_moving_head() {
    let mut ui = BranchUi::new();
    let tab = &mut ui.app.tabs[0];
    let head = tab.repo.head.clone();
    tab.select(&ui.ctx, 1, true);
    let next = tab.entries[2].commit.id.clone();
    tab.follow(&ui.ctx, next);
    assert_eq!(tab.selected, Some(2));
    ui.wait("← Back");
    ui.key(Key::ArrowLeft, Modifiers::ALT);
    assert_eq!(ui.app.tabs[0].selected, Some(1));
    assert!(ui.app.tabs[0].showing_details());
    assert_eq!(ui.app.tabs[0].repo.head, head);
    assert!(ui.app.tabs[0].find.trail.is_empty());
}
