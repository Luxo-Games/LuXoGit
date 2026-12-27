use super::*;

#[test]
fn cancel_after_preview_checkout_can_return_through_normal_checkout() {
    let mut ui = BranchUi::forward(false);
    let original = ui.app.tabs[0].repo.head.clone();
    ui.click("Checkout main");
    ui.wait_for_operation();
    ui.wait("Fast-forward main");
    ui.click("Cancel");
    ui.wait("Checked out main");
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
    ui.click("Return to feature/share");
    ui.wait_for_operation();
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
    ui.wait_for_operation();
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
    ui.wait_for_operation();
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
