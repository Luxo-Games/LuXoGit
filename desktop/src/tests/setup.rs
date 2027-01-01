use super::*;

fn press(ui: &mut BranchUi, label: &str) {
    for _ in 0..4 {
        ui.frame(vec![]);
    }
    let at = ui.wait(label);
    assert!(Rect::from_min_size(Pos2::ZERO, ui.size).contains(at));
    ui.click_at(at);
}

fn wait_for_report(ui: &mut BranchUi) {
    // Setup can run separate core and account checks on a cold Windows
    // runner. The buttons appear before those external tools finish.
    ui.wait_with_timeout("Git and desktop", Duration::from_secs(60));
}

#[test]
fn first_launch_checks_once_and_continues_without_installing_or_registering() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("setup.json");
    ui.app.tabs.clear();
    ui.size = vec2(760., 480.);
    ui.app.setup = crate::setup::Setup::new(Some(marker.clone()));
    ui.wait("Set up LuXoGit");
    wait_for_report(&mut ui);
    ui.wait("Difftastic (optional)");
    assert!(!marker.exists());
    assert!(ui.opened_url.is_none());
    press(&mut ui, "Continue");
    ui.wait("Open repository…");
    assert!(marker.is_file());
    ui.app.setup = crate::setup::Setup::new(Some(marker));
    ui.wait("Open repository…");
    ui.size = vec2(1024., 940.);
    press(&mut ui, "Check dependencies");
    wait_for_report(&mut ui);
    ui.wait("Difftastic (optional)");
    #[cfg(not(target_os = "macos"))]
    ui.wait("Add LuXoGit to search");
    #[cfg(target_os = "macos")]
    {
        assert!(ui.labels.iter().any(|(s, _)| s.contains("HTTPS")));
        assert!(!ui.labels.iter().any(|(s, _)| matches!(
            s.as_str(),
            "Add LuXoGit to search" | "Install Difftastic" | "Review installation…"
        )));
    }
    press(&mut ui, "Check again");
    wait_for_report(&mut ui);
    ui.wait("Difftastic (optional)");
    press(&mut ui, "Done");
    ui.wait("Open repository…");
}

#[test]
#[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
fn install_difftastic_is_only_offered_for_a_missing_tool() {
    use std::io::{Error, ErrorKind};
    let mut ui = BranchUi::new();
    ui.size = vec2(1200., 1100.);
    ui.app.setup = crate::setup::Setup::new(None);
    wait_for_report(&mut ui);
    for (result, offer) in [
        (Err(Error::from(ErrorKind::NotFound)), true),
        (Ok("tools/difftastic/0.72.0/difft".into()), false),
        (Err(Error::other("Invalid LUXOGIT_DIFFT")), false),
        (Err(Error::other("Incompatible Difftastic")), false),
    ] {
        ui.app.setup.set_difftastic_result(result);
        ui.frame(vec![]);
        assert_eq!(
            ui.labels.iter().any(|(s, _)| s == "Install Difftastic"),
            offer
        );
    }
}

#[test]
fn checking_dependencies_preserves_the_error_and_open_tab() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    for message in [
        "Git could not open the checkout",
        "Push rejected. Fetch and compare the tips.",
        "This folder already exists.",
        "Access denied (403).",
        "Git timed out.",
        "Invalid input at /tmp/git-credential-manager/difft.exe",
        "Sign-in was cancelled or failed. Check Git Credential Manager and the provider settings.",
    ] {
        ui.app.error = Some(message.into());
        ui.wait(message);
        assert!(
            !ui.labels
                .iter()
                .any(|(s, _)| s == "Check dependencies" || s == "Check again")
        );
    }
    use luxogit_core::dependency;
    for message in [
        dependency::GIT,
        dependency::OLD_GIT,
        dependency::CURL,
        dependency::MANAGER_PATH,
        dependency::MANAGER,
    ] {
        ui.app.error = Some(message.into());
        ui.wait(message);
        ui.wait("Check dependencies");
        assert!(!ui.labels.iter().any(|(s, _)| s == "Check again"));
    }
    press(&mut ui, "Check dependencies");
    wait_for_report(&mut ui);
    press(&mut ui, "Done");
    ui.wait(dependency::MANAGER);
    assert_eq!(ui.app.tabs[0].repo.root, root);
    press(&mut ui, "Dismiss");
    ui.click_icon("Plus");
    press(&mut ui, "Check dependencies");
    wait_for_report(&mut ui);
    ui.wait("Check again");
}

fn no_shortcut(ui: &BranchUi) {
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| s == "Check dependencies" || s == "Check again")
    );
    assert!(ui.app.operation.is_none());
}

#[test]
fn rejected_publication_keeps_fetch_and_compare_without_a_setup_scan() {
    let mut ui = BranchUi::new();
    let path = ui.app.tabs[0].repo.root.clone();
    assert!(
        git(&path)
            .args([
                "remote",
                "add",
                "studio",
                "https://git.example/studio/Notes.git"
            ])
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(path).unwrap();
    let tab = &mut ui.app.tabs[0];
    let route = luxogit_core::sync::Routes::read(&tab.repo)
        .unwrap()
        .destination(&tab.repo, "studio", "main", None)
        .unwrap();
    tab.sync.push_failed(
        &route,
        "Push rejected. Fetch and compare the tips.".into(),
        None,
    );
    ui.wait("Fetch and compare");
    no_shortcut(&ui);
    ui.key(Key::Escape, Modifiers::NONE);
    ui.frame(vec![]);
    let tab = &mut ui.app.tabs[0];
    tab.sync
        .push_failed(&route, luxogit_core::dependency::CURL.into(), None);
    ui.wait("Check dependencies");
    ui.wait("Fetch and compare");
}

#[test]
fn setup_preserves_repository_tool_drafts_and_does_not_repeat_the_action() {
    let mut ui = BranchUi::new();
    ui.size = vec2(1280., 960.);
    ui.app.tools.open(&ui.app.tabs[0]);
    ui.app.tools.complete(Err("Invalid remote name".into()));
    ui.wait("Invalid remote name");
    no_shortcut(&ui);
    let name = ui.wait("Remote name");
    ui.click_at(name + vec2(12., 24.));
    ui.frame(vec![Event::Text("keep-my-remote".into())]);
    ui.wait("keep-my-remote");
    ui.app
        .tools
        .complete(Err(luxogit_core::dependency::GIT.into()));
    let root = ui.app.tabs[0].repo.root.clone();
    press(&mut ui, "Check dependencies");
    wait_for_report(&mut ui);
    press(&mut ui, "Check again");
    wait_for_report(&mut ui);
    press(&mut ui, "Done");
    ui.wait("keep-my-remote");
    ui.wait(luxogit_core::dependency::GIT);
    assert_eq!(ui.app.tabs[0].repo.root, root);
    assert!(ui.app.operation.is_none() && !ui.app.tools.running());
}

#[test]
fn clone_collision_keeps_open_existing_without_a_setup_scan() {
    let mut ui = BranchUi::new();
    ui.size = vec2(1280., 960.);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("already-here")).unwrap();
    ui.app.settings.view.clone_parent = Some(dir.path().into());
    ui.app.start_clone();
    press(&mut ui, "git@host:group/project.git");
    ui.frame(vec![Event::Text(
        "https://git.example/group/already-here.git".into(),
    )]);
    ui.wait("already-here");
    press(&mut ui, "Clone & open");
    ui.wait("Open existing…");
    no_shortcut(&ui);
    assert!(!ui.app.clone.transferring());
}
