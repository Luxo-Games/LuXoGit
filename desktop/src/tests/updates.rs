use super::*;

fn press(ui: &mut BranchUi, label: &str) {
    for _ in 0..4 {
        ui.frame(vec![]);
    }
    let pos = ui.wait(label);
    assert!(Rect::from_min_size(Pos2::ZERO, ui.size).contains(pos));
    ui.click_at(pos);
}

#[test]
fn updates_open_from_both_views_and_download_only_on_request() {
    let mut ui = BranchUi::new();
    ui.app.updates = crate::updates::tests::example();
    ui.size = vec2(760., 480.);
    press(&mut ui, "Update available");
    ui.wait("Restore the active worktree.");
    assert!(ui.opened_url.is_none());
    press(&mut ui, "Download in browser");
    let suffix = if cfg!(windows) {
        "win64.zip"
    } else {
        "linux-x86_64.tar.gz"
    };
    assert_eq!(
        ui.opened_url.take().unwrap(),
        format!("https://updates.example.org/desktop/LuXoGit-v0.1.0-alpha.10-{suffix}")
    );
    press(&mut ui, "Copy SHA-256");
    assert_eq!(
        ui.copied.take().unwrap(),
        if cfg!(windows) { "a" } else { "b" }.repeat(64)
    );
    ui.size = vec2(1280., 720.);
    press(&mut ui, "Later");
    assert!(!ui.app.updates.notify());
    assert!(!ui.app.accounts.open);
    assert_eq!(ui.app.tabs.len(), 1);
    ui.app.tabs.clear();
    press(&mut ui, "Updates…");
    press(&mut ui, "Resume reminder");
    press(&mut ui, "Done");
    press(&mut ui, "Update available");
    press(&mut ui, "Skip this version");
    assert!(!ui.app.updates.notify());
    press(&mut ui, "Updates…");
    press(&mut ui, "Undo skip");
    press(&mut ui, "Check automatically every day");
    press(&mut ui, "Stable");
    assert!(!ui.app.updates.notify());
    assert!(ui.opened_url.is_none());
}
