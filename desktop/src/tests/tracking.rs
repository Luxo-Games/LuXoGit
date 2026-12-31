use super::{BranchUi, git};
use crate::Session;
use eframe::egui::{Event, Key, Modifiers};

#[test]
fn checkout_picker_searches_known_remote_branches_and_reviews_before_writing() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| {
        let out = git(&root).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    for remote in ["origin", "mirror"] {
        run(&["remote", "add", remote, "."]);
        run(&[
            "update-ref",
            &format!("refs/remotes/{remote}/qa-fix"),
            "feature/share",
        ]);
    }
    for n in 0..9 {
        run(&[
            "update-ref",
            &format!("refs/remotes/origin/earlier-{n}"),
            "HEAD",
        ]);
    }
    run(&["tag", "tag-only"]);
    let snapshot = || {
        (
            run(&["symbolic-ref", "HEAD"]),
            run(&["show-ref"]),
            std::fs::read(root.join(".git/index")).unwrap(),
            std::fs::read(root.join("toolbar.toml")).unwrap(),
        )
    };
    let search = |ui: &mut BranchUi, query: &str| {
        ui.click_icon("Branches");
        ui.wait("Filter branches…");
        ui.frame(vec![Event::Text(query.into())]);
        ui.wait("Create branch here…");
    };
    for existing in [false, true] {
        if existing {
            run(&["branch", "--track", "qa-fix", "origin/qa-fix"]);
            for n in 0..7 {
                run(&["branch", &format!("local-{n}")]);
            }
        }
        ui.app.tabs[0] = Session::open(root.clone()).unwrap();
        let before = snapshot();
        search(&mut ui, "qa-fix");
        ui.wait("origin/qa-fix");
        ui.wait("mirror/qa-fix");
        assert!(ui.app.tabs[0].find.scope.is_none());
        ui.key(Key::Escape, Modifiers::NONE);
        search(&mut ui, "origin/qa-fix");
        ui.wait("origin/qa-fix");
        ui.key(Key::Enter, Modifiers::NONE);
        ui.wait("Track origin/qa-fix");
        ui.wait(if existing {
            "Checkout qa-fix"
        } else {
            "Create and switch"
        });
        ui.click("Cancel");
        ui.frame(vec![]);
        assert!(ui.app.operation.is_none());
        assert_eq!(snapshot(), before);
    }
    search(&mut ui, "tag-only");
    ui.wait("No matching branches. Search covers locally known refs.");
    ui.wait("Branch actions…");
}

#[test]
fn remote_double_click_can_create_then_offer_an_existing_tracking_branch() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    for args in [
        &["remote", "add", "origin", "."][..],
        &["update-ref", "refs/remotes/origin/shared", "feature/share"],
    ] {
        assert!(git(&root).args(args).status().unwrap().success());
    }
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    let from = ui.app.tabs[0].repo.head.clone();
    ui.click("origin");
    let open = |ui: &mut BranchUi| {
        let origin = ui.wait("origin");
        ui.wait("shared");
        let p = ui
            .labels
            .iter()
            .find(|(t, p)| t == "shared" && p.x < 210.0 && p.y > origin.y)
            .unwrap()
            .1;
        ui.click_at(p);
        ui.click_at(p);
        ui.wait("Track origin/shared");
    };
    open(&mut ui);
    assert!(ui.app.operation.is_none());
    ui.click("Checkout after creation");
    ui.click("Create branch");
    ui.wait_for_operation("Create branch");
    let repo = &ui.app.tabs[0].repo;
    assert_eq!(repo.branch.as_deref(), Some("refs/heads/main"));
    assert_eq!(repo.head, from);
    let branch = repo.refs.iter().find(|r| r.short() == "shared").unwrap();
    assert_eq!(
        branch.upstream.as_deref(),
        Some("refs/remotes/origin/shared")
    );
    open(&mut ui);
    ui.click("Checkout shared");
    ui.wait_for_operation("Checkout shared");
    ui.wait_for_branch("shared");
    assert_eq!(
        ui.app.tabs[0].repo.head.as_deref(),
        Some(ui.commit_id("Share").as_str())
    );
}

#[test]
fn narrow_graph_preserves_remote_names_and_disambiguates_long_local_prefixes() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let local = "team/a-very-long-namespace/share";
    let remote = "mirror/a-very-long-namespace/export";
    for args in [
        &["branch", "-m", "feature/share", local][..],
        &["update-ref", &format!("refs/remotes/{remote}"), "HEAD~1"],
    ] {
        assert!(git(&root).args(args).status().unwrap().success());
    }
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.size = eframe::egui::vec2(760., 480.);
    ui.frame(vec![]);
    ui.frame(vec![]);
    assert!(ui.labels.iter().any(|(s, _)| s == "…/share"));
    assert!(ui.labels.iter().any(|(s, _)| s == remote));
    let point = ui.pill(local);
    ui.context(point);
    ui.wait(&format!("Checkout {local}"));
}

#[test]
fn new_branch_without_checkout_starts_at_the_clicked_commit() {
    let mut ui = BranchUi::new();
    let share = ui.commit_id("Share");
    let before = ui.app.tabs[0].repo.head.clone();
    let pos = ui.wait("Share");
    ui.context(pos);
    ui.click("New branch here…");
    ui.wait("Local branch name");
    ui.frame(vec![Event::Text("backup/share".into())]);
    ui.click("Checkout after creation");
    ui.click("Create branch");
    ui.wait_for_operation("Create branch");
    let repo = &ui.app.tabs[0].repo;
    assert_eq!(repo.branch.as_deref(), Some("refs/heads/main"));
    assert_eq!(repo.head, before);
    assert!(
        repo.refs
            .iter()
            .any(|r| r.short() == "backup/share" && r.tip == share)
    );
}

#[test]
fn commit_cherry_pick_opens_a_review_on_the_current_branch_without_writing() {
    let mut ui = BranchUi::new();
    let share = ui.commit_id("Share");
    let main = ui.commit_id("Print");
    let position = ui.wait("Share");
    ui.context(position);
    ui.click("Cherry-pick…");
    ui.wait(&format!("Source   {}", &share[..8]));
    ui.wait(&format!("Target   main   {}", &main[..8]));
    ui.wait("1 predicted conflict");
    assert!(ui.app.operation.is_none());
    assert_eq!(ui.app.tabs[0].repo.head.as_deref(), Some(main.as_str()));
    assert_eq!(
        std::fs::read_to_string(ui._dir.path().join("toolbar.toml"))
            .unwrap()
            .trim(),
        "Print"
    );
}
