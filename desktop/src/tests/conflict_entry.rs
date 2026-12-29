use super::*;

#[test]
fn no_unmerged_paths_leaves_normal_changes_open() {
    let mut ui = BranchUi::new();
    let tab = &mut ui.app.tabs[0];
    std::fs::write(tab.repo.root.join("notes.txt"), "unstaged").unwrap();
    tab.changes.open_conflict();
    ui.wait("Unstaged   1");
    assert!(ui.app.tabs[0].changes.editor.is_none());
}

#[test]
fn paused_operation_prefers_text_then_offers_explicit_binary_choices() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| assert!(git(&root).args(args).status().unwrap().success());
    for branch in ["feature/share", "main"] {
        run(&["switch", "-q", branch]);
        std::fs::write(root.join("a.bin"), format!("\0{branch}")).unwrap();
        std::fs::write(
            root.join("toolbar.toml"),
            format!("{branch}\nshared\n{branch} tools\n"),
        )
        .unwrap();
        run(&["add", "a.bin", "toolbar.toml"]);
        run(&["commit", "-qm", "Add binary"]);
    }
    let merge = git(&root)
        .args(["merge", "feature/share"])
        .output()
        .unwrap();
    assert_eq!(merge.status.code(), Some(1));
    let unmerged = || {
        git(&root)
            .args(["ls-files", "-u", "-z"])
            .output()
            .unwrap()
            .stdout
    };
    let before = unmerged();
    let binary = std::fs::read(root.join("a.bin")).unwrap();

    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.app.tabs[0].changes.open_conflict();
    ui.wait("Save result");
    assert_eq!(
        ui.app.tabs[0].changes.editor.as_ref().unwrap().path(),
        Path::new("toolbar.toml")
    );
    ui.wait("1 / 2");
    ui.click("Next");
    ui.wait("2 / 2");
    ui.key(Key::F7, Modifiers::SHIFT);
    ui.wait("1 / 2");
    assert!(!ui.app.tabs[0].changes.editor.as_ref().unwrap().dirty());
    ui.click("Save result");
    ui.wait("Edit result");
    assert!(ui.app.tabs[0].changes.editor.is_none());
    assert_eq!(unmerged(), before);

    // A repeat operation notification may still see both paths in the index.
    // The saved one must never displace the outstanding binary conflict.
    ui.size = vec2(760., 480.);
    ui.app.tabs[0].changes.open_conflict();
    ui.wait("Choose a version");
    let folder = tempfile::tempdir().unwrap();
    let copy = folder.path().join("current.copy");
    ui.ctx
        .data_mut(|d| d.insert_temp(Id::new("test export conflict"), copy.clone()));
    ui.click("Export version…");
    ui.wait(&format!("Exported to {}", copy.display()));
    assert_eq!(std::fs::read(&copy).unwrap(), binary);
    let incoming = folder.path().join("incoming.copy");
    ui.ctx
        .data_mut(|d| d.insert_temp(Id::new("test export conflict"), incoming.clone()));
    let buttons: Vec<_> = ui
        .labels
        .iter()
        .filter(|(label, _)| label == "Export version…")
        .map(|(_, pos)| *pos)
        .collect();
    assert_eq!(buttons.len(), 2);
    assert!(buttons[0].x < buttons[1].x);
    ui.click_at(buttons[1]);
    ui.wait(&format!("Exported to {}", incoming.display()));
    assert_eq!(std::fs::read(&incoming).unwrap(), b"\0feature/share");
    assert_eq!(unmerged(), before);
    ui.click("Save result");
    assert!(!ui.app.tabs[0].changes.editor.as_ref().unwrap().saving());
    assert_eq!(std::fs::read(root.join("a.bin")).unwrap(), binary);
    ui.click("Copy path");
    assert_eq!(
        ui.copied,
        Some(root.join("a.bin").to_string_lossy().into_owned())
    );
    ui.click("Back to Changes");
    let resolve = ui.wait("Resolve");
    assert!(resolve.y > 125. && resolve.y < ui.size.y - 16.);
    assert!(ui.app.tabs[0].changes.editor.is_none());
    ui.pointer(resolve, true);
    assert_eq!(
        ui.labels
            .iter()
            .find(|(text, _)| text == "Resolve")
            .unwrap()
            .1,
        resolve
    );
    ui.pointer(resolve, false);
    ui.click("Use incoming");
    assert_eq!(std::fs::read(root.join("a.bin")).unwrap(), binary);
    ui.click("Save result");
    ui.wait("Edit result");
    assert_eq!(
        std::fs::read(root.join("a.bin")).unwrap(),
        b"\0feature/share"
    );
    assert_eq!(unmerged(), before);
}

fn open_conflict(delete: bool) -> BranchUi {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| assert!(git(&root).args(args).status().unwrap().success());
    for branch in ["feature/share", "main"] {
        run(&["switch", "-q", branch]);
        if delete {
            if branch == "main" {
                break;
            }
            run(&["rm", "--", "toolbar.toml"]);
        } else {
            std::fs::write(root.join("added.txt"), format!("{branch}\n")).unwrap();
            run(&["add", "added.txt"]);
        }
        run(&["commit", "-qm", "Change file"]);
    }
    assert_eq!(
        git(&root)
            .args(["merge", "feature/share"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.app.tabs[0].changes.open_conflict();
    ui
}

#[test]
fn deletion_requires_explicit_confirmation_then_separate_staging() {
    let mut ui = open_conflict(true);
    let root = ui.app.tabs[0].repo.root.clone();
    let file = root.join("toolbar.toml");
    let before = std::fs::read(&file).unwrap();
    ui.click("Use incoming");
    ui.click("Save deletion…");
    ui.click("Cancel");
    ui.wait("Use incoming");
    assert_eq!(std::fs::read(&file).unwrap(), before);
    ui.click("Save deletion…");
    ui.click("Delete file");
    ui.wait("Edit result");
    assert!(!file.exists());
    assert!(
        !git(&root)
            .args(["ls-files", "-u"])
            .output()
            .unwrap()
            .stdout
            .is_empty()
    );
    ui.click("Stage");
    ui.wait("Unstaged   0");
    assert!(
        git(&root)
            .args(["ls-files", "-u"])
            .output()
            .unwrap()
            .stdout
            .is_empty()
    );
}

#[test]
fn text_additions_keep_manual_editing_and_undoable_version_choices() {
    let mut ui = open_conflict(false);
    let root = ui.app.tabs[0].repo.root.clone();
    let file = root.join("added.txt");
    let before = std::fs::read(&file).unwrap();
    ui.wait("Both added");
    ui.click("Save result");
    assert!(!ui.app.tabs[0].changes.editor.as_ref().unwrap().saving());
    ui.click("Use incoming");
    ui.click("Undo");
    ui.click("Redo");
    assert_eq!(std::fs::read(&file).unwrap(), before);
    ui.click("Save result");
    ui.wait("Edit result");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap().trim_end(),
        "feature/share"
    );
    assert!(
        !git(&root)
            .args(["ls-files", "-u", "--", "added.txt"])
            .output()
            .unwrap()
            .stdout
            .is_empty()
    );
}

#[test]
fn chooser_defers_to_external_resolution_for_an_unknown_working_copy() {
    let mut ui = open_conflict(true);
    let file = ui.app.tabs[0].repo.root.join("toolbar.toml");
    std::fs::write(&file, b"another editor").unwrap();
    ui.wait("Could not safely open this conflict");
    assert!(
        ui.labels
            .iter()
            .any(|(label, _)| label.contains("LuXoGit left the working copy untouched."))
    );
    assert!(
        !ui.labels
            .iter()
            .any(|(label, _)| label.contains("confirm deletion"))
    );
    ui.click("Copy details");
    let stages = ui.copied.as_deref().unwrap();
    assert!(stages.contains("toolbar.toml") && stages.contains("100644"));
    assert!(stages.contains("Base") && stages.contains("Current") && !stages.contains("Incoming"));
    assert!(!ui.labels.iter().any(|(label, _)| matches!(
        label.as_str(),
        "Save result" | "Use incoming" | "Use current"
    )));
    ui.click("Copy path");
    assert_eq!(ui.copied, Some(file.to_string_lossy().into_owned()));
    ui.click("Back to Changes");
    ui.wait("Resolve");
    assert_eq!(std::fs::read(&file).unwrap(), b"another editor");
}

fn competing_renames() -> BranchUi {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| assert!(git(&root).args(args).status().unwrap().success());
    for (field, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.org"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
    ] {
        run(&["config", field, value]);
    }
    std::fs::write(root.join("notes.txt"), "shared text for both sides\n").unwrap();
    run(&["add", "notes.txt"]);
    run(&["commit", "-qm", "Notes"]);
    for (branch, name) in [("topic", "manual.txt"), ("main", "guide.txt")] {
        if branch == "topic" {
            run(&["switch", "-qc", branch]);
        } else {
            run(&["switch", "-q", branch]);
        }
        run(&["mv", "notes.txt", name]);
        std::fs::write(
            root.join(name),
            format!("shared text for both sides\n{branch}\n"),
        )
        .unwrap();
        run(&["commit", "-qam", branch]);
    }
    assert_eq!(
        git(&root)
            .args(["merge", "topic"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.app.tabs[0].changes.open_conflict();
    ui.wait("Competing renames");
    ui
}

#[test]
fn competing_rename_reviews_one_group_cancels_then_stages_the_chosen_path() {
    let mut ui = competing_renames();
    let root = ui.app.tabs[0].repo.root.clone();
    let index = || {
        git(&root)
            .args(["ls-files", "--stage", "-z"])
            .output()
            .unwrap()
            .stdout
    };
    let before = index();
    let paths = ["guide.txt", "manual.txt"];
    let files = || paths.map(|p| std::fs::read(root.join(p)).unwrap());
    let original = files();
    ui.wait("Original · notes.txt");
    ui.wait("guide.txt");
    ui.wait("manual.txt");
    ui.wait("2 · main");
    ui.wait("2 · topic");
    ui.click("Incoming path");
    ui.click("Current contents");
    ui.click("Review removals…");
    ui.wait("Keep · manual.txt");
    ui.wait("From · guide.txt");
    ui.wait("Remove · guide.txt");
    ui.wait("Keep the original path absent · notes.txt");
    ui.click("Cancel");
    ui.click("Back to Changes");
    ui.wait("Unstaged   1");
    assert_eq!(files(), original);
    assert_eq!(index(), before);
    ui.click("Resolve");
    ui.click("Incoming path");
    ui.click("Current contents");
    ui.click("Review removals…");
    ui.click("Save result");
    ui.wait("Edit result");
    ui.wait("Unstaged   1");
    assert_eq!(index(), before);
    assert!(!root.join("guide.txt").exists());
    assert_eq!(
        std::fs::read(root.join("manual.txt")).unwrap(),
        b"shared text for both sides\nmain\n"
    );
    ui.click("Stage");
    ui.wait("Unstaged   0");
    assert!(
        git(&root)
            .args(["ls-files", "-u"])
            .output()
            .unwrap()
            .stdout
            .is_empty()
    );
    ui.click("Finish merge");
    ui.wait_for_operation();
    assert!(!root.join(".git/MERGE_HEAD").exists());
    assert_eq!(
        git(&root)
            .args(["show", "HEAD:manual.txt"])
            .output()
            .unwrap()
            .stdout,
        b"shared text for both sides\nmain\n"
    );
}

#[test]
fn competing_rename_can_keep_the_current_path_and_finish_the_merge() {
    let mut ui = competing_renames();
    let root = ui.app.tabs[0].repo.root.clone();
    ui.size = vec2(760., 480.);
    ui.click("Current path");
    ui.click("Incoming contents");
    ui.click("Review removals…");
    ui.wait("Keep · guide.txt");
    ui.wait("Remove · manual.txt");
    ui.click("Save result");
    ui.wait("Edit result");
    assert!(!root.join("manual.txt").exists());
    ui.click("Stage");
    ui.wait("Unstaged   0");
    ui.click("Finish merge");
    ui.wait_for_operation();
    assert_eq!(
        git(&root)
            .args(["show", "HEAD:guide.txt"])
            .output()
            .unwrap()
            .stdout,
        b"shared text for both sides\ntopic\n"
    );
    assert!(!root.join(".git/MERGE_HEAD").exists());
}

#[test]
fn competing_rename_detects_an_external_edit_and_offers_fresh_review() {
    let mut ui = competing_renames();
    let root = ui.app.tabs[0].repo.root.clone();
    ui.click("Current path");
    ui.click("Incoming contents");
    ui.click("Review removals…");
    ui.wait("Keep · guide.txt");
    ui.wait("Remove · manual.txt");
    std::fs::write(root.join("guide.txt"), b"outside changes").unwrap();
    ui.click("Save result");
    ui.click("Start fresh review");
    ui.click("Copy details");
    let details = ui.copied.as_deref().unwrap();
    for path in ["notes.txt", "guide.txt", "manual.txt"] {
        assert!(details.contains(path));
    }
    assert_eq!(
        std::fs::read(root.join("guide.txt")).unwrap(),
        b"outside changes"
    );
    assert!(root.join("manual.txt").exists());
}
