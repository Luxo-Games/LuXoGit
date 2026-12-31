//! Exercise the real tab, clone and settings controls without contacting a host.
use super::*;

fn preferences() -> BranchUi {
    let mut ui = BranchUi::new();
    ui.size = vec2(1200.0, 722.0);
    ui.app.settings.view.accounts = serde_json::from_str(
        r#"{
        "hosts": {
            "https://github.com": ["alex", "sam-work"],
            "https://gitlab.com": ["dana"],
            "https://git.team.example": ["mila"]
        },
        "checkouts": {},
        "projects": {
            "https://git.team.example@mila": ["engineering/tools/Compass"],
            "https://github.com@alex": ["alex/Notes", "studio/Beacon"]
        }
    }"#,
    )
    .unwrap();
    ui
}

/// Let the modal center after changing the page height, then click a
/// visible control. A clipped footer must fail the test, not scroll itself.
fn press(ui: &mut BranchUi, label: &str) {
    for _ in 0..3 {
        ui.frame(vec![]);
    }
    let pos = ui
        .labels
        .iter()
        .find(|(t, _)| t == label)
        .unwrap_or_else(|| panic!("Missing {label} in {:?}", ui.labels))
        .1;
    assert!(Rect::from_min_size(Pos2::ZERO, ui.size).contains(pos));
    ui.click_at(pos);
}

#[test]
fn setup_shortcut_stays_out_of_account_and_project_validation() {
    let mut ui = preferences();
    ui.app.manage_accounts(false);
    press(&mut ui, "+ Add account");
    press(&mut ui, "alex");
    ui.frame(vec![Event::Text("alex".into())]);
    ui.app.accounts.failed_sign_in("Sign-in was cancelled.");
    ui.wait("Sign-in was cancelled.");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Check dependencies"));
    ui.app
        .accounts
        .failed_sign_in(luxogit_core::dependency::MANAGER);
    ui.wait("Check dependencies");
    ui.wait("alex");
    press(&mut ui, "Cancel");
    press(&mut ui, "Done");
    ui.app.start_clone();
    press(&mut ui, "GitLab.com");
    press(&mut ui, "Add project");
    ui.wait("Enter a project with its full namespace.");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Check dependencies"));
}

#[test]
fn compact_settings_keep_navigation_and_actions_visible() {
    let mut ui = preferences();
    ui.size = vec2(760.0, 480.0);
    ui.app.manage_accounts(false);
    press(&mut ui, "Cloning");
    ui.wait("Default parent folder");
    press(&mut ui, "Git");
    press(&mut ui, "Fetch immediately");
    assert!(!ui.app.settings.view.fetch_immediately);
    press(&mut ui, "Done");
    assert!(!ui.app.accounts.open);
    ui.app.manage_accounts(false);
    press(&mut ui, "Merges");
    press(&mut ui, "Always preview merges");
    assert!(ui.app.settings.view.always_preview_merges);
    press(&mut ui, "Accounts");
    press(&mut ui, "Done");
    assert!(!ui.app.accounts.open);
}

#[test]
fn linked_accounts_fit_and_unlink_requires_confirmation() {
    let mut ui = preferences();
    ui.app.manage_accounts(false);
    press(&mut ui, "Done");
    assert!(!ui.app.accounts.open);
    ui.app.manage_accounts(false);
    press(&mut ui, "Make default");
    press(&mut ui, "Unlink");
    ui.wait("Unlink @sam-work?");
    press(&mut ui, "Cancel");
    press(&mut ui, "Unlink");
    ui.wait("Unlink @sam-work?");
    press(&mut ui, "Unlink");
    press(&mut ui, "Done");
    assert!(!ui.app.accounts.open);
    ui.app.start_clone();
    press(&mut ui, "GitHub");
    ui.wait("@alex · Default");
    ui.wait("https://github.com/alex/Notes.git");
    press(&mut ui, "Cancel");
    assert!(!ui.app.clone.busy());
}

#[test]
fn hosted_sign_in_uses_the_selected_provider_and_keeps_the_username() {
    let mut ui = preferences();
    ui.app.manage_accounts(false);
    press(&mut ui, "+ Add account");
    ui.wait("Connect an account");
    ui.wait("Sign in to GitHub");
    press(&mut ui, "alex");
    ui.frame(vec![Event::Text("lena".into())]);
    press(&mut ui, "GitLab.com");
    ui.wait("Sign in to GitLab.com");
    ui.wait("lena");
    ui.wait("Sign in…");
    assert!(!ui.labels.iter().any(|(label, _)| label == "Setup guide"));
    ui.size = vec2(390.0, 620.0);
    press(&mut ui, "GitLab.com");
    press(&mut ui, "GitHub");
    ui.wait("Sign in to GitHub");
    ui.wait("lena");
    press(&mut ui, "Cancel");
    ui.size = vec2(1200.0, 722.0);
    ui.wait("Linked accounts");
    assert!(ui.opened_url.is_none());
}

#[test]
fn reconnect_uses_the_saved_method_for_each_provider() {
    for (host, method) in [
        ("https://github.com", "Sign in to GitHub"),
        ("https://gitlab.com", "Sign in to GitLab.com"),
        ("https://git.team.example", "Reconnect with token…"),
        ("https://git.team.example:8443/work", "Continue in browser…"),
    ] {
        let mut ui = preferences();
        let key = format!("{host}@mila");
        let mut profile = serde_json::json!({
            "hosts": { (host): ["mila"] }, "connected": { (key.clone()): 42 },
            "checkouts": {}, "projects": {}
        });
        if host.ends_with("/work") {
            profile["gitlab_apps"] = serde_json::json!({ (key): "demo-client" });
        }
        ui.app.settings.view.accounts = serde_json::from_value(profile).unwrap();
        ui.app.manage_accounts(false);
        press(&mut ui, "Reconnect…");
        ui.wait(method);
        ui.wait("mila");
        assert!(!ui.labels.iter().any(|(label, _)| label == "Add account"));
        if host.ends_with("/work") {
            ui.wait("demo-client");
        }
        press(&mut ui, "Cancel");
        ui.wait("Linked accounts");
    }
}

#[test]
fn self_hosted_gitlab_offers_native_browser_and_token_sign_in() {
    for host in [
        "https://git.team.example",
        "https://git.team.example:8443/work",
    ] {
        let mut ui = preferences();
        ui.app.settings.view.accounts = serde_json::from_value(serde_json::json!({
            "hosts": { (host): ["mila"] }, "checkouts": {}, "projects": {}
        }))
        .unwrap();
        ui.app.manage_accounts(false);
        press(&mut ui, "Sign in…");
        ui.wait("Continue in browser…");
        ui.wait("Application ID");
        ui.wait("Setup guide");
        press(&mut ui, "Public GitLab Application ID");
        ui.frame(vec![Event::Text("demo-client".into())]);
        ui.wait("demo-client");
        press(&mut ui, "Personal access token");
        ui.wait("Sign in with token…");
        ui.wait("Token guide");
        assert!(!ui.labels.iter().any(|(label, _)| label == "demo-client"));
        press(&mut ui, "Browser sign-in");
        ui.wait("demo-client");
        press(&mut ui, "Cancel");
        ui.wait("Linked accounts");
    }
}

#[test]
fn gitlab_guide_preserves_account_fields_and_uses_the_selected_instance() {
    let mut ui = preferences();
    let host = "https://git.team.example:8443/work";
    ui.app.settings.view.accounts = serde_json::from_value(serde_json::json!({
        "hosts": { (host): ["mila"] }, "checkouts": {}, "projects": {}
    }))
    .unwrap();
    let accounts = ui.app.settings.view.accounts.clone();
    ui.app.manage_accounts(false);
    press(&mut ui, "Sign in…");
    press(&mut ui, "Public GitLab Application ID");
    ui.frame(vec![Event::Text("demo-client".into())]);
    press(&mut ui, "Setup guide");
    ui.wait("Set up self-hosted GitLab");
    for scope in ["read_user", "read_repository", "write_repository"] {
        ui.wait(scope);
    }
    assert!(ui.opened_url.is_none());
    press(&mut ui, "Copy URI");
    assert_eq!(ui.copied.as_deref(), Some("http://127.0.0.1/"));
    ui.wait("Copied!");
    press(&mut ui, "Open Applications");
    assert_eq!(
        ui.opened_url.take(),
        Some(format!("{host}/-/user_settings/applications"))
    );
    press(&mut ui, "Personal access token");
    for scope in [
        "read_user",
        "read_repository",
        "write_repository",
        "read_api",
    ] {
        ui.wait(scope);
    }
    press(&mut ui, "Open Personal access tokens");
    assert_eq!(
        ui.opened_url.take(),
        Some(format!("{host}/-/user_settings/personal_access_tokens"))
    );
    press(&mut ui, "Back to sign-in");
    ui.wait("Sign in with token…");
    ui.wait("mila");
    ui.wait(host);
    press(&mut ui, "Token guide");
    ui.wait("Create a personal access token");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("Sign in with token…");
    press(&mut ui, "Browser sign-in");
    ui.wait("demo-client");
    assert_eq!(ui.app.settings.view.accounts, accounts);
}

#[test]
fn setup_help_works_before_entering_a_gitlab_url_without_opening_a_site() {
    let mut ui = preferences();
    ui.app.manage_accounts(false);
    press(&mut ui, "+ Add account");
    ui.wait("GitHub");
    assert!(!ui.labels.iter().any(|(label, _)| label == "Setup guide"));
    press(&mut ui, "Self-hosted GitLab");
    press(&mut ui, "Setup guide");
    ui.wait("Add LuXoGit to GitLab");
    assert!(
        !ui.labels
            .iter()
            .any(|(label, _)| label == "Open Applications")
    );
    press(&mut ui, "Personal access token");
    ui.wait("Create a personal access token");
    assert!(
        !ui.labels
            .iter()
            .any(|(label, _)| label == "Open Personal access tokens")
    );
    press(&mut ui, "Browser sign-in");
    press(&mut ui, "Back to sign-in");
    ui.wait("Continue in browser…");
    assert!(ui.opened_url.is_none());
}

#[test]
fn compact_gitlab_guide_keeps_navigation_visible() {
    let mut ui = preferences();
    ui.app.manage_accounts(false);
    press(&mut ui, "+ Add account");
    press(&mut ui, "Self-hosted GitLab");
    press(&mut ui, "Setup guide");
    ui.size = vec2(390.0, 420.0);
    ui.wait("Edit profile → Access → Applications");
    press(&mut ui, "Personal access token");
    ui.wait("Edit profile → Access → Personal access tokens");
    press(&mut ui, "Back to sign-in");
    ui.size = vec2(1200.0, 722.0);
    ui.wait("Sign in with token…");
    assert!(ui.opened_url.is_none());
}

#[test]
fn switching_hosts_and_adding_accounts_resumes_the_clone_on_the_right_login() {
    let mut ui = preferences();
    ui.app.start_clone();
    press(&mut ui, "Self-hosted GitLab");
    ui.wait("https://git.team.example/engineering/tools/Compass.git");
    press(&mut ui, "GitHub");
    ui.wait("https://github.com/alex/Notes.git");
    assert!(!ui.labels.iter().any(|(t, _)| t.contains("Compass")));
    press(&mut ui, "alex/Notes");
    press(&mut ui, "Find project");
    ui.frame(vec![Event::Text("beac".into())]);
    press(&mut ui, "studio/Beacon");
    ui.wait("https://github.com/studio/Beacon.git");
    press(&mut ui, "Manage accounts");
    press(&mut ui, "+ Add account");
    press(&mut ui, "alex");
    ui.frame(vec![Event::Text("jack".into())]);
    press(&mut ui, "Add account");
    ui.wait("@jack");
    assert!(!ui.app.accounts.open);
    assert!(ui.app.clone.busy());
    assert!(!ui.labels.iter().any(|(t, _)| t.contains("studio/Beacon")));
    press(&mut ui, "@jack");
    press(&mut ui, "@alex · Default");
    ui.wait("https://github.com/alex/Notes.git");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.clone.busy());
}

#[test]
fn repository_hook_settings_work_without_a_remote() {
    let mut ui = preferences();
    let root = ui.app.tabs[0].repo.root.clone();
    ui.app.manage_accounts(true);
    press(&mut ui, "Block");
    assert_eq!(
        ui.app.settings.view.git_hooks[&root]["post-checkout"],
        crate::hooks::Policy::Block
    );
    press(&mut ui, "Close");
    ui.app.manage_accounts(true);
    press(&mut ui, "Ask before running");
    assert!(!ui.app.settings.view.git_hooks.contains_key(&root));
}

#[test]
fn active_tab_menu_copies_the_checked_out_path_and_opens_repository_settings() {
    let mut ui = preferences();
    let path = ui.app.tabs[0].repo.root.clone();
    let url = "https://github.com/alex/Notes.git";
    // Metadata only. No fetching or contacting this remote.
    assert!(
        git(&path)
            .args(["remote", "add", "origin", url])
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(path.clone()).unwrap();
    ui.frame(vec![]);
    let arrow = ui
        .ctx
        .read_response(Id::new("worktree tab").with(&path).with("Down"))
        .unwrap()
        .rect
        .center();
    ui.click_at(arrow);
    press(&mut ui, "Copy repository path");
    assert_eq!(ui.copied, Some(path.display().to_string()));
    ui.frame(vec![]);
    ui.click_at(arrow);
    press(&mut ui, "Repository account…");
    ui.wait("Settings");
    ui.wait(&path.display().to_string());
    assert!(ui.app.accounts.open);
    ui.wait(url);
    press(&mut ui, "Add account…");
    ui.wait("Sign in to GitHub");
    press(&mut ui, "Self-hosted GitLab");
    ui.wait("Sign in to GitHub");
    assert!(!ui.labels.iter().any(|(label, _)| label == "Setup guide"));
    press(&mut ui, "Cancel");
    ui.wait(url);
    press(&mut ui, "Choose account…");
    press(&mut ui, "@sam-work");
    press(&mut ui, "Save account");
    assert!(!ui.app.accounts.open);
    assert_eq!(
        ui.app.settings.view.accounts.selection(&path, url),
        (Some("sam-work".into()), true)
    );
    assert_eq!(ui.app.tabs[0].sync.account_endpoint(), Some(url));
}

#[test]
fn dragging_reorders_tabs_and_overflow_keeps_the_add_menu_visible() {
    let mut ui = preferences();
    let mut dirs = vec![];
    for _ in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path());
        ui.app.tabs.push(Session::open(dir.path().into()).unwrap());
        dirs.push(dir);
    }
    let id = Id::new("worktree tab");
    let paths: Vec<_> = ui.app.tabs.iter().map(|t| t.repo.root.clone()).collect();
    let tab = |ui: &BranchUi, i: usize| {
        ui.ctx
            .read_response(id.with(&paths[i]))
            .unwrap()
            .rect
            .center()
    };
    // fast-import leaves these worktrees dirty. Each asynchronous status
    // badge changes the tab width, so measure only once all badges are known.
    let loading = Instant::now();
    while ui.app.tabs.iter().any(|tab| tab.changes.counts().is_none()) {
        assert!(loading.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    ui.frame(vec![]);
    let start = tab(&ui, 0);
    let end = tab(&ui, 2);
    ui.pointer(start, true);
    ui.frame(vec![Event::PointerMoved(end)]);
    ui.frame(vec![]);
    assert_eq!(ui.app.active, 0);
    ui.pointer(end, false);
    assert_eq!(ui.app.active, 2);
    assert_eq!(ui.app.tabs[2].repo.root, paths[0]);
    ui.size = vec2(430., 722.);
    for _ in 0..18 {
        ui.frame(vec![]);
    }
    let add = ui.ctx.read_response(id.with("add")).unwrap().rect;
    assert!(add.right() <= ui.size.x, "{add:?}");
    ui.click_at(add.center());
    press(&mut ui, "Clone repository…");
    ui.wait("Clone repository");
    assert!(ui.app.clone.busy());
    press(&mut ui, "Cancel");
    assert!(!ui.app.clone.busy());
}
