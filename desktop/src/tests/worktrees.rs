use super::*;

fn linked(ui: &BranchUi, branch: &str) -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("linked café's copy ")
        .tempdir()
        .unwrap();
    assert!(
        git(ui._dir.path())
            .args(["worktree", "add", "-q"])
            .arg(dir.path())
            .arg(branch)
            .status()
            .unwrap()
            .success()
    );
    dir
}

#[track_caller]
fn checkout(ui: &mut BranchUi, pos: Pos2) {
    ui.click_at(pos);
    ui.click_at(pos);
    ui.wait_for_operation("Checkout branch from graph");
    assert!(ui.app.error.is_none(), "{:?}", ui.app.error);
    assert_eq!(ui.app.active, 0);
}

#[test]
fn occupied_worktree_offers_a_new_tab_then_focuses_it_without_losing_edits() {
    let mut ui = BranchUi::new();
    let linked = linked(&ui, "feature/share");
    let source = ui._dir.path().join("toolbar.toml");
    let other = linked.path().join("toolbar.toml");
    std::fs::write(&source, "Print draft").unwrap();
    std::fs::write(&other, "Share draft").unwrap();
    // Wait for the top row before measuring the graph. Asynchronous
    // status can move every commit down by one row.
    ui.size = vec2(760.0, 480.0);
    ui.app.tabs[0] = Session::open(ui._dir.path().to_owned()).unwrap();
    ui.wait("1 file · 0 staged");
    ui.frame(vec![]);
    let pill = ui.pill("feature/share");
    checkout(&mut ui, pill);
    ui.wait("feature/share is already checked out in another worktree");
    let path = luxogit_core::Repository::open(linked.path()).unwrap().root;
    ui.wait(&path.display().to_string());
    let button = ui.wait("Open in new tab");
    assert!(button.x < ui.size.x && button.y < 200.0);
    assert_eq!(ui.app.tabs.len(), 1);
    ui.click("Dismiss");
    ui.frame(vec![]);
    assert!(ui.app.tabs[0].branches.worktree.is_none());
    assert!(ui.app.opening.is_none());
    assert_eq!(ui.app.tabs.len(), 1);

    let sidebar = ui.sidebar_label("feature/share");
    checkout(&mut ui, sidebar);
    ui.click("Open in new tab");
    ui.wait_for_branch("feature/share");
    assert_eq!(ui.app.active, 1);
    assert_eq!(ui.app.tabs.len(), 2);
    assert_eq!(ui.app.tabs[1].repo.root, path);
    assert!(ui.app.tabs[0].branches.worktree.is_none());
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );

    let open = ui.app.tabs[1].repo.clone();
    ui.app.tabs[1].select(&ui.ctx, 1, true);
    let first = ui
        ._dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    ui.click(&first);
    ui.wait_for_branch("main");
    ui.wait("1 file · 0 staged");
    ui.frame(vec![]);
    let pill = ui.pill("feature/share");
    checkout(&mut ui, pill);
    ui.click("Switch to tab");
    ui.wait_for_branch("feature/share");
    assert_eq!(ui.app.active, 1);
    assert_eq!(ui.app.tabs.len(), 2);
    assert!(std::sync::Arc::ptr_eq(&ui.app.tabs[1].repo, &open));
    assert_eq!(ui.app.tabs[1].selected, Some(1));
    assert_eq!(std::fs::read_to_string(source).unwrap(), "Print draft");
    assert_eq!(std::fs::read_to_string(other).unwrap(), "Share draft");
}

#[test]
fn branch_dropdown_routes_occupied_checkouts_to_the_existing_worktree() {
    let mut ui = BranchUi::new();
    let other = linked(&ui, "feature/share");
    ui.click_icon("Branches");
    ui.wait("Branch actions…");
    let choice = ui
        .labels
        .iter()
        .rev()
        .find(|(t, p)| t == "feature/share" && p.y < 200.)
        .unwrap()
        .1;
    ui.click_at(choice);
    ui.wait_for_operation("Checkout from branch dropdown");
    ui.click("Open in new tab");
    ui.wait_for_branch("feature/share");
    assert_eq!(ui.app.tabs.len(), 2);
    assert_eq!(
        ui.app.tabs[1].repo.root.canonicalize().unwrap(),
        other.path().canonicalize().unwrap()
    );
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
}

#[test]
fn occupied_worktree_offer_rechecks_the_branch_on_acceptance() {
    let mut ui = BranchUi::new();
    let linked = linked(&ui, "feature/share");
    let pill = ui.pill("feature/share");
    checkout(&mut ui, pill);
    ui.wait("Open in new tab");
    assert!(
        git(linked.path())
            .args(["switch", "-qc", "other"])
            .status()
            .unwrap()
            .success()
    );
    ui.click("Open in new tab");
    ui.wait("The worktree for feature/share changed or is unavailable. Refresh and try again.");
    assert_eq!(ui.app.active, 0);
    assert_eq!(ui.app.tabs.len(), 1);
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
}

const REVIEW_MAIN: &str = "Review in main’s worktree";

fn linked_preview() -> (BranchUi, tempfile::TempDir) {
    let mut ui = BranchUi::forward(false);
    ui.wait("Checkout main");
    let target = linked(&ui, "main");
    ui.click("Recheck");
    ui.wait(REVIEW_MAIN);
    (ui, target)
}

#[test]
fn linked_merge_preview_moves_to_the_target_and_waits_for_confirmation() {
    let (mut ui, target) = linked_preview();
    let before = ui.commit_id("Start");
    let after = ui.commit_id("Share");
    let file = target.path().join("toolbar.toml");
    let source = ui._dir.path().join("toolbar.toml");
    std::fs::write(&source, "Share draft").unwrap();
    ui.click("Recheck");
    ui.click(REVIEW_MAIN);
    ui.wait("Fast-forward main");
    assert_eq!(ui.app.active, 1);
    assert_eq!(ui.app.tabs.len(), 2);
    assert!(ui.app.tabs[0].branches.review.is_none());
    assert!(ui.app.tabs[0].branches.worktree.is_none());
    assert!(ui.app.operation.is_none());
    assert_eq!(ui.app.tabs[1].repo.head.as_ref(), Some(&before));
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "Start");
    ui.click("Fast-forward main");
    ui.wait_for_operation("Fast-forward main");
    assert_eq!(ui.app.tabs[1].repo.head.as_ref(), Some(&after));
    assert_eq!(std::fs::read_to_string(file).unwrap().trim(), "Share");
    assert_eq!(std::fs::read_to_string(source).unwrap(), "Share draft");
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/feature/share")
    );
}

#[test]
fn diverged_merge_opens_the_linked_targets_conflict_review_without_writing() {
    let mut ui = BranchUi::new();
    let target = linked(&ui, "feature/share");
    let before = ui.commit_id("Share");
    ui.drag(ui.pill("main"), ui.pill("feature/share"));
    ui.click("Merge main into feature/share…");
    ui.wait("1 predicted conflict");
    ui.click("Review in feature/share’s worktree");
    ui.wait("Start merge");
    ui.wait("1 predicted conflict");
    assert_eq!(ui.app.active, 1);
    assert_eq!(ui.app.tabs[1].repo.head.as_ref(), Some(&before));
    assert!(ui.app.operation.is_none());
    assert_eq!(
        std::fs::read_to_string(target.path().join("toolbar.toml"))
            .unwrap()
            .trim(),
        "Share"
    );
    ui.click("Cancel");
    assert!(ui.app.tabs[1].branches.review.is_none());
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
}

#[test]
fn late_worktree_claim_reuses_the_tab_and_rechecks_its_edits() {
    let mut ui = BranchUi::forward(false);
    ui.wait("Checkout main");
    let target = linked(&ui, "main");
    ui.app
        .tabs
        .push(Session::open(target.path().into()).unwrap());
    let file = target.path().join("toolbar.toml");
    std::fs::write(&file, "Main draft").unwrap();
    ui.click("Checkout main");
    ui.wait_for_operation("Checkout main");
    ui.click(REVIEW_MAIN);
    ui.wait("Unstaged changes");
    assert_eq!(ui.app.active, 1);
    assert_eq!(ui.app.tabs.len(), 2);
    assert!(ui.app.tabs[1].branches.review.is_some());
    assert!(!ui.labels.iter().any(|(s, _)| s == "Fast-forward main"));
    assert_eq!(std::fs::read_to_string(file).unwrap(), "Main draft");
}

#[test]
fn linked_merge_rejects_a_switched_worktree_and_keeps_the_original_review() {
    let (mut ui, target) = linked_preview();
    assert!(
        git(target.path())
            .args(["switch", "-qc", "other"])
            .status()
            .unwrap()
            .success()
    );
    ui.click(REVIEW_MAIN);
    ui.wait("The worktree for main changed or is unavailable. Refresh and try again.");
    assert_eq!(ui.app.active, 0);
    assert_eq!(ui.app.tabs.len(), 1);
    assert!(ui.app.tabs[0].branches.review.is_some());
    assert!(ui.app.operation.is_none());
}

#[test]
fn linked_merge_keeps_the_pinned_tips_when_a_branch_moves() {
    let (mut ui, _target) = linked_preview();
    let before = ui.commit_id("Start");
    assert!(
        git(ui._dir.path())
            .args(["commit", "--allow-empty", "-qm", "Late change"])
            .status()
            .unwrap()
            .success()
    );
    ui.click(REVIEW_MAIN);
    ui.wait("Refresh preview");
    assert_eq!(ui.app.active, 1);
    assert_eq!(ui.app.tabs[1].repo.head.as_ref(), Some(&before));
    assert!(ui.app.operation.is_none());
}

#[test]
fn graph_worktree_opens_the_older_commit_and_leaves_the_original_draft_and_edits() {
    let mut ui = BranchUi::new();
    ui.size = vec2(1480., 1000.);
    let root = ui._dir.path().to_owned();
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().join("custom checkout");
    let source = root.join("toolbar.toml");
    std::fs::write(&source, "staged\n").unwrap();
    assert!(
        git(&root)
            .args(["add", "toolbar.toml"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(&source, "later\n").unwrap();
    let index = std::fs::read(root.join(".git/index")).unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    let base = ui.commit_id("Start");
    let before = ui.commit_id("Print");
    ui.click("1 file · 1 staged");
    ui.click("Summary");
    ui.frame(vec![Event::Text("Original draft".into())]);
    ui.wait("Original draft");
    ui.app.tabs[0].changes.open = false;
    ui.frame(vec![]);
    let row = ui.wait("Start");
    ui.context(row);
    ui.click("New branch in worktree…");
    ui.wait(&base);
    ui.click("hotfix/example");
    ui.frame(vec![Event::Text("hotfix/older".into())]);
    ui.click("hotfix-older");
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("custom checkout".into())]);
    let label = ui.wait("Parent folder");
    ui.click_at(label + vec2(0., 24.));
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text(parent.path().display().to_string())]);
    ui.click("Review worktree");
    ui.wait(&format!("Destination · {}", path.display()));
    ui.wait(&format!("{base} Start"));
    ui.click("Create worktree");
    ui.wait_for_operation("Create worktree");
    ui.wait_for_branch("hotfix/older");
    assert_eq!(ui.app.active, 1);
    assert_eq!(ui.app.tabs[1].repo.head.as_deref(), Some(base.as_str()));
    assert_eq!(
        ui.app.tabs[1].repo.root.canonicalize().unwrap(),
        path.canonicalize().unwrap()
    );
    assert_eq!(ui.app.tabs[0].repo.head.as_deref(), Some(before.as_str()));
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some("Original draft")
    );
    assert_eq!(std::fs::read_to_string(source).unwrap(), "later\n");
    assert_eq!(std::fs::read(root.join(".git/index")).unwrap(), index);
    let linked = ui.app.tabs[1].repo.root.clone();
    ui.app.active = 0;
    ui.app.open(&ui.ctx, path.clone());
    ui.wait_for_branch("hotfix/older");
    assert_eq!(ui.app.tabs.len(), 2);
    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&linked)));
    ui.key(Key::Delete, Modifiers::NONE);
    assert_eq!(ui.app.tabs.len(), 1);
    assert!(path.join(".git").is_file());
    assert!(
        luxogit_core::tools::worktrees(&ui.app.tabs[0].repo)
            .unwrap()
            .contains("refs/heads/hotfix/older")
    );
}

#[test]
fn graph_worktree_branch_menu_pins_the_clicked_label_and_cancel_creates_nothing() {
    let mut ui = BranchUi::new();
    ui.size.y = 1000.;
    let start = ui.commit_id("Share");
    ui.click("Start");
    let position = ui.pill("feature/share");
    ui.context(position);
    ui.click("New branch in worktree…");
    ui.wait("Starting point · feature/share");
    ui.wait(&start);
    ui.click("hotfix/example");
    ui.frame(vec![Event::Text("hotfix/cancel".into())]);
    ui.wait("hotfix-cancel");
    ui.click("Close");
    assert!(ui.app.operation.is_none());
    assert_eq!(ui.app.tabs.len(), 1);
    let repo = luxogit_core::Repository::open(ui._dir.path()).unwrap();
    assert!(!repo.refs.iter().any(|r| r.short() == "hotfix/cancel"));
    assert_eq!(
        luxogit_core::tools::worktrees(&repo)
            .unwrap()
            .matches("worktree ")
            .count(),
        1
    );
}
