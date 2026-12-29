use super::*;

fn press(ui: &mut BranchUi, label: &str) {
    for _ in 0..4 {
        ui.frame(vec![]);
    }
    let at = ui.wait(label);
    assert!(Rect::from_min_size(Pos2::ZERO, ui.size).contains(at));
    ui.click_at(at);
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
    ui.wait("Git and desktop");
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
    ui.wait("Difftastic (optional)");
    ui.wait("Add LuXoGit to search");
    press(&mut ui, "Check again");
    ui.wait("Difftastic (optional)");
    press(&mut ui, "Done");
    ui.wait("Open repository…");
}

#[test]
fn checking_dependencies_preserves_the_error_and_open_tab() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    ui.app.error = Some("Git could not open the checkout".into());
    press(&mut ui, "Check dependencies");
    ui.wait("Git and desktop");
    press(&mut ui, "Done");
    ui.wait("Git could not open the checkout");
    assert_eq!(ui.app.tabs[0].repo.root, root);
    press(&mut ui, "Dismiss");
    ui.click_icon("Plus");
    press(&mut ui, "Check dependencies");
    ui.wait("Check again");
}
