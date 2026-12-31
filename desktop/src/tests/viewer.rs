use super::BranchUi;
use crate::Session;
use eframe::egui::{Event, Key, Modifiers};
use std::fs;

#[test]
fn graph_focus_takes_precedence_over_a_visible_commit_patch() {
    let mut ui = BranchUi::new();
    let tab = &mut ui.app.tabs[0];
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Share")
        .unwrap();
    tab.select(&ui.ctx, row, true);
    let graph = tab.row_id(row);
    ui.wait("+Share");
    ui.app.tabs[0].workspace.focus_graph = true;
    ui.frame(vec![]);
    assert_eq!(ui.ctx.memory(|m| m.focused()), Some(graph));
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in history");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.click("+Share");
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in diff");
}

#[test]
fn branch_comparison_search_is_available_only_while_the_patch_is_visible() {
    let mut ui = BranchUi::new();
    ui.drag(ui.pill("feature/share"), ui.pill("main"));
    ui.click("Merge feature/share into main");
    ui.wait("1 predicted conflict");
    ui.click("toolbar.toml");
    ui.wait("+Share");
    ui.click("‹ Back to history diagram");
    ui.click("Show diff");
    ui.wait("+Share");
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in diff");
    ui.frame(vec![Event::Text("Share".into())]);
    ui.wait("1 / 1");
    ui.click("‹ Back to history diagram");
    ui.wait("Proposed history");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.tabs[0].branches.review.is_none());
}

#[test]
fn image_history_patch_cannot_capture_find_or_swallow_escape() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    ::image::DynamicImage::new_rgb8(7, 5)
        .save(root.join("art.png"))
        .unwrap();
    fs::write(root.join("toolbar.toml"), "New text\n").unwrap();
    for args in [
        &["add", "art.png", "toolbar.toml"][..],
        &["commit", "-qm", "Artwork"],
    ] {
        assert!(super::git(&root).args(args).status().unwrap().success());
    }
    let mut tab = Session::open(root).unwrap();
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Artwork")
        .unwrap();
    tab.select(&ui.ctx, row, true);
    ui.app.tabs[0] = tab;
    ui.click("toolbar.toml");
    ui.wait("+New text");
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in diff");
    ui.click("art.png");
    ui.wait("After · 7 × 5");
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in history");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("After · 7 × 5");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.tabs[0].showing_details());
}

#[test]
fn find_in_unsaved_file_scrolls_repeated_matches_and_escape_restores_the_caret() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let path = root.join("toolbar.toml");
    let text = format!("begin\n{}Café", "line\n".repeat(68));
    fs::write(&path, &text).unwrap();
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.click("1 file · 0 staged");
    ui.click("toolbar.toml");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.click("Full file");
    ui.wait(&text);
    ui.size = eframe::egui::vec2(760., 480.);
    ui.key(Key::End, Modifiers::COMMAND);
    ui.frame(vec![Event::Text(" Café".into())]);
    ui.wait("Unsaved edits");
    let editor = ui.ctx.memory(|m| m.focused()).unwrap();
    ui.key(Key::F, Modifiers::MAC_CMD | Modifiers::COMMAND);
    ui.wait("Find in file");
    ui.frame(vec![Event::Text("Café".into())]);
    ui.wait("1 / 2");
    ui.wait("2");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("2 / 2");
    ui.wait("70");
    ui.key(Key::Enter, Modifiers::SHIFT);
    ui.wait("1 / 2");
    ui.wait("2");
    ui.frame(vec![Event::Text("missing".into())]);
    ui.wait("No results");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("Unsaved edits");
    assert_eq!(ui.ctx.memory(|m| m.focused()), Some(editor));
    ui.frame(vec![Event::Text("!".into())]);
    ui.wait(&text.replacen("begin", "begin Café!", 1));
    assert_eq!(fs::read_to_string(path).unwrap(), text);
    assert!(ui.app.operation.is_none());
}

#[test]
fn find_in_working_diff_tracks_the_selected_side_and_file_without_staging() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let path = root.join("toolbar.toml");
    fs::write(&path, "Staged value\n").unwrap();
    assert!(
        super::git(&root)
            .args(["add", "toolbar.toml"])
            .status()
            .unwrap()
            .success()
    );
    fs::write(&path, "Working value\n").unwrap();
    fs::write(root.join("other.txt"), "Different\n").unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("2 files · 1 staged");
    ui.click("toolbar.toml");
    ui.wait("+Working value");
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in diff");
    ui.frame(vec![Event::Text("Working".into())]);
    ui.wait("1 / 1");
    ui.click("Show staged");
    ui.wait("+Staged value");
    ui.wait("No results");
    ui.click("Show unstaged");
    ui.wait("1 / 1");
    ui.click("other.txt");
    ui.wait("+Different");
    ui.wait("No results");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("+Different");
    assert!(ui.app.operation.is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), "Working value\n");
    assert_eq!(
        super::git(&root)
            .args(["show", ":toolbar.toml"])
            .output()
            .unwrap()
            .stdout,
        b"Staged value\n"
    );
}

#[test]
fn history_patch_focus_searches_only_the_selected_commit_diff() {
    let mut ui = BranchUi::new();
    let tab = &mut ui.app.tabs[0];
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Share")
        .unwrap();
    tab.select(&ui.ctx, row, true);
    ui.click("+Share");
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in diff");
    ui.frame(vec![Event::Text("Share".into())]);
    ui.wait("1 / 1");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("+Share");
    ui.click("toolbar.toml");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("Full file");
    ui.key(Key::F, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("Start".into())]);
    ui.wait("1 / 1");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("Full file");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.tabs[0].viewer.is_none());
}

#[test]
fn history_search_follows_a_new_comparison_parent_in_the_large_viewer() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| assert!(super::git(&root).args(args).status().unwrap().success());
    run(&[
        "merge",
        "-q",
        "--no-commit",
        "--no-ff",
        "-s",
        "ours",
        "feature/share",
    ]);
    fs::write(root.join("toolbar.toml"), "Combined\n").unwrap();
    run(&["add", "toolbar.toml"]);
    run(&["commit", "-qm", "Combine"]);
    let mut tab = Session::open(root).unwrap();
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Combine")
        .unwrap();
    let second = format!("Parent 2   {}", &tab.entries[row].commit.parents[1][..8]);
    tab.select(&ui.ctx, row, true);
    ui.app.tabs[0] = tab;
    ui.click("toolbar.toml");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("Full file");
    ui.wait("-Print");
    ui.key(Key::F, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("Print".into())]);
    ui.wait("1 / 1");
    ui.click("Parent 1");
    ui.click(&second);
    ui.wait("-Share");
    ui.wait("No results");
    ui.wait("Full file");
}

#[test]
fn full_view_follows_working_files_and_keeps_drafts_safe() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    fs::write(root.join("toolbar.toml"), "Print\nExport\n").unwrap();
    fs::write(root.join("notes.md"), "Notes\n").unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("2 files · 0 staged");
    let pos = ui.wait("toolbar.toml");
    ui.click_at(pos);
    ui.click_at(pos);
    ui.wait("Full file");
    ui.wait("+Export");
    ui.click("notes.md");
    ui.wait("+Notes");
    ui.click("Full file");
    ui.wait("Notes\n");
    ui.click("toolbar.toml");
    ui.wait("Print\nExport\n");
    ui.click("Print\nExport\n");
    ui.key(Key::End, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("Draft".into())]);
    ui.wait("Unsaved edits");
    ui.click("Diff");
    ui.wait("Unsaved edits excluded");
    ui.wait("+Export");
    ui.click("Full file");
    ui.wait("Print\nExportDraft\n");
    ui.click("notes.md");
    ui.click("Keep editing");
    ui.wait("Print\nExportDraft\n");
    ui.click("notes.md");
    ui.click("Save and switch");
    ui.wait("Notes\n");
    ui.size = eframe::egui::vec2(760., 480.);
    ui.click("Notes\n");
    ui.frame(vec![Event::Text("Temporary".into())]);
    ui.wait("Unsaved edits");
    ui.click("toolbar.toml");
    ui.click("Discard edits");
    ui.wait("Print\nExportDraft\n");
    assert_eq!(
        fs::read_to_string(root.join("toolbar.toml")).unwrap(),
        "Print\nExportDraft\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("notes.md")).unwrap(),
        "Notes\n"
    );
    assert!(ui.app.operation.is_none());
    ui.click("← Graph");
    assert!(ui.app.tabs[0].viewer.is_none());
}

#[test]
fn history_full_view_switches_files_and_shows_the_selected_commit_diff() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    fs::write(root.join("toolbar.toml"), "Export\n").unwrap();
    fs::write(root.join("notes.md"), "Notes\n").unwrap();
    for args in [&["add", "."][..], &["commit", "-qm", "Two files"]] {
        assert!(super::git(&root).args(args).status().unwrap().success());
    }
    fs::write(root.join("toolbar.toml"), "Edited after commit\n").unwrap();
    let mut tab = Session::open(root).unwrap();
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Two files")
        .unwrap();
    tab.select(&ui.ctx, row, true);
    ui.app.tabs[0] = tab;
    let pos = ui.wait("notes.md");
    ui.click_at(pos);
    ui.click_at(pos);
    ui.wait("Full file");
    ui.wait("+Notes");
    ui.click("toolbar.toml");
    ui.wait("-Print");
    ui.wait("+Export");
    ui.click("notes.md");
    ui.wait("+Notes");
    ui.click("Full file");
    ui.wait("Notes\n");
    ui.click("Layout");
    ui.click("Below");
    ui.click("toolbar.toml");
    ui.wait("Export\n");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.tabs[0].viewer.is_none());
    assert_eq!(ui.app.tabs[0].selected, Some(row));
    ui.wait("+Export");
    ui.click("toolbar.toml");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("Full file");
    ui.wait("-Print");
    ui.wait("+Export");
}

#[test]
fn history_viewer_keeps_blocked_paths_read_only_and_can_create_a_missing_file() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| assert!(super::git(&root).args(args).status().unwrap().success());
    fs::create_dir(root.join("folder")).unwrap();
    fs::write(root.join("folder/child"), "Nested\n").unwrap();
    fs::write(root.join("file"), "Original\n").unwrap();
    fs::write(root.join("missing"), "Recover\n").unwrap();
    run(&["add", "-A"]);
    run(&["commit", "-qm", "Old layout"]);
    fs::remove_file(root.join("folder/child")).unwrap();
    fs::remove_dir(root.join("folder")).unwrap();
    fs::write(root.join("folder"), "Replacement\n").unwrap();
    fs::remove_file(root.join("file")).unwrap();
    fs::create_dir(root.join("file")).unwrap();
    fs::write(root.join("file/other"), "Keep\n").unwrap();
    fs::remove_file(root.join("missing")).unwrap();
    run(&["add", "-A"]);
    run(&["commit", "-qm", "New layout"]);
    let mut tab = Session::open(root.clone()).unwrap();
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Old layout")
        .unwrap();
    tab.workspace.prefs.tree = true;
    tab.select(&ui.ctx, row, true);
    ui.app.tabs[0] = tab;
    ui.click("file");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.click("Full file");
    for (name, text) in [("file", "Original\n"), ("child", "Nested\n")] {
        ui.click(name);
        ui.wait(text);
        ui.wait("Read only · Path unavailable");
        for action in [
            "Create working copy",
            "Edit working copy",
            "Restore this version…",
        ] {
            assert!(!ui.labels.iter().any(|(label, _)| label == action));
        }
        ui.frame(vec![Event::Text("Wrong".into())]);
        ui.key(Key::S, Modifiers::COMMAND);
        ui.wait(text);
        assert!(!ui.app.tabs[0].viewer.as_ref().unwrap().dirty());
    }
    ui.click("missing");
    ui.wait("Recover\n");
    ui.click("Create working copy");
    ui.wait("Unsaved edits");
    ui.key(Key::S, Modifiers::COMMAND);
    ui.wait("Saved to disk");
    assert_eq!(fs::read(root.join("missing")).unwrap(), b"Recover\n");
    assert_eq!(fs::read(root.join("folder")).unwrap(), b"Replacement\n");
    assert_eq!(fs::read(root.join("file/other")).unwrap(), b"Keep\n");
    run(&["diff", "--cached", "--quiet"]);
}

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
    ui.click("Full file");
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
    assert!(ui.close_cancelled());
    ui.wait("File edits · toolbar.toml");
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(ui.app.active, 1);
    assert!(ui.close_cancelled());
    ui.click("Review");
    assert_eq!(ui.app.active, 0);
    ui.click(&second.file_name().unwrap().to_string_lossy());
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
    ui.wait("1 file · 0 staged");
}

#[test]
fn restore_from_history_requires_a_fresh_preview_and_leaves_staging_alone() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let path = root.join("toolbar.toml");
    fs::write(&path, "Staged\n").unwrap();
    assert!(
        super::git(&root)
            .args(["add", "toolbar.toml"])
            .status()
            .unwrap()
            .success()
    );
    fs::write(&path, "Disk\n").unwrap();
    let mut tab = Session::open(root.clone()).unwrap();
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Share")
        .unwrap();
    tab.select(&ui.ctx, row, true);
    ui.app.tabs[0] = tab;
    ui.click("toolbar.toml");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.click("Full file");
    ui.size = eframe::egui::vec2(760., 480.);
    ui.click("Restore this version…");
    ui.wait("- Disk   · LF");
    ui.wait("+ Share   · LF");
    ui.click("Cancel");
    ui.wait("Edit working copy");
    assert_eq!(fs::read(&path).unwrap(), b"Disk\n");
    ui.click("Restore this version…");
    ui.wait("- Disk   · LF");
    fs::write(&path, "External\n").unwrap();
    ui.click("Restore working file");
    ui.wait("Compare again");
    assert_eq!(fs::read(&path).unwrap(), b"External\n");
    ui.click("Compare again");
    ui.wait("- External   · LF");
    ui.click("Restore working file");
    ui.wait("Restored to disk · staging unchanged");
    assert_eq!(fs::read(&path).unwrap(), b"Share\n");
    assert_eq!(
        super::git(&root)
            .args(["show", ":toolbar.toml"])
            .output()
            .unwrap()
            .stdout,
        b"Staged\n"
    );
    ui.key(Key::Escape, Modifiers::NONE);
    ui.size = eframe::egui::vec2(1340., 720.);
    ui.click("1 file · 1 staged");
    ui.click("toolbar.toml");
    ui.wait("-Staged");
    ui.wait("+Share");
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
    ui.click("1 file · 1 staged");
    ui.click("Summary");
    ui.frame(vec![Event::Text("Commit Share".into())]);
    let row = |ui: &mut BranchUi, index| {
        ui.wait("Partial");
        let p = ui
            .labels
            .iter()
            .filter(|(s, _)| s == "toolbar.toml")
            .nth(index)
            .unwrap()
            .1;
        ui.click_at(p);
        ui.click_at(p);
    };
    row(&mut ui, 0);
    ui.wait("Full file");
    ui.wait("+Export");
    ui.wait("Show staged");
    ui.click("Full file");
    ui.wait("Working copy · main");
    ui.click("Print\nShare\nExport\n");
    ui.key(Key::End, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("Preview".into())]);
    ui.wait("Unsaved edits");
    assert!(ui.close_cancelled());
    ui.wait("Review 2 unsaved drafts");
    ui.click("Keep working");

    // A second editor wins the disk write. Keep both versions recoverable
    // through the actual viewer controls, including keyboard Undo.
    fs::write(&toolbar, "External write\n").unwrap();
    ui.key(Key::S, Modifiers::COMMAND);
    ui.click("Copy draft");
    let copy = ui.copied.take().unwrap();
    assert!(copy.contains("Preview"));
    ui.click("Reload from disk");
    ui.wait("Disk changes");
    ui.click("Your draft");
    ui.click("Keep editing");
    ui.click("Reload from disk");
    ui.click("Discard draft and reload");
    ui.wait("External write\n");
    ui.key(Key::Z, Modifiers::COMMAND);
    ui.wait(&copy.replace("\r\n", "\n"));
    assert_eq!(fs::read_to_string(&toolbar).unwrap(), "External write\n");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.click("Save and close");
    let started = std::time::Instant::now();
    while ui.app.tabs[0].viewer.is_some() {
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        ui.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    ui.wait("Commit Share");
    row(&mut ui, 1);
    ui.wait("Full file");
    ui.wait("+Share");
    ui.click("Full file");
    ui.wait("Staged · read-only");
    ui.wait("Print\nShare\n");
    ui.click("Diff");
    ui.wait("+Share");
    ui.click("Show unstaged");
    ui.wait("Show staged");
    ui.click("Show staged");
    ui.wait("+Share");
    ui.click("Full file");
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
