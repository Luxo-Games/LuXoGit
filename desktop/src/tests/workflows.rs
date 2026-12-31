use super::*;

#[test]
fn commit_drop_offers_a_pick_while_branch_drop_offers_squash() {
    let mut ui = BranchUi::new();
    let before = ui.app.tabs[0].repo.head.clone();
    let target = ui.pill("main");
    let source = ui.wait("Share");
    let id = ui.app.tabs[0]
        .repo
        .refs
        .iter()
        .find(|r| r.short() == "feature/share")
        .unwrap()
        .tip
        .clone();
    ui.drag(source, target);
    ui.wait("Compare commits");
    ui.click(&format!("Cherry-pick {} onto main…", &id[..8]));
    ui.wait("Cherry-pick");
    ui.wait("1 predicted conflict");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.frame(vec![]);
    ui.drag(ui.pill("feature/share"), ui.pill("main"));
    ui.click("Squash merge feature/share into main…");
    ui.wait("Start squash merge");
    assert_eq!(
        Session::open(ui._dir.path().into()).unwrap().repo.head,
        before
    );
    assert!(
        git(ui._dir.path())
            .args(["status", "--porcelain"])
            .output()
            .unwrap()
            .stdout
            .is_empty()
    );
}

#[test]
fn rebase_requires_separate_checkout_and_confirmed_abort() {
    let mut ui = BranchUi::new();
    for (field, value) in [("user.name", "Test"), ("user.email", "test@example.org")] {
        assert!(
            git(ui._dir.path())
                .args(["config", field, value])
                .status()
                .unwrap()
                .success()
        );
    }
    let before = ui.app.tabs[0]
        .repo
        .refs
        .iter()
        .find(|r| r.short() == "feature/share")
        .unwrap()
        .tip
        .clone();
    ui.drag(ui.pill("feature/share"), ui.pill("main"));
    ui.click("Rebase feature/share onto main…");
    ui.click("Checkout feature/share");
    ui.wait_for_operation("Checkout feature/share");
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&before));
    ui.click("Start rebase");
    ui.wait_for_operation("Start rebase");
    ui.wait("Save result");
    ui.click("Back to Changes");
    ui.wait("Resolve");
    ui.click("Abort rebase…");
    ui.click("Keep working");
    assert!(ui.app.tabs[0].repo.branch.is_none());
    ui.click("Abort rebase…");
    ui.click("Restore original branch");
    ui.wait_for_operation("Restore original branch");
    ui.wait("Rebase aborted");
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&before));
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/feature/share")
    );
}

#[test]
fn rebase_empty_stop_reopens_with_confirmed_skip() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    let run = |args: &[&str]| {
        let out = git(&root).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.org"]);
    std::fs::write(root.join("toolbar.toml"), "Share\n").unwrap();
    std::fs::write(root.join("extra"), "Upstream\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "--amend", "-m", "Squashed upstream work"]);
    run(&["switch", "feature/share"]);
    let first = run(&["rev-parse", "HEAD"]);
    std::fs::write(root.join("tail"), "Later\n").unwrap();
    run(&["add", "tail"]);
    run(&["commit", "-m", "Later change"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.wait("Later change");
    ui.frame(vec![]);
    ui.drag(ui.pill("feature/share"), ui.pill("main"));
    ui.click("Rebase feature/share onto main…");
    ui.click("Start rebase");
    ui.wait_for_operation("Start rebase");
    let warning = format!("{} became empty. Review before skipping.", &first[..8]);
    ui.wait(&warning);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.app.tabs[0].changes.open = true;
    ui.wait(&warning);
    ui.wait("Abort rebase…");
    ui.click("Skip commit…");
    ui.click("Keep working");
    assert!(ui.app.tabs[0].repo.branch.is_none());
    // A watcher update must invalidate permission to discard the old snapshot.
    ui.click("Skip commit…");
    ui.wait("Skip this commit");
    std::fs::write(root.join("extra"), "New work\n").unwrap();
    let refresh = |ui: &mut BranchUi| {
        let tab = &mut ui.app.tabs[0];
        let status = crate::changes::Changes::read(&tab.repo, None).unwrap();
        tab.changes.update(&ui.ctx, &tab.repo, status);
        ui.frame(vec![]);
    };
    refresh(&mut ui);
    assert!(
        !ui.labels
            .iter()
            .any(|(label, _)| label == "Skip this commit")
    );
    assert_eq!(
        std::fs::read_to_string(root.join("extra")).unwrap(),
        "New work\n"
    );
    run(&["restore", "extra"]);
    refresh(&mut ui);
    ui.click("Skip commit…");
    ui.click("Skip this commit");
    ui.wait_for_operation("Skip this commit");
    ui.wait("Rebase complete");
    assert_eq!(run(&["branch", "--show-current"]), "feature/share");
    assert_eq!(run(&["rev-parse", "HEAD~1"]), run(&["rev-parse", "main"]));
    assert_eq!(run(&["show", "HEAD:tail"]), "Later");
}

#[test]
fn changes_lead_the_timeline_and_files_drag_in_both_directions() {
    let mut ui = BranchUi::new();
    let path = ui.app.tabs[0].repo.root.clone();
    for args in [
        &["switch", "-qc", "child"][..],
        &["commit", "-qm", "Descendant", "--allow-empty"],
        &["switch", "-q", "main"],
    ] {
        assert!(git(&path).args(args).status().unwrap().success());
    }
    std::fs::write(path.join("toolbar.toml"), "Print\nShare\n").unwrap();
    ui.app.tabs[0] = Session::open(path.clone()).unwrap();
    let label = "1 file · 0 staged";
    let dirty = ui.wait(label);
    ui.frame(vec![]);
    let head = ui.pill("main");
    let child = ui.pill("child");
    assert!(dirty.y < child.y && child.y < head.y);
    assert!(
        (child.y - dirty.y - ui.app.settings.view.row).abs() < 1.0,
        "Newest commit {child:?}, edits {dirty:?}, pitch {}",
        ui.app.settings.view.row
    );
    ui.click(label);
    for (action, status) in [("stage", "Staged   1"), ("unstage", "Unstaged   1")] {
        let from = ui.wait("toolbar.toml");
        let to = ui.wait(&format!("Drop files here to {action}"));
        ui.pointer(from, true);
        ui.frame(vec![Event::PointerMoved(to)]);
        ui.pointer(to, false);
        ui.wait_for_operation(action);
        ui.wait(status);
    }
    ui.click_icon("List");
    let from = ui.wait("toolbar.toml");
    let to = ui.wait("Drop files here to stage");
    ui.pointer(from, true);
    ui.frame(vec![Event::PointerMoved(to)]);
    ui.key(Key::Escape, Modifiers::NONE);
    ui.pointer(to, false);
    assert!(ui.app.operation.is_none());
    ui.wait("Unstaged   1");
    ui.click("Stage all");
    ui.wait_for_operation("Stage all");
    ui.wait("Staged   1");
    ui.click("Unstage all");
    ui.wait_for_operation("Unstage all");
    ui.wait("Unstaged   1");
    for width in [1280.0, 760.0] {
        ui.size.x = width;
        ui.click("toolbar.toml");
        ui.wait("+Share");
        ui.key(Key::Escape, Modifiers::NONE);
        ui.wait(label);
        ui.key(Key::Escape, Modifiers::NONE);
        assert!(!ui.app.tabs[0].changes.open);
        ui.key(Key::Enter, Modifiers::NONE);
        ui.wait("Unstaged   1");
    }
    assert!(
        git(&path)
            .args(["diff", "--cached", "--quiet"])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(
        std::fs::read_to_string(path.join("toolbar.toml")).unwrap(),
        "Print\nShare\n"
    );
}

#[test]
fn folio_combines_print_and_share_then_commits_the_three_reviewed_files() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let run = |args: &[&str]| {
        let out = git(path).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {:?}", out.stderr);
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let toolbar = |buttons: &str| format!("[toolbar]\nitems = [{buttons}]\ncompact = false\n");
    let config = path.join("config/toolbar.toml");
    let commit = |message: &str| {
        run(&["add", "."]);
        run(&["commit", "-qm", message]);
    };
    run(&["init", "-q", "-b", "main"]);
    // The test Git helper skips system config and the desktop uses normal
    // Git settings. Pin conversion locally so both see the same Windows checkout.
    run(&["config", "core.autocrlf", "true"]);
    run(&["config", "core.commentChar", ";"]);
    run(&["config", "user.name", "Folio Tester"]);
    run(&["config", "user.email", "folio@example.org"]);
    std::fs::create_dir(path.join("config")).unwrap();
    std::fs::create_dir(path.join("src")).unwrap();
    std::fs::write(&config, toolbar(r#""Open", "Save""#)).unwrap();
    commit("Start");
    run(&["switch", "-qc", "feature/share"]);
    std::fs::write(path.join("src/targets.rs"), "pub mod targets {}\n").unwrap();
    commit("Add share targets");
    std::fs::write(path.join("src/share.rs"), "pub fn share() {}\n").unwrap();
    std::fs::write(&config, toolbar(r#""Open", "Save", "Share""#)).unwrap();
    commit("Show Share in the toolbar");
    let share = run(&["rev-parse", "HEAD"]);
    run(&["switch", "-q", "main"]);
    std::fs::write(&config, toolbar(r#""Open", "Save", "Print""#)).unwrap();
    commit("Add Print to the toolbar");
    let print = run(&["rev-parse", "HEAD"]);

    ui.size = vec2(1400.0, 1000.0);
    ui.app.tabs[0] = Session::open(path.into()).unwrap();
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Separate follow-up".into())]);
    ui.wait("Separate follow-up");
    ui.app.tabs[0].changes.open = false;
    ui.frame(vec![]);
    ui.frame(vec![]);
    ui.drag(ui.pill("feature/share"), ui.pill("main"));
    ui.click("Merge feature/share into main");
    ui.click("Start merge");
    ui.wait_for_operation("Start merge");
    ui.wait("Save result");
    let defaults = "The draft starts with Current in each conflict. Review Incoming before saving.";
    ui.wait(defaults);
    ui.click("Back to Changes");
    ui.wait("Staged   2");
    ui.click("Stage folder");
    assert!(ui.app.operation.is_none());
    assert!(!run(&["ls-files", "-u"]).is_empty());
    ui.click("src");
    ui.frame(vec![]);
    assert!(!ui.labels.iter().any(|(t, _)| t == "targets.rs"));
    ui.click("src");
    ui.wait("targets.rs");
    ui.click("Resolve");
    ui.click("Combine items");
    ui.key(Key::Z, Modifiers::COMMAND);
    ui.key(Key::Y, Modifiers::COMMAND);
    ui.wait(defaults);
    let combined = toolbar(r#""Open", "Save", "Print", "Share""#);
    assert!(ui.close_cancelled());
    ui.wait("Review 2 unsaved drafts");
    ui.wait("Paused commit message · Separate follow-up");
    ui.click("Review");
    ui.click("Copy draft");
    let original = ui.copied.take().unwrap();
    assert_eq!(original.replace("\r\n", "\n"), combined);

    // A second editor changes the file while the conflict is open. Cancelling
    // and undoing a reload must both preserve our draft, including CRLF.
    let external = toolbar(r#""External edit""#);
    std::fs::write(&config, &external).unwrap();
    ui.click("Save result");
    ui.wait("Save failed. Your draft is still open. The file changed on disk. Choose Reload from disk to compare versions or Export draft to keep a copy.");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), external);
    ui.click("Reload from disk");
    ui.wait("Disk changes");
    ui.click("Keep editing");
    ui.click("Copy draft");
    assert_eq!(ui.copied.take().unwrap(), original);
    ui.click("Reload from disk");
    ui.click("After reload");
    ui.click("Discard draft and reload");
    ui.click("Copy draft");
    assert_eq!(ui.copied.take().unwrap(), external);
    assert!(!ui.labels.iter().any(|(label, _)| label == defaults));
    ui.key(Key::Z, Modifiers::COMMAND);
    ui.click("Copy draft");
    assert_eq!(ui.copied.take().unwrap(), original);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), external);
    ui.click("Save result");
    ui.wait("Edit result");
    assert_eq!(
        std::fs::read_to_string(&config)
            .unwrap()
            .replace("\r\n", "\n"),
        combined
    );
    assert!(!run(&["ls-files", "-u"]).is_empty());
    // Only the imported MERGE_MSG is stripped. Text added in the composer
    // must survive both staging and final commit, even with this prefix.
    let note = "; Keep both toolbar actions";
    ui.click("Description (optional)");
    ui.frame(vec![Event::Text(note.into())]);
    ui.wait(note);
    ui.click("Stage");
    ui.wait_for_operation("Stage");
    ui.wait("Staged   3");
    ui.wait(note);
    assert!(run(&["ls-files", "-u"]).is_empty());
    assert_eq!(run(&["rev-parse", "HEAD"]), print);
    assert_eq!(
        run(&["diff", "--cached", "--numstat"]),
        "1\t1\tconfig/toolbar.toml\n1\t0\tsrc/share.rs\n1\t0\tsrc/targets.rs"
    );
    ui.click("Finish merge");
    ui.wait_for_operation("Finish merge");
    assert_eq!(
        run(&["show", "-s", "--format=%P", "HEAD"]),
        format!("{print} {share}")
    );
    assert_eq!(run(&["rev-parse", "feature/share"]), share);
    assert_eq!(run(&["show", "HEAD:config/toolbar.toml"]), combined.trim());
    assert_eq!(
        run(&["show", "-s", "--format=%B", "HEAD"]),
        format!("Merge feature/share into main\n\n{note}")
    );
    ui.app.tabs[0].changes.open = true;
    ui.wait("Separate follow-up");
    assert!(run(&["status", "--porcelain"]).is_empty());
}

#[test]
fn toolbar_keeps_actions_in_bounds_in_a_small_window() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760.0, 480.0);
    for label in [
        "Fetch", "Pull", "Push", "Stash", "Pop", "Find", "More", "Layout", "Branches", "Plus",
    ] {
        let pos = ui.icon(label);
        assert!(
            pos.x > 0.0 && pos.x < ui.size.x && pos.y < 144.0,
            "{label} at {pos:?}"
        );
    }
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in history");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.click_icon("Plus");
    ui.wait("Open repository…");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.click_icon("More");
    ui.wait("New branch…");
    ui.wait("Merge…");
    ui.wait("Rebase…");
    ui.wait("Working Changes");
}
