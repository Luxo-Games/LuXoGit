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
        ui.wait("Sign in with token…");
        ui.wait("Application ID for browser sign-in");
        ui.wait("Browser…");
        press(&mut ui, "Public GitLab Application ID");
        ui.frame(vec![Event::Text("demo-client".into())]);
        ui.wait("demo-client");
        press(&mut ui, "Cancel");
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
    ui.wait("demo-client");
    ui.wait("mila");
    ui.wait(host);
    press(&mut ui, "Token guide");
    ui.wait("Create a personal access token");
    ui.key(Key::Escape, Modifiers::NONE);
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
    press(&mut ui, "GitHub");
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
    ui.wait("Sign in with token…");
    assert!(ui.opened_url.is_none());
}

#[test]
fn compact_gitlab_guide_keeps_navigation_visible() {
    let mut ui = preferences();
    ui.app.manage_accounts(false);
    press(&mut ui, "+ Add account");
    press(&mut ui, "GitHub");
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
