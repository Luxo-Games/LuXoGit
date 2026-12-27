use luxogit_core::{Diff, Repository};
use std::{fs, path::Path, process::Command};

#[test]
fn one_count_pass_tracks_root_rename_binary_and_literal_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .args([
                "-c",
                "user.name=Folio",
                "-c",
                "user.email=folio@example.org",
                "-c",
                "core.autocrlf=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-b", "main"]);
    fs::write(root.join("old.txt"), "alpha\nbeta\ngamma\ndelta\n").unwrap();
    fs::write(root.join("binary.dat"), [0, 1, 2, 3]).unwrap();
    fs::write(root.join("remove.me"), "gone\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "Root"]);
    let old = git(&["rev-parse", "HEAD"]);
    let repo = Repository::open(root).unwrap();
    let commit = repo.history().unwrap().next_page(1).unwrap().pop().unwrap();
    let initial = Diff::for_commit(&commit, 0)
        .unwrap()
        .line_counts(&repo)
        .unwrap();
    assert_eq!(initial[Path::new("binary.dat")], None);
    assert_eq!(initial[Path::new("old.txt")], Some([4, 0]));

    git(&["mv", "old.txt", "renamed [1].txt"]);
    fs::write(
        root.join("renamed [1].txt"),
        "alpha\nbeta\ngamma\ndelta\nextra\n",
    )
    .unwrap();
    fs::write(root.join("binary.dat"), [0, 2, 3, 4]).unwrap();
    fs::write(root.join("é with spaces"), "one\ntwo").unwrap();
    fs::remove_file(root.join("remove.me")).unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-m", "Changes"]);
    let id = git(&["rev-parse", "HEAD"]);
    let diff = Diff::between(&old, &id);
    let counts = diff.line_counts(&repo).unwrap();
    assert_eq!(diff.changes(&repo).unwrap().len(), counts.len());
    assert_eq!(counts[Path::new("renamed [1].txt")], Some([1, 0]));
    assert_eq!(counts[Path::new("remove.me")], Some([0, 1]));
    assert_eq!(counts[Path::new("é with spaces")], Some([2, 0]));
    assert_eq!(counts[Path::new("binary.dat")], None);
    assert!(git(&["status", "--porcelain"]).is_empty());
}
