use super::staging_keys::{output, undo_last};
use super::*;
use crate::{resume::Resume, workspace::View};
use std::fs;

fn enable(ui: &mut BranchUi, file: &Path) {
    (ui.app.resume, ui.app.closed, ui.app.error) = Resume::load(Some(file.to_owned()));
}

pub(super) fn restart(ui: &mut BranchUi, file: &Path, path: Option<&Path>) {
    ui.app.tabs.clear();
    ui.app.active = 0;
    ui.app.exit = Default::default();
    ui.app.opening = path.map(|path| Opening::read(None, path.to_owned()));
    enable(ui, file);
    let start = Instant::now();
    while ui.app.resume.restoring() || ui.app.opening.is_some() {
        assert!(start.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(6));
    }
}

fn roots(ui: &BranchUi) -> Vec<&Path> {
    ui.app
        .tabs
        .iter()
        .map(|tab| tab.repo.root.as_path())
        .collect()
}

pub(super) fn message(ui: &mut BranchUi, summary: &str, description: &str) {
    ui.app.tabs[ui.app.active].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text(summary.into())]);
    ui.click("Description (optional)");
    ui.frame(vec![Event::Text(description.into())]);
    ui.wait(description);
}

#[test]
fn comparison_progress_resumes_exact_patches_per_worktree() {
    let mut ui = BranchUi::new();
    ui.size = vec2(1380., 960.);
    let root = ui.app.tabs[0].repo.root.clone();
    let saved = tempfile::tempdir().unwrap();
    let profile = saved.path().join("graph.json");
    let linked = saved.path().join("linked");
    let run = |args: &[&str]| {
        let out = git(&root).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    run(&["switch", "feature/share"]);
    fs::write(root.join("alpha.txt"), "alpha").unwrap();
    fs::write(root.join("binary.bin"), b"a\0b").unwrap();
    fs::write(root.join("extra.txt"), "extra").unwrap();
    fs::write(root.join("new.txt"), "rename").unwrap();
    run(&["add", "."]);
    run(&["commit", "-qm", "New files"]);
    run(&["switch", "main"]);
    fs::write(root.join("old.txt"), "rename").unwrap();
    run(&["add", "."]);
    run(&["commit", "-qm", "Old file"]);
    run(&[
        "worktree",
        "add",
        "--detach",
        linked.to_str().unwrap(),
        "HEAD",
    ]);
    let snapshot = || {
        (
            run(&["show-ref"]),
            run(&["symbolic-ref", "HEAD"]),
            fs::read(root.join(".git/index")).unwrap(),
            fs::read(root.join("toolbar.toml")).unwrap(),
            fs::read(root.join("old.txt")).unwrap(),
        )
    };
    let before = snapshot();
    let compare = |ui: &mut BranchUi| {
        let source = ui.pill("feature/share");
        let target = ui.pill("main");
        ui.drag(source, target);
        ui.click("Compare branches");
        ui.wait("Tip diff");
    };
    let reopen = |ui: &mut BranchUi, path: &Path| {
        ui.app.settings.view = crate::profile::Profile::load(&profile).unwrap();
        let session = if path == root {
            "main.json"
        } else {
            "linked.json"
        };
        restart(ui, &saved.path().join(session), Some(path));
        assert_eq!(roots(ui).len(), 1);
        assert_eq!(
            roots(ui)[0].canonicalize().unwrap(),
            path.canonicalize().unwrap()
        );
        ui.wait("feature/share");
        compare(ui);
    };
    reopen(&mut ui, &root);
    ui.wait("0 of 5 reviewed");
    ui.click("binary.bin");
    ui.wait("0 of 5 reviewed");
    ui.click("Mark reviewed");
    ui.wait("1 of 5 reviewed");
    ui.click("old.txt → new.txt");
    ui.click("Mark reviewed");
    ui.wait("2 of 5 reviewed");
    ui.click_icon("List");
    ui.wait("2 of 5 reviewed");
    ui.click("Unreviewed only");
    ui.wait("3 of 5 files");
    for path in ["alpha.txt", "extra.txt", "toolbar.toml"] {
        ui.wait(path);
    }
    ui.click("Mark unreviewed");
    ui.wait("1 of 5 reviewed");
    ui.wait("4 of 5 files");
    ui.wait("old.txt → new.txt");
    ui.click("Mark reviewed");
    ui.wait("2 of 5 reviewed");
    ui.click("Incoming files");
    ui.wait("0 of 5 reviewed");
    ui.click("Target changes");
    ui.wait("0 of 2 reviewed");
    ui.click("Tip diff");
    ui.wait("2 of 5 reviewed");
    ui.click("Swap sides");
    ui.wait("0 of 5 reviewed");
    ui.click("Close");
    ui.app.settings.view.save(&profile).unwrap();
    assert!(!fs::read_to_string(&profile).unwrap().contains("binary.bin"));
    reopen(&mut ui, &linked);
    ui.wait("0 of 5 reviewed");
    ui.click("Close");
    reopen(&mut ui, &root);
    ui.wait("2 of 5 reviewed");
    ui.click("binary.bin");
    ui.wait("Mark unreviewed");
    ui.click("Clear marks");
    ui.wait("0 of 5 reviewed");
    ui.size = vec2(760., 480.);
    ui.wait("Unreviewed only");
    ui.click("Mark reviewed");
    ui.wait("1 of 5 reviewed");
    ui.click("Clear marks");
    ui.wait("0 of 5 reviewed");
    ui.size = vec2(1380., 960.);
    ui.click("Close");
    assert_eq!(before, snapshot());
    ui.app.settings.view.save(&profile).unwrap();
    reopen(&mut ui, &root);
    ui.wait("0 of 5 reviewed");
    ui.click("alpha.txt");
    ui.click("Mark reviewed");
    ui.wait("1 of 5 reviewed");
    ui.click("Close");
    ui.app.settings.view.save(&profile).unwrap();
    run(&["commit", "-q", "--allow-empty", "-m", "New target tip"]);
    reopen(&mut ui, &root);
    ui.wait("0 of 5 reviewed");
    assert!(ui.app.operation.is_none());
}

#[test]
fn denied_keychain_retry_recovers_linked_drafts_without_mutating_the_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let linked = dir.path().join("linked");
    let run = |path: &Path, args: &[&str]| {
        let out = git(path).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
    };
    run(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            linked.to_str().unwrap(),
            "feature/share",
        ],
    );
    for path in [&root, &linked] {
        fs::write(path.join("toolbar.toml"), "staged\n").unwrap();
        run(path, &["add", "toolbar.toml"]);
        fs::write(path.join("toolbar.toml"), "unstaged\n").unwrap();
    }
    let checkout = || {
        [&root, &linked].map(|path| {
            let git_dir = PathBuf::from(run(path, &["rev-parse", "--absolute-git-dir"]));
            (
                run(path, &["rev-parse", "HEAD"]),
                fs::read(git_dir.join("HEAD")).unwrap(),
                fs::read(git_dir.join("index")).unwrap(),
                fs::read(path.join("toolbar.toml")).unwrap(),
            )
        })
    };
    let before = checkout();
    enable(&mut ui, &file);
    ui.app.tabs.push(Session::open(linked.clone()).unwrap());
    let saved = [
        ("Private main", "First line\nSecond line", "main"),
        ("Private linked", "Other line\nMore text", "feature/share"),
    ];
    for (i, (summary, body, _)) in saved.iter().enumerate() {
        ui.app.active = i;
        message(&mut ui, summary, body);
    }
    ui.app.save_session().unwrap();
    let drafts = ui.app.resume.draft_dir().unwrap();
    let ciphertext = || {
        let mut files = fs::read_dir(&drafts)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect::<Vec<_>>();
        files.sort();
        files
            .into_iter()
            .map(|path| fs::read(path).unwrap())
            .collect::<Vec<_>>()
    };
    let start = Instant::now();
    while ui.app.tabs.iter().any(|tab| {
        !crate::changes::DraftStore::has_saved(&drafts, &tab.repo.root)
            || tab.changes.pending_draft_write()
    }) {
        assert!(start.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    let encrypted = ciphertext();
    assert_eq!(encrypted.len(), 2);
    for bytes in &encrypted {
        let record: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        assert!(record["encrypted_v1"].is_string());
        assert!(!String::from_utf8_lossy(bytes).contains("Private "));
    }

    // Simulate interruption, with no quit sheet or explicit final save.
    ui.app.tabs.clear();
    ui.app.active = 0;
    enable(&mut ui, &file);
    ui.app.resume.drafts.deny_keychain_once(&ui.ctx);
    ui.wait("Retry");
    assert!(
        ui.labels
            .iter()
            .any(|(s, _)| s.contains("macOS Keychain") && s.contains("only in memory"))
    );
    let start = Instant::now();
    while ui.app.resume.restoring() {
        assert!(start.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    assert_eq!(ui.app.tabs.len(), 2);
    assert_eq!(ui.app.active, 1);
    message(&mut ui, "During denial", "New line\nStill here");
    assert!(ui.app.finish_messages(true).is_err());
    assert_eq!(ciphertext(), encrypted);
    assert!(!fs::read_to_string(&file).unwrap().contains("During denial"));
    ui.click("Retry");
    ui.wait("Review saved draft");
    assert_eq!(
        ui.app.tabs[1].changes.message_draft().as_deref(),
        Some("During denial\n\nNew line\nStill here")
    );
    for (i, (summary, body, branch)) in saved.iter().enumerate() {
        ui.app.active = i;
        ui.wait("Review saved draft");
        ui.click("Review saved draft");
        ui.wait(summary);
        ui.wait(body);
        let origin = format!("Saved on {branch} · {}", &before[i].0[..8]);
        assert!(ui.labels.iter().any(|(s, _)| s.starts_with(&origin)));
        ui.click(if i == 0 {
            "Restore draft"
        } else {
            "Keep aside"
        });
    }
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some("Private main\n\nFirst line\nSecond line")
    );
    ui.app.finish_messages(true).unwrap();
    restart(&mut ui, &file, None);
    ui.wait("Next draft  1/2");
    ui.click("Review saved draft");
    ui.wait("Private linked");
    ui.wait("Restore draft");
    ui.click("Restore draft");
    assert_eq!(
        ui.app.tabs[1].changes.message_draft().as_deref(),
        Some("Private linked\n\nOther line\nMore text")
    );
    ui.wait("Review saved draft");
    ui.click("Review saved draft");
    ui.wait("During denial");
    ui.wait("New line\nStill here");
    ui.click("Keep aside");
    assert!(ui.app.operation.is_none());
    assert_eq!(checkout(), before);
}

#[test]
fn keep_review_commit_and_discard_drafts_in_separate_worktrees() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let linked = dir.path().join("linked");
    assert!(
        git(&root)
            .args(["worktree", "add", "-q"])
            .arg(&linked)
            .arg("feature/share")
            .status()
            .unwrap()
            .success()
    );
    for (field, value) in [("user.name", "Test"), ("user.email", "test@example.org")] {
        assert!(
            git(&root)
                .args(["config", field, value])
                .status()
                .unwrap()
                .success()
        );
    }
    fs::write(root.join("new"), "staged").unwrap();
    assert!(git(&root).args(["add", "new"]).status().unwrap().success());
    restart(&mut ui, &file, Some(&root));
    restart(&mut ui, &file, Some(&linked));
    ui.app.active = 0;
    message(&mut ui, "First summary", "Line one\nLine two");
    ui.app.active = 1;
    message(&mut ui, "Second summary", "Other\nMore");
    assert!(ui.close_cancelled());
    ui.click("Keep drafts and quit");
    assert!(ui.app.exit == crate::exit::State::Approved);
    assert!(!fs::read_to_string(&file).unwrap().contains("summary"));
    restart(&mut ui, &file, None);
    for (index, expected) in [
        (0, "First summary\n\nLine one\nLine two"),
        (1, "Second summary\n\nOther\nMore"),
    ] {
        ui.app.active = index;
        ui.wait("Summary");
        ui.click("Review saved draft");
        ui.wait(expected.lines().next().unwrap());
        if index == 1 {
            ui.click("Discard saved draft");
            assert!(ui.app.tabs[index].changes.message_draft().is_none());
            continue;
        }
        ui.click("Restore draft");
        ui.wait("First summary");
        assert_eq!(
            ui.app.tabs[index].changes.message_draft().as_deref(),
            Some(expected)
        );
        ui.click("First summary");
        ui.key(Key::Enter, Modifiers::COMMAND);
        ui.wait_for_operation("Ctrl+Enter to commit");
        assert!(
            String::from_utf8_lossy(
                &git(&root)
                    .args(["log", "-1", "--format=%B"])
                    .output()
                    .unwrap()
                    .stdout
            )
            .starts_with(expected)
        );
    }
    restart(&mut ui, &file, None);
    for i in 0..2 {
        ui.app.active = i;
        ui.frame(vec![]);
        assert!(ui.app.tabs[i].changes.message_draft().is_none());
        assert!(!ui.labels.iter().any(|(s, _)| s == "Review saved draft"));
    }
}

#[test]
fn live_branch_switch_sets_aside_both_messages_and_never_submits_on_review() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    enable(&mut ui, &file);
    let run = |args: &[&str]| {
        let out = git(&root).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    let state = || {
        (
            run(&["show-ref", "--head"]),
            run(&["ls-files", "-s"]),
            fs::read(root.join("new")).unwrap(),
        )
    };
    // The final commit is made by the application, outside the fixture's git -c settings.
    run(&["config", "user.name", "Folio Tester"]);
    run(&["config", "user.email", "folio@example.org"]);
    run(&["config", "commit.gpgsign", "false"]);
    message(&mut ui, "For main only", "First line\nSecond line");
    run(&["switch", "-q", "feature/share"]);
    fs::write(root.join("new"), "staged").unwrap();
    run(&["add", "new"]);
    let before = state();
    ui.key(Key::F5, Modifiers::NONE);
    ui.wait("Review draft");
    ui.click("Summary");
    ui.key(Key::Z, Modifiers::COMMAND);
    ui.key(Key::Enter, Modifiers::COMMAND);
    assert!(ui.app.operation.is_none());
    assert!(ui.app.tabs[0].changes.message_draft().is_none());
    ui.click("Review draft");
    ui.wait("Keep aside");
    assert!(
        ui.labels
            .iter()
            .any(|(s, _)| s.contains("Saved on main") && s.contains("feature/share"))
    );
    ui.click("Keep aside");
    assert_eq!(before, state());
    message(&mut ui, "On share", "A different draft");
    run(&["switch", "-q", "main"]);
    ui.wait_for_branch("main");
    let before = state();
    ui.click("Review draft");
    ui.wait("For main only");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.tabs[0].changes.message_draft().is_none());
    assert_eq!(before, state());
    ui.click("Review draft");
    ui.click("Use here");
    ui.wait("For main only");
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some("For main only\n\nFirst line\nSecond line")
    );
    assert_eq!(before, state());
    assert!(ui.close_cancelled());
    ui.click("Keep drafts and quit");
    restart(&mut ui, &file, None);
    ui.click("Review saved draft");
    ui.wait("On share");
    ui.click("Restore draft");
    ui.wait("A different draft");
    assert!(!ui.app.tabs[0].sync.is_commit_push());
    assert_eq!(before, state());
    ui.click("On share");
    ui.key(Key::Enter, Modifiers::COMMAND);
    ui.wait_for_operation("Ctrl+Enter to commit");
    assert!(ui.app.error.is_none(), "{:?}", ui.app.error);
    assert!(run(&["log", "-1", "--format=%B"]).starts_with(b"On share\n\nA different draft"));
    ui.click("Review saved draft");
    ui.wait("For main only");
}

#[test]
fn in_app_checkout_and_detaching_at_the_same_commit_start_empty() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    message(&mut ui, "Ordinary draft", "One\nTwo");
    ui.app.tabs[0].changes.open = false;
    ui.frame(vec![]);
    let source = ui.pill("feature/share");
    ui.click_at(source);
    ui.click_at(source);
    ui.wait_for_operation("Checkout branch from graph");
    ui.wait_for_branch("feature/share");
    ui.click("Review draft");
    ui.click("Use here");
    ui.wait("One\nTwo");
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some("Ordinary draft\n\nOne\nTwo")
    );
    assert!(
        git(&root)
            .args(["switch", "-q", "--detach", "HEAD"])
            .status()
            .unwrap()
            .success()
    );
    ui.wait("Review draft");
    assert!(ui.app.tabs[0].changes.message_draft().is_none());
    ui.click("Review draft");
    ui.wait("Use here");
    assert!(
        ui.labels
            .iter()
            .any(|(s, _)| s.contains("Saved on feature/share") && s.contains("Detached HEAD"))
    );
}

#[test]
fn committing_on_detached_head_does_not_set_aside_the_submitted_message() {
    let mut ui = BranchUi::new();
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
    run(&["config", "user.name", "Folio Tester"]);
    run(&["config", "user.email", "folio@example.org"]);
    run(&["config", "commit.gpgsign", "false"]);
    run(&["switch", "-q", "--detach", "HEAD"]);
    fs::write(root.join("new"), "staged").unwrap();
    run(&["add", "new"]);
    let original = run(&["rev-parse", "HEAD"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    message(&mut ui, "Detached commit", "Only once");
    ui.key(Key::Enter, Modifiers::COMMAND);
    ui.wait_for_operation("Ctrl+Enter on detached HEAD");
    assert!(ui.app.error.is_none(), "{:?}", ui.app.error);
    assert_ne!(run(&["rev-parse", "HEAD"]), original);
    assert!(run(&["log", "-1", "--format=%B"]).starts_with(b"Detached commit\n\nOnly once"));
    let tab = &ui.app.tabs[0];
    assert!(tab.repo.branch.is_none());
    assert!(!tab.changes.has_commit_draft());
    assert!(!ui.close_cancelled());
}

const ORIGINAL: &str = "Original draft\n\nFirst line\nSecond line";

fn refresh_changes(ui: &mut BranchUi) {
    let tab = &mut ui.app.tabs[0];
    tab.changes.open = true;
    tab.changes.refresh(&ui.ctx, &tab.repo);
}

#[track_caller]
fn displace_draft(
    ui: &mut BranchUi,
    file: &Path,
    merge: bool,
    undo_action: &'static str,
) -> String {
    let root = ui.app.tabs[0].repo.root.clone();
    let print = ui.commit_id("Print");
    let start = ui.commit_id("Start");
    // The test Git helper ignores system config. Keep the desktop's abort
    // checkout on the fixture's LF convention on Windows too.
    output(ui, &["config", "core.autocrlf", "false"]);
    output(ui, &["config", "user.name", "Test"]);
    output(ui, &["config", "user.email", "test@example.org"]);
    output(ui, &["config", "commit.gpgsign", "false"]);
    if merge {
        fs::write(root.join("extra"), "Local patch").unwrap();
        output(ui, &["add", "extra"]);
    }
    output(ui, &["commit", "--allow-empty", "-m", "Checkpoint"]);
    let original = output(ui, &["rev-parse", "HEAD"]);
    restart(ui, file, Some(&root));
    message(ui, "Original draft", "First line\nSecond line");
    undo_last(ui, &print, undo_action);
    ui.wait("Checkpoint");
    assert_eq!(
        ui.app.tabs[0].changes.paused_draft().as_deref(),
        Some(ORIGINAL)
    );
    if merge {
        assert_eq!(output(ui, &["show", ":extra"]), "Local patch");
        output(ui, &["stash", "push"]);
        let result = git(&root)
            .args(["merge", "-m", "Join changes", "feature/share"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        refresh_changes(ui);
        ui.wait("Join changes");
        assert!(ui.app.tabs[0].changes.message_draft().is_none());
    } else {
        assert!(output(ui, &["status", "--porcelain"]).is_empty());
        undo_last(ui, &start, "Undo last commit a second time");
        ui.wait("1 file staged");
        assert_eq!(output(ui, &["show", ":toolbar.toml"]), "Print");
        assert_eq!(
            ui.app.tabs[0].changes.message_draft().as_deref(),
            Some("Print")
        );
    }
    let changes = &ui.app.tabs[0].changes;
    assert_eq!(changes.paused_draft().as_deref(), Some("Checkpoint"));
    assert_eq!(changes.set_aside().collect::<Vec<_>>(), [ORIGINAL]);
    format!("Saved on main · {}", &original[..8])
}

#[test]
fn undo_then_undo_or_conflict_preserves_the_original_draft_once_across_restart() {
    for merge in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.json");
        let mut ui = BranchUi::new();
        let context = displace_draft(
            &mut ui,
            &file,
            merge,
            if merge {
                "Undo last commit before conflict"
            } else {
                "Undo last commit before second undo"
            },
        );
        let index = output(&ui, &["ls-files", "--stage"]);
        let working = fs::read(ui._dir.path().join("toolbar.toml")).unwrap();
        for saved in [false, true] {
            if saved {
                assert!(ui.close_cancelled());
                ui.click("Keep drafts and quit");
                assert!(ui.app.exit == crate::exit::State::Approved);
                restart(&mut ui, &file, None);
                ui.wait(if merge {
                    "Next draft  1/2"
                } else {
                    "Next draft  1/3"
                });
                assert!(ui.app.tabs[0].changes.message_draft().is_none());
                assert!(ui.app.tabs[0].changes.paused_draft().is_none());
            }
            ui.click(if saved {
                "Review saved draft"
            } else {
                "Review draft"
            });
            ui.wait("Original draft");
            ui.wait("First line\nSecond line");
            assert!(ui.labels.iter().any(|(s, _)| s.starts_with(&context)));
            ui.click("Keep aside");
        }
        if !merge {
            ui.click("Next draft  1/3");
            ui.click("Review saved draft");
            ui.wait("Print");
            ui.click("Keep aside");
        }
        ui.click(if merge {
            "Next draft  1/2"
        } else {
            "Next draft  2/3"
        });
        ui.click("Review saved draft");
        ui.wait("Checkpoint");
        ui.click("Keep aside");
        assert_eq!(output(&ui, &["ls-files", "--stage"]), index);
        assert_eq!(
            fs::read(ui._dir.path().join("toolbar.toml")).unwrap(),
            working
        );
    }
}

#[test]
fn finish_or_abort_after_undo_restores_only_the_checkpoint_for_a_later_commit() {
    for abort in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.json");
        let mut ui = BranchUi::new();
        displace_draft(
            &mut ui,
            &file,
            true,
            if abort {
                "Undo last commit before Abort merge"
            } else {
                "Undo last commit before Finish merge"
            },
        );
        ui.click("Description (optional)");
        ui.frame(vec![Event::Text("Merge details".into())]);
        ui.wait("Merge details");
        let print = ui.commit_id("Print");
        let share = ui.commit_id("Share");
        if abort {
            ui.click("Abort merge…");
            ui.click("Abort merge");
            ui.wait_for_operation("Abort merge");
            assert_eq!(output(&ui, &["rev-parse", "HEAD"]), print);
        } else {
            let repo = &ui.app.tabs[0].repo;
            let path = Path::new("toolbar.toml");
            repo.save_resolution(&repo.resolution(path).unwrap(), "Combined\n")
                .unwrap();
            repo.stage_file(
                &repo.working_changes().unwrap(),
                path,
                luxogit_core::ChangeSide::Unstaged,
            )
            .unwrap();
            refresh_changes(&mut ui);
            ui.wait("1 file staged");
            ui.click("Finish merge");
            ui.wait_for_operation("Finish merge");
            assert_eq!(
                output(&ui, &["log", "-1", "--format=%P"]),
                format!("{print} {share}")
            );
            assert_eq!(
                output(&ui, &["log", "-1", "--format=%B"]),
                "Join changes\n\nMerge details"
            );
        }
        let changes = &ui.app.tabs[0].changes;
        assert!(changes.paused_draft().is_none());
        assert_eq!(changes.message_draft().as_deref(), Some("Checkpoint"));
        assert_eq!(changes.set_aside().collect::<Vec<_>>(), [ORIGINAL]);
        output(&ui, &["stash", "apply", "--index"]);
        refresh_changes(&mut ui);
        ui.wait("1 file staged");
        ui.click("Checkpoint");
        ui.key(Key::Enter, Modifiers::COMMAND);
        ui.wait_for_operation(if abort {
            "Ctrl+Enter after Abort merge"
        } else {
            "Ctrl+Enter after Finish merge"
        });
        assert_eq!(output(&ui, &["log", "-1", "--format=%B"]), "Checkpoint");
        assert_eq!(output(&ui, &["show", "HEAD:extra"]), "Local patch");
        assert_eq!(output(&ui, &["status", "--porcelain"]), "");
        assert!(ui.app.tabs[0].changes.message_draft().is_none());
        assert_eq!(
            ui.app.tabs[0].changes.set_aside().collect::<Vec<_>>(),
            [ORIGINAL]
        );
        restart(&mut ui, &file, None);
        ui.click("Review saved draft");
        ui.click("Restore draft");
        assert_eq!(
            ui.app.tabs[0].changes.message_draft().as_deref(),
            Some(ORIGINAL)
        );
        ui.frame(vec![]);
        assert!(!ui.labels.iter().any(|(s, _)| s == "Review saved draft"));
    }
}

#[test]
fn crash_recovery_reviews_original_branch_before_replacing_new_text() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    restart(&mut ui, &file, Some(&root));
    message(&mut ui, "Unfinished", "A\nB");
    std::thread::sleep(Duration::from_millis(450));
    ui.frame(vec![]);
    // Drop the UI without a close event, switch branches and leave both
    // staged and unstaged changes for the new session.
    ui.app.tabs.clear();
    assert!(
        git(&root)
            .args(["switch", "-q", "feature/share"])
            .status()
            .unwrap()
            .success()
    );
    fs::write(root.join("data"), "staged").unwrap();
    assert!(git(&root).args(["add", "data"]).status().unwrap().success());
    fs::write(root.join("data"), "unstaged").unwrap();
    let snapshot = || {
        (
            git(&root)
                .args(["rev-parse", "HEAD"])
                .output()
                .unwrap()
                .stdout,
            git(&root)
                .args(["ls-files", "--stage"])
                .output()
                .unwrap()
                .stdout,
            fs::read(root.join("data")).unwrap(),
        )
    };
    let before = snapshot();
    restart(&mut ui, &file, None);
    ui.wait("Review saved draft");
    assert!(ui.app.tabs[0].changes.message_draft().is_none());
    message(&mut ui, "Newer", "Leave this");
    ui.click("Review saved draft");
    ui.wait("Replace current text");
    assert!(
        ui.labels
            .iter()
            .any(|(s, _)| s.contains("Saved on main") && s.contains("feature/share"))
    );
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("Newer");
    ui.click("Review saved draft");
    ui.click("Replace current text");
    ui.wait("Unfinished");
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some("Unfinished\n\nA\nB")
    );
    assert_eq!(before, snapshot());
    assert!(ui.app.operation.is_none());
}

#[test]
fn tab_changes_survive_a_restart_without_a_window_close_event() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prefs/session.json");
    let mut ui = BranchUi::new();
    let first = ui.app.tabs[0].repo.root.clone();
    let other = dir.path().join("second");
    fs::create_dir(&other).unwrap();
    fixture(&other);

    // Drop the app state without running the quit handler, as on SIGTERM.
    restart(&mut ui, &file, Some(&first));
    restart(&mut ui, &file, Some(&other));
    assert_eq!(ui.app.tabs.len(), 2);
    let second = ui.app.tabs[1].repo.root.clone();
    restart(&mut ui, &file, None);
    assert_eq!(roots(&ui), [first.as_path(), &second]);
    assert_eq!(ui.app.active, 1);

    ui.key(Key::Tab, Modifiers::CTRL);
    restart(&mut ui, &file, None);
    assert_eq!(ui.app.active, 0);
    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&first)));
    ui.key(Key::ArrowRight, Modifiers::SHIFT);
    restart(&mut ui, &file, None);
    assert_eq!(roots(&ui), [second.as_path(), &first]);
    assert_eq!(ui.app.active, 1);

    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&first)));
    ui.key(Key::Delete, Modifiers::NONE);
    restart(&mut ui, &file, None);
    assert_eq!(roots(&ui), [second.as_path()]);
    assert_eq!(ui.app.closed[0].root(), first);
}

#[test]
fn restores_order_active_worktree_and_views_without_replaying_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prefs/session.json");
    let mut ui = BranchUi::new();
    enable(&mut ui, &file);
    assert!(ui.app.error.is_none());
    let root = ui.app.tabs[0].repo.root.clone();
    let linked = dir.path().join("linked café");
    assert!(
        git(&root)
            .args(["worktree", "add", "-q"])
            .arg(&linked)
            .arg("feature/share")
            .status()
            .unwrap()
            .success()
    );
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    fixture(&other);
    let first = Session::open(other).unwrap();
    let last = Session::open(linked).unwrap();
    let a = first.repo.root.clone();
    let b = last.repo.root.clone();
    ui.app.tabs.insert(0, first);
    ui.app.tabs.push(last);
    ui.app.active = 1;
    let active = &mut ui.app.tabs[1];
    active.choose_scope(&ui.ctx, Some("refs/heads/main".into()));
    wait_for_page(active, &ui.ctx);
    active.select(&ui.ctx, 1, true);
    active.workspace.view = View::Files;
    let selected = active.entries[1].commit.id.clone();
    ui.app.tabs[2].changes.open = true;
    assert!(!ui.close_cancelled());
    // Simulate quitting again before the first read finishes.
    ui.app.tabs.clear();
    enable(&mut ui, &file);
    ui.frame(vec![]);
    assert!(ui.app.resume.restoring());
    assert!(!ui.close_cancelled());

    assert!(
        git(&root)
            .args(["switch", "-q", "--detach", "HEAD"])
            .status()
            .unwrap()
            .success()
    );
    fs::write(b.join("toolbar.toml"), "external edit").unwrap();
    restart(&mut ui, &file, None);
    assert!(ui.app.error.is_none(), "{:?}", ui.app.error);
    assert_eq!(roots(&ui), [a.as_path(), &root, &b]);
    assert_eq!(ui.app.active, 1);
    let tab = &mut ui.app.tabs[1];
    wait_for_page(tab, &ui.ctx);
    assert_eq!(tab.find.scope.as_deref(), Some("refs/heads/main"));
    assert_eq!(tab.workspace.view, View::Files);
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, selected);
    assert!(tab.inspector.is_some());
    assert!(tab.repo.branch.is_none());
    assert!(
        luxogit_core::Repository::open(&root)
            .unwrap()
            .branch
            .is_none()
    );
    assert!(ui.app.tabs[2].changes.open);
    assert_eq!(
        fs::read_to_string(b.join("toolbar.toml")).unwrap(),
        "external edit"
    );

    // A command-line subdirectory activates its saved tab, without duplication.
    let nested = b.join("directory");
    fs::create_dir(&nested).unwrap();
    restart(&mut ui, &file, Some(&nested));
    assert_eq!(roots(&ui), [a.as_path(), &root, &b]);
    assert_eq!(ui.app.active, 2);
    assert!(ui.app.tabs[2].changes.open);
}

#[test]
fn deep_selection_and_scroll_follow_a_commit_after_new_history() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = BranchUi::new();
    enable(&mut ui, &file);
    let repo = dir.path().join("history");
    fs::create_dir(&repo).unwrap();
    fixture(&repo);
    let mut tab = Session::open(repo.clone()).unwrap();
    tab.load_more(&ui.ctx);
    wait_for_page(&mut tab, &ui.ctx);
    let id = tab.entries[257].commit.id.clone();
    tab.select(&ui.ctx, 257, true);
    tab.workspace.view = View::Files;
    tab.top = 231.5;
    ui.app.tabs[0] = tab;
    assert!(!ui.close_cancelled());
    assert!(
        git(&repo)
            .args(["commit", "-q", "--allow-empty", "-m", "New tip"])
            .status()
            .unwrap()
            .success()
    );
    restart(&mut ui, &file, None);
    let tab = &mut ui.app.tabs[0];
    wait_for_page(tab, &ui.ctx);
    assert_eq!(tab.selected, Some(258));
    assert_eq!(tab.entries[258].commit.id, id);
    assert_eq!(tab.top, 232.5);
    assert_eq!(tab.workspace.view, View::Files);
}

#[test]
fn recent_draft_marker_survives_restart_without_plaintext_in_session() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    enable(&mut ui, &file);
    message(&mut ui, "Private summary", "Private body");
    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&root)));
    ui.key(Key::Delete, Modifiers::NONE);
    ui.wait("Commit draft");
    assert!(ui.close_cancelled());
    ui.click("Keep drafts and quit");
    let navigation = fs::read_to_string(&file).unwrap();
    assert!(!navigation.contains("Private") && !navigation.contains("retained_message"));
    restart(&mut ui, &file, None);
    ui.wait("Commit draft");
    assert!(!ui.labels.iter().any(|(s, _)| s.contains("Private")));
    ui.key(Key::T, Modifiers::CTRL | Modifiers::SHIFT);
    ui.click("Review saved draft");
    ui.click("Restore draft");
    ui.wait("Private summary");
    ui.wait("Private body");
    assert!(ui.app.tabs[0].changes.has_commit_draft());
}

#[test]
fn closing_last_tab_and_discarding_a_draft_keeps_only_recent_navigation() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut ui = BranchUi::new();
    enable(&mut ui, &file);
    let root = ui.app.tabs[0].repo.root.clone();
    ui.app.tabs[0].select(&ui.ctx, 1, false);
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Never persist this message".into())]);
    ui.wait("Never persist this message");
    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&root)));
    ui.key(Key::Delete, Modifiers::NONE);
    assert!(ui.app.tabs.is_empty());
    // Let the pending autosave finish after the tab has moved to Recent.
    std::thread::sleep(Duration::from_millis(450));
    ui.frame(vec![]);
    let saved = || {
        fs::read_dir(dir.path().join("commit-drafts"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
            .count()
    };
    assert_eq!(saved(), 1);
    let before_quit = fs::read_to_string(&file).unwrap();
    assert!(!before_quit.contains("Never persist"));
    assert!(ui.close_cancelled());
    ui.click("Keep working");
    assert_eq!(fs::read_to_string(&file).unwrap(), before_quit);
    assert!(ui.close_cancelled());
    ui.click("Discard and quit");
    assert_eq!(saved(), 0);
    assert!(!fs::read_to_string(&file).unwrap().contains("Never persist"));
    restart(&mut ui, &file, None);
    ui.wait("Recently closed");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Commit draft"));
    assert!(ui.app.tabs.is_empty());
    ui.key(Key::T, Modifiers::CTRL | Modifiers::SHIFT);
    ui.wait("Summary");
    assert_eq!(roots(&ui), [root.as_path()]);
    assert_eq!(ui.app.tabs[0].selected, Some(1));
    assert!(ui.app.tabs[0].changes.message_draft().is_none());
    assert!(ui.app.closed.is_empty());
}

#[test]
fn missing_nested_duplicate_and_invalid_tabs_do_not_block_other_worktrees() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let root = ui.app.tabs[0].repo.root.clone();
    let nested = root.join("former repo");
    fs::create_dir(&nested).unwrap();
    let data = serde_json::json!({
        "tabs": [
            {"root": nested}, {"root": dir.path().join("missing")},
            {"root": "."}, {"root": root}, {"root": root}
        ],
        "recent": [{"root": root}],
        "active": 100
    });
    fs::write(&file, data.to_string()).unwrap();
    restart(&mut ui, &file, None);
    assert_eq!(roots(&ui), [root.as_path()]);
    assert_eq!(ui.app.active, 0);
    assert!(ui.app.closed.is_empty());
    let warning = ui.app.error.as_deref().unwrap();
    assert!(warning.contains("former repo") && warning.contains("missing"));
    assert!(ui.close_cancelled());
    ui.click("Keep working");
    assert_eq!(fs::read_to_string(&file).unwrap(), data.to_string());
    fs::write(&file, "{").unwrap();
    restart(&mut ui, &file, None);
    assert!(ui.app.tabs.is_empty());
    assert!(ui.app.error.as_deref().unwrap().contains("last session"));
}

#[test]
fn working_changes_reopens_the_staged_side_from_fresh_git_data() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    enable(&mut ui, &file);
    let root = ui.app.tabs[0].repo.root.clone();
    fs::write(root.join("toolbar.toml"), "Print\nExport\n").unwrap();
    assert!(
        git(&root)
            .args(["add", "toolbar.toml"])
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("1 file · 1 staged");
    ui.click("toolbar.toml");
    ui.wait("Unstage hunk");
    assert!(!ui.close_cancelled());
    assert!(!fs::read_to_string(&file).unwrap().contains("Export"));
    fs::write(root.join("toolbar.toml"), "Print\nExport\nNew edit\n").unwrap();
    restart(&mut ui, &file, None);
    ui.wait("Unstage hunk");
    ui.wait("+Export");
    assert_eq!(ui.app.tabs[0].changes.counts(), Some((1, 1)));
    assert!(
        fs::read_to_string(root.join("toolbar.toml"))
            .unwrap()
            .contains("New edit")
    );
}

#[test]
fn restores_sidebar_and_back_navigation_and_skips_bad_commit_ids() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    enable(&mut ui, &file);
    ui.click("Tags");
    ui.wait("      No tags");
    let start = ui.commit_id("Start");
    let share = ui.commit_id("Share");
    let tab = &mut ui.app.tabs[0];
    tab.seek(&ui.ctx, start.clone(), true);
    tab.follow(&ui.ctx, share.clone());
    assert!(!ui.close_cancelled());
    restart(&mut ui, &file, None);
    ui.wait("      No tags");
    assert!(ui.app.tabs[0].workspace.toggled.contains("Tags"));
    ui.click("← Back");
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, start);

    let data = fs::read_to_string(&file)
        .unwrap()
        .replace(&start, "bad")
        .replace(&share, "bad");
    fs::write(&file, data).unwrap();
    restart(&mut ui, &file, None);
    assert!(ui.app.tabs[0].find.trail.is_empty());
    assert!(ui.app.tabs[0].selected.is_none());
}

#[test]
fn maximized_window_keeps_its_normal_size_across_restarts() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    enable(&mut ui, &file);
    for (maximized, size) in [(false, vec2(1040., 625.)), (true, vec2(1580., 940.))] {
        let mut input = RawInput::default();
        let viewport = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
        viewport.maximized = Some(maximized);
        viewport.inner_rect = Some(Rect::from_min_size(Pos2::ZERO, size));
        let _ = ui.ctx.run(input, |ctx| ui.app.resume.observe_window(ctx));
    }
    assert!(!ui.close_cancelled());
    enable(&mut ui, &file);
    let viewport = ui.app.resume.viewport(ViewportBuilder::default());
    assert_eq!(viewport.inner_size, Some(vec2(1040., 625.)));
    assert_eq!(viewport.maximized, Some(true));
}

#[test]
fn failed_save_allows_staying_or_quitting_without_overwriting_existing_data() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("file");
    fs::write(&blocked, "untouched").unwrap();
    enable(&mut ui, &blocked.join("session.json"));
    assert!(ui.close_cancelled());
    ui.click("Keep working");
    assert!(ui.app.exit == crate::exit::State::Idle);
    assert!(ui.close_cancelled());
    ui.click("Quit without saving session");
    assert!(ui.app.exit == crate::exit::State::Approved);
    assert_eq!(fs::read_to_string(blocked).unwrap(), "untouched");
}

#[test]
fn stale_session_cannot_replace_newer_tabs_on_autosave_or_quit() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let mut first = BranchUi::new();
    let mut stale = BranchUi::new();
    enable(&mut first, &file);
    first.app.save_session().unwrap();
    restart(&mut stale, &file, None);
    assert_eq!(roots(&first), roots(&stale));
    let second = tempfile::tempdir().unwrap();
    fixture(second.path());
    first
        .app
        .tabs
        .push(Session::open(second.path().into()).unwrap());
    first.app.active = 1;
    first.app.save_tab_change();
    let newer = fs::read(&file).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&newer).unwrap()["tabs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    stale.app.save_tab_change();
    assert!(
        stale
            .app
            .error
            .as_deref()
            .unwrap()
            .contains("changed on disk")
    );
    assert_eq!(fs::read(&file).unwrap(), newer);
    assert!(stale.close_cancelled());
    stale.wait("Back up, replace session and quit");
    // The disk copy changed again while the recovery choice was visible.
    first.app.active = 0;
    first.app.save_session().unwrap();
    let latest = fs::read(&file).unwrap();
    assert_ne!(newer, latest);
    stale.click("Back up, replace session and quit");
    assert_eq!(fs::read(&file).unwrap(), latest);
    stale.click("Quit without saving session");
    assert!(stale.app.exit == crate::exit::State::Approved);
    restart(&mut first, &file, None);
    assert_eq!(roots(&first).len(), 2);
    assert_eq!(first.app.active, 0);
}

#[test]
fn cancel_restore_keeps_pending_tabs_until_explicit_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let other = tempfile::tempdir().unwrap();
    fixture(other.path());
    let mut ui = BranchUi::new();
    enable(&mut ui, &file);
    ui.app
        .tabs
        .push(Session::open(other.path().into()).unwrap());
    ui.app.active = 1;
    ui.app.save_session().unwrap();
    let original = fs::read(&file).unwrap();
    let first = ui.app.tabs[0].repo.root.clone();
    let active = ui.app.tabs[1].repo.root.clone();

    for midway in [false, true] {
        ui.app.tabs.clear();
        ui.app.active = 0;
        enable(&mut ui, &file);
        ui.app.poll_restore(&ui.ctx);
        if midway {
            let (loaded, send) = ui.app.resume.hold_restore();
            send.send(Ok(loaded)).unwrap();
            ui.app.poll_restore(&ui.ctx);
            assert_eq!(roots(&ui), [active.as_path()]);
        }
        let (late, send) = ui.app.resume.hold_restore();
        ui.click("Cancel");
        assert!(!ui.app.resume.restoring());
        assert!(send.send(Ok(late)).is_err());
        assert_eq!(fs::read(&file).unwrap(), original);
        assert!(!ui.app.resume.can_restart());
        ui.frame(vec![]);
        assert_eq!(ui.app.tabs.len(), usize::from(midway));
        if midway {
            // Fast-import leaves two staged deletions. Wait for the loaded count.
            ui.click("Changes · 2");
            assert!(ui.app.tabs[0].changes.open);
        }
        ui.app.save_tab_change();
        assert_eq!(fs::read(&file).unwrap(), original);
        assert!(ui.close_cancelled());
        if midway {
            ui.click("Back up, replace session and quit");
            let backup = fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .find(|f| {
                    f.file_name()
                        .to_string_lossy()
                        .starts_with("session-backup-")
                })
                .unwrap();
            assert_eq!(fs::read(backup.path()).unwrap(), original);
            restart(&mut ui, &file, None);
            assert_eq!(roots(&ui), [active.as_path()]);
            assert!(ui.app.tabs[0].changes.open);
        } else {
            ui.click("Quit without saving session");
            assert_eq!(fs::read(&file).unwrap(), original);
            restart(&mut ui, &file, None);
            assert_eq!(roots(&ui), [first.as_path(), active.as_path()]);
            assert_eq!(ui.app.active, 1);
        }
    }
}

#[test]
fn failed_session_load_needs_explicit_recovery_and_backs_up_original_bytes() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    let original = br#"{"active":"wrong type","tabs":[]}"#;
    fs::write(&file, original).unwrap();
    restart(&mut ui, &file, None);
    assert!(ui.app.error.as_deref().unwrap().contains("last session"));
    assert!(ui.close_cancelled());
    assert_eq!(fs::read(&file).unwrap(), original);
    ui.click("Keep working");
    ui.app
        .tabs
        .push(Session::open(ui._dir.path().to_owned()).unwrap());
    ui.app.save_tab_change();
    assert_eq!(fs::read(&file).unwrap(), original);
    assert!(ui.close_cancelled());
    ui.click("Back up, replace session and quit");
    assert!(ui.app.exit == crate::exit::State::Approved);
    let backup = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .find(|f| {
            f.file_name()
                .to_string_lossy()
                .starts_with("session-backup-")
        })
        .unwrap();
    assert_eq!(fs::read(backup.path()).unwrap(), original);
    restart(&mut ui, &file, None);
    assert_eq!(roots(&ui).len(), 1);
    assert!(ui.app.error.is_none());
}

#[test]
fn session_creation_and_replacement_respect_the_writer_lock_and_missing_file() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("session.json");
    enable(&mut ui, &file);
    let lock = fs::File::create(file.with_extension("lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(ui.app.save_session().is_err());
    assert!(!file.exists());
    drop(lock);
    ui.app.save_session().unwrap();
    fs::remove_file(&file).unwrap();
    assert!(ui.app.save_session().is_err());
    assert!(!file.exists());
    assert!(ui.close_cancelled());
    ui.click("Create session and quit");
    assert!(ui.app.exit == crate::exit::State::Approved);
    assert!(file.is_file());
}
