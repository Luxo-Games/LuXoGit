use super::*;
use crate::workspace::{Dock, View};

fn run(ui: &BranchUi, args: &[&str]) {
    let output = git(ui._dir.path()).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn commit_description_is_readable_and_copyable_across_inspector_layouts() {
    let mut ui = BranchUi::new();
    let body = "Keep the toolbar readable.\n\n  Preserve indentation and accents · café";
    run(
        &ui,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "Describe the toolbar",
            "-m",
            body,
        ],
    );
    let mut tab = Session::open(ui._dir.path().into()).unwrap();
    let head = tab.repo.head.clone().unwrap();
    let initial = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.parents.is_empty())
        .unwrap();
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.id == head)
        .unwrap();
    tab.select(&ui.ctx, row, true);
    ui.app.tabs[0] = tab;
    ui.wait("No changes in this comparison.");
    for (dock, view) in [
        (Dock::Beside, View::Details),
        (Dock::Below, View::Details),
        (Dock::Below, View::Files),
    ] {
        let tab = &mut ui.app.tabs[0];
        tab.dock(&ui.ctx, dock);
        tab.workspace.view = view;
        ui.wait("→");
        ui.click("Keep the toolbar readable.");
        ui.wait(body);
        ui.copied = None;
        ui.click("Copy description");
        assert_eq!(ui.copied.as_deref(), Some(body));
        assert_eq!(ui.app.tabs[0].selected, Some(row));
    }
    ui.app.tabs[0].select(&ui.ctx, initial, true);
    ui.wait("Initial files");
    ui.wait("toolbar.toml");
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| s == "Keep the toolbar readable.")
    );
}

#[test]
fn renamed_files_match_both_names_and_show_the_destination_on_a_narrow_list() {
    let mut ui = BranchUi::new();
    let dir = "some/exceptionally/deep/folder/for/toolbar/files";
    std::fs::create_dir_all(ui._dir.path().join(dir)).unwrap();
    run(&ui, &["mv", "toolbar.toml", &format!("{dir}/actions.toml")]);
    std::fs::write(ui._dir.path().join("notes.md"), "Notes\n").unwrap();
    run(&ui, &["add", "notes.md"]);
    run(&ui, &["commit", "-qm", "Rename toolbar"]);
    let mut tab = Session::open(ui._dir.path().into()).unwrap();
    tab.workspace.prefs.tree = false;
    ui.size = vec2(1340., 720.);
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Rename toolbar")
        .unwrap();
    tab.select(&ui.ctx, row, true);
    ui.app.tabs[0] = tab;
    ui.wait("Renamed");
    ui.wait("actions.toml");
    ui.click_icon("Find");
    ui.frame(vec![Event::Text("TOOLBAR.TOML".into())]);
    ui.wait("1 of 2 files");
    ui.click("actions.toml");
    ui.wait("rename from toolbar.toml");
    ui.click_icon("Tree");
    ui.wait("actions.toml");
    ui.click_icon("List");
    ui.wait("actions.toml");
    ui.click("TOOLBAR.TOML");
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("files\\actions.toml".into())]);
    ui.wait("1 of 2 files");
    ui.wait("rename from toolbar.toml");
}

#[test]
fn binary_size_comes_from_the_selected_revision_even_after_deletion() {
    let mut ui = BranchUi::new();
    let file = "résumé sample.bin";
    std::fs::write(ui._dir.path().join(file), [1, 0, 3, 4, 5]).unwrap();
    run(&ui, &["add", file]);
    run(&ui, &["commit", "-qm", "Add binary"]);
    run(&ui, &["rm", "-q", file]);
    run(&ui, &["commit", "-qm", "Remove binary"]);
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    for (subject, caption) in [
        ("Add binary", "File size · 5 bytes"),
        ("Remove binary", "Before deletion · 5 bytes"),
    ] {
        let tab = &mut ui.app.tabs[0];
        let row = (0..tab.entries.len())
            .find(|&i| tab.entries[i].commit.subject == subject)
            .unwrap();
        tab.select(&ui.ctx, row, true);
        ui.wait("Binary file · BIN");
        ui.wait(caption);
        ui.click(file);
        ui.key(Key::Enter, Modifiers::NONE);
        assert!(ui.app.tabs[0].viewer.is_none());
    }
}
