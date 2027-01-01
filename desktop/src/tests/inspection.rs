use super::*;
use crate::workspace::{Dock, View};

fn inspect_then_follow_tip(ui: &mut BranchUi, root: &Path) -> String {
    fixture(root);
    // Put the two-file merge on page two and leave an empty comparison at the tip.
    for subject in ["New tip", "Empty tip"] {
        assert!(
            git(root)
                .args(["commit", "-q", "--allow-empty", "-m", subject])
                .status()
                .unwrap()
                .success()
        );
    }
    let mut tab = Session::open(root.into()).unwrap();
    tab.load_more(&ui.ctx);
    wait_for_page(&mut tab, &ui.ctx);
    assert_eq!(tab.entries[257].commit.subject, "Revision 4");
    let merge = tab.entries[257].commit.id.clone();
    tab.select(&ui.ctx, 257, true);
    tab.top = 243.;
    ui.app.tabs[0] = tab;
    ui.click("toolbar.toml");
    ui.wait("+toolbar entry 000");

    let tab = &mut ui.app.tabs[0];
    tab.follow(&ui.ctx, tab.entries[0].commit.id.clone());
    // Reload just the first page so Back has to fetch the inspected merge.
    let mut fresh = Session::open(root.into()).unwrap();
    fresh.restore(&ui.ctx, tab);
    *tab = fresh;
    ui.wait("No changes in this comparison.");
    merge
}

fn refresh_during_jump(ui: &mut BranchUi) {
    ui.key(Key::F5, Modifiers::NONE);
    let start = Instant::now();
    while ui.app.opening.is_some() {
        assert!(start.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn back_across_refresh_restores_the_selected_file_patch_and_commit_actions() {
    for refresh in [false, true] {
        let mut ui = BranchUi::new();
        let dir = tempfile::tempdir().unwrap();
        let merge = inspect_then_follow_tip(&mut ui, dir.path());
        ui.app.tabs[0].back(&ui.ctx);
        let deliver = ui.app.tabs[0].hold_history_page();
        if refresh {
            refresh_during_jump(&mut ui);
        }
        assert_eq!(deliver(), !refresh);
        let tab = &mut ui.app.tabs[0];
        wait_for_page(tab, &ui.ctx);
        assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, merge);
        let inspector = tab.inspector.as_ref().unwrap();
        assert_eq!(inspector.commit_id(), merge);
        assert_eq!(
            inspector.inspection().file.unwrap().0,
            Path::new("config/toolbar.toml")
        );
        ui.wait(&merge[..8]);
        ui.wait("+toolbar entry 000");
        ui.click_icon("Copy");
        assert_eq!(ui.copied.as_deref(), Some(merge.as_str()));
    }
}

#[test]
fn parent_jump_across_refresh_keeps_the_destination_and_one_back_entry() {
    for (refresh, scoped) in [(false, false), (true, false), (true, true)] {
        let mut ui = BranchUi::new();
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path());
        let mut tab = Session::open(dir.path().into()).unwrap();
        if scoped {
            tab.choose_scope(&ui.ctx, Some("refs/heads/main".into()));
            wait_for_page(&mut tab, &ui.ctx);
        }
        assert_eq!(tab.entries.len(), 256);
        let merge = tab.entries[255].commit.id.clone();
        let parent = tab.entries[255].commit.parents[1].clone();
        let scope = tab.find.scope.clone();
        tab.select(&ui.ctx, 255, true);
        tab.top = 240.;
        tab.follow(&ui.ctx, parent.clone());
        let deliver = tab.hold_history_page();
        ui.app.tabs[0] = tab;
        if refresh {
            refresh_during_jump(&mut ui);
        }
        assert_eq!(deliver(), !refresh);
        let tab = &mut ui.app.tabs[0];
        wait_for_page(tab, &ui.ctx);
        assert_eq!(tab.find.scope, scope);
        assert_eq!(tab.selected, Some(256));
        assert_eq!(tab.entries[256].commit.id, parent);
        assert_eq!(tab.inspector.as_ref().unwrap().commit_id(), parent);
        assert_eq!(tab.workspace.view, View::Details);
        assert_eq!(tab.find.trail.len(), 1);
        assert!(!tab.seeking());
        ui.wait(&parent[..8]);
        ui.click("← Back");
        ui.wait(&merge[..8]);
        let tab = &ui.app.tabs[0];
        assert_eq!(tab.selected, Some(255));
        assert_eq!(tab.inspector.as_ref().unwrap().commit_id(), merge);
        assert_eq!(tab.find.scope, scope);
        assert!(tab.find.trail.is_empty());
    }
}

#[test]
fn refreshed_jump_can_be_cancelled_and_a_pending_scope_keeps_history_mode() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let mut tab = Session::open(dir.path().into()).unwrap();
    let parent = tab.entries[255].commit.parents[1].clone();
    tab.select(&ui.ctx, 255, true);
    tab.follow(&ui.ctx, parent.clone());
    let stale = tab.hold_history_page();
    let mut fresh = Session::open(dir.path().into()).unwrap();
    fresh.restore(&ui.ctx, &mut tab);
    drop(tab);
    assert!(!stale());
    let deliver = fresh.hold_history_page();
    ui.app.tabs[0] = fresh;
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.tabs[0].seeking());
    assert!(deliver());
    let tab = &mut ui.app.tabs[0];
    wait_for_page(tab, &ui.ctx);
    assert!(tab.inspector.is_none());
    assert_ne!(tab.selected, Some(256));
    tab.choose_scope(&ui.ctx, Some("refs/heads/side".into()));
    let mut refreshed = Session::open(dir.path().into()).unwrap();
    refreshed.restore(&ui.ctx, tab);
    wait_for_page(&mut refreshed, &ui.ctx);
    assert_eq!(refreshed.find.scope.as_deref(), Some("refs/heads/side"));
    assert_eq!(
        refreshed.entries[refreshed.selected.unwrap()].commit.id,
        parent
    );
    assert_eq!(refreshed.workspace.view, View::History);
    assert!(refreshed.inspector.is_none());
}

#[test]
fn back_across_refresh_with_cancelled_or_missing_target_clears_unrelated_details() {
    for cancel in [true, false] {
        let mut ui = BranchUi::new();
        let dir = tempfile::tempdir().unwrap();
        inspect_then_follow_tip(&mut ui, dir.path());
        let tab = &mut ui.app.tabs[0];
        let missing = "f".repeat(40);
        if !cancel {
            tab.find.trail.back_mut().unwrap().id = missing.clone();
        }
        tab.back(&ui.ctx);
        let old_page = tab.hold_history_page();
        let mut fresh = Session::open(dir.path().into()).unwrap();
        fresh.restore(&ui.ctx, tab);
        *tab = fresh;
        assert!(!old_page());
        let deliver = tab.hold_history_page();
        if cancel {
            ui.key(Key::Escape, Modifiers::NONE);
        }
        assert!(deliver());
        let tab = &mut ui.app.tabs[0];
        wait_for_page(tab, &ui.ctx);
        assert_eq!(tab.missing, (!cancel).then_some(missing));
        assert!(tab.selected.is_none());
        assert!(tab.inspector.is_none());
        assert_eq!(tab.workspace.view, View::History);
    }
}

#[test]
fn drag_copies_commit_and_working_patches_without_staging() {
    let mut ui = BranchUi::new();
    let tab = &mut ui.app.tabs[0];
    let head = (0..tab.entries.len())
        .find(|&i| Some(&tab.entries[i].commit.id) == tab.repo.head.as_ref())
        .unwrap();
    tab.select(&ui.ctx, head, true);
    let copy = |ui: &mut BranchUi, first: &str, last: &str| {
        let start = ui.wait(first) - vec2(29., 0.);
        let end = ui.wait(last) + vec2(65., 0.);
        ui.pointer(start, true);
        ui.frame(vec![Event::PointerMoved(end)]);
        ui.pointer(end, false);
        ui.frame(vec![Event::Copy]);
        ui.copied.take()
    };
    assert_eq!(
        copy(&mut ui, "-Start", "+Print").as_deref(),
        Some("-Start\n+Print")
    );
    ui.click("+Print");
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Copy]);
    assert_eq!(ui.copied.take().as_deref(), Some("-Start\n+Print"));

    let path = ui._dir.path();
    std::fs::write(path.join("toolbar.toml"), "Print\nCafé\n\tShare\n").unwrap();
    ui.app.tabs[0] = Session::open(path.into()).unwrap();
    ui.click("1 file · 0 staged");
    ui.click("toolbar.toml");
    assert_eq!(
        copy(&mut ui, "+Café", "+\tShare").as_deref(),
        Some("+Café\n+\tShare")
    );
    let pos = ui.wait("+Café");
    ui.context(pos);
    ui.click("Copy selection");
    assert_eq!(ui.copied.take().as_deref(), Some("+Café\n+\tShare"));
    assert!(ui.app.operation.is_none());
    ui.click("+Café");
    ui.wait("Partial");
}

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
fn working_images_compare_head_index_and_disk_and_refresh_only_the_modified_side() {
    use ::image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    use std::{fs, io::Cursor};

    for (name, format) in [
        ("art.png", ImageFormat::Png),
        ("art.jpg", ImageFormat::Jpeg),
    ] {
        let mut ui = BranchUi::new();
        let root = ui.app.tabs[0].repo.root.clone();
        let file = root.join(name);
        let picture = |width, color| {
            let mut data = Cursor::new(Vec::new());
            DynamicImage::ImageRgb8(RgbImage::from_pixel(width, 10, Rgb(color)))
                .write_to(&mut data, format)
                .unwrap();
            data.into_inner()
        };
        let red = picture(10, [255, 0, 0]);
        let green = picture(20, [0, 255, 0]);
        let blue = picture(30, [0, 0, 255]);
        fs::write(&file, &red).unwrap();
        run(&ui, &["add", name]);
        run(&ui, &["commit", "-qm", "Red"]);
        fs::write(&file, &green).unwrap();
        run(&ui, &["add", name]);
        fs::write(&file, &blue).unwrap();
        ui.app.tabs[0] = Session::open(root.clone()).unwrap();
        ui.click("1 file · 1 staged");
        ui.click(name);
        ui.wait("Index · 20 × 10");
        ui.wait("Working copy · 30 × 10");
        ui.click("+");
        ui.wait("125%");
        ui.click("Fit");
        ui.wait("100%");
        ui.click("Show staged");
        ui.wait("HEAD · 10 × 10");
        ui.wait("Index · 20 × 10");
        assert_eq!(fs::read(&file).unwrap(), blue);
        ui.click("Show unstaged");
        ui.wait("Working copy · 30 × 10");
        fs::write(&file, picture(40, [20, 20, 20])).unwrap();
        ui.wait("Working copy · 40 × 10");
        ui.wait("Index · 20 × 10");
        fs::write(&file, b"broken image").unwrap();
        ui.wait("Working copy · invalid PNG or JPEG");
        ui.wait("Stage");
        fs::remove_file(&file).unwrap();
        ui.wait("Working copy · absent");
        ui.wait("Index · 20 × 10");
        assert_eq!(
            git(&root)
                .args(["show", &format!(":{name}")])
                .output()
                .unwrap()
                .stdout,
            green
        );
        assert_eq!(
            git(&root)
                .args(["show", &format!("HEAD:{name}")])
                .output()
                .unwrap()
                .stdout,
            red
        );
    }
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

#[test]
fn browse_filters_available_paths_when_an_old_blob_is_missing() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path();
    std::fs::write(root.join("same.txt"), "offline\n").unwrap();
    run(&ui, &["add", "same.txt"]);
    run(&ui, &["commit", "-qm", "Available"]);
    std::fs::write(root.join("toolbar.toml"), "Latest\n").unwrap();
    run(&ui, &["commit", "-qam", "Later"]);
    run(&ui, &["config", "uploadpack.allowFilter", "true"]);
    run(
        &ui,
        &["clone", "--no-local", "--filter=blob:none", ".", "partial"],
    );
    let mut tab = Session::open(root.join("partial")).unwrap();
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Available")
        .unwrap();
    tab.select(&ui.ctx, row, true);
    ui.app.tabs[0] = tab;
    ui.wait("+offline");
    ui.click("Browse");
    ui.wait("2 of 2 tracked paths");
    ui.click("Unavailable locally · toolbar.toml");
    ui.wait("This file is unavailable locally. Retrieve it in Git, then reopen Browse.");
    ui.click("‹ Back");
    ui.click("Filter all tracked paths");
    ui.frame(vec![Event::Text("SAME".into())]);
    ui.wait("1 of 2 tracked paths");
    // Both the inspector underneath and Browse show this name.
    let row = ui
        .labels
        .iter()
        .rev()
        .find(|(t, _)| t == "same.txt")
        .unwrap()
        .1;
    ui.click_at(row);
    ui.wait("    1   offline");
    let missing = git(ui._dir.path())
        .args([
            "-C",
            "partial",
            "--no-lazy-fetch",
            "cat-file",
            "-e",
            "HEAD~:toolbar.toml",
        ])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
}

#[test]
fn browse_blame_explains_shallow_lines_and_restores_patch_navigation_after_deepening() {
    let mut ui = BranchUi::new();
    run(&ui, &["commit", "--allow-empty", "-qm", "Unrelated"]);
    std::fs::write(ui._dir.path().join("toolbar.toml"), "Print\nEdited\n").unwrap();
    run(&ui, &["commit", "-qam", "Edit"]);
    run(&ui, &["clone", "--no-local", "--depth=2", ".", "shallow"]);
    let browse = |ui: &mut BranchUi| {
        let mut tab = Session::open(ui._dir.path().join("shallow")).unwrap();
        tab.select(&ui.ctx, 0, true);
        ui.app.tabs[0] = tab;
        ui.wait("+Edited");
        ui.click("Browse");
        ui.wait("1 of 1 tracked path");
        ui.click("Blame");
        ui.wait("Select a line to inspect its last change.");
    };
    let line = |ui: &BranchUi, text: &str, author: &str| {
        ui.labels
            .iter()
            .find(|(t, _)| t.ends_with(text) && t.contains(author))
            .unwrap()
            .1
    };
    browse(&mut ui);
    ui.wait(
        "Blame cannot verify the marked lines in this shallow clone. Run git fetch --deepen=1 and refresh history.",
    );
    ui.click_at(line(&ui, "Print", "Shallow"));
    ui.wait("Line 1 · Last change unknown at this boundary.");
    assert!(!ui.labels.iter().any(|(t, _)| t == "Open patch"));
    ui.click_at(line(&ui, "Edited", "Folio Tester"));
    ui.wait("Open patch");
    ui.click("Done");
    run(&ui, &["-C", "shallow", "fetch", "--deepen=2"]);
    browse(&mut ui);
    assert!(!ui.labels.iter().any(|(t, _)| t.contains("Shallow")));
    ui.click_at(line(&ui, "Print", "Folio Tester"));
    ui.click("Open patch");
    ui.wait("+Print");
}

#[test]
fn browse_history_and_blame_keep_the_inspected_file_and_checkout() {
    let mut ui = BranchUi::new();
    let tab = &mut ui.app.tabs[0];
    let head = tab.repo.head.clone().unwrap();
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.id == head)
        .unwrap();
    tab.select(&ui.ctx, row, true);
    ui.wait("+Print");
    ui.click("Browse");
    ui.wait("1 of 1 tracked path");
    ui.click("File history");
    ui.wait("2 changes · following renames");
    let old = ui.labels.iter().rev().find(|(t, _)| t == "Open").unwrap().1;
    ui.click_at(old);
    ui.wait("    1   Start");
    ui.click("Blame");
    ui.wait("Select a line to inspect its last change.");
    let pos = ui
        .labels
        .iter()
        .find(|(t, _)| t.contains("Folio Tester") && t.ends_with("Start"))
        .unwrap()
        .1;
    ui.click_at(pos);
    ui.click("Open patch");
    ui.wait("+Start");
    ui.click("‹ Back");
    ui.wait("Open patch");
    ui.click("‹ Back");
    ui.wait("2 changes · following renames");
    ui.click("Done");
    ui.wait("+Print");
    assert!(!ui.app.tabs[0].find.busy());
    assert_eq!(ui.app.tabs[0].selected, Some(row));
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&head));
}

#[test]
fn reflog_recovery_keeps_checkout_and_search_filters_exclude_subject_matches() {
    let mut ui = BranchUi::new();
    let lost = ui.app.tabs[0].repo.head.clone().unwrap();
    run(&ui, &["reset", "--hard", "HEAD~1"]);
    run(&ui, &["commit", "-q", "--allow-empty", "-m", "Print"]);
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    let head = ui.app.tabs[0].repo.head.clone().unwrap();
    ui.key(Key::F, Modifiers::COMMAND);
    ui.click("Filters");
    ui.click("Literal text added or removed · case sensitive");
    ui.frame(vec![Event::Text("Print".into())]);
    ui.wait("No matching commits");
    ui.click("Reflog");
    let recover = format!("HEAD@{{2}}   {}   commit: Print", &lost[..8]);
    ui.wait(&recover);
    ui.click(&recover);
    ui.click("New local branch name");
    ui.frame(vec![Event::Text("recovery".into())]);
    ui.click("Create recovery branch");
    ui.wait("recovery");
    let repo = luxogit_core::Repository::open(ui._dir.path()).unwrap();
    assert_eq!(repo.branch.as_deref(), Some("refs/heads/main"));
    assert_eq!(repo.head.as_ref(), Some(&head));
    assert!(
        repo.refs
            .iter()
            .any(|r| r.short() == "recovery" && r.tip == lost)
    );
}

#[test]
fn png_diff_shows_both_dimensions_and_a_common_zoom() {
    let mut ui = BranchUi::new();
    for (width, height) in [(7, 5), (11, 6)] {
        ::image::DynamicImage::new_rgb8(width, height)
            .save(ui._dir.path().join("button.png"))
            .unwrap();
        run(&ui, &["add", "button.png"]);
        run(&ui, &["commit", "-qm", "Button"]);
    }
    let mut tab = Session::open(ui._dir.path().into()).unwrap();
    let row = (0..tab.entries.len())
        .find(|&i| Some(&tab.entries[i].commit.id) == tab.repo.head.as_ref())
        .unwrap();
    tab.select(&ui.ctx, row, true);
    ui.app.tabs[0] = tab;
    ui.wait("Before · 7 × 5");
    ui.wait("After · 11 × 6");
    ui.click("+");
    ui.wait("125%");
    ui.click("Fit");
    ui.wait("100%");
}
