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
    ui.wait_for_operation();
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&before));
    ui.click("Start rebase");
    ui.wait_for_operation();
    ui.wait("Resolve");
    ui.click("Abort rebase…");
    ui.click("Keep working");
    assert!(ui.app.tabs[0].repo.branch.is_none());
    ui.click("Abort rebase…");
    ui.click("Restore original branch");
    ui.wait_for_operation();
    ui.wait("Rebase aborted");
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&before));
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/feature/share")
    );
}

#[test]
fn toolbar_keeps_actions_in_bounds_in_a_small_window() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760.0, 480.0);
    for label in [
        "↓ Fetch",
        "↓ Pull",
        "↑ Push…",
        "↓ Stash",
        "↑ Pop ▾",
        "Changes",
        "Find",
        "More",
        "Layout",
        "Open repository…",
    ] {
        let pos = ui.wait(label);
        assert!(
            pos.x > 0.0 && pos.x < ui.size.x && pos.y < 144.0,
            "{label} at {pos:?}"
        );
    }
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in history");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.click("More");
    ui.wait("New branch…");
    ui.wait("Merge…");
    ui.wait("Rebase…");
}
