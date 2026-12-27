use luxogit_core::{Checkout, Repository, Revision};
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

fn remote() -> (tempfile::TempDir, Repository, Revision) {
    let dir = fixture();
    let p = dir.path();
    start(p, "Share\n");
    git(p, &["remote", "add", "origin", "."]);
    git(
        p,
        &["update-ref", "refs/remotes/origin/feature/share", "HEAD"],
    );
    fs::write(p.join("toolbar"), "Print\n").unwrap();
    git(p, &["commit", "-am", "Print"]);
    let repo = Repository::open(p).unwrap();
    let at = Revision::Named(
        repo.refs
            .iter()
            .find(|r| r.short() == "origin/feature/share")
            .unwrap()
            .clone(),
    );
    (dir, repo, at)
}

#[test]
fn branch_creation_leaves_working_files_index_and_head_unchanged() {
    let (dir, repo, remote) = remote();
    let p = dir.path();
    fs::write(p.join("toolbar"), "staged\n").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "work\n").unwrap();
    let index = fs::read(p.join(".git/index")).unwrap();
    let at = Revision::Commit(remote.id().into());
    repo.create_branch("local-only", &at).unwrap();
    repo.create_branch("published", &remote).unwrap();
    let current = Repository::open(p).unwrap();
    assert_eq!(current.head, repo.head);
    assert_eq!(current.branch, repo.branch);
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"work\n");
    for (name, upstream) in [
        ("local-only", None),
        ("published", Some("refs/remotes/origin/feature/share")),
    ] {
        let branch = current.refs.iter().find(|r| r.short() == name).unwrap();
        assert_eq!(branch.tip, remote.id());
        assert_eq!(branch.upstream.as_deref(), upstream);
    }
    assert!(
        repo.create_branch("local-only", &Revision::Commit(repo.head.clone().unwrap()))
            .is_err()
    );
}

#[test]
fn explicit_tracking_can_switch_and_never_uses_an_unreviewed_remote_tip() {
    let (dir, repo, at) = remote();
    let p = dir.path();
    let create = || Checkout::Create {
        name: "local-share".into(),
        at: at.clone(),
    };
    git(
        p,
        &["update-ref", "refs/remotes/origin/feature/share", "HEAD"],
    );
    assert!(repo.checkout(&create()).is_err());
    assert!(repo.create_branch("local-share", &at).is_err());
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
    assert_eq!(git(p, &["branch", "--list", "local-share"]), "");
    git(
        p,
        &["update-ref", "refs/remotes/origin/feature/share", at.id()],
    );
    repo.checkout(&create()).unwrap();
    assert_eq!(git(p, &["branch", "--show-current"]), "local-share");
    assert_eq!(
        git(p, &["rev-parse", "--symbolic-full-name", "@{upstream}"]),
        "refs/remotes/origin/feature/share"
    );
    assert_eq!(
        fs::read_to_string(p.join("toolbar")).unwrap().trim(),
        "Share"
    );
}
