use super::BranchUi;
use crate::Session;
use eframe::egui::{Event, Key, Modifiers};
use std::fs;

#[test]
fn history_viewer_switches_to_the_current_copy_and_preserves_a_tab_draft() {
    let mut ui = BranchUi::new();
    let another = BranchUi::new();
    let second = another.app.tabs[0].repo.root.clone();
    ui.app.tabs.push(Session::open(second.clone()).unwrap());
    let first = ui.app.tabs[0].repo.root.clone();
    let tab = &mut ui.app.tabs[0];
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Share")
        .unwrap();
    tab.select(&ui.ctx, row, true);
    let pos = ui.wait("toolbar.toml");
    ui.click_at(pos);
    ui.click_at(pos);
    ui.wait("Edit working copy");
    ui.wait("Share\n");
    ui.click("Edit working copy");
    ui.wait("Working copy · main");
    ui.click("Print\n");
    ui.key(Key::End, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("Draft".into())]);
    ui.wait("Unsaved edits");
    ui.click(&second.file_name().unwrap().to_string_lossy());
    assert_eq!(ui.app.active, 1);
    ui.click(&first.file_name().unwrap().to_string_lossy());
    assert_eq!(ui.app.active, 0);
    ui.wait("Unsaved edits");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("Save and close");
    ui.wait("Discard edits");
    ui.click("Keep editing");
    ui.key(Key::S, Modifiers::COMMAND);
    ui.wait("Saved to disk");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.tabs[0].viewer.is_none());
    assert_eq!(ui.app.tabs[0].selected, Some(row));
    let disk = fs::read_to_string(first.join("toolbar.toml")).unwrap();
    assert!(disk.contains("Print") && disk.contains("Draft"));
    assert!(!disk.contains("Share"));
    ui.wait("Working Changes     1 file · 0 staged");
}

#[test]
fn changes_viewer_keeps_the_staged_snapshot_and_commit_message() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let toolbar = root.join("toolbar.toml");
    fs::write(&toolbar, "Print\nShare\n").unwrap();
    assert!(
        super::git(&root)
            .args(["add", "toolbar.toml"])
            .status()
            .unwrap()
            .success()
    );
    fs::write(&toolbar, "Print\nShare\nExport\n").unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("Working Changes     1 file · 1 staged");
    ui.click("Summary");
    ui.frame(vec![Event::Text("Commit Share".into())]);
    let row = |ui: &mut BranchUi, index| {
        ui.wait("Partial  toolbar.toml");
        let p = ui
            .labels
            .iter()
            .filter(|(s, _)| s == "Partial  toolbar.toml")
            .nth(index)
            .unwrap()
            .1;
        ui.click_at(p);
        ui.click_at(p);
    };
    row(&mut ui, 1);
    ui.wait("Working copy · main");
    ui.click("Print\nShare\nExport\n");
    ui.key(Key::End, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("Preview".into())]);
    ui.wait("Unsaved edits");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.click("Save and close");
    let started = std::time::Instant::now();
    while ui.app.tabs[0].viewer.is_some() {
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        ui.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    ui.wait("Commit Share");
    row(&mut ui, 0);
    ui.wait("Staged · read-only");
    ui.wait("Print\nShare\n");
    ui.click("Edit working copy");
    ui.wait("Working copy · main");
    let saved = fs::read_to_string(toolbar).unwrap();
    assert!(saved.contains("Preview"));
    ui.wait(&saved);
    assert_eq!(
        super::git(&root)
            .args(["show", ":toolbar.toml"])
            .output()
            .unwrap()
            .stdout,
        b"Print\nShare\n"
    );
}
