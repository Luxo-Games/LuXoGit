use luxogit_core::{ChangeSide::Unstaged, RebaseAction::*, Repository, Revision};
use std::{fs, path::Path, process::Command};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn fixture(conflict: bool) -> (tempfile::TempDir, Repository, Revision, Revision) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-b", "main"]);
    for (name, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.org"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
    ] {
        git(root, &["config", name, value]);
    }
    fs::write(root.join("toolbar"), "Open\nSave\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Base"]);
    git(root, &["switch", "-c", "feature/share"]);
    fs::write(root.join("share.rs"), "Share\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Add target"]);
    fs::write(root.join("export.rs"), "Export\n").unwrap();
    if conflict {
        fs::write(root.join("toolbar"), "Open\nSave\nShare\n").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Share"]);
    git(root, &["switch", "main"]);
    fs::write(root.join("toolbar"), "Open\nSave\nPrint\n").unwrap();
    git(root, &["commit", "-am", "Print"]);
    let repo = Repository::open(root).unwrap();
    let get = |name| {
        Revision::Named(
            repo.refs
                .iter()
                .find(|r| r.short() == name)
                .unwrap()
                .clone(),
        )
    };
    let (a, b) = (get("feature/share"), get("main"));
    (dir, repo, a, b)
}

#[test]
fn branch_switch_is_separate_and_clean_replay_changes_only_source() {
    let (dir, repo, source, target) = fixture(false);
    let p = dir.path();
    assert!(repo.start_rebase(&source, &target, Start).is_err());
    repo.start_rebase(&source, &target, Checkout).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), source.id());
    let repo = Repository::open(p).unwrap();
    repo.start_rebase(&source, &target, Start).unwrap();
    assert_eq!(git(p, &["rev-parse", "main"]), target.id());
    assert_eq!(git(p, &["rev-parse", "HEAD~2"]), target.id());
    assert_ne!(git(p, &["rev-parse", "HEAD"]), source.id());
    assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
}

#[test]
fn folio_pause_abort_skip_continue() {
    for action in [Abort, Skip, Continue] {
        let (dir, repo, source, target) = fixture(true);
        let p = dir.path();
        repo.start_rebase(&source, &target, Checkout).unwrap();
        let repo = Repository::open(p).unwrap();
        repo.start_rebase(&source, &target, Start).unwrap();
        let repo = Repository::open(p).unwrap();
        let state = repo.replay_state().unwrap().unwrap();
        assert_eq!((state.current, state.total), (2, 2));
        assert_eq!(state.patch, source.id());
        assert!(repo.resume_rebase(&state, Continue).is_err());
        if action == Continue {
            let path = Path::new("toolbar");
            let input = repo.resolution(path).unwrap();
            assert!(input.current.contains("Print"));
            assert!(input.incoming.contains("Share"));
            repo.save_resolution(&input, "Open\nSave\nPrint\nShare\n")
                .unwrap();
            repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
                .unwrap();
        }
        repo.resume_rebase(&state, action).unwrap();
        assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
        assert_eq!(git(p, &["rev-parse", "main"]), target.id());
        assert!(git(p, &["status", "--porcelain"]).is_empty());
        match action {
            Abort => assert_eq!(git(p, &["rev-parse", "HEAD"]), source.id()),
            Skip => assert_eq!(git(p, &["rev-parse", "HEAD~1"]), target.id()),
            Continue => {
                assert_eq!(git(p, &["rev-parse", "HEAD~2"]), target.id());
                assert_eq!(
                    git(p, &["show", "HEAD:toolbar"]),
                    "Open\nSave\nPrint\nShare"
                );
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn externally_edited_replay_stays_paused() {
    let (dir, repo, source, target) = fixture(true);
    let p = dir.path();
    repo.start_rebase(&source, &target, Checkout).unwrap();
    Repository::open(p)
        .unwrap()
        .start_rebase(&source, &target, Start)
        .unwrap();
    let repo = Repository::open(p).unwrap();
    let state = repo.replay_state().unwrap().unwrap();
    fs::write(p.join(".git/rebase-merge/git-rebase-todo"), "break\n").unwrap();
    assert!(repo.resume_rebase(&state, Skip).is_err());
    assert!(p.join(".git/rebase-merge").exists());
    assert_eq!(git(p, &["rev-parse", "feature/share"]), source.id());
}

#[test]
fn first_stop_keeps_the_rest_of_the_reviewed_replay() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    fs::write(p.join("share.rs"), "Conflicting side\n").unwrap();
    git(p, &["add", "share.rs"]);
    git(p, &["commit", "-m", "Other action"]);
    git(p, &["switch", "feature/share"]);
    let repo = Repository::open(p).unwrap();
    let get = |name| {
        Revision::Named(
            repo.refs
                .iter()
                .find(|r| r.short() == name)
                .unwrap()
                .clone(),
        )
    };
    let source = get("feature/share");
    let target = get("main");
    repo.start_rebase(&source, &target, Start).unwrap();
    let repo = Repository::open(p).unwrap();
    let state = repo.replay_state().unwrap().unwrap();
    assert_eq!((state.current, state.total), (1, 2));
    repo.resume_rebase(&state, Skip).unwrap();
    assert_eq!(git(p, &["show", "HEAD:share.rs"]), "Conflicting side");
    assert_eq!(git(p, &["show", "HEAD:export.rs"]), "Export");
}

#[test]
fn temporary_addition_cannot_overwrite_ignored_content() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    git(p, &["switch", "feature/share"]);
    git(p, &["rm", "share.rs"]);
    git(p, &["commit", "-m", "Remove file"]);
    fs::write(p.join(".git/info/exclude"), "share.rs\n").unwrap();
    fs::write(p.join("share.rs"), "local\n").unwrap();
    let repo = Repository::open(p).unwrap();
    let get = |name| {
        Revision::Named(
            repo.refs
                .iter()
                .find(|r| r.short() == name)
                .unwrap()
                .clone(),
        )
    };
    let error = repo
        .start_rebase(&get("feature/share"), &get("main"), Start)
        .unwrap_err();
    assert!(error.to_string().contains("ignored"), "{error}");
    assert_eq!(fs::read_to_string(p.join("share.rs")).unwrap(), "local\n");
}
