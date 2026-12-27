use luxogit_core::{Repository, stash::Action};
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
fn drop_follows_the_reviewed_object_without_applying_or_losing_local_work() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "base\n");
    let save = |text: &str| {
        fs::write(p.join("toolbar"), text).unwrap();
        git(p, &["stash", "push", "-m", text]);
        repo.stash_review().unwrap()
    };
    let first = save("first");
    let second = save("second");
    fs::write(p.join("toolbar"), "index").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "disk").unwrap();
    first.restore(&repo, 0, Action::Drop).unwrap();
    assert_eq!(repo.stashes().unwrap(), second.entries[..1]);
    assert!(first.restore(&repo, 0, Action::Drop).is_err());
    assert_eq!(git(p, &["show", ":toolbar"]), "index");
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "disk");
}

#[test]
fn save_inspect_pin_apply_and_pop_a_specific_stash() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "base\n");
    fs::write(p.join("toolbar"), "staged\n").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "working\n").unwrap();
    fs::write(p.join("scratch.txt"), "hello\n").unwrap();
    fs::write(p.join(".git/info/exclude"), "ignored\n").unwrap();
    fs::write(p.join("ignored"), "untouched\n").unwrap();
    repo.stash_review()
        .unwrap()
        .save(&repo, "Toolbar", true)
        .unwrap();
    assert_eq!(git(p, &["status", "--short"]), "");
    assert_eq!(
        fs::read_to_string(p.join("ignored")).unwrap(),
        "untouched\n"
    );
    let original = repo.stash_review().unwrap();
    assert!(original.entries[0].message.contains("Toolbar"));
    assert_eq!(
        original.entries[0].files(&repo).unwrap(),
        [Path::new("scratch.txt"), Path::new("toolbar")]
    );
    fs::write(p.join("toolbar"), "later\n").unwrap();
    git(p, &["stash", "push", "-m", "Newer"]);
    assert!(original.restore(&repo, 0, Action::Pop).is_err());
    assert_eq!(git(p, &["status", "--short"]), "");
    let review = repo.stash_review().unwrap();
    assert_eq!(review.entries.len(), 2);
    review.restore(&repo, 0, Action::Apply).unwrap();
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "later\n");
    assert_eq!(repo.stash_review().unwrap().entries, review.entries);
    git(p, &["restore", "toolbar"]);
    review.restore(&repo, 1, Action::Pop).unwrap();
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "working\n");
    assert_eq!(git(p, &["show", ":toolbar"]), "staged");
    assert_eq!(
        fs::read_to_string(p.join("scratch.txt")).unwrap(),
        "hello\n"
    );
    assert_eq!(repo.stash_review().unwrap().entries, review.entries[..1]);
}

#[test]
fn tracked_by_default_and_stale_or_ignored_files_are_preserved() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "base\n");
    fs::write(p.join("toolbar"), "changed\n").unwrap();
    let review = repo.stash_review().unwrap();
    fs::write(p.join("scratch.txt"), "hello\n").unwrap();
    assert!(review.save(&repo, "Stale", false).is_err());
    repo.stash_review().unwrap().save(&repo, "", false).unwrap();
    assert_eq!(
        fs::read_to_string(p.join("scratch.txt")).unwrap(),
        "hello\n"
    );
    let dirty = repo.stash_review().unwrap();
    assert!(dirty.restore(&repo, 0, Action::Pop).is_err());
    dirty.save(&repo, "Scratch", true).unwrap();
    fs::write(p.join(".git/info/exclude"), "scratch.txt\n").unwrap();
    fs::write(p.join("scratch.txt"), "keep local\n").unwrap();
    let clean = repo.stash_review().unwrap();
    assert!(clean.restore(&repo, 0, Action::Pop).is_err());
    assert_eq!(
        fs::read_to_string(p.join("scratch.txt")).unwrap(),
        "keep local\n"
    );
    assert_eq!(repo.stash_review().unwrap().entries, clean.entries);
}

#[test]
fn conflicted_pop_keeps_the_stash_until_explicit_drop() {
    let dir = fixture();
    let p = dir.path();
    start(p, "base\n");
    fs::write(p.join("toolbar"), "saved\n").unwrap();
    git(p, &["stash", "push", "-m", "Saved"]);
    fs::write(p.join("toolbar"), "new\n").unwrap();
    git(p, &["commit", "-am", "New"]);
    let repo = Repository::open(p).unwrap();
    let review = repo.stash_review().unwrap();
    let e = review.restore(&repo, 0, Action::Pop).unwrap_err();
    assert!(e.to_string().contains("conflicts"), "{e}");
    let conflict = repo.stash_review().unwrap();
    assert!(conflict.restore(&repo, 0, Action::Drop).is_err());
    assert_eq!(conflict.entries, review.entries);
    assert_eq!(conflict.retained.as_deref(), Some(review.entries[0].id()));
    let file = Path::new("toolbar");
    let editor = repo.resolution(file).unwrap();
    repo.save_resolution(&editor, "new\nsaved\n").unwrap();
    repo.stage_file(
        &repo.working_changes().unwrap(),
        file,
        luxogit_core::ChangeSide::Unstaged,
    )
    .unwrap();
    let resolved = repo.stash_review().unwrap();
    assert!(resolved.restore(&repo, 0, Action::Pop).is_err());
    resolved.restore(&repo, 0, Action::Drop).unwrap();
    assert_eq!(git(p, &["show", ":toolbar"]), "new\nsaved");
    assert!(repo.stash_review().unwrap().entries.is_empty());
}
