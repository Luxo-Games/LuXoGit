use luxogit_core::{
    ChangeSide::{Staged, Unstaged},
    Repository,
    file::WorkingPath,
};
use std::{fs, path::Path, process::Command};

fn git(p: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(p)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Folio Tester"),
        ("user.email", "folio@example.org"),
        ("core.autocrlf", "false"),
        ("core.hooksPath", ".git/hooks"),
        ("commit.gpgSign", "false"),
    ] {
        git(p, &["config", key, value]);
    }
    dir
}

fn start(p: &Path, content: &str) -> Repository {
    fs::write(p.join("toolbar"), content).unwrap();
    git(p, &["add", "toolbar"]);
    git(p, &["commit", "-m", "Root"]);
    Repository::open(p).unwrap()
}

#[test]
fn consecutive_saves_keep_the_separator_across_unterminated_text() {
    for ending in ["\r\n", "\n"] {
        let dir = fixture();
        let p = dir.path();
        let repo = start(p, &format!("old{ending}text{ending}"));
        let index = fs::read(p.join(".git/index")).unwrap();
        let file = Path::new("toolbar");
        let history = repo
            .commit_file(repo.head.as_deref().unwrap(), file)
            .unwrap();
        let mut editor = history.edit(&repo).unwrap();
        for short in ["one", ""] {
            let saved = editor.save(&repo, short).unwrap();
            assert_eq!(fs::read(p.join(file)).unwrap(), short.as_bytes());
            editor = saved.save(&repo, "next\nline\n").unwrap();
            assert_eq!(
                fs::read_to_string(p.join(file)).unwrap(),
                format!("next{ending}line{ending}")
            );
        }
        let saved = editor.save(&repo, "mine").unwrap();
        fs::write(p.join(file), "external").unwrap();
        assert!(saved.save(&repo, "draft").is_err());
        assert_eq!(saved.text(), "mine");
        assert_eq!(fs::read(p.join(file)).unwrap(), b"external");
        assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    }
}

#[test]
fn history_index_and_disk_are_distinct_and_saving_keeps_staging() {
    let dir = fixture();
    let p = dir.path();
    let file = Path::new("toolbar");
    let repo = start(p, "Share\n");
    let tip = repo.head.as_deref().unwrap();
    fs::write(p.join(file), "Print\n").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join(file), "Print\r\nPreview\r\n").unwrap();
    let before = fs::read(p.join(".git/index")).unwrap();
    let history = repo.commit_file(tip, file).unwrap();
    let changes = repo.working_changes().unwrap();
    let staged = repo.change_file(&changes, file, Staged).unwrap();
    let work = repo.change_file(&changes, file, Unstaged).unwrap();
    assert_eq!(history.text(), "Share\n");
    assert_eq!(history.working_path(), WorkingPath::File);
    assert_eq!(staged.text(), "Print\n");
    assert!(staged.save(&repo, "Wrong\n").is_err());
    assert!(history.save(&repo, "Wrong\n").is_err());
    assert_eq!(history.edit(&repo).unwrap().text(), work.text());
    assert_eq!(staged.edit(&repo).unwrap().text(), work.text());
    let saved = work.save(&repo, "Print\nPreview\nMore\n").unwrap();
    assert_eq!(
        fs::read(p.join(file)).unwrap(),
        b"Print\r\nPreview\r\nMore\r\n"
    );
    assert_eq!(before, fs::read(p.join(".git/index")).unwrap());
    // An external EOL-only change also invalidates the old draft.
    fs::write(p.join(file), "Print\nPreview\nMore\n").unwrap();
    assert!(saved.save(&repo, "Lost\n").is_err());
    assert_eq!(fs::read(p.join(file)).unwrap(), b"Print\nPreview\nMore\n");
    assert!(repo.change_file(&changes, file, Unstaged).is_err());
}

#[test]
fn history_stays_readable_when_a_file_and_directory_trade_places() {
    let dir = fixture();
    let p = dir.path();
    let toolbar = p.join("toolbar");
    let child = toolbar.join("readme");
    let first = start(p, "First\r\n雪\r\n").head.unwrap();
    fs::remove_file(&toolbar).unwrap();
    fs::create_dir(&toolbar).unwrap();
    fs::write(&child, "Nested\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "Directory"]);

    let check = |id: &str, path: &str, expected: &str, working: &Path, bytes: &[u8]| {
        let repo = Repository::open(p).unwrap();
        let index = fs::read(p.join(".git/index")).unwrap();
        let file = Path::new(path);
        let snapshot = repo.commit_file(id, file).unwrap();
        assert_eq!(snapshot.text(), expected);
        assert_eq!(snapshot.working_path(), WorkingPath::Unavailable);
        assert!(!snapshot.editable());
        assert!(snapshot.edit(&repo).is_err());
        assert!(snapshot.save(&repo, "Wrong").is_err());
        assert!(repo.preview_file_restore(id, file).is_err());
        assert_eq!(fs::read(working).unwrap(), bytes);
        assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
        assert_eq!(git(p, &["status", "--porcelain"]), "");
        repo.head.unwrap()
    };
    let second = check(&first, "toolbar", "First\r\n雪\r\n", &child, b"Nested\n");
    fs::remove_file(&child).unwrap();
    fs::remove_dir(&toolbar).unwrap();
    fs::write(&toolbar, "Final\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "File again"]);
    check(&second, "toolbar/readme", "Nested\n", &toolbar, b"Final\n");
}

#[test]
fn restore_replaces_exact_disk_bytes_without_moving_head_or_touching_the_index() {
    let dir = fixture();
    let p = dir.path();
    let path = Path::new("toolbar");
    let first = start(p, "A\r\n").head.unwrap();
    fs::write(p.join(path), "B\n").unwrap();
    git(p, &["commit", "-am", "Second"]);
    let repo = Repository::open(p).unwrap();
    fs::write(p.join(path), "C\n").unwrap();
    fs::write(p.join("unrelated"), "keep").unwrap();
    git(p, &["add", "toolbar", "unrelated"]);
    fs::write(p.join(path), "D\n").unwrap();
    let index = fs::read(p.join(".git/index")).unwrap();
    let preview = || repo.preview_file_restore(&first, path).unwrap();
    let cancelled = preview();
    assert_eq!(cancelled.before(), "D\n");
    assert_eq!(cancelled.after(), "A\r\n");
    drop(cancelled);
    assert_eq!(fs::read(p.join(path)).unwrap(), b"D\n");
    preview().apply(&repo).unwrap();
    assert_eq!(fs::read(p.join(path)).unwrap(), b"A\r\n");
    assert_eq!(fs::read(p.join("unrelated")).unwrap(), b"keep");
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(git(p, &["show", ":toolbar"]), "C");
    assert_eq!(git(p, &["rev-parse", "HEAD"]), repo.head.unwrap());
}

#[test]
fn restore_requires_a_fresh_comparison_after_external_changes() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    let path = Path::new("toolbar");
    let tip = repo.head.as_deref().unwrap();
    let preview = || repo.preview_file_restore(tip, path);
    fs::write(p.join(path), "work\n").unwrap();
    let stale = preview().unwrap();
    fs::write(p.join(path), "work\r\n").unwrap();
    assert!(stale.apply(&repo).is_err());
    let stale = preview().unwrap();
    git(p, &["add", "toolbar"]);
    assert!(stale.apply(&repo).is_err());
    let stale = preview().unwrap();
    git(p, &["switch", "-c", "same-tip"]);
    assert!(stale.apply(&repo).is_err());
    assert_eq!(fs::read(p.join(path)).unwrap(), b"work\r\n");
    git(p, &["switch", "main"]);
    fs::write(p.join(path), b"binary\0").unwrap();
    assert!(preview().is_err());
    fs::remove_file(p.join(path)).unwrap();
    assert!(preview().is_err());
}

#[test]
fn creation_never_overwrites_a_file_that_appeared_or_a_switched_branch() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "Share\n");
    let file = Path::new("toolbar");
    let history = || {
        repo.commit_file(repo.head.as_deref().unwrap(), file)
            .unwrap()
    };
    fs::remove_file(p.join(file)).unwrap();
    fs::create_dir(p.join(file)).unwrap();
    let blocked = history();
    fs::remove_dir(p.join(file)).unwrap();
    // Removing the obstacle must not turn a blocked snapshot into a creation request.
    assert!(blocked.edit(&repo).is_err());
    let absent = history();
    assert_eq!(absent.working_path(), WorkingPath::Missing);
    let draft = absent.edit(&repo).unwrap();
    assert!(!draft.exists());
    assert_eq!(draft.text(), "Share\n");
    fs::write(p.join(file), "new").unwrap();
    assert!(draft.save(&repo, "Wrong").is_err());
    assert_eq!(fs::read(p.join(file)).unwrap(), b"new");
    fs::remove_file(p.join(file)).unwrap();
    let created = draft.save(&repo, "Local").unwrap();
    assert_eq!(fs::read(p.join(file)).unwrap(), b"Local");
    git(p, &["switch", "-c", "another"]);
    assert!(created.save(&repo, "Wrong").is_err());
    assert_eq!(fs::read(p.join(file)).unwrap(), b"Local");
}

#[test]
#[cfg(target_os = "linux")]
fn editing_and_restoring_a_script_preserves_execution_and_case() {
    use std::os::unix::fs::PermissionsExt;

    let dir = fixture();
    let p = dir.path();
    let file = Path::new("run");
    git(p, &["config", "core.filemode", "true"]);
    fs::write(p.join(file), "#!/bin/sh\n").unwrap();
    fs::set_permissions(p.join(file), fs::Permissions::from_mode(0o750)).unwrap();
    fs::write(p.join("Run"), "separate\n").unwrap();
    git(p, &["add", "run", "Run"]);
    git(p, &["commit", "-m", "Script"]);
    let repo = Repository::open(p).unwrap();
    let history = || {
        repo.commit_file(repo.head.as_deref().unwrap(), file)
            .unwrap()
    };
    let script = "#!/bin/sh\necho hello\n";
    history().edit(&repo).unwrap().save(&repo, script).unwrap();
    assert_eq!(
        fs::metadata(p.join(file)).unwrap().permissions().mode() & 0o777,
        0o750
    );
    repo.stage_file(&repo.working_changes().unwrap(), file, Unstaged)
        .unwrap();
    assert!(git(p, &["ls-files", "--stage", "run"]).starts_with("100755"));
    assert_eq!(git(p, &["show", ":Run"]), "separate");
    assert_eq!(fs::read(p.join("Run")).unwrap(), b"separate\n");

    fs::remove_file(p.join(file)).unwrap();
    let draft = history().edit(&repo).unwrap();
    draft.save(&repo, draft.text()).unwrap();
    assert_ne!(
        fs::metadata(p.join(file)).unwrap().permissions().mode() & 0o100,
        0
    );
    assert_eq!(git(p, &["diff", "HEAD", "--", "run"]), "");
}

#[test]
#[cfg(unix)]
fn replacing_a_draft_with_a_symlink_cannot_overwrite_its_target() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "Share\n");
    let file = Path::new("toolbar");
    let draft = repo
        .commit_file(repo.head.as_deref().unwrap(), file)
        .unwrap()
        .edit(&repo)
        .unwrap();
    fs::rename(p.join(file), p.join("original")).unwrap();
    std::os::unix::fs::symlink("original", p.join(file)).unwrap();
    let history = repo
        .commit_file(repo.head.as_deref().unwrap(), file)
        .unwrap();
    assert_eq!(history.working_path(), WorkingPath::Unavailable);
    assert_eq!(history.text(), "Share\n");
    assert!(history.edit(&repo).is_err());
    assert!(draft.save(&repo, "Wrong\n").is_err());
    assert!(p.join(file).is_symlink());
    assert_eq!(fs::read(p.join("original")).unwrap(), b"Share\n");
}

#[test]
fn refuse_unreviewed_paths_and_binary_content() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "Share\n");
    fs::write(p.join("toolbar"), b"binary\0").unwrap();
    let status = repo.working_changes().unwrap();
    for file in ["toolbar", "../toolbar", ".git/config", ".git/HEAD"] {
        assert!(
            repo.change_file(&status, Path::new(file), Unstaged)
                .is_err()
        );
    }
    assert!(repo.commit_file("--help", Path::new("toolbar")).is_err());
    fs::write(p.join("invalid"), [0xff]).unwrap();
    fs::write(p.join("large"), vec![b'x'; 512 * 1024 + 1]).unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "Unsupported snapshots"]);
    let tip = git(p, &["rev-parse", "HEAD"]);
    for file in ["toolbar", "invalid", "large"] {
        fs::remove_file(p.join(file)).unwrap();
        fs::create_dir(p.join(file)).unwrap();
        assert!(repo.commit_file(&tip, Path::new(file)).is_err());
    }
}
