use luxogit_core::{
    ChangeSide::{self, Staged, Unstaged},
    Repository, WorkingDiff,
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
fn staging_groups_preserves_work_and_refuses_a_late_addition() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "a\n");
    fs::write(p.join("toolbar"), "b\n").unwrap();
    let previous = repo.working_changes().unwrap();
    fs::write(p.join("new file"), "added\n").unwrap();
    assert!(repo.stage_group(&previous, Unstaged).is_err());
    assert_eq!(git(p, &["show", ":toolbar"]), "a");
    let status = repo.working_changes().unwrap();
    repo.stage_group(&status, Unstaged).unwrap();
    assert_eq!(git(p, &["show", ":toolbar"]), "b");
    assert_eq!(git(p, &["show", ":new file"]), "added");
    repo.stage_group(&repo.working_changes().unwrap(), Staged)
        .unwrap();
    assert_eq!(git(p, &["diff", "--cached", "--name-only"]), "");
    assert_eq!(fs::read_to_string(p.join("new file")).unwrap(), "added\n");
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "b\n");
}

fn diff(repo: &Repository, side: ChangeSide) -> WorkingDiff {
    repo.working_diff(&repo.working_changes().unwrap(), Path::new("toolbar"), side)
        .unwrap()
}

fn apply(repo: &Repository, side: ChangeSide, prefix: &str) {
    let view = diff(repo, side);
    let line = view
        .lines
        .iter()
        .find(|line| line.text.starts_with(prefix))
        .unwrap();
    repo.stage_selection(&view, line.selection.unwrap())
        .unwrap();
}

#[test]
fn replacement_halves_and_hunks_round_trip() {
    let dir = fixture();
    let p = dir.path();
    let context = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
    let before = format!("Export\n{context}Old");
    let after = format!("Share\n{context}New");
    let repo = start(p, &before);
    fs::write(p.join("toolbar"), &after).unwrap();
    let original = diff(&repo, Unstaged);
    assert_eq!(
        original
            .lines
            .iter()
            .filter(|l| l.text.starts_with("@@"))
            .count(),
        2
    );
    assert!(
        original
            .lines
            .iter()
            .any(|l| l.text == " 1" && l.selection.is_none())
    );
    apply(&repo, Unstaged, "+Share");
    assert_eq!(
        git(p, &["show", ":toolbar"]),
        format!("Export\nShare\n{context}Old")
    );
    let changes = repo.working_changes().unwrap();
    assert_eq!(changes.files.len(), 1);
    let f = &changes.files[0];
    assert_eq!((f.staged, f.unstaged), (Some('M'), Some('M')));
    assert!(
        diff(&repo, Unstaged)
            .lines
            .iter()
            .any(|l| l.text == "-Export")
    );
    apply(&repo, Staged, "+Share");
    assert_eq!(git(p, &["show", ":toolbar"]), before);
    apply(&repo, Unstaged, "@@");
    assert_eq!(
        git(p, &["show", ":toolbar"]),
        format!("Share\n{context}Old")
    );
    apply(&repo, Staged, "@@");
    assert_eq!(diff(&repo, Unstaged).lines, original.lines);
    apply(&repo, Unstaged, "-Export");
    let ready = repo.working_changes().unwrap();
    let id = repo
        .commit_staged(&ready, "Remove Export", "Leave Share for later.")
        .unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), id);
    assert_eq!(git(p, &["show", "HEAD:toolbar"]), format!("{context}Old"));
    assert_eq!(
        git(p, &["log", "-1", "--format=%B"]),
        "Remove Export\n\nLeave Share for later."
    );
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), after);
    assert_eq!(git(p, &["status", "--short"]), " M toolbar");
}

#[test]
fn initial_commit_untracked_deletion_and_file_moves_do_not_edit_disk() {
    let dir = fixture();
    let p = dir.path();
    let repo = Repository::open(p).unwrap();
    let name = Path::new("-a file [1].txt");
    fs::write(p.join(name), "one\ntwo\n").unwrap();
    let status = repo.working_changes().unwrap();
    assert_eq!(status.files[0].unstaged, Some('?'));
    let view = repo.working_diff(&status, name, Unstaged).unwrap();
    let line = view.lines.iter().find(|l| l.text == "+two").unwrap();
    repo.stage_selection(&view, line.selection.unwrap())
        .unwrap();
    assert_eq!(git(p, &["show", ":-a file [1].txt"]), "two");
    let toggle = |repo: &Repository, side| {
        repo.stage_file(&repo.working_changes().unwrap(), name, side)
            .unwrap()
    };
    toggle(&repo, Staged);
    assert_eq!(repo.working_changes().unwrap().files[0].unstaged, Some('?'));
    toggle(&repo, Unstaged);
    repo.commit_staged(&repo.working_changes().unwrap(), "First", "")
        .unwrap();
    let repo = Repository::open(p).unwrap();
    fs::remove_file(p.join(name)).unwrap();
    toggle(&repo, Unstaged);
    assert_eq!(repo.working_changes().unwrap().files[0].staged, Some('D'));
    toggle(&repo, Staged);
    assert!(!p.join(name).exists());
    assert_eq!(git(p, &["show", ":-a file [1].txt"]), "one\ntwo");
}

#[test]
fn stale_input_external_index_lock_and_rejected_commit_leave_state_intact() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "Export\n");
    let path = Path::new("toolbar");
    fs::write(p.join(path), "Share\n").unwrap();
    let status = repo.working_changes().unwrap();
    let view = diff(&repo, Unstaged);
    fs::write(p.join(path), "Print\nNew\n").unwrap();
    assert!(
        repo.stage_selection(&view, view.lines[0].selection.unwrap())
            .is_err()
    );
    assert!(repo.stage_file(&status, path, Unstaged).is_err());
    let current = repo.working_changes().unwrap();
    fs::write(p.join(".git/index.lock"), "busy").unwrap();
    assert!(repo.stage_file(&current, path, Unstaged).is_err());
    assert_eq!(
        fs::read_to_string(p.join(".git/index.lock")).unwrap(),
        "busy"
    );
    fs::remove_file(p.join(".git/index.lock")).unwrap();
    assert_eq!(git(p, &["show", ":toolbar"]), "Export");
    repo.stage_file(&current, path, Unstaged).unwrap();
    let reviewed = repo.working_changes().unwrap();
    fs::write(p.join(path), "Newer\n").unwrap();
    git(p, &["add", "toolbar"]);
    assert!(repo.commit_staged(&reviewed, "Stale", "").is_err());
    let latest = repo.working_changes().unwrap();
    assert!(repo.commit_staged(&latest, " ", "").is_err());
    fs::write(p.join(".git/hooks/pre-commit"), "exit 1").unwrap();
    assert!(
        repo.commit_staged(&latest, "Rejected", "")
            .unwrap_err()
            .to_string()
            .contains("pre-commit")
    );
    assert_eq!(git(p, &["show", ":toolbar"]), "Newer");
    assert_eq!(git(p, &["show", "HEAD:toolbar"]), "Export");
    assert!(!p.join(".git/index.lock").exists());
}

#[test]
fn resolved_merge_rechecks_the_reviewed_index_and_all_parents() {
    let dir = fixture();
    let p = dir.path();
    start(p, "base\n");
    git(p, &["switch", "-c", "share"]);
    fs::write(p.join("toolbar"), "Share\n").unwrap();
    fs::write(p.join("menu"), "new\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "Share"]);
    let share = git(p, &["rev-parse", "HEAD"]);
    git(p, &["switch", "main"]);
    fs::write(p.join("toolbar"), "Print\n").unwrap();
    git(p, &["commit", "-am", "Print"]);
    let main = git(p, &["rev-parse", "HEAD"]);
    let output = Command::new("git")
        .arg("-C")
        .arg(p)
        .args(["merge", "share"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let repo = Repository::open(p).unwrap();
    let path = Path::new("toolbar");
    let conflicts = repo.working_changes().unwrap();
    assert!(conflicts.commit_blocker().is_some());
    assert!(repo.stage_file(&conflicts, path, Unstaged).is_err());
    let resolution = repo.resolution(path).unwrap();
    repo.save_resolution(&resolution, "Print\nShare\nHelp\n")
        .unwrap();
    apply(&repo, Unstaged, "+Share");
    let partial = repo.working_changes().unwrap();
    assert!(repo.commit_staged(&partial, "Incomplete", "").is_err());
    assert_eq!(git(p, &["show", ":toolbar"]), "Print\nShare");
    repo.stage_file(&partial, path, Unstaged).unwrap();
    let ready = repo.working_changes().unwrap();
    assert_eq!(ready.merge_parents, vec![main.clone(), share.clone()]);
    assert_eq!(ready.commit_blocker(), None);
    repo.commit_staged(&ready, "Combine", "").unwrap();
    assert_eq!(
        git(p, &["log", "-1", "--format=%P"]),
        format!("{main} {share}")
    );
    assert_eq!(git(p, &["show", "HEAD:toolbar"]), "Print\nShare\nHelp");
    assert_eq!(git(p, &["status", "--short"]), "");
}

#[test]
fn accepting_current_side_only_can_finish_with_an_unchanged_tree() {
    let dir = fixture();
    let p = dir.path();
    start(p, "base\n");
    git(p, &["switch", "-c", "share"]);
    fs::write(p.join("toolbar"), "Share\n").unwrap();
    git(p, &["commit", "-am", "Share"]);
    git(p, &["switch", "main"]);
    fs::write(p.join("toolbar"), "Print\n").unwrap();
    git(p, &["commit", "-am", "Print"]);
    let output = Command::new("git")
        .arg("-C")
        .arg(p)
        .args(["merge", "share"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let repo = Repository::open(p).unwrap();
    let path = Path::new("toolbar");
    let resolution = repo.resolution(path).unwrap();
    repo.save_resolution(&resolution, &resolution.current)
        .unwrap();
    repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
        .unwrap();
    fs::write(p.join("scratch.txt"), "keep local").unwrap();
    let ready = repo.working_changes().unwrap();
    assert!(ready.files.iter().all(|f| f.staged.is_none()));
    assert_eq!(ready.commit_blocker(), None);
    repo.commit_staged(&ready, "Retain Print", "").unwrap();
    assert_eq!(
        git(p, &["log", "-1", "--format=%P"]),
        ready.merge_parents.join(" ")
    );
    assert_eq!(git(p, &["status", "--short"]), "?? scratch.txt");
}
