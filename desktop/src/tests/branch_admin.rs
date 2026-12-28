use super::*;

fn execute(ui: &BranchUi, args: &[&str]) {
    assert!(
        git(&ui.app.tabs[0].repo.root)
            .args(args)
            .status()
            .unwrap()
            .success()
    );
}

fn reload(ui: &mut BranchUi) {
    ui.app.tabs[0] = Session::open(ui.app.tabs[0].repo.root.clone()).unwrap();
    ui.frame(vec![]);
    ui.frame(vec![]);
}

#[test]
fn b1_context_follows_graph_and_keyboard_sidebar_label_even_with_shared_tip() {
    let mut ui = BranchUi::new();
    execute(&ui, &["branch", "second", "feature/share"]);
    reload(&mut ui);
    let root = ui.app.tabs[0].repo.root.clone();
    let index = std::fs::read(root.join(".git/index")).unwrap();
    let before = git(&root).arg("show-ref").output().unwrap().stdout;
    ui.context(ui.pill("feature/share"));
    ui.click("Copy branch name");
    assert_eq!(ui.copied.as_deref(), Some("feature/share"));
    ui.frame(vec![]);
    let pos = ui.sidebar_label("feature/share");
    ui.frame(vec![Event::PointerMoved(pos)]);
    ui.ctx
        .interaction_snapshot(|s| s.hovered.clone())
        .into_iter()
        .filter_map(|id| ui.ctx.read_response(id))
        .find(|hit| hit.sense.senses_drag() && hit.sense.senses_click())
        .unwrap()
        .request_focus();
    ui.key(Key::F10, Modifiers::SHIFT);
    ui.wait("Checkout feature/share");
    ui.click("Delete local branch…");
    ui.wait("refs/heads/feature/share");
    ui.wait("Compare");
    ui.click("Cancel");
    assert!(ui.app.operation.is_none());
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
    assert_eq!(git(&root).arg("show-ref").output().unwrap().stdout, before);
    assert_eq!(std::fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(
        std::fs::read_to_string(root.join("toolbar.toml"))
            .unwrap()
            .trim(),
        "Print"
    );
}

#[test]
fn compact_branch_menu_can_scroll_to_final_review_with_keyboard() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760., 480.);
    ui.frame(vec![]);
    let tab = &ui.app.tabs[0];
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Share")
        .unwrap();
    let id = tab.row_id(row).with("refs/heads/feature/share");
    ui.ctx.memory_mut(|m| m.request_focus(id));
    ui.key(Key::F10, Modifiers::SHIFT);
    ui.wait("Checkout feature/share");
    // Merge → navigation group → wrap to the last action.
    for _ in 0..5 {
        ui.key(Key::ArrowUp, Modifiers::NONE);
    }
    let start = Instant::now();
    while !ui
        .labels
        .iter()
        .any(|(s, p)| s == "Delete local branch…" && p.y < ui.size.y - 20.)
    {
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", ui.labels);
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("Review local deletion");
    let point = ui.wait("1 commit outside main · Compare for details");
    assert!(point.y < ui.size.y);
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.operation.is_none());
}

#[test]
fn b2_delete_restores_selection_and_refreshes_linked_worktree() {
    let mut ui = BranchUi::new();
    let base = ui.commit_id("Start");
    execute(&ui, &["branch", "done", &base]);
    let other = tempfile::tempdir().unwrap();
    let path = other.path().join("linked");
    execute(
        &ui,
        &[
            "worktree",
            "add",
            "-b",
            "sibling",
            path.to_str().unwrap(),
            "main",
        ],
    );
    reload(&mut ui);
    ui.app.tabs.push(Session::open(path).unwrap());
    ui.app.tabs[0].seek(&ui.ctx, base.clone(), false);
    ui.frame(vec![]);
    ui.context(ui.pill("done"));
    ui.click("Delete local branch…");
    ui.wait("Merged into main");
    ui.frame(vec![]);
    ui.click("Delete local branch");
    ui.wait_for_operation();
    ui.wait("Deleted local branch done");
    ui.click("Copy commit ID");
    assert_eq!(ui.copied.as_ref(), Some(&base));
    ui.click("Done");
    for tab in &ui.app.tabs {
        assert!(tab.repo.refs.iter().all(|r| r.short() != "done"));
    }
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, base);
}

#[test]
fn b8_bulk_review_excludes_ineligible_refs_and_reports_late_changes() {
    let mut ui = BranchUi::new();
    let base = ui.commit_id("Start");
    for name in ["ready", "moving"] {
        execute(&ui, &["branch", name, &base]);
    }
    reload(&mut ui);
    ui.context(ui.pill("main"));
    ui.click("Bulk branch cleanup…");
    ui.wait("Delete 0 selected local branches");
    ui.click(&format!("moving   {}", &base[..8]));
    ui.click(&format!("ready   {}", &base[..8]));
    execute(&ui, &["branch", "-f", "moving", "main"]);
    ui.click("Delete 2 selected local branches");
    ui.wait_for_operation();
    ui.wait("Deleted ready");
    ui.wait("Skipped feature/share · Unmerged or unavailable");
    assert!(
        ui.labels
            .iter()
            .any(|(s, _)| s.starts_with("Skipped moving · "))
    );
    let repo = &ui.app.tabs[0].repo;
    assert!(repo.refs.iter().all(|r| r.short() != "ready"));
    assert!(
        repo.refs
            .iter()
            .any(|r| r.short() == "moving" && Some(&r.tip) == repo.head.as_ref())
    );
}

#[test]
fn checkout_hook_prompt_remembers_only_the_reviewed_file() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let hook = root.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho ran >> .git/hook-log\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let switch = |ui: &mut BranchUi, name: &str| {
        let branch = ui.app.tabs[0]
            .repo
            .refs
            .iter()
            .find(|r| r.short() == name)
            .unwrap()
            .clone();
        ui.app.begin_operation(
            &ui.ctx,
            crate::operation::Request::Checkout(luxogit_core::Checkout::Branch(branch)),
        );
    };
    switch(&mut ui, "feature/share");
    ui.wait("Allow once");
    ui.click("Cancel");
    ui.wait_for_operation();
    ui.wait_for_branch("main");
    assert!(!root.join(".git/hook-log").exists());
    switch(&mut ui, "feature/share");
    ui.wait("Allow once");
    ui.click("Allow once");
    ui.wait_for_operation();
    ui.wait_for_branch("feature/share");
    assert!(ui.app.settings.view.git_hooks.is_empty());
    switch(&mut ui, "main");
    ui.wait("Always allow for this repository");
    ui.click("Always allow for this repository");
    ui.wait_for_operation();
    ui.wait_for_branch("main");
    switch(&mut ui, "feature/share");
    ui.wait_for_operation();
    ui.wait_for_branch("feature/share");
    std::fs::write(&hook, "#!/bin/sh\necho changed >> .git/hook-log\n").unwrap();
    switch(&mut ui, "main");
    ui.wait("Allow once");
    ui.click("Cancel");
    ui.wait_for_operation();
    assert_eq!(
        std::fs::read_to_string(root.join(".git/hook-log"))
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["ran"; 3]
    );
}

#[test]
fn hook_branch_approval_is_independent_of_index_policy() {
    let mut ui = BranchUi::new();
    let repo = ui.app.tabs[0].repo.clone();
    let root = &repo.root;
    for name in ["reference-transaction", "post-index-change"] {
        let path = root.join(".git/hooks").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "#!/bin/sh\necho \"$1\" >> .git/transactions\ncat >/dev/null\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    ui.app
        .settings
        .view
        .git_hooks
        .entry(root.clone())
        .or_default()
        .insert("post-index-change".into(), crate::hooks::Policy::Block);
    let create = |ui: &mut BranchUi, name: &str| {
        ui.app.begin_operation(
            &ui.ctx,
            crate::operation::Request::CreateBranch {
                name: name.into(),
                at: luxogit_core::Revision::Commit(repo.head.clone().unwrap()),
            },
        );
    };
    create(&mut ui, "approved");
    ui.wait("Allow reference-transaction?");
    ui.click("Always allow for this repository");
    ui.wait_for_operation();
    assert!(
        ui.app.tabs[0]
            .repo
            .refs
            .iter()
            .any(|r| r.short() == "approved")
    );
    assert!(
        std::fs::read_to_string(root.join(".git/transactions"))
            .unwrap()
            .contains("committed")
    );
    ui.app
        .settings
        .view
        .git_hooks
        .get_mut(root)
        .unwrap()
        .insert("reference-transaction".into(), crate::hooks::Policy::Block);
    create(&mut ui, "blocked");
    ui.wait_for_operation();
    assert!(
        !ui.app.tabs[0]
            .repo
            .refs
            .iter()
            .any(|r| r.short() == "blocked")
    );
}
