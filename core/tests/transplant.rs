use luxogit_core::{
    ChangeSide::Unstaged,
    Repository, Revision,
    Transplant::{CherryPick, Squash},
};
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
fn squash_on_diverged_target_needs_a_separate_commit_and_aborts_cleanly() {
    let (dir, repo, a, b) = fixture(false);
    let p = dir.path();
    let preview = repo.transplant_preview(&a, &b, Squash).unwrap();
    assert!(preview.blockers.is_empty(), "{preview:?}");
    assert!(git(p, &["status", "--porcelain"]).is_empty());
    repo.transplant(&a, &b, Squash, false).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
    let changes = repo.working_changes().unwrap();
    assert_eq!(changes.transplant, Some(Squash));
    assert!(changes.files.iter().any(|f| f.staged == Some('A')));
    repo.abort_transplant(&changes).unwrap();
    assert!(git(p, &["status", "--porcelain"]).is_empty());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
    repo.transplant(&a, &b, Squash, false).unwrap();
    fs::write(p.join("unrelated"), "keep me").unwrap();
    let changes = repo.working_changes().unwrap();
    repo.commit_staged(&changes, "One parent", "").unwrap();
    assert_eq!(git(p, &["status", "--porcelain"]), "?? unrelated");
    assert_eq!(git(p, &["show", "-s", "--format=%P"]), b.id());
    assert_eq!(git(p, &["rev-parse", "feature/share"]), a.id());
    assert!(
        Repository::open(p)
            .unwrap()
            .working_changes()
            .unwrap()
            .operations
            .is_empty()
    );
}

#[test]
fn cherry_pick_requires_separate_checkout_and_preserves_source() {
    let (dir, _, a, b) = fixture(false);
    let p = dir.path();
    git(p, &["switch", "feature/share"]);
    let repo = Repository::open(p).unwrap();
    let pick = Revision::Commit(a.id().to_owned());
    assert!(repo.transplant(&pick, &b, CherryPick(None), false).is_err());
    repo.transplant(&pick, &b, CherryPick(None), true).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
    Repository::open(p)
        .unwrap()
        .transplant(&pick, &b, CherryPick(None), false)
        .unwrap();
    assert_eq!(git(p, &["show", "-s", "--format=%P"]), b.id());
    assert_eq!(git(p, &["show", "HEAD:share.rs"]), "Share");
    assert_eq!(git(p, &["rev-parse", "feature/share"]), a.id());
}

#[test]
fn merge_commit_pick_needs_a_valid_mainline_and_projects_one_parent() {
    let (dir, _, a, b) = fixture(false);
    let p = dir.path();
    git(p, &["branch", "dest", "main"]);
    git(p, &["merge", "--no-ff", "--no-edit", "feature/share"]);
    let pick = Revision::Commit(git(p, &["rev-parse", "HEAD"]));
    git(p, &["switch", "dest"]);
    let repo = Repository::open(p).unwrap();
    let dest = Revision::Named(
        repo.refs
            .iter()
            .find(|r| r.short() == "dest")
            .unwrap()
            .clone(),
    );
    let preview = repo
        .transplant_preview(&pick, &dest, CherryPick(None))
        .unwrap();
    assert_eq!(preview.parents, [b.id(), a.id()]);
    for mainline in [None, Some(0), Some(2), Some(3)] {
        assert!(
            repo.transplant(&pick, &dest, CherryPick(mainline), false)
                .is_err()
        );
    }
    repo.transplant(&pick, &dest, CherryPick(Some(1)), false)
        .unwrap();
    assert_eq!(git(p, &["show", "-s", "--format=%P"]), b.id());
    assert_eq!(git(p, &["show", "HEAD:share.rs"]), "Share");
}

#[test]
fn squash_and_pick_conflicts_reopen_then_explicitly_stage_and_finish() {
    for op in [Squash, CherryPick(None)] {
        let (dir, repo, a, b) = fixture(true);
        let p = dir.path();
        let source = if op == Squash {
            a.clone()
        } else {
            Revision::Commit(a.id().to_owned())
        };
        repo.transplant(&source, &b, op, false).unwrap();
        let repo = Repository::open(p).unwrap();
        let path = Path::new("toolbar");
        let changes = repo.working_changes().unwrap();
        assert_eq!(changes.transplant, Some(op));
        assert!(changes.commit_blocker().is_some());
        assert!(repo.stage_file(&changes, path, Unstaged).is_err());
        let draft = repo.resolution(path).unwrap();
        repo.save_resolution(&draft, "Open\nSave\nPrint\nShare\n")
            .unwrap();
        let changes = repo.working_changes().unwrap();
        assert!(changes.commit_blocker().is_some());
        repo.stage_file(&changes, path, Unstaged).unwrap();
        let changes = repo.working_changes().unwrap();
        assert_eq!(changes.commit_blocker(), None);
        repo.commit_staged(&changes, "Combined", "").unwrap();
        assert_eq!(git(p, &["show", "-s", "--format=%P"]), b.id());
        assert_eq!(
            git(p, &["show", "HEAD:toolbar"]),
            "Open\nSave\nPrint\nShare"
        );
        assert_eq!(git(p, &["rev-parse", "feature/share"]), a.id());
        assert!(
            Repository::open(p)
                .unwrap()
                .working_changes()
                .unwrap()
                .operations
                .is_empty()
        );
    }
}

#[test]
fn abort_conflicted_pick_or_squash_rejects_unrelated_staged_changes() {
    for op in [Squash, CherryPick(None)] {
        let (dir, repo, a, b) = fixture(true);
        let p = dir.path();
        let source = if op == Squash {
            a
        } else {
            Revision::Commit(a.id().to_owned())
        };
        repo.transplant(&source, &b, op, false).unwrap();
        fs::write(p.join("unrelated"), "sentinel").unwrap();
        git(p, &["add", "unrelated"]);
        assert!(
            repo.abort_transplant(&repo.working_changes().unwrap())
                .is_err()
        );
        git(p, &["restore", "--staged", "unrelated"]);
        repo.abort_transplant(&repo.working_changes().unwrap())
            .unwrap();
        assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
        assert_eq!(git(p, &["status", "--porcelain"]), "?? unrelated");
    }
}

#[test]
fn root_pick_uses_the_empty_tree_and_retains_authorship() {
    let (dir, _, _, b) = fixture(false);
    let p = dir.path();
    git(p, &["switch", "--orphan", "independent"]);
    fs::write(p.join("new.txt"), "independent\n").unwrap();
    git(p, &["add", "new.txt"]);
    git(
        p,
        &[
            "commit",
            "--author=Folio Guest <guest@example.org>",
            "-m",
            "Independent root",
        ],
    );
    let root = Revision::Commit(git(p, &["rev-parse", "HEAD"]));
    git(p, &["switch", "main"]);
    let repo = Repository::open(p).unwrap();
    let preview = repo
        .transplant_preview(&root, &b, CherryPick(None))
        .unwrap();
    assert!(preview.blockers.is_empty(), "{preview:?}");
    assert_eq!(preview.diff.unwrap().changes(&repo).unwrap().len(), 1);
    repo.transplant(&root, &b, CherryPick(None), false).unwrap();
    assert_eq!(git(p, &["show", "-s", "--format=%an"]), "Folio Guest");
    assert_eq!(git(p, &["show", "-s", "--format=%P"]), b.id());
}

#[test]
fn changes_after_preview_and_ignored_obstructions_block_both_actions() {
    let (dir, repo, a, b) = fixture(false);
    let p = dir.path();
    for op in [Squash, CherryPick(None)] {
        let source = if op == Squash {
            a.clone()
        } else {
            Revision::Commit(a.id().to_owned())
        };
        assert!(
            repo.transplant_preview(&source, &b, op)
                .unwrap()
                .blockers
                .is_empty()
        );
        fs::write(p.join(".git/info/exclude"), "share.rs\n").unwrap();
        fs::write(p.join("share.rs"), "local\n").unwrap();
        assert!(repo.transplant(&source, &b, op, false).is_err());
        assert_eq!(fs::read_to_string(p.join("share.rs")).unwrap(), "local\n");
        fs::remove_file(p.join("share.rs")).unwrap();
        fs::write(p.join("toolbar"), "editing\n").unwrap();
        assert!(repo.transplant(&source, &b, op, false).is_err());
        assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
        git(p, &["restore", "toolbar"]);
    }
}
