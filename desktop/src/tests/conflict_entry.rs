use super::*;

#[test]
fn staged_sequence_results_reopen_from_a_row_or_an_unchanged_path() {
    use luxogit_core::{
        ResolutionSource,
        tools::{Action, Sequence},
    };
    for keep_current in [true, false] {
        let mut ui = BranchUi::new();
        ui.size.y = 1040.;
        let root = ui.app.tabs[0].repo.root.clone();
        let run = |args: &[&str]| {
            let out = git(&root).args(args).output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
        };
        run(&["config", "core.autocrlf", "false"]);
        run(&["config", "user.name", "Folio Tester"]);
        run(&["config", "user.email", "folio@example.org"]);
        run(&["config", "commit.gpgSign", "false"]);
        run(&["switch", "feature/share"]);
        let first = run(&["rev-parse", "HEAD"]);
        std::fs::write(root.join("tail.txt"), "unrelated\n").unwrap();
        run(&["add", "tail.txt"]);
        run(&["commit", "-qm", "Second pick"]);
        let second = run(&["rev-parse", "HEAD"]);
        run(&["switch", "main"]);
        let repo = Repository::open(&root).unwrap();
        let result = Action::Sequence(Sequence::CherryPick(vec![first, second]))
            .review(&repo)
            .unwrap()
            .apply(&repo)
            .unwrap();
        assert!(result.contains("Paused"), "{result}");
        let path = Path::new("toolbar.toml");
        let editor = repo.resolution(path).unwrap();
        let draft: &str = if keep_current {
            &editor.current
        } else {
            "Print\nShare\n"
        };
        repo.save_resolution(&editor, draft).unwrap();
        ui.app.tabs[0] = Session::open(root.clone()).unwrap();
        ui.app.tabs[0].changes.open = true;
        ui.wait("0 unresolved · 1 saved awaiting staging");
        ui.click("Stage");
        ui.wait_for_operation("Stage");
        ui.wait("Unstaged   0");
        let (changes, reviewed, replay) = crate::changes::Changes::read(&repo, None).unwrap();
        assert_eq!(
            changes.resolution_source,
            Some(ResolutionSource::CherryPickSequence)
        );
        assert_eq!(changes.files.len(), usize::from(!keep_current));
        assert_eq!(reviewed.saved, [path]);
        assert!(reviewed.pending.is_empty() && replay.is_none());

        // The freshly opened tab has no editor state from before staging.
        ui.app.tabs[0] = Session::open(root.clone()).unwrap();
        ui.app.tabs[0].changes.open = true;
        if keep_current {
            ui.wait("Staged   0");
            ui.click("Edit result   toolbar.toml");
        } else {
            ui.wait("Staged   1");
            ui.click("toolbar.toml");
            ui.wait("Edit result");
            ui.key(Key::Enter, Modifiers::NONE);
        }
        ui.wait("Save result");
        ui.wait("0 unresolved · 0 saved awaiting staging");
        ui.click("Copy draft");
        assert_eq!(ui.copied.take().as_deref(), Some(draft));
        ui.click(draft);
        ui.key(Key::A, Modifiers::COMMAND);
        ui.frame(vec![Event::Text("Revised\n".into())]);
        ui.click("Save result");
        ui.wait("0 unresolved · 1 saved awaiting staging");
        assert_eq!(run(&["show", ":toolbar.toml"]), draft.trim_end());
        assert_eq!(
            std::fs::read_to_string(root.join(path)).unwrap(),
            "Revised\n"
        );
        ui.click("Stage");
        ui.wait_for_operation("Stage");
        ui.wait("Unstaged   0");
        assert_eq!(run(&["show", ":toolbar.toml"]), "Revised");
        assert!(!root.join("tail.txt").exists());
    }
}

fn hunk_conflict(current: &str, incoming: &str, crlf: bool) -> (BranchUi, PathBuf) {
    use super::staging_keys::output;
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let file = root.join("toolbar.toml");
    output(&ui, &["config", "core.autocrlf", &crlf.to_string()]);
    for (branch, lines) in [("feature/share", incoming), ("main", current)] {
        output(&ui, &["switch", branch]);
        std::fs::write(&file, lines).unwrap();
        output(&ui, &["commit", "-qam", "Edit conflict"]);
    }
    let merge = git(&root)
        .args(["merge", "feature/share"])
        .output()
        .unwrap();
    assert_eq!(merge.status.code(), Some(1));
    ui.size = vec2(790., 720.);
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.app.tabs[0].changes.open_conflict();
    (ui, file)
}

#[test]
fn empty_current_hunk_preserves_worktree_endings_and_incoming_final_newline() {
    use super::staging_keys::output;
    for incoming in ["a\nb\n", "a\nb", "a\r\nb\r\n", "a\r\nb"] {
        let (mut ui, file) = hunk_conflict("", incoming, incoming.contains('\r'));
        let unresolved = output(&ui, &["ls-files", "-su"]);
        let marked = std::fs::read(&file).unwrap();
        ui.wait("Use deletion");
        ui.click("Use hunk");
        ui.click("Copy draft");
        assert_eq!(ui.copied.take().as_deref(), Some(incoming));
        assert_eq!(std::fs::read(&file).unwrap(), marked);
        assert_eq!(output(&ui, &["ls-files", "-su"]), unresolved);
        ui.click("Save result");
        ui.wait("Edit result");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), incoming);
        assert_eq!(output(&ui, &["ls-files", "-su"]), unresolved);
    }
}

#[test]
fn choosing_a_hunk_is_one_undoable_draft_edit_before_explicit_save() {
    use super::staging_keys::output;
    let text = |first: &str, last: &str| {
        format!("head\n{first}\n{}{last}\n", "shared\n".repeat(16)).replace('\n', "\r\n")
    };
    let original = text("red\nblue", "keep");
    let incoming = text("one\ntwo\nthree", "other");
    let (mut ui, file) = hunk_conflict(&original, &incoming, true);
    let unresolved = output(&ui, &["ls-files", "-su"]);
    let disk = std::fs::read(&file).unwrap();
    let copy = |ui: &mut BranchUi| {
        ui.click("Copy draft");
        ui.copied.take().unwrap()
    };
    let buttons = |ui: &mut BranchUi| {
        let left = ui.wait("Use hunk");
        let right = ui
            .labels
            .iter()
            .find(|(t, pos)| t == "Use hunk" && pos.x > left.x && pos.y == left.y)
            .unwrap()
            .1;
        (left, right)
    };
    assert_eq!(copy(&mut ui), original);
    // Move from the footer and press in the same frame on a scrollable source.
    let (left, right) = buttons(&mut ui);
    ui.click_at(right);
    let chosen = text("one\ntwo\nthree", "keep");
    assert_eq!(copy(&mut ui), chosen);
    assert_eq!(buttons(&mut ui), (left, right));
    ui.click("Undo");
    assert_eq!(copy(&mut ui), original);
    ui.click_at(left); // Choosing the same hunk must keep Redo available.
    assert_eq!(copy(&mut ui), original);
    ui.click("Redo");
    assert_eq!(copy(&mut ui), chosen);
    ui.key(Key::F7, Modifiers::NONE);
    ui.wait("2 / 2");
    let second = buttons(&mut ui);
    ui.click_at(second.1);
    assert_eq!(copy(&mut ui), incoming);
    assert_eq!(buttons(&mut ui), second);
    ui.click("Undo");
    ui.key(Key::F7, Modifiers::SHIFT);
    ui.wait("1 / 2");
    assert_eq!(buttons(&mut ui), (left, right));
    assert_eq!(copy(&mut ui), chosen);
    assert_eq!(std::fs::read(&file).unwrap(), disk);
    assert_eq!(output(&ui, &["ls-files", "-su"]), unresolved);
    ui.click("Save result");
    ui.wait("Edit result");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), chosen);
    assert_eq!(output(&ui, &["ls-files", "-su"]), unresolved);
}

#[test]
fn navigation_counts_files_not_hunks_and_never_stages_or_replaces_a_live_draft() {
    let mut ui = BranchUi::new();
    ui.size.y = 1040.;
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| {
        let out = git(&root).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    for branch in ["feature/share", "main"] {
        run(&["switch", "-q", branch]);
        std::fs::create_dir_all(root.join("tree")).unwrap();
        std::fs::write(
            root.join("toolbar.toml"),
            format!("{branch}\nshared\n{branch} tools\n"),
        )
        .unwrap();
        std::fs::write(root.join("tree/extra.txt"), format!("{branch}\n")).unwrap();
        std::fs::write(root.join("z.bin"), format!("\0{branch}")).unwrap();
        if branch == "feature/share" {
            for n in 0..5 {
                std::fs::write(root.join(format!("clean-{n}")), "clean").unwrap();
            }
        }
        run(&["add", "."]);
        run(&["commit", "-qm", "Prepare conflicts"]);
    }
    let head = run(&["rev-parse", "HEAD"]);
    assert_eq!(
        git(&root)
            .args(["merge", "feature/share"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    let initial = run(&["ls-files", "-su"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.app.tabs[0].workspace.prefs.collapse_folders = true;
    ui.app.tabs[0].changes.open_conflict();
    ui.wait("Save result");
    ui.wait("3 unresolved · 0 saved awaiting staging");
    ui.key(Key::F7, Modifiers::NONE);
    ui.wait("2 / 2");
    ui.wait("3 unresolved · 0 saved awaiting staging");
    ui.click("Save result");
    ui.wait("2 unresolved · 1 saved awaiting staging");
    ui.wait("Edit result");
    ui.click_icon("Filter");
    ui.click("Filter paths");
    ui.frame(vec![Event::Text("clean-".into())]);
    ui.wait("Unstaged   0 of 3 visible");
    ui.key(Key::N, Modifiers::ALT);
    ui.wait("Both added");
    ui.wait("Path filter cleared");
    assert_eq!(
        ui.app.tabs[0].changes.editor.as_ref().unwrap().path(),
        Path::new("tree/extra.txt")
    );
    assert_eq!(run(&["ls-files", "-su"]), initial);
    assert_eq!(run(&["rev-parse", "HEAD"]), head);
    ui.click("Use incoming");
    ui.click("Copy draft");
    let draft = ui.copied.take().unwrap();
    assert!(draft.contains("feature/share"));
    run(&["add", "toolbar.toml"]);
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("2 unresolved · 0 saved awaiting staging");
    ui.click("Copy draft");
    assert_eq!(ui.copied.take(), Some(draft));
    ui.click("Save result");
    ui.wait("1 unresolved · 1 saved awaiting staging");
    ui.wait("extra.txt");
    ui.click("Next unresolved file");
    ui.wait("Choose a version");
    ui.click("Use incoming");
    ui.click("Save result");
    ui.wait("0 unresolved · 2 saved awaiting staging");
    ui.click("Review saved results");
    ui.wait("Edit result");
    assert!(!run(&["ls-files", "-u", "--", "tree/extra.txt"]).is_empty());
    assert!(!run(&["ls-files", "-u", "--", "z.bin"]).is_empty());
    run(&["add", "tree/extra.txt", "z.bin"]);
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("Unstaged   0");
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| s == "Review saved results" || s == "Next unresolved file")
    );
    assert!(ui.app.tabs[0].changes.editor.is_none());
    assert_eq!(run(&["rev-parse", "HEAD"]), head);
}

#[test]
fn external_edits_invalidate_a_saved_result_and_staging_removes_the_conflict() {
    let mut ui = open_conflict(false);
    let root = ui.app.tabs[0].repo.root.clone();
    ui.click("Use incoming");
    ui.click("Save result");
    ui.wait("1 unresolved · 1 saved awaiting staging");
    std::fs::write(root.join("added.txt"), "edited outside\n").unwrap();
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("2 unresolved · 0 saved awaiting staging");
    ui.wait("Resolve");
    assert!(ui.app.tabs[0].changes.editor.is_none());
    assert!(
        git(&root)
            .args(["add", "--", "added.txt"])
            .status()
            .unwrap()
            .success()
    );
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("1 unresolved · 0 saved awaiting staging");
    assert!(ui.app.tabs[0].changes.editor.is_none());
    ui.click("Next unresolved file");
    ui.wait("Save result");
    assert_eq!(
        ui.app.tabs[0].changes.editor.as_ref().unwrap().path(),
        Path::new("toolbar.toml")
    );
    assert_eq!(
        std::fs::read(root.join("added.txt")).unwrap(),
        b"edited outside\n"
    );
}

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
    ui.wait("1 unresolved · 0 saved awaiting staging");
    assert_eq!(files(), original);
    assert_eq!(index(), before);
    ui.click("Resolve");
    ui.click("Incoming path");
    ui.click("Current contents");
    ui.click("Review removals…");
    ui.click("Save result");
    ui.wait("Edit result");
    ui.wait("Unstaged   1");
    ui.wait("0 unresolved · 1 saved awaiting staging");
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
    ui.wait_for_operation("Finish merge");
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
    ui.wait_for_operation("Finish merge");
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
