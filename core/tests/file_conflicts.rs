use luxogit_core::{
    ChangeSide::Unstaged,
    ConflictChoice::{Current, Incoming},
    Repository,
};
use std::{fs, path::Path, process::Command};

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
    let expected = if args[0] == "merge" { 1 } else { 0 };
    assert_eq!(
        output.status.code(),
        Some(expected),
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

const FILE: &str = "art work.bin";
const OLD: &[u8] = b"\x00\xffbase";
const OURS: &[u8] = b"\xff\0local\n";
const THEIRS: &[u8] = b"incoming\x00\xfe\r\n";

fn conflict(
    base: Option<&[u8]>,
    ours: Option<&[u8]>,
    theirs: Option<&[u8]>,
    rename: bool,
) -> (tempfile::TempDir, Repository) {
    conflict_at(FILE, base, ours, theirs, rename)
}

fn conflict_at(
    name: &str,
    base: Option<&[u8]>,
    ours: Option<&[u8]>,
    theirs: Option<&[u8]>,
    rename: bool,
) -> (tempfile::TempDir, Repository) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-b", "main"]);
    for (field, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.org"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
    ] {
        git(root, &["config", field, value]);
    }
    let file = root.join(name);
    if let Some(data) = base {
        fs::write(&file, data).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "--allow-empty", "-qm", "Base"]);
    for (branch, bytes) in [("topic", theirs), ("main", ours)] {
        if branch == "topic" {
            git(root, &["switch", "-qc", branch]);
        } else {
            git(root, &["switch", "-q", branch]);
        }
        if branch == "main" && rename {
            git(root, &["mv", name, "renamed.bin"]);
        } else if let Some(data) = bytes {
            fs::write(&file, data).unwrap();
        } else {
            git(root, &["rm", "--", name]);
        }
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", branch]);
    }
    git(root, &["merge", "topic"]);
    let repo = Repository::open(root).unwrap();
    (dir, repo)
}

#[test]
fn binary_and_both_added_preserve_exact_source_bytes_and_stage_only_on_request() {
    for base in [Some(OLD), None] {
        let (dir, repo) = conflict(base, Some(OURS), Some(THEIRS), false);
        let root = dir.path();
        let path = Path::new(FILE);
        let index = git(root, &["ls-files", "-u", "-z"]);
        assert!(repo.resolution(path).is_err());
        let source = repo.file_conflict(path).unwrap();
        assert_eq!(source.base().is_some(), base.is_some());
        assert_eq!(source.preview_bytes(Current).unwrap(), OURS);
        assert_eq!(source.preview_bytes(Incoming).unwrap(), THEIRS);
        assert!(
            repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
                .is_err()
        );
        repo.save_file_conflict(&source, Incoming).unwrap();
        assert_eq!(fs::read(root.join(path)).unwrap(), THEIRS);
        assert_eq!(git(root, &["ls-files", "-u", "-z"]), index);
        assert!(repo.save_file_conflict(&source, Current).is_err());
        let reviewed = repo.working_changes().unwrap();
        repo.stage_file(&reviewed, path, Unstaged).unwrap();
        assert_eq!(git(root, &["show", ":art work.bin"]), THEIRS);
        assert!(git(root, &["ls-files", "-u"]).is_empty());
        assert!(repo.resolution_saved(path).unwrap());
        assert_eq!(
            repo.file_conflict(path)
                .unwrap()
                .preview_bytes(Current)
                .unwrap(),
            OURS
        );
    }
}

#[test]
fn large_image_choices_stream_without_a_preview_and_recheck_disk_and_index() {
    let name = "large photo.JpG";
    let path = Path::new(name);
    let mut ours = vec![0; 8 * 1024 * 1024 + 1];
    ours[..OURS.len()].copy_from_slice(OURS);
    let mut theirs = vec![0; 32 * 1024 * 1024 + 1];
    theirs[..THEIRS.len()].copy_from_slice(THEIRS);
    let (dir, repo) = conflict_at(name, Some(OLD), Some(&ours), Some(&theirs), false);
    let root = dir.path();
    let file = root.join(path);
    let index = git(root, &["ls-files", "-u", "-z"]);
    let source = repo.file_conflict(path).unwrap();
    assert!(source.matches_disk(Current));
    assert_eq!(source.version(Incoming).unwrap().1, theirs.len() as u64);
    assert_eq!(
        source.preview_bytes(Incoming).unwrap_err().kind(),
        std::io::ErrorKind::FileTooLarge
    );
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("version.copy");
    source.export_version(Incoming, &target).unwrap();
    assert_eq!(
        source.export_version(Current, &target).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&target).unwrap(), theirs);
    let inside = root.join("version.copy");
    assert!(source.export_version(Current, &inside).is_err());
    assert!(!inside.exists());
    assert_eq!(fs::read(&file).unwrap(), ours);
    assert_eq!(git(root, &["ls-files", "-u", "-z"]), index);

    // A same-size edit after review must survive a failed save.
    *ours.last_mut().unwrap() = 1;
    fs::write(&file, &ours).unwrap();
    assert!(repo.save_file_conflict(&source, Incoming).is_err());
    assert_eq!(fs::read(&file).unwrap(), ours);
    assert!(!repo.resolution_saved(path).unwrap());
    *ours.last_mut().unwrap() = 0;
    fs::write(&file, &ours).unwrap();
    repo.save_file_conflict(&source, Incoming).unwrap();
    assert_eq!(fs::read(&file).unwrap(), theirs);
    assert_eq!(git(root, &["ls-files", "-u", "-z"]), index);
    let reopened = repo.file_conflict(path).unwrap();
    assert!(reopened.matches_disk(Incoming));
    repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
        .unwrap();
    assert!(git(root, &["ls-files", "-u"]).is_empty());
    assert_eq!(
        git(root, &["rev-parse", &format!(":{name}")]).trim_ascii(),
        source.version(Incoming).unwrap().0.as_bytes()
    );
    assert!(repo.save_file_conflict(&reopened, Current).is_err());
    assert_eq!(fs::read(&file).unwrap(), theirs);
}

#[test]
fn large_nonimage_versions_still_require_external_resolution() {
    let large = vec![0; 8 * 1024 * 1024 + 1];
    let (_dir, repo) = conflict(Some(OLD), Some(OURS), Some(&large), false);
    let error = repo.file_conflict(Path::new(FILE)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::FileTooLarge);
    assert!(error.to_string().contains("Incoming"));
}

#[test]
fn modify_delete_can_restore_then_remove_either_side_and_finish() {
    for (ours, theirs, delete, keep) in [
        (Some(OURS), None, Incoming, Current),
        (None, Some(OURS), Current, Incoming),
    ] {
        let (dir, repo) = conflict(Some(OLD), ours, theirs, false);
        let root = dir.path();
        let path = Path::new(FILE);
        let file = root.join(path);
        let index = git(root, &["ls-files", "-u"]);
        let choice = repo.file_conflict(path).unwrap();
        assert!(choice.version(delete).is_none());
        repo.save_file_conflict(&choice, delete).unwrap();
        assert!(!file.exists());
        assert!(repo.resolution_saved(path).unwrap());
        fs::write(&file, "another editor").unwrap();
        assert!(!repo.resolution_saved(path).unwrap());
        assert!(
            repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
                .is_err()
        );
        assert!(repo.file_conflict(path).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"another editor");
        fs::remove_file(&file).unwrap();
        repo.save_file_conflict(&repo.file_conflict(path).unwrap(), keep)
            .unwrap();
        assert_eq!(fs::read(&file).unwrap(), OURS);
        repo.save_file_conflict(&repo.file_conflict(path).unwrap(), delete)
            .unwrap();
        assert_eq!(git(root, &["ls-files", "-u"]), index);
        let changes = repo.working_changes().unwrap();
        assert!(changes.commit_blocker().is_some());
        assert!(
            repo.working_diff(&changes, path, Unstaged)
                .unwrap()
                .notice
                .unwrap()
                .contains("deletion")
        );
        repo.stage_file(&changes, path, Unstaged).unwrap();
        assert!(git(root, &["ls-files", "--stage"]).is_empty());
        assert!(repo.resolution_saved(path).unwrap());
        repo.commit_staged(&repo.working_changes().unwrap(), "Merge topic", "")
            .unwrap();
        assert!(git(root, &["status", "--porcelain"]).is_empty());
        assert!(!file.exists());
    }
}

#[test]
fn reject_rename_delete_and_never_erase_external_work() {
    let (dir, repo) = conflict(Some(OLD), Some(OLD), None, true);
    let renamed = Path::new("renamed.bin");
    assert!(repo.file_conflict(renamed).is_err());
    let report = repo.unmerged_details().unwrap();
    assert!(report.contains("renamed.bin") && report.contains("100644"));
    assert!(report.contains("Base") && report.contains("Current") && !report.contains("Incoming"));
    assert_eq!(fs::read(dir.path().join(renamed)).unwrap(), OLD);

    let (dir, repo) = conflict(Some(OLD), Some(OURS), None, false);
    let path = Path::new(FILE);
    let file = dir.path().join(path);
    let input = repo.file_conflict(path).unwrap();
    fs::write(&file, b"\xff\0other\n").unwrap();
    assert!(repo.save_file_conflict(&input, Incoming).is_err());
    assert!(repo.file_conflict(path).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"\xff\0other\n");
    fs::write(&file, OURS).unwrap();
    git(dir.path(), &["add", "--", FILE]);
    assert!(repo.save_file_conflict(&input, Incoming).is_err());
    assert_eq!(fs::read(&file).unwrap(), OURS);
    assert!(!repo.resolution_saved(path).unwrap());
}

#[test]
fn locks_and_content_filters_are_rechecked_before_exposing_or_staging_a_choice() {
    let (dir, repo) = conflict(Some(OLD), Some(OURS), Some(THEIRS), false);
    let root = dir.path();
    let path = Path::new(FILE);
    let input = repo.file_conflict(path).unwrap();
    let original = git(root, &["ls-files", "-u"]);
    let lock = root.join(".git/index.lock");
    fs::write(&lock, "busy").unwrap();
    assert!(repo.save_file_conflict(&input, Incoming).is_err());
    assert_eq!(fs::read_to_string(&lock).unwrap(), "busy");
    fs::remove_file(lock).unwrap();
    let attributes = root.join(".git/info/attributes");
    fs::write(&attributes, "*.bin filter=custom\n").unwrap();
    assert!(repo.file_conflict(path).is_err());
    assert!(repo.save_file_conflict(&input, Incoming).is_err());
    assert_eq!(fs::read(root.join(path)).unwrap(), OURS);
    fs::write(&attributes, "").unwrap();
    repo.save_file_conflict(&input, Incoming).unwrap();
    fs::write(&attributes, "*.bin text eol=lf\n").unwrap();
    assert!(
        repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
            .is_err()
    );
    assert_eq!(git(root, &["ls-files", "-u"]), original);
    assert_eq!(fs::read(root.join(path)).unwrap(), THEIRS);
}

#[test]
fn binary_merge_attribute_wins_even_for_printable_bytes() {
    let (dir, repo) = conflict(Some(b"base"), Some(b"one"), Some(b"two"), false);
    let path = Path::new(FILE);
    // Model the output of Git's binary merge driver, which leaves ours.
    fs::write(dir.path().join(".git/info/attributes"), "*.bin binary\n").unwrap();
    fs::write(dir.path().join(path), b"one").unwrap();
    assert!(repo.resolution(path).is_err());
    let conflict = repo.file_conflict(path).unwrap();
    repo.save_file_conflict(&conflict, Incoming).unwrap();
    assert_eq!(fs::read(dir.path().join(path)).unwrap(), b"two");
    assert!(!git(dir.path(), &["ls-files", "-u"]).is_empty());
}
