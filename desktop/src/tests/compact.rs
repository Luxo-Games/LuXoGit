use super::*;

#[test]
fn sidebar_follows_the_chosen_stash_even_when_a_new_one_arrives() {
    let mut ui = BranchUi::new();
    ui.size = vec2(1280., 880.);
    fn save(ui: &BranchUi, name: &str) {
        std::fs::write(ui._dir.path().join(format!("{name}.txt")), name).unwrap();
        run(ui, &["stash", "push", "-q", "-u", "-m", name]);
    }
    save(&ui, "First");
    save(&ui, "Second");
    ui.click("Stashes");
    let first = ui.wait("First");
    assert!(!ui.app.tabs[0].stash.busy());
    save(&ui, "Third");
    ui.click_at(first);
    ui.click("First.txt");
    ui.wait("+First");
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(ui.app.tabs[0].repo.stashes().unwrap().len(), 3);
}

fn run(ui: &BranchUi, args: &[&str]) {
    let out = git(ui._dir.path()).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
#[test]
fn toolbar_keeps_labels_and_route_at_minimum_width() {
    let mut ui = BranchUi::new();
    run(
        &ui,
        &[
            "remote",
            "add",
            "origin",
            "https://code.example.invalid/team/app.git",
        ],
    );
    run(&ui, &["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    run(&ui, &["branch", "--set-upstream-to=origin/trunk"]);
    ui.app.tabs[0] = Session::open(ui._dir.path().to_owned()).unwrap();
    ui.wait("origin/trunk");
    for w in [760., 835., 836., 960., 1200., 1440.] {
        ui.size = vec2(w, 480.);
        ui.frame(vec![]);
        ui.frame(vec![]);
        let pos = |label: &str| {
            ui.labels
                .iter()
                .find(|(t, p)| t == label && p.y < 135.)
                .unwrap_or_else(|| panic!("Missing {label} at {w} {:?}", ui.labels))
                .1
        };
        let ordered = ["Fetch", "Pull", "Push", "Choose account", "Stash", "Pop"].map(pos);
        assert!(ordered.windows(2).all(|p| p[0].x < p[1].x));
        for p in ordered
            .into_iter()
            .chain([pos("Layout"), pos("origin/trunk")])
        {
            assert!(p.x > 0. && p.x < w && p.y < 135., "{w} {p:?}");
        }
        if w <= 835. {
            assert!(pos("Fetch").y > pos("Layout").y + 28.);
        }
        if w >= 960. {
            assert!((pos("Fetch").y - pos("Layout").y).abs() < 2.);
        }
    }
}

#[test]
fn picking_existing_worktree_preserves_session_but_f5_refreshes() {
    let mut ui = BranchUi::new();
    let original = ui.app.tabs[0].repo.clone();
    ui.app.open(&ui.ctx, original.root.clone());
    let start = Instant::now();
    while ui.app.opening.is_some() {
        assert!(start.elapsed() < Duration::from_secs(10));
        ui.frame(vec![]);
    }
    assert!(std::sync::Arc::ptr_eq(&original, &ui.app.tabs[0].repo));
    assert_eq!(ui.app.tabs.len(), 1);
    ui.key(Key::F5, Modifiers::NONE);
    while ui.app.opening.is_some() {
        assert!(start.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
    }
    assert!(!std::sync::Arc::ptr_eq(&original, &ui.app.tabs[0].repo));
}
