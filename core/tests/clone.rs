use luxogit_core::{
    Repository,
    clone::{Progress, clone_repository, destination, suggested_name},
};
use std::{fs, io::ErrorKind, path::Path, process::Command};

#[test]
fn urls_and_portable_folder_names() {
    for source in [
        "https://git.example/studio/Beacon.git",
        "git@git.example:org/studio/Beacon.git",
        "ssh://git@git.example:2222/studio/Beacon.git/",
    ] {
        assert_eq!(suggested_name(source).unwrap(), "Beacon");
    }
    for source in [
        "",
        "http://host/repo",
        "https://user:password@host/repo",
        "https://token@host/repo",
        "https://host/project?token=value",
        "git@site:password@host/repo",
        "ssh://user:secret@host/repo",
        "ssh://host:99999/repo",
        "relative/path",
        "ext::helper",
    ] {
        assert!(suggested_name(source).is_err());
    }
    let dir = tempfile::tempdir().unwrap();
    for invalid in [
        "",
        ".",
        "..",
        ".Git",
        "folder/other",
        "con.txt",
        "a\\b",
        "folder.",
        "C:",
        "bad?",
    ] {
        assert!(destination(dir.path(), invalid).is_err());
    }
    assert!(destination(Path::new("relative"), "Beacon").is_err());
    assert_eq!(
        destination(dir.path(), "Manual name").unwrap(),
        dir.path().join("Manual name")
    );
}

fn git(path: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(path)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=Folio",
            "-c",
            "user.email=folio@example.org",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
}

#[test]
fn clone_tracks_default_branch_and_protects_existing_folders() {
    let dir = tempfile::Builder::new()
        .prefix("Clone test ")
        .tempdir()
        .unwrap();
    let parent = dir.path();
    git(parent, &["init", "-b", "trunk", "original"]);
    let source = parent.join("original");
    fs::write(source.join("hello"), "hello").unwrap();
    git(&source, &["add", "hello"]);
    git(&source, &["commit", "-m", "hello"]);
    let url = source.to_str().unwrap();
    let clone = || clone_repository(url, parent, "Manual name", None, &Progress::default());
    let checkout = clone().unwrap();
    let repo = Repository::open(&checkout).unwrap();
    assert_eq!(repo.branch.as_deref(), Some("refs/heads/trunk"));
    assert_eq!(
        repo.refs[0].upstream.as_deref(),
        Some("refs/remotes/origin/trunk")
    );
    assert_eq!(fs::read_to_string(checkout.join("hello")).unwrap(), "hello");
    assert!(git(&checkout, &["status", "--porcelain"]).is_empty());
    assert_eq!(git(&checkout, &["remote", "get-url", "origin"]), url);
    fs::write(checkout.join("hello"), "edited").unwrap();
    assert_eq!(clone().unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(
        fs::read_to_string(checkout.join("hello")).unwrap(),
        "edited"
    );
    #[cfg(windows)]
    assert_eq!(
        clone_repository(url, parent, "MANUAL NAME", None, &Progress::default())
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
}

#[test]
fn cancellation_and_failed_clones_leave_parent_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path();
    let progress = Progress::default();
    let missing = parent.join("missing");
    let source = missing.to_str().unwrap();
    progress.cancel();
    assert_eq!(
        clone_repository(source, parent, "cancelled", None, &progress)
            .unwrap_err()
            .kind(),
        ErrorKind::Interrupted
    );
    assert!(clone_repository(source, parent, "failed", None, &Progress::default()).is_err());
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn hook_clone_uses_reviewed_global_hook_and_null_old_tip() {
    // Change global Git configuration only in this test's child process.
    if let Some(parent) = std::env::var_os("LUXOGIT_TEST_CLONE_PARENT") {
        let parent = Path::new(&parent);
        let source = parent.join("source");
        let (result, warnings) = luxogit_core::with_hook_permissions(
            |h| {
                assert_eq!(h.name, "post-checkout");
                Ok(())
            },
            || {
                clone_repository(
                    source.to_str().unwrap(),
                    parent,
                    "copy",
                    None,
                    &Progress::default(),
                )
            },
        );
        let target = result.unwrap();
        assert!(warnings.is_empty());
        let id = git(&target, &["rev-parse", "HEAD"]);
        assert_eq!(
            fs::read_to_string(target.join(".git/args")).unwrap().trim(),
            format!("{} {id} 1", "0".repeat(id.len()))
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main", "source"]);
    git(
        &p.join("source"),
        &["commit", "--allow-empty", "-m", "Root"],
    );
    let folder = p.join("global hooks");
    fs::create_dir(&folder).unwrap();
    let hook = folder.join("post-checkout");
    fs::write(&hook, "#!/bin/sh\necho \"$@\" > .git/args\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(
        p,
        &[
            "config",
            "--file",
            "global",
            "core.hooksPath",
            folder.to_str().unwrap(),
        ],
    );
    assert!(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "hook_clone_uses_reviewed_global_hook_and_null_old_tip"
            ])
            .env("LUXOGIT_TEST_CLONE_PARENT", p)
            .env("GIT_CONFIG_GLOBAL", p.join("global"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap()
            .success()
    );
}
