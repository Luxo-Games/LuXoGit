use luxogit_core::{
    ChangeSide::Unstaged,
    ConflictChoice::{Current, Incoming},
    Repository,
};
use std::{fs, path::Path, process::Command};

mod support;

fn git(root: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(i32::from(args[0] == "merge" && args[1] != "--abort")),
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn conflict(edited: bool) -> (tempfile::TempDir, Repository) {
    with_autocrlf(edited, "false")
}

fn with_autocrlf(edited: bool, autocrlf: &str) -> (tempfile::TempDir, Repository) {
    fixture(
        edited,
        autocrlf,
        ["notes.txt", "guide.txt", "manual.txt"],
        false,
    )
}

fn fixture(
    edited: bool,
    autocrlf: &str,
    [original, current, incoming]: [&str; 3],
    unrelated_conflict: bool,
) -> (tempfile::TempDir, Repository) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-b", "main"]);
    for (field, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.org"),
        ("core.autocrlf", autocrlf),
        ("commit.gpgsign", "false"),
    ] {
        git(root, &["config", field, value]);
    }
    let shared = "one\ntwo\nthree\nfour\nfive\nsix\nseven\n";
    fs::create_dir_all(root.join(original).parent().unwrap()).unwrap();
    fs::write(root.join(original), shared).unwrap();
    fs::write(root.join("other.txt"), "untouched").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "Base"]);
    for (branch, path) in [("topic", incoming), ("main", current)] {
        if branch == "topic" {
            git(root, &["switch", "-qc", branch]);
        } else {
            git(root, &["switch", "-q", branch]);
        }
        fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        git(root, &["mv", original, path]);
        if edited {
            fs::write(root.join(path), format!("{shared}{branch}\n")).unwrap();
        }
        if unrelated_conflict {
            fs::write(root.join("other.txt"), branch).unwrap();
        }
        git(root, &["commit", "-qam", branch]);
    }
    git(root, &["merge", "topic"]);
    let repo = Repository::open(root).unwrap();
    (dir, repo)
}

#[test]
fn parent_stage_counts_a_saved_rename_once_and_never_omits_a_conflict() {
    let names = ["old/notes.txt", "ours/guide.txt", "theirs/manual.txt"];
    let (dir, repo) = fixture(false, "false", names, false);
    let root = dir.path();
    git(root, &["init", "-q", "ours/library"]);
    let parent =
        |folder| luxogit_core::ParentStage::review(&repo.working_changes().unwrap().into(), folder);
    let before = git(root, &["ls-files", "-su"]);
    assert!(repo.stage_parent(&parent(None).unwrap()).is_err());
    assert_eq!(git(root, &["ls-files", "-su"]), before);
    let rename = repo.rename_conflict(Path::new(names[1])).unwrap();
    repo.save_rename_conflict(&rename, Incoming, Incoming)
        .unwrap();
    assert!(parent(Some(Path::new("ours"))).is_none());
    let review = parent(None).unwrap();
    assert_eq!(review.remaining(), 1);
    assert!(review.excluded()[Path::new("ours/library")].contains("Untracked repository"));
    repo.stage_parent(&review).unwrap();
    assert!(git(root, &["ls-files", "-u"]).is_empty());
    assert!(git(root, &["ls-files", "ours/library"]).is_empty());
    assert!(!git(root, &["ls-files", names[2]]).is_empty());
}

#[test]
fn nested_paths_stage_together_without_resolving_another_conflict() {
    let names = ["old/notes.txt", "ours/guide.txt", "theirs/manual.txt"];
    let (dir, repo) = fixture(false, "false", names, true);
    let root = dir.path();
    let path = Path::new(names[1]);
    let review = repo.rename_conflict(path).unwrap();
    let index = || git(root, &["ls-files", "-u", "-z"]);
    let before = index();
    let other = git(root, &["ls-files", "-u", "-z", "--", "other.txt"]);
    assert!(!other.is_empty());
    let attrs = root.join(".git/info/attributes");
    fs::write(&attrs, "*.txt text eol=lf\n").unwrap();
    assert!(
        repo.save_rename_conflict(&review, Current, Current)
            .is_err()
    );
    fs::write(&attrs, "").unwrap();
    repo.save_rename_conflict(&review, Current, Current)
        .unwrap();
    let changes = repo.working_changes().unwrap();
    assert!(
        repo.stage_folder(&changes, Path::new("ours"), Unstaged)
            .is_err()
    );
    fs::write(&attrs, "*.txt filter=custom\n").unwrap();
    assert!(repo.stage_file(&changes, path, Unstaged).is_err());
    assert_eq!(index(), before);
    fs::write(&attrs, "").unwrap();
    repo.stage_file(&changes, path, Unstaged).unwrap();
    assert_eq!(index(), other);
}

#[test]
fn autocrlf_checks_exact_checkout_bytes_and_stages_the_parent_blob() {
    for (target, keep) in [(Current, "guide.txt"), (Incoming, "manual.txt")] {
        let (dir, repo) = with_autocrlf(true, "true");
        let root = dir.path();
        let path = Path::new(keep);
        let disk = root.join(path);
        let initial = fs::read_to_string(&disk).unwrap();
        assert!(initial.contains("\r\n"));
        let review = repo.rename_conflict(path).unwrap();
        fs::write(&disk, initial.replace("\r\n", "\n")).unwrap();
        assert!(
            repo.save_rename_conflict(&review, target, Incoming)
                .is_err()
        );
        fs::write(&disk, &initial).unwrap();
        let review = repo.rename_conflict(path).unwrap();
        repo.save_rename_conflict(&review, target, Incoming)
            .unwrap();
        let raw = git(root, &["show", "topic:manual.txt"]);
        assert_eq!(
            fs::read_to_string(&disk).unwrap(),
            String::from_utf8_lossy(&raw).replace('\n', "\r\n")
        );
        repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
            .unwrap();
        assert!(git(root, &["ls-files", "-u"]).is_empty());
        assert_eq!(git(root, &["show", &format!(":{keep}")]), raw);
        assert!(repo.working_changes().unwrap().commit_blocker().is_none());
        assert!(repo.resolution(path).is_err());
        assert!(repo.rename_conflict(path).unwrap().staged());
    }
}

#[test]
fn choose_either_path_and_independently_choose_contents_then_stage() {
    for (target, content, kept, removed, branch, edited) in [
        (Current, Incoming, "guide.txt", "manual.txt", "topic", true),
        (Incoming, Current, "manual.txt", "guide.txt", "HEAD", true),
        (
            Incoming,
            Incoming,
            "manual.txt",
            "guide.txt",
            "topic",
            false,
        ),
    ] {
        let (dir, repo) = conflict(edited);
        let root = dir.path();
        let source = if content == Current {
            "guide.txt"
        } else {
            "manual.txt"
        };
        let wanted = git(root, &["show", &format!("{branch}:{source}")]);
        fs::write(root.join("other.txt"), "staged edit").unwrap();
        git(root, &["add", "other.txt"]);
        fs::write(root.join("other.txt"), "unstaged edit").unwrap();
        let index = || git(root, &["ls-files", "--stage", "-z"]);
        let before = index();
        let changes = repo.working_changes().unwrap();
        assert_eq!(changes.reviews(&[]).filter(|f| f.unmerged).count(), 1);
        let path = Path::new(kept);
        let review = repo.rename_conflict(path).unwrap();
        assert_eq!(review.original(), Path::new("notes.txt"));
        assert_eq!(review.destination(Current), Path::new("guide.txt"));
        assert_eq!(review.destination(Incoming), Path::new("manual.txt"));
        assert_eq!(review.version(content).1, wanted);
        assert!(repo.stage_file(&changes, path, Unstaged).is_err());
        assert_eq!(index(), before);
        repo.save_rename_conflict(&review, target, content).unwrap();
        assert_eq!(fs::read(root.join(path)).unwrap(), wanted);
        assert!(!root.join(removed).exists());
        assert!(!root.join("notes.txt").exists());
        assert_eq!(index(), before);
        assert_eq!(repo.saved_resolutions().unwrap(), [path]);
        let changes = repo.working_changes().unwrap();
        assert!(
            repo.working_diff(&changes, path, Unstaged)
                .unwrap()
                .notice
                .unwrap()
                .contains(removed)
        );
        repo.stage_file(&changes, path, Unstaged).unwrap();
        assert!(git(root, &["ls-files", "-u"]).is_empty());
        assert_eq!(git(root, &["show", &format!(":{kept}")]), wanted);
        assert!(git(root, &["ls-files", "--", removed, "notes.txt"]).is_empty());
        assert_eq!(git(root, &["show", ":other.txt"]), b"staged edit");
        assert_eq!(fs::read(root.join("other.txt")).unwrap(), b"unstaged edit");
        assert!(repo.resolution_saved(path).unwrap());
    }
}

#[test]
fn changed_destinations_and_unexpected_files_block_saving_and_staging() {
    let (dir, repo) = conflict(false);
    let root = dir.path();
    let path = Path::new("guide.txt");
    let other = root.join("manual.txt");
    let index = || git(root, &["ls-files", "--stage", "-z"]);
    let before = index();
    let original = fs::read(&other).unwrap();
    let review = repo.rename_conflict(path).unwrap();
    fs::write(&other, "new work").unwrap();
    assert!(
        repo.save_rename_conflict(&review, Current, Incoming)
            .is_err()
    );
    assert_eq!(fs::read(root.join(path)).unwrap(), original);
    assert_eq!(fs::read(&other).unwrap(), b"new work");
    assert!(repo.rename_conflict(path).is_err());
    fs::write(&other, &original).unwrap();
    let review = repo.rename_conflict(path).unwrap();
    repo.save_rename_conflict(&review, Current, Incoming)
        .unwrap();
    let reopen = repo.rename_conflict(path).unwrap();
    assert_eq!(reopen.selected(), Some((Current, Incoming)));
    fs::write(&other, "unrelated file").unwrap();
    assert!(
        repo.save_rename_conflict(&reopen, Incoming, Current)
            .is_err()
    );
    assert!(
        repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
            .is_err()
    );
    assert_eq!(fs::read(&other).unwrap(), b"unrelated file");
    assert_eq!(index(), before);
    fs::remove_file(&other).unwrap();
    let reopen = repo.rename_conflict(path).unwrap();
    repo.save_rename_conflict(&reopen, Incoming, Current)
        .unwrap();
    assert_eq!(fs::read(&other).unwrap(), original);
    assert!(!root.join(path).exists());
    assert_eq!(index(), before);
    fs::write(root.join("other.txt"), "ordinary edit").unwrap();
    repo.stage_group(&repo.working_changes().unwrap(), Unstaged)
        .unwrap();
    assert!(git(root, &["ls-files", "-u"]).is_empty());
    assert_eq!(git(root, &["ls-files"]), b"manual.txt\nother.txt\n");
    assert_eq!(git(root, &["show", ":manual.txt"]), original);
    assert_eq!(git(root, &["show", ":other.txt"]), b"ordinary edit");
    repo.commit_staged(&repo.working_changes().unwrap(), "Merge topic", "")
        .unwrap();
    assert!(git(root, &["status", "--porcelain"]).is_empty());
}

#[test]
fn saved_rename_rechecks_merge_identity_even_when_the_parent_ids_are_unchanged() {
    let (dir, repo) = conflict(true);
    let root = dir.path();
    let path = Path::new("guide.txt");
    let review = repo.rename_conflict(path).unwrap();
    repo.save_rename_conflict(&review, Current, Incoming)
        .unwrap();
    let version = repo.working_changes().unwrap();
    let index = fs::read(root.join(".git/index")).unwrap();
    let marker = root.join(".git/MERGE_HEAD");
    let old = fs::metadata(&marker).unwrap().modified().unwrap();
    // Simulate another merge of the same parents starting during the
    // private updates. The saved result belongs only to the original stop.
    support::install_hook(
        root,
        "post-index-change",
        "touch -t 202001010000.00 .git/MERGE_HEAD",
    );
    let (result, warnings) = luxogit_core::with_hook_permissions(
        |_| Ok(()),
        || repo.stage_file(&version, path, Unstaged),
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_ne!(fs::metadata(marker).unwrap().modified().unwrap(), old);
    assert!(result.is_err());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(
        fs::read(root.join(path)).unwrap(),
        review.version(Incoming).1
    );
    assert!(!root.join("notes.txt").exists());
    assert!(!root.join("manual.txt").exists());
    assert!(!repo.resolution_saved(path).unwrap());
}

#[test]
fn saved_rename_rejects_an_external_partial_stage_even_after_refresh() {
    let (dir, repo) = conflict(true);
    let root = dir.path();
    let path = Path::new("guide.txt");
    let review = repo.rename_conflict(path).unwrap();
    repo.save_rename_conflict(&review, Current, Incoming)
        .unwrap();
    let seen = repo.working_changes().unwrap();
    assert_eq!(repo.reviewed_resolutions(&seen).unwrap().pending, [path]);
    git(
        root,
        &["update-index", "--force-remove", "--", "manual.txt"],
    );
    let changed = fs::read(root.join(".git/index")).unwrap();
    let fresh = repo.working_changes().unwrap();
    assert!(
        repo.reviewed_resolutions(&fresh)
            .unwrap()
            .pending
            .is_empty()
    );
    assert!(repo.stage_file(&seen, path, Unstaged).is_err());
    assert!(repo.stage_file(&fresh, path, Unstaged).is_err());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), changed);
    assert_eq!(
        fs::read(root.join(path)).unwrap(),
        review.version(Incoming).1
    );
}

#[test]
fn multiple_merge_bases_leave_competing_renames_for_external_review() {
    let (dir, _) = conflict(false);
    let root = dir.path();
    git(root, &["merge", "--abort"]);
    let id = |args: &[&str]| {
        String::from_utf8(git(root, args))
            .unwrap()
            .trim()
            .to_owned()
    };
    // Keep the exact same three file trees but give the two sides two
    // equally good merge bases. Never pick an arbitrary one for staging.
    let tree = id(&["rev-parse", "HEAD~^{tree}"]);
    let a = id(&["commit-tree", &tree, "-p", "HEAD~", "-m", "A"]);
    let b = id(&["commit-tree", &tree, "-p", "HEAD~", "-m", "B"]);
    for (branch, first, second) in [("main", &a, &b), ("topic", &b, &a)] {
        let tree = id(&["rev-parse", &format!("{branch}^{{tree}}")]);
        let tip = id(&[
            "commit-tree",
            &tree,
            "-p",
            first,
            "-p",
            second,
            "-m",
            branch,
        ]);
        git(root, &["update-ref", &format!("refs/heads/{branch}"), &tip]);
    }
    assert_eq!(
        id(&["merge-base", "--all", "HEAD", "topic"])
            .lines()
            .count(),
        2
    );
    git(root, &["merge", "topic"]);
    let repo = Repository::open(root).unwrap();
    let index = fs::read(root.join(".git/index")).unwrap();
    let seen = repo.working_changes().unwrap();
    assert_eq!(seen.files.iter().filter(|f| f.unmerged).count(), 3);
    assert!(seen.rename_paths(Path::new("guide.txt")).is_none());
    assert!(repo.rename_conflict(Path::new("guide.txt")).is_err());
    assert!(repo.stage_group(&seen, Unstaged).is_err());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
}

#[test]
fn a_partially_staged_rename_keeps_the_external_handoff() {
    let (dir, repo) = conflict(false);
    let root = dir.path();
    let path = Path::new("notes.txt");
    let review = repo.rename_conflict(path).unwrap();
    git(root, &["add", "manual.txt"]);
    let before = git(root, &["ls-files", "--stage", "-z"]);
    assert!(repo.rename_conflict(path).is_err());
    assert!(
        repo.save_rename_conflict(&review, Current, Current)
            .is_err()
    );
    let details = repo.unmerged_details().unwrap();
    assert!(details.contains("notes.txt") && details.contains("guide.txt"));
    assert_eq!(git(root, &["ls-files", "--stage", "-z"]), before);
}
