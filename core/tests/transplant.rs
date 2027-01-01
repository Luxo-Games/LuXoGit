use luxogit_core::{
    ChangeSide::Unstaged,
    Repository, Revision,
    Transplant::{CherryPick, Revert, Squash},
};
use std::{fs, path::Path, process::Command};

mod support;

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

fn named(repo: &Repository, name: &str) -> Revision {
    Revision::Named(
        repo.refs
            .iter()
            .find(|r| r.short() == name)
            .unwrap()
            .clone(),
    )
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
    let (a, b) = (named(&repo, "feature/share"), named(&repo, "main"));
    (dir, repo, a, b)
}

fn binary_patch(linear: bool, extra: bool) -> (tempfile::TempDir, Repository, Revision, Revision) {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    fs::write(p.join("toolbar"), b"start\0a\n").unwrap();
    git(p, &["commit", "-am", "A"]);
    git(p, &["switch", "-c", "change"]);
    fs::write(p.join("toolbar"), b"second\0b\n").unwrap();
    if extra {
        fs::write(p.join("extra"), "extra\n").unwrap();
        git(p, &["add", "extra"]);
    }
    git(p, &["commit", "-am", "B"]);
    git(p, &["switch", "main"]);
    if linear {
        git(p, &["merge", "--ff-only", "change"]);
    }
    fs::write(p.join("toolbar"), b"third\0c\n").unwrap();
    git(p, &["commit", "-am", "C"]);
    let repo = Repository::open(p).unwrap();
    let (source, target) = (named(&repo, "change"), named(&repo, "main"));
    (dir, repo, source, target)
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
fn binary_conflict_is_actionable_even_when_the_preview_tree_keeps_our_version() {
    for op in [Revert(None), CherryPick(None), Squash] {
        let (dir, repo, branch, target) = binary_patch(op == Revert(None), false);
        let p = dir.path();
        let source = if op == Squash {
            branch
        } else {
            Revision::Commit(branch.id().to_owned())
        };
        let plan = repo.transplant_preview(&source, &target, op).unwrap();
        assert!(
            matches!(&plan.forecast, luxogit_core::Forecast::Conflicts(paths)
            if paths == &[Path::new("toolbar")])
        );
        assert!(plan.blockers.is_empty(), "{plan:?}");
        repo.transplant(&source, &target, op, false).unwrap();
        assert_eq!(git(p, &["ls-files", "-u", "toolbar"]).lines().count(), 3);
        let changes = repo.working_changes().unwrap();
        assert_eq!(changes.transplant, Some(op));
        if op != Revert(None) {
            let file = repo.file_conflict(Path::new("toolbar")).unwrap();
            assert_eq!(
                file.preview_bytes(luxogit_core::ConflictChoice::Incoming)
                    .unwrap(),
                b"second\0b\n"
            );
        }
        repo.abort_transplant(&changes).unwrap();
        assert_eq!(git(p, &["rev-parse", "HEAD"]), target.id());
        assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"third\0c\n");
        assert!(git(p, &["status", "--short"]).is_empty());
    }
}

#[test]
fn clean_empty_patch_remains_blocked() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    git(p, &["switch", "-c", "empty"]);
    git(p, &["commit", "--allow-empty", "-m", "Empty"]);
    git(p, &["switch", "main"]);
    let repo = Repository::open(p).unwrap();
    let target = named(&repo, "main");
    for op in [Revert(None), CherryPick(None), Squash] {
        let source = if op == Squash {
            named(&repo, "empty")
        } else {
            Revision::Commit(named(&repo, "empty").id().to_owned())
        };
        let plan = repo.transplant_preview(&source, &target, op).unwrap();
        assert!(matches!(plan.forecast, luxogit_core::Forecast::Clean));
        assert!(plan.blockers.iter().any(|b| b.contains("makes no changes")));
    }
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
fn shallow_boundaries_are_not_roots_for_amend_pick_or_revert() {
    use luxogit_core::TipEdit;
    let source = tempfile::tempdir().unwrap();
    let p = source.path();
    git(p, &["init", "-b", "main"]);
    for (name, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.org"),
        ("commit.gpgsign", "false"),
    ] {
        git(p, &["config", name, value]);
    }
    for name in ["readme", "b"] {
        fs::write(p.join(name), name).unwrap();
        git(p, &["add", name]);
        git(p, &["commit", "-m", name]);
    }
    let clone = tempfile::tempdir().unwrap();
    let c = clone.path();
    git(
        c,
        &["clone", "--no-local", "--depth=1", p.to_str().unwrap(), "."],
    );
    git(c, &["config", "user.name", "Test"]);
    git(c, &["config", "user.email", "test@example.org"]);
    git(c, &["config", "commit.gpgsign", "false"]);
    let repo = Repository::open(c).unwrap();
    let tip = Revision::Commit(repo.head.clone().unwrap());
    let target = Revision::Named(
        repo.refs
            .iter()
            .find(|r| r.short() == "main")
            .unwrap()
            .clone(),
    );
    let state = || {
        (
            git(c, &["rev-parse", "HEAD"]),
            fs::read(c.join(".git/index")).unwrap(),
            fs::read(c.join(".git/shallow")).unwrap(),
            fs::read(c.join("readme")).unwrap(),
            fs::read(c.join("b")).unwrap(),
        )
    };
    let before = state();
    let review = repo.review_tip(TipEdit::Amend).unwrap();
    assert!(review.blocked.as_deref().unwrap().contains("--deepen"));
    assert!(repo.plan_amendment(&review, "Revised", false).is_err());
    for op in [CherryPick(None), Revert(None)] {
        let plan = repo.transplant_preview(&tip, &target, op).unwrap();
        assert!(
            plan.blockers
                .iter()
                .any(|reason| reason.contains("--deepen"))
        );
        assert!(plan.diff.is_none());
        assert!(repo.transplant(&tip, &target, op, false).is_err());
    }
    assert_eq!(before, state());
    assert_eq!(repo.history().unwrap().next_page(10).unwrap().len(), 1);

    // The branch and tip stay identical when a user changes clone depth.
    // Refuse plans prepared on the deeper history after shortening it again.
    git(c, &["fetch", "--deepen=1"]);
    let review = repo.review_tip(TipEdit::Amend).unwrap();
    let plan = repo.plan_amendment(&review, "Revised", false).unwrap();
    assert!(
        repo.transplant_preview(&tip, &target, Revert(None))
            .unwrap()
            .blockers
            .is_empty()
    );
    git(c, &["fetch", "--depth=1"]);
    let before = state();
    assert!(repo.amend_tip(&review, &plan).is_err());
    assert!(repo.transplant(&tip, &target, Revert(None), false).is_err());
    assert_eq!(before, state());
    assert_eq!(git(c, &["log", "--format=%H"]), tip.id());
    git(c, &["fetch", "--deepen=1"]);
    repo.transplant(&tip, &target, Revert(None), false).unwrap();
    assert_eq!(git(c, &["ls-tree", "--name-only", "HEAD"]), "readme");
    assert_eq!(fs::read(c.join("readme")).unwrap(), b"readme");
}

#[test]
fn revert_merge_requires_mainline_and_previews_the_inverse_patch() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    git(p, &["merge", "--no-ff", "--no-edit", "feature/share"]);
    let merge = Revision::Commit(git(p, &["rev-parse", "HEAD"]));
    fs::write(p.join("later"), "untouched").unwrap();
    git(p, &["add", "later"]);
    git(p, &["commit", "-m", "Later"]);
    let repo = Repository::open(p).unwrap();
    let dest = Revision::Named(
        repo.refs
            .iter()
            .find(|r| r.short() == "main")
            .unwrap()
            .clone(),
    );
    assert!(repo.transplant(&merge, &dest, Revert(None), false).is_err());
    let plan = repo
        .transplant_preview(&merge, &dest, Revert(Some(1)))
        .unwrap();
    assert!(plan.blockers.is_empty(), "{plan:?}");
    let changes = plan.diff.unwrap().changes(&repo).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].status, 'D');
    assert_eq!(changes[0].path, Path::new("share.rs"));
    repo.transplant(&merge, &dest, Revert(Some(1)), false)
        .unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD^"]), dest.id());
    assert!(!p.join("share.rs").exists());
    assert_eq!(git(p, &["show", "HEAD:later"]), "untouched");
}

#[test]
fn revert_root_uses_an_empty_tree_for_the_inverse_patch() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    git(p, &["switch", "-c", "root-only", "main^"]);
    let repo = Repository::open(p).unwrap();
    let dest = Revision::Named(
        repo.refs
            .iter()
            .find(|r| r.short() == "root-only")
            .unwrap()
            .clone(),
    );
    let source = Revision::Commit(dest.id().to_owned());
    let plan = repo
        .transplant_preview(&source, &dest, Revert(None))
        .unwrap();
    assert!(plan.blockers.is_empty(), "{plan:?}");
    assert_eq!(plan.diff.unwrap().changes(&repo).unwrap()[0].status, 'D');
    repo.transplant(&source, &dest, Revert(None), false)
        .unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD^"]), dest.id());
    assert!(!p.join("toolbar").exists());
}

#[test]
fn revert_binary_choices_match_the_inverse_patch_and_require_separate_staging() {
    use luxogit_core::ConflictChoice::{Current, Incoming};
    for choice in [Current, Incoming] {
        let (dir, repo, branch, target) = binary_patch(true, true);
        let p = dir.path();
        let source = Revision::Commit(branch.id().to_owned());
        repo.transplant(&source, &target, Revert(None), false)
            .unwrap();
        let repo = Repository::open(p).unwrap();
        let file = Path::new("toolbar");
        let stages = git(p, &["ls-files", "-u"]);
        let review = repo.file_conflict(file).unwrap();
        assert_eq!(
            review.base().unwrap(),
            git(p, &["rev-parse", "change:toolbar"])
        );
        assert_eq!(review.preview_bytes(Current).unwrap(), b"third\0c\n");
        assert_eq!(review.preview_bytes(Incoming).unwrap(), b"start\0a\n");
        let expected = review.version(choice).unwrap().0;
        repo.save_file_conflict(&review, choice).unwrap();
        assert_eq!(
            fs::read(p.join(file)).unwrap(),
            review.preview_bytes(choice).unwrap()
        );
        assert_eq!(git(p, &["ls-files", "-u"]), stages);
        repo.stage_file(&repo.working_changes().unwrap(), file, Unstaged)
            .unwrap();
        assert_eq!(git(p, &["rev-parse", ":toolbar"]), expected);
        assert!(git(p, &["ls-files", "-u"]).is_empty());
        assert!(repo.save_file_conflict(&review, choice).is_err());
        repo.commit_staged(&repo.working_changes().unwrap(), "Revert B", "")
            .unwrap();
        assert_eq!(git(p, &["rev-parse", "HEAD:toolbar"]), expected);
        assert!(!p.join("extra").exists());
    }
}

#[test]
fn revert_uses_selected_mainline_and_rejects_replaced_conflict_blobs() {
    use luxogit_core::ConflictChoice::{Current, Incoming};
    let (dir, _, _, _) = binary_patch(false, true);
    let p = dir.path();
    git(p, &["merge", "-s", "ours", "--no-edit", "change"]);
    let merge = Revision::Commit(git(p, &["rev-parse", "HEAD"]));
    fs::write(p.join("toolbar"), b"last\0d\n").unwrap();
    git(p, &["commit", "-am", "D"]);
    let repo = Repository::open(p).unwrap();
    let target = named(&repo, "main");
    repo.transplant(&merge, &target, Revert(Some(2)), false)
        .unwrap();
    let path = Path::new("toolbar");
    let review = repo.file_conflict(path).unwrap();
    assert_eq!(review.preview_bytes(Current).unwrap(), b"last\0d\n");
    assert_eq!(review.preview_bytes(Incoming).unwrap(), b"second\0b\n");
    let stale = git(p, &["rev-parse", "HEAD^^:toolbar"]);
    git(
        p,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "100644",
            &stale,
            "toolbar",
        ],
    );
    assert!(repo.save_file_conflict(&review, Incoming).is_err());
    assert_eq!(fs::read(p.join(path)).unwrap(), b"last\0d\n");
    assert_eq!(git(p, &["rev-parse", ":toolbar"]), stale);
}

#[test]
fn revert_of_added_file_offers_deletion_but_rejects_renames() {
    use luxogit_core::ConflictChoice::Incoming;
    for renamed in [false, true] {
        let (dir, _, _, _) = fixture(false);
        let p = dir.path();
        fs::write(p.join("asset"), b"asset\0").unwrap();
        fs::write(p.join("extra"), "extra\n").unwrap();
        git(p, &["add", "asset", "extra"]);
        git(p, &["commit", "-m", "New asset"]);
        let added = Revision::Commit(git(p, &["rev-parse", "HEAD"]));
        let path = if renamed {
            git(p, &["mv", "asset", "moved"]);
            Path::new("moved")
        } else {
            fs::write(p.join("asset"), b"changed\0").unwrap();
            Path::new("asset")
        };
        git(p, &["commit", "-am", "Update"]);
        let repo = Repository::open(p).unwrap();
        let target = named(&repo, "main");
        repo.transplant(&added, &target, Revert(None), false)
            .unwrap();
        let stages = git(p, &["ls-files", "-u"]);
        assert!(!stages.is_empty());
        if renamed {
            assert!(repo.file_conflict(path).is_err());
            assert_eq!(git(p, &["ls-files", "-u"]), stages);
            assert!(p.join(path).exists());
        } else {
            let review = repo.file_conflict(path).unwrap();
            assert!(review.version(Incoming).is_none());
            repo.save_file_conflict(&review, Incoming).unwrap();
            assert!(!p.join(path).exists());
            assert_eq!(git(p, &["ls-files", "-u"]), stages);
            repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
                .unwrap();
            assert!(git(p, &["ls-files", "asset"]).is_empty());
        }
    }
}

#[test]
fn revert_conflict_survives_reopen_and_allows_abort_or_resolution() {
    let (dir, _, _, b) = fixture(false);
    let p = dir.path();
    fs::write(p.join("toolbar"), "Another change\n").unwrap();
    git(p, &["commit", "-am", "Later change"]);
    let source = Revision::Commit(b.id().to_owned());
    let repo = Repository::open(p).unwrap();
    let dest = Revision::Named(
        repo.refs
            .iter()
            .find(|r| r.short() == "main")
            .unwrap()
            .clone(),
    );
    for abort in [true, false] {
        repo.transplant(&source, &dest, Revert(None), false)
            .unwrap();
        let reopened = Repository::open(p).unwrap();
        let changes = reopened.working_changes().unwrap();
        assert_eq!(changes.transplant, Some(Revert(None)));
        assert!(changes.merge_message.starts_with("Revert"));
        let file = Path::new("toolbar");
        let draft = reopened.resolution(file).unwrap();
        assert_eq!(draft.operation, "Revert");
        if abort {
            reopened.abort_transplant(&changes).unwrap();
            assert_eq!(git(p, &["rev-parse", "HEAD"]), dest.id());
            assert_eq!(git(p, &["show", ":toolbar"]), "Another change");
        } else {
            reopened.save_resolution(&draft, "Resolved\n").unwrap();
            reopened
                .stage_file(&reopened.working_changes().unwrap(), file, Unstaged)
                .unwrap();
            reopened
                .commit_staged(&reopened.working_changes().unwrap(), "Revert Print", "")
                .unwrap();
            assert_eq!(git(p, &["show", "HEAD:toolbar"]), "Resolved");
            assert_eq!(git(p, &["rev-parse", "HEAD^"]), dest.id());
        }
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
fn hook_approval_rechecks_ignored_paths_in_the_resulting_tree() {
    for (op, incoming, local) in [
        (None, "share.rs", "share.rs"),
        (Some(Squash), "share.rs", "share.rs/local"),
        (Some(CherryPick(None)), "output/share.rs", "output"),
        (Some(Revert(None)), "share.rs", "share.rs"),
    ] {
        let (dir, _, _, _) = fixture(false);
        let p = dir.path();
        if incoming != "share.rs" {
            git(p, &["switch", "feature/share"]);
            fs::create_dir(p.join("output")).unwrap();
            git(p, &["mv", "share.rs", incoming]);
            git(p, &["commit", "--amend", "--no-edit"]);
            git(p, &["switch", "main"]);
        }
        if op == Some(Revert(None)) {
            git(p, &["switch", "feature/share"]);
            git(p, &["rm", "share.rs"]);
            git(p, &["commit", "-m", "Remove share"]);
            git(p, &["switch", "main"]);
        }
        fs::write(
            p.join(".git/info/exclude"),
            "output\nshare.rs\nother.cache\n",
        )
        .unwrap();
        fs::write(p.join("other.cache"), "keep").unwrap();
        support::install_hook(
            p,
            if op.is_none() {
                "post-merge"
            } else {
                "post-commit"
            },
            "exit 0",
        );
        let repo = Repository::open(p).unwrap();
        let a = named(&repo, "feature/share");
        let b = named(&repo, "main");
        let index = git(p, &["write-tree"]);
        let apply = || match op {
            None => repo
                .merge_if_clean(&a, &b)
                .map(|step| assert!(step.is_some())),
            Some(Squash) => repo.transplant(&a, &b, Squash, false),
            Some(op) => repo.transplant(&Revision::Commit(a.id().to_owned()), &b, op, false),
        };
        let path = p.join(local);
        let (result, _) = luxogit_core::with_hook_permissions(
            move |_| {
                fs::create_dir_all(path.parent().unwrap())?;
                fs::write(&path, "local during approval")
            },
            apply,
        );
        let err = result.unwrap_err();
        assert!(err.to_string().contains("ignored file"), "{op:?} {err}");
        assert_eq!(fs::read(p.join(local)).unwrap(), b"local during approval");
        assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
        assert_eq!(git(p, &["write-tree"]), index);
        assert!(repo.working_changes().unwrap().operations.is_empty());
        fs::remove_file(p.join(local)).unwrap();
        if local.contains('/') {
            fs::remove_dir(p.join("share.rs")).unwrap();
        }
        luxogit_core::with_hook_permissions(|_| Ok(()), apply)
            .0
            .unwrap();
        assert_eq!(fs::read(p.join(incoming)).unwrap(), b"Share\n");
        assert_eq!(fs::read(p.join("other.cache")).unwrap(), b"keep");
    }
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
