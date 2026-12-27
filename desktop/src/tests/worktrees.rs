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

fn checkout(ui: &mut BranchUi, pos: Pos2) {
    ui.click_at(pos);
    ui.click_at(pos);
    ui.wait_for_operation();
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
    // Wait for the dirty row before measuring the graph. The row above
    // HEAD can move the target while status loads asynchronously.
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
    ui.wait_for_operation();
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

#[test]
fn occupied_worktree_from_merge_preview_only_opens_the_target() {
    let mut ui = BranchUi::forward(false);
    let _linked = linked(&ui, "main");
    let before = ui.commit_id("Start");
    ui.click("Checkout main");
    ui.wait_for_operation();
    ui.click("Open in new tab");
    ui.wait_for_branch("main");
    assert_eq!(ui.app.active, 1);
    assert_eq!(ui.app.tabs[1].repo.head.as_ref(), Some(&before));
    assert!(ui.app.tabs[1].branches.review.is_none());
    assert!(ui.app.tabs[0].branches.review.is_some());
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/feature/share")
    );
}
