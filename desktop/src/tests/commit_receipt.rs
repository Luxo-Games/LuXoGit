use super::{
    restart::{message, restart},
    staging_keys::output,
    *,
};
use crate::changes::DraftStore;
use std::fs;

fn staged() -> BranchUi {
    let ui = BranchUi::new();
    output(&ui, &["config", "user.name", "Folio Tester"]);
    output(&ui, &["config", "user.email", "test@example.org"]);
    output(&ui, &["config", "commit.gpgsign", "false"]);
    fs::write(ui._dir.path().join("new"), "staged").unwrap();
    output(&ui, &["add", "new"]);
    ui
}

fn submit_with_broken_history(ui: &mut BranchUi, file: &Path) {
    let root = ui.app.tabs[0].repo.root.clone();
    restart(ui, file, Some(&root));
    message(ui, "Add file", "First line\nSecond line");
    let start = Instant::now();
    let drafts = ui.app.resume.draft_dir().unwrap();
    while !DraftStore::has_saved(&drafts, &root) {
        assert!(start.elapsed() < Duration::from_secs(12));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    // Break the next graph read without interfering with Git's commit.
    output(ui, &["config", "log.date", "unknown"]);
    ui.key(Key::Enter, Modifiers::COMMAND);
}

#[test]
fn committing_with_an_older_selection_selects_the_created_commit_at_the_top() {
    let mut ui = staged();
    ui.app.tabs[0] = Session::open(ui._dir.path().to_owned()).unwrap();
    ui.app.tabs[0].select(&ui.ctx, 2, false);
    ui.click("1 file · 1 staged");
    ui.click("Summary");
    ui.frame(vec![Event::Text("Commit the staged file".into())]);
    ui.key(Key::Enter, Modifiers::COMMAND);
    ui.wait_for_operation("Ctrl+Enter to commit");
    ui.wait("Commit the staged file");
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.top, 0.);
    assert_eq!(tab.selected, tab.head_row);
    assert_eq!(
        tab.entries[tab.selected.unwrap()].commit.subject,
        "Commit the staged file"
    );
}

#[test]
fn committed_message_and_post_hook_warning_survive_a_failed_reload_without_resubmission() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = staged();
    let root = ui.app.tabs[0].repo.root.clone();
    let before = output(&ui, &["rev-parse", "HEAD"]);
    let hook = root.join(".git/hooks/post-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(
        &hook,
        "#!/bin/sh\necho committed >> .git/commit-log\nexit 1\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    submit_with_broken_history(&mut ui, &file);
    ui.click("Allow once");
    ui.wait_for_operation("Allow commit hook once");
    let id = output(&ui, &["rev-parse", "HEAD"]);
    assert_ne!(before, id);
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.repo.head.as_ref(), Some(&before));
    assert!(!tab.changes.has_commit_draft());
    let receipt = format!("Committed {}", &id[..8]);
    assert_eq!(tab.branches.receipt.as_ref(), Some(&receipt));
    let warning = ui.app.error.as_deref().unwrap();
    assert!(
        warning.contains(&receipt)
            && warning.contains("F5")
            && warning.contains("post-commit hook failed"),
        "{warning}"
    );
    assert!(!DraftStore::has_saved(
        &ui.app.resume.draft_dir().unwrap(),
        &root
    ));
    output(&ui, &["config", "--unset", "log.date"]);
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("Add file");
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.repo.head.as_ref(), Some(&id));
    assert_eq!(tab.selected, tab.head_row);
    assert_eq!(tab.top, 0.);
    assert_eq!(tab.branches.receipt.as_ref(), Some(&receipt));
    assert!(!tab.changes.has_commit_draft());
    assert_eq!(
        output(&ui, &["log", "-1", "--format=%B"]),
        "Add file\n\nFirst line\nSecond line"
    );
    assert_eq!(output(&ui, &["rev-parse", "HEAD^"]), before);
    assert_eq!(output(&ui, &["status", "--porcelain"]), "");
    assert_eq!(
        fs::read_to_string(root.join(".git/commit-log"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    restart(&mut ui, &file, None);
    assert!(!ui.app.tabs[0].changes.has_commit_draft());
    assert!(!DraftStore::has_saved(
        &ui.app.resume.draft_dir().unwrap(),
        &root
    ));
}

#[test]
fn refused_commit_with_a_failed_reload_keeps_the_saved_message() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = staged();
    let before = output(&ui, &["rev-parse", "HEAD"]);
    output(&ui, &["config", "commit.gpgsign", "true"]);
    submit_with_broken_history(&mut ui, &file);
    ui.wait_for_operation("Submit commit with signing enabled");
    let draft = "Add file\n\nFirst line\nSecond line";
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some(draft)
    );
    assert!(ui.app.tabs[0].branches.receipt.is_none());
    let error = ui.app.error.as_deref().unwrap();
    assert!(
        error.contains("signed commits") && error.contains("reload"),
        "{error}"
    );
    output(&ui, &["config", "--unset", "log.date"]);
    restart(&mut ui, &file, None);
    ui.click("Review saved draft");
    ui.click("Restore draft");
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some(draft)
    );
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), before);
    assert_eq!(output(&ui, &["show", ":new"]), "staged");
}

#[test]
fn rejected_publication_compares_only_the_branch_and_tip_that_were_committed() {
    for changed in ["branch", "tip", "neither"] {
        let mut ui = staged();
        output(&ui, &["remote", "add", "origin", "."]);
        output(&ui, &["branch", "trunk", "feature/share"]);
        output(&ui, &["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
        output(&ui, &["branch", "--set-upstream-to=origin/trunk"]);
        let repo = Repository::open(ui._dir.path()).unwrap();
        let route = luxogit_core::sync::Routes::read(&repo)
            .unwrap()
            .destination(&repo, "origin", "trunk", None)
            .unwrap();
        let mut write = crate::changes::Write::Commit {
            snapshot: Arc::new(repo.working_changes().unwrap()),
            summary: "Publish the staged file".into(),
            description: String::new(),
            context: String::new(),
            route: Some(Box::new(route)),
            created: None,
            receipt: None,
        };
        let error = write.perform(&repo).unwrap_err();
        assert!(
            error.to_string().contains("server branch changed"),
            "{error}"
        );
        let id = output(&ui, &["rev-parse", "HEAD"]);
        // Change just the branch or just the tip between the rejected push
        // and the separate session read. Both reads of the graph succeed.
        match changed {
            "branch" => {
                output(&ui, &["switch", "-qc", "another"]);
            }
            "tip" => {
                output(&ui, &["commit", "--allow-empty", "-qm", "Later"]);
            }
            _ => {}
        }
        ui.app.tabs[0] = Session::open(repo.root).unwrap();
        write.apply(&mut ui.app.tabs[0], Err(error));
        ui.wait("Check publication");
        let tab = &ui.app.tabs[0];
        assert!(tab.unrefreshed_commit.is_none());
        assert_eq!(
            tab.branches.receipt.as_ref().unwrap(),
            &format!("Committed {} locally", &id[..8])
        );
        if changed == "neither" {
            ui.wait("Compare last fetched tips");
            ui.wait("Fetch and compare");
        } else {
            assert!(
                !ui.labels.iter().any(|(label, _)| matches!(
                    label.as_str(),
                    "Compare last fetched tips" | "Fetch and compare"
                )),
                "{changed} changed"
            );
            ui.wait(
                "The local branch or tip changed. Review the original branch before comparing.",
            );
            ui.click("Close");
            assert!(!ui.app.tabs[0].sync.busy());
            assert!(ui.app.tabs[0].branches.review.is_none() && ui.app.operation.is_none());
        }
    }
}

#[test]
fn failed_graph_read_retains_both_commit_and_push_outcomes() {
    for rejected in [false, true] {
        let mut ui = staged();
        // A different local branch acts as the server. In the refusal case
        // its tip no longer matches the last fetched tracking ref.
        output(&ui, &["remote", "add", "origin", "."]);
        let tip = if rejected { "feature/share" } else { "HEAD" };
        output(&ui, &["branch", "trunk", tip]);
        let before = output(&ui, &["rev-parse", "trunk"]);
        output(&ui, &["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
        output(&ui, &["branch", "--set-upstream-to=origin/trunk"]);
        ui.app.tabs[0] = Session::open(ui._dir.path().to_owned()).unwrap();
        message(&mut ui, "Publish new file", "Only the staged file");
        let start = Instant::now();
        while ui.app.tabs[0].sync.loading_routes() {
            assert!(start.elapsed() < Duration::from_secs(12));
            ui.frame(vec![]);
            std::thread::sleep(Duration::from_millis(8));
        }
        ui.app.tabs[0].sync.choose_commit_push();
        assert!(ui.app.tabs[0].sync.is_commit_push());
        output(&ui, &["config", "log.date", "unknown"]);
        ui.click("Commit & Push\nmain → origin/trunk\nLocal Git");
        ui.wait_for_operation("Commit & Push");
        let id = output(&ui, &["rev-parse", "HEAD"]);
        let tab = &ui.app.tabs[0];
        let receipt = tab.branches.receipt.as_deref().unwrap();
        assert!(receipt.starts_with(&format!("Committed {}", &id[..8])));
        assert_eq!(tab.unrefreshed_commit.as_ref(), Some(&id));
        assert!(!tab.changes.has_commit_draft());
        assert!(!tab.sync.is_commit_push());
        if rejected {
            assert_eq!(output(&ui, &["rev-parse", "trunk"]), before);
            assert!(receipt.contains("locally") && tab.branches.published.is_none());
            ui.wait("Check publication");
            assert!(
                ui.labels
                    .iter()
                    .any(|(s, _)| s.contains("server branch changed"))
            );
            ui.wait("Close this dialog and press F5 to refresh before comparing tips.");
            assert!(!ui.labels.iter().any(|(label, _)| matches!(
                label.as_str(),
                "Compare last fetched tips" | "Fetch and compare"
            )));
            ui.click("Close");
            let tab = &ui.app.tabs[0];
            assert!(!tab.sync.busy() && tab.branches.review.is_none());
            assert!(ui.app.operation.is_none());
            assert_eq!(tab.unrefreshed_commit.as_ref(), Some(&id));
        } else {
            assert_eq!(output(&ui, &["rev-parse", "trunk"]), id);
            assert!(receipt.contains("Pushed") && receipt.contains("origin/trunk"));
        }
    }
}
