use luxogit_core::{
    Repository,
    stash::{Action, Target},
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

fn child(p: &Path, name: &str) -> std::path::PathBuf {
    let path = p.join(name);
    git(p, &["init", "-b", "main", name]);
    git(&path, &["config", "user.name", "Test"]);
    git(&path, &["config", "user.email", "test@example.org"]);
    git(&path, &["config", "commit.gpgSign", "false"]);
    git(&path, &["config", "core.hooksPath", ".git/hooks"]);
    fs::write(path.join("toolbar"), "inside").unwrap();
    git(&path, &["add", "toolbar"]);
    git(&path, &["commit", "-m", "Inside"]);
    path
}

#[test]
fn nested_untracked_repo_does_not_create_an_empty_stash() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "base");
    let extra = child(p, "extra");
    let review = repo.stash_review().unwrap();
    assert!(matches!(
        review.changes.files[0].stash_target(),
        Target::Keep(_)
    ));
    assert!(review.save(&repo, "Only child", true).is_err());
    assert!(repo.stashes().unwrap().is_empty());

    fs::write(p.join("draft"), "new").unwrap();
    let review = repo.stash_review().unwrap();
    assert!(
        review
            .save_selected(&repo, "", &["draft".into(), "extra/".into()])
            .is_err()
    );
    assert!(repo.stashes().unwrap().is_empty());
    review.save(&repo, "Only ordinary untracked", true).unwrap();
    assert_eq!(
        repo.stashes().unwrap()[0].files(&repo).unwrap(),
        [Path::new("draft")]
    );
    assert_eq!(git(p, &["show", "stash^3:draft"]), "new");
    assert!(!p.join("draft").exists());
    assert_eq!(fs::read_to_string(extra.join("toolbar")).unwrap(), "inside");
}

#[test]
fn nested_dirty_and_advanced_children_stay_out_of_both_saved_trees() {
    let dir = fixture();
    let p = dir.path();
    let dirty = child(p, "dirty");
    let advanced = child(p, "advanced");
    git(p, &["add", "dirty", "advanced"]);
    let repo = start(p, "base");
    fs::write(dirty.join("toolbar"), "edit").unwrap();
    fs::write(advanced.join("toolbar"), "advanced").unwrap();
    git(&advanced, &["commit", "-am", "Advance"]);
    let tip = git(&advanced, &["rev-parse", "HEAD"]);
    assert!(repo.stash_review().unwrap().save(&repo, "", false).is_err());
    assert!(repo.stashes().unwrap().is_empty());
    fs::write(p.join("toolbar"), "staged").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "working").unwrap();
    let review = repo.stash_review().unwrap();
    assert_eq!(
        review
            .changes
            .files
            .iter()
            .filter(|f| f.stash_target().selectable())
            .count(),
        1
    );
    review.save(&repo, "Only parent", false).unwrap();
    assert_eq!(
        repo.stashes().unwrap()[0].files(&repo).unwrap(),
        [Path::new("toolbar")]
    );
    assert_eq!(git(p, &["show", "stash^2:toolbar"]), "staged");
    assert_eq!(git(p, &["show", "stash:toolbar"]), "working");
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "base");
    assert_eq!(git(&advanced, &["rev-parse", "HEAD"]), tip);
    assert_eq!(fs::read_to_string(dirty.join("toolbar")).unwrap(), "edit");
}

#[test]
fn nested_staged_pointer_saves_only_the_index_commit_and_can_be_applied() {
    let dir = fixture();
    let p = dir.path();
    let vendor = child(p, "vendor");
    git(p, &["add", "vendor"]);
    let repo = start(p, "base");
    let base = git(&vendor, &["rev-parse", "HEAD"]);
    fs::write(vendor.join("toolbar"), "second").unwrap();
    git(&vendor, &["commit", "-am", "Second"]);
    git(p, &["add", "vendor"]);
    let staged = git(&vendor, &["rev-parse", "HEAD"]);
    fs::write(vendor.join("toolbar"), "third").unwrap();
    git(&vendor, &["commit", "-am", "Third"]);
    let tip = git(&vendor, &["rev-parse", "HEAD"]);
    fs::write(vendor.join("toolbar"), "child edit").unwrap();
    git(p, &["config", "diff.ignoreSubmodules", "all"]);
    let review = repo.stash_review().unwrap();
    assert_eq!(
        review.changes.files[0].stash_target(),
        Target::StagedPointer
    );
    git(p, &["add", "vendor"]);
    assert!(review.save(&repo, "Stale", false).is_err());
    assert!(repo.stashes().unwrap().is_empty());
    assert_eq!(git(p, &["rev-parse", ":vendor"]), tip);
    git(
        p,
        &["update-index", "--cacheinfo", "160000", &staged, "vendor"],
    );
    repo.stash_review()
        .unwrap()
        .save(&repo, "Pointer", false)
        .unwrap();
    assert_eq!(
        repo.stashes().unwrap()[0].files(&repo).unwrap(),
        [Path::new("vendor")]
    );
    for rev in ["stash:vendor", "stash^2:vendor"] {
        assert_eq!(git(p, &["rev-parse", rev]), staged);
    }
    assert_eq!(git(p, &["rev-parse", ":vendor"]), base);
    assert_eq!(git(&vendor, &["rev-parse", "HEAD"]), tip);
    assert_eq!(
        fs::read_to_string(vendor.join("toolbar")).unwrap(),
        "child edit"
    );

    // Restore requires a clean checkout. Return the fixture to its base first.
    git(&vendor, &["restore", "toolbar"]);
    git(&vendor, &["switch", "--detach", &base]);
    repo.stash_review()
        .unwrap()
        .restore(&repo, 0, Action::Apply)
        .unwrap();
    assert_eq!(git(p, &["rev-parse", ":vendor"]), staged);
    assert_eq!(git(&vendor, &["rev-parse", "HEAD"]), base);
}

#[test]
fn nested_staged_addition_and_unselected_pointer_keep_their_index_entries() {
    let dir = fixture();
    let p = dir.path();
    let vendor = child(p, "vendor");
    git(p, &["add", "vendor"]);
    let repo = start(p, "base");
    let extra = child(p, "extra");
    fs::write(vendor.join("toolbar"), "second").unwrap();
    git(&vendor, &["commit", "-am", "Second"]);
    git(p, &["add", "vendor", "extra"]);
    let staged = git(p, &["ls-files", "-s", "vendor", "extra"]);
    fs::write(p.join("toolbar"), "working").unwrap();
    let review = repo.stash_review().unwrap();
    assert!(matches!(
        review
            .changes
            .file_status(Path::new("extra"))
            .unwrap()
            .stash_target(),
        Target::Keep(_)
    ));
    review
        .save_selected(&repo, "Parent file", &["toolbar".into()])
        .unwrap();
    assert_eq!(git(p, &["ls-files", "-s", "vendor", "extra"]), staged);
    assert_eq!(
        repo.stashes().unwrap()[0].files(&repo).unwrap(),
        [Path::new("toolbar")]
    );

    fs::write(p.join("toolbar"), "more").unwrap();
    repo.stash_review()
        .unwrap()
        .save(&repo, "Mixed", true)
        .unwrap();
    assert_eq!(
        repo.stashes().unwrap()[0].files(&repo).unwrap(),
        [Path::new("toolbar"), Path::new("vendor")]
    );
    assert_eq!(
        git(p, &["rev-parse", ":extra"]),
        git(&extra, &["rev-parse", "HEAD"])
    );
    assert_eq!(
        git(p, &["rev-parse", "stash^2:vendor"]),
        git(&vendor, &["rev-parse", "HEAD"])
    );
    assert_eq!(git(p, &["show", "stash:toolbar"]), "more");
}

#[test]
fn show_stash_keeps_working_files_and_the_stash_picker_available() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "base\n");
    git(p, &["config", "status.showStash", "true"]);
    fs::write(p.join("toolbar"), "saved\n").unwrap();
    git(p, &["stash", "push", "-m", "Saved"]);
    assert!(repo.working_changes().unwrap().files.is_empty());
    let saved = repo.stash_picker().unwrap().entries;
    assert_eq!(saved.len(), 1);

    fs::write(p.join("toolbar"), "changed\n").unwrap();
    fs::write(p.join("untracked"), "new\n").unwrap();
    let changes = repo.working_changes().unwrap();
    let status = |path: &str| changes.file_status(Path::new(path)).unwrap().unstaged;
    assert_eq!(status("toolbar"), Some('M'));
    assert_eq!(status("untracked"), Some('?'));
    assert_eq!(repo.stash_picker().unwrap().entries, saved);

    git(p, &["stash", "drop"]);
    assert!(repo.stash_picker().unwrap().entries.is_empty());
    assert_eq!(repo.working_changes().unwrap().files.len(), 2);
    assert_eq!(git(p, &["config", "status.showStash"]), "true");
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
    assert_eq!(git(p, &["show", "stash:toolbar"]), "changed");
    assert_eq!(git(p, &["show", "stash^2:toolbar"]), "base");
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "base\n");
    assert_eq!(
        repo.stashes().unwrap()[0].files(&repo).unwrap(),
        [Path::new("toolbar")]
    );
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
fn tracked_only_stash_refuses_untracked_file_directory_collisions() {
    for (tracked, kept) in [("foo/bar", "foo"), ("toolbar", "toolbar/keep")] {
        let dir = fixture();
        let p = dir.path();
        let file = p.join(tracked);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "original\n").unwrap();
        git(p, &["add", tracked]);
        let repo = start(p, "original\n");
        fs::write(&file, "earlier stash\n").unwrap();
        git(p, &["stash", "push"]);
        fs::remove_file(&file).unwrap();
        if tracked == "foo/bar" {
            fs::remove_dir(p.join("foo")).unwrap();
        }
        let before_replacement = repo.stash_review().unwrap();
        let local = p.join(kept);
        fs::create_dir_all(local.parent().unwrap()).unwrap();
        let bytes = b"keep\0exact bytes\r\n";
        fs::write(&local, bytes).unwrap();
        let index = fs::read(p.join(".git/index")).unwrap();
        let entries = repo.stashes().unwrap();
        for review in [before_replacement, repo.stash_review().unwrap()] {
            let err = review
                .save(&repo, "default", false)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains(tracked) && err.contains(kept) && err.contains("Keep"),
                "{err}"
            );
            assert_eq!(fs::read(&local).unwrap(), bytes);
            assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
            assert_eq!(repo.stashes().unwrap(), entries);
        }
    }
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
    git(p, &["config", "status.showStash", "true"]);
    let repo = Repository::open(p).unwrap();
    let review = repo.stash_review().unwrap();
    let e = review.restore(&repo, 0, Action::Pop).unwrap_err();
    assert!(e.to_string().contains("conflicts"), "{e}");
    assert!(repo.working_changes().unwrap().files[0].unmerged);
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

#[test]
fn selective_save_isolates_both_snapshots_and_restores_the_staging_split() {
    let dir = fixture();
    let p = dir.path();
    let names = ["feature.txt", "unrelated.txt"];
    for name in names {
        fs::write(p.join(name), "base\n").unwrap();
    }
    git(p, &["add", "."]);
    let repo = start(p, "unchanged");
    for name in names {
        fs::write(p.join(name), format!("index {name}\n")).unwrap();
        git(p, &["add", name]);
        fs::write(p.join(name), format!("disk {name}\n")).unwrap();
    }
    repo.stash_review()
        .unwrap()
        .save_selected(&repo, "Only feature", &["feature.txt".into()])
        .unwrap();
    assert_eq!(git(p, &["status", "--short"]), "MM unrelated.txt");
    assert_eq!(git(p, &["show", ":unrelated.txt"]), "index unrelated.txt");
    assert_eq!(
        fs::read_to_string(p.join("unrelated.txt")).unwrap(),
        "disk unrelated.txt\n"
    );
    assert_eq!(fs::read_to_string(p.join("feature.txt")).unwrap(), "base\n");
    for tip in ["stash^2", "stash"] {
        assert_eq!(
            git(p, &["diff", "--name-only", "stash^1", tip]),
            "feature.txt"
        );
    }
    git(
        p,
        &[
            "restore",
            "--source=HEAD",
            "--staged",
            "--worktree",
            "unrelated.txt",
        ],
    );
    let review = repo.stash_review().unwrap();
    assert!(review.entries[0].message.contains("Only feature"));
    review.restore(&repo, 0, Action::Apply).unwrap();
    assert_eq!(git(p, &["status", "--short"]), "MM feature.txt");
    assert_eq!(git(p, &["show", ":feature.txt"]), "index feature.txt");
    assert_eq!(
        fs::read_to_string(p.join("feature.txt")).unwrap(),
        "disk feature.txt\n"
    );
}

#[test]
fn selected_untracked_and_literal_paths_never_include_ignored_or_other_files() {
    let dir = fixture();
    let p = dir.path();
    for name in ["file[1]", "file1"] {
        fs::write(p.join(name), "base").unwrap();
    }
    git(p, &["add", "."]);
    let repo = start(p, "unchanged");
    fs::write(p.join(".git/info/exclude"), "ignored\n").unwrap();
    for name in ["ignored", "file[1]", "file1", "extra", "left"] {
        fs::write(p.join(name), name).unwrap();
    }
    let review = repo.stash_review().unwrap();
    assert!(
        review
            .save_selected(&repo, "", &["ignored".into()])
            .is_err()
    );
    review
        .save_selected(&repo, "", &["file[1]".into(), "extra".into()])
        .unwrap();
    assert_eq!(
        git(p, &["diff", "--name-only", "stash^1", "stash"]),
        "file[1]"
    );
    assert_eq!(
        git(p, &["ls-tree", "-r", "--name-only", "stash^3"]),
        "extra"
    );
    assert_eq!(git(p, &["show", "stash^3:extra"]), "extra");
    assert_eq!(fs::read_to_string(p.join("file[1]")).unwrap(), "base");
    assert!(!p.join("extra").exists());
    for name in ["ignored", "file1", "left"] {
        assert_eq!(fs::read_to_string(p.join(name)).unwrap(), name);
    }
}

#[test]
fn selective_save_protects_assume_unchanged_files() {
    hidden_edit(&["--assume-unchanged"], "h");
}

#[test]
fn selective_save_protects_skip_worktree_files() {
    hidden_edit(&["--skip-worktree"], "S");
}

#[test]
fn selective_save_protects_files_with_both_flags() {
    hidden_edit(&["--skip-worktree", "--assume-unchanged"], "s");
}

#[test]
fn selective_save_protects_unlisted_edits_when_stashing_every_visible_file() {
    for include_untracked in [false, true] {
        let dir = fixture();
        let p = dir.path();
        let hidden = "folder/hidden.txt";
        fs::create_dir(p.join("folder")).unwrap();
        fs::write(p.join(hidden), "original").unwrap();
        git(p, &["add", hidden]);
        let repo = start(p, "base");
        git(p, &["update-index", "--assume-unchanged", "--", hidden]);
        fs::write(p.join(hidden), "invisible edit").unwrap();
        fs::write(p.join("toolbar"), "staged").unwrap();
        git(p, &["add", "toolbar"]);
        fs::write(p.join("toolbar"), "working").unwrap();
        fs::write(p.join("scratch.txt"), "scratch").unwrap();
        let review = repo.stash_review().unwrap();
        assert!(
            review
                .changes
                .files
                .iter()
                .all(|f| f.path != Path::new(hidden))
        );
        review
            .save(&repo, "All visible", include_untracked)
            .unwrap();
        assert_eq!(
            fs::read_to_string(p.join(hidden)).unwrap(),
            "invisible edit"
        );
        assert!(git(p, &["ls-files", "-v", "--", hidden]).starts_with("h "));
        for tree in [":", "stash:", "stash^2:"] {
            assert_eq!(git(p, &["show", &format!("{tree}{hidden}")]), "original");
        }
        assert_eq!(git(p, &["show", "stash^2:toolbar"]), "staged");
        assert_eq!(git(p, &["show", "stash:toolbar"]), "working");
        assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "base");
        if include_untracked {
            assert!(!p.join("scratch.txt").exists());
            assert_eq!(git(p, &["show", "stash^3:scratch.txt"]), "scratch");
            repo.stash_review()
                .unwrap()
                .restore(&repo, 0, Action::Apply)
                .unwrap();
            assert_eq!(
                fs::read_to_string(p.join(hidden)).unwrap(),
                "invisible edit"
            );
            assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "working");
            assert_eq!(git(p, &["show", ":toolbar"]), "staged");
        } else {
            assert_eq!(
                fs::read_to_string(p.join("scratch.txt")).unwrap(),
                "scratch"
            );
        }
    }
}

#[test]
fn restore_protects_hidden_edits_without_blocking_inspection_or_drop() {
    hidden_restore(false, "assume-unchanged");
}

#[test]
fn restore_protects_hidden_edits_at_renamed_destinations() {
    for flag in ["assume-unchanged", "skip-worktree"] {
        hidden_restore(true, flag);
    }
}

fn hidden_restore(renamed: bool, flag: &str) {
    let dir = fixture();
    let p = dir.path();
    start(p, "base");
    fs::write(p.join("toolbar"), "saved").unwrap();
    git(p, &["stash", "push", "-m", "Earlier version"]);
    let name = if renamed {
        git(p, &["mv", "toolbar", "new.txt"]);
        git(p, &["commit", "-m", "Rename after stashing"]);
        "new.txt"
    } else {
        "toolbar"
    };
    let repo = Repository::open(p).unwrap();
    git(p, &["update-index", &format!("--{flag}"), "--", name]);
    // Keep size and mtime identical. A stat-only check cannot see this edit.
    let target = p.join(name);
    let modified = target.metadata().unwrap().modified().unwrap();
    fs::write(&target, "mine").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&target)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let review = repo.stash_review().unwrap();
    assert!(review.changes.files.is_empty());
    assert_eq!(
        review.entries[0].files(&repo).unwrap(),
        [Path::new("toolbar")]
    );
    let patches = review.entries[0]
        .preview(&repo, Path::new("toolbar"))
        .unwrap();
    assert!(
        patches
            .iter()
            .any(|patch| patch.text.as_ref().is_ok_and(|s| s.contains("+saved")))
    );
    let before = fs::read(p.join(".git/index")).unwrap();
    for action in [Action::Apply, Action::Pop] {
        let result = review.restore(&repo, 0, action);
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
        let reason = result.unwrap_err().to_string();
        assert!(reason.contains(name) && reason.contains(flag), "{reason}");
        assert_eq!(fs::read(p.join(".git/index")).unwrap(), before);
        assert_eq!(repo.stashes().unwrap(), review.entries);
    }
    review.restore(&repo, 0, Action::Drop).unwrap();
    assert!(repo.stashes().unwrap().is_empty());
    assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
}

fn hidden_edit(flags: &[&str], tag: &str) {
    let dir = fixture();
    let p = dir.path();
    let name = "feature[1].txt";
    let file = p.join(name);
    fs::write(&file, "base").unwrap();
    git(p, &["add", "."]);
    let repo = start(p, "original");
    fs::write(&file, "staged").unwrap();
    git(p, &["add", "--", name]);
    for flag in flags {
        git(p, &["update-index", flag, "--", name]);
    }
    fs::write(&file, "hidden working edit").unwrap();
    fs::write(p.join("toolbar"), "other edit").unwrap();
    let review = repo.stash_review().unwrap();
    let hidden = review
        .changes
        .files
        .iter()
        .find(|f| f.path == Path::new(name))
        .unwrap();
    assert_eq!((hidden.staged, hidden.unstaged), (Some('M'), None));
    let before = fs::read(p.join(".git/index")).unwrap();
    for mode in [None, Some(false), Some(true)] {
        let result = match mode {
            None => review.save_selected(&repo, "", &[name.into()]),
            Some(include_untracked) => review.save(&repo, "", include_untracked),
        };
        assert_eq!(fs::read_to_string(&file).unwrap(), "hidden working edit");
        let reason = result.unwrap_err().to_string();
        assert!(
            reason.contains(name) && flags.iter().all(|flag| reason.contains(&flag[2..])),
            "{reason}"
        );
        assert_eq!(fs::read(p.join(".git/index")).unwrap(), before);
        assert!(repo.stashes().unwrap().is_empty());
    }

    // The same flagged entry must not prevent an independent selective save.
    review
        .save_selected(&repo, "", &["toolbar".into()])
        .unwrap();
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "original");
    assert_eq!(fs::read_to_string(file).unwrap(), "hidden working edit");
    assert_eq!(git(p, &["show", &format!(":{name}")]), "staged");
    assert!(
        git(p, &["ls-files", "-v"])
            .lines()
            .any(|line| line == format!("{tag} {name}"))
    );
    for tree in ["stash", "stash^2"] {
        assert_eq!(git(p, &["show", &format!("{tree}:{name}")]), "base");
    }
}

#[test]
fn stale_same_size_edit_and_replaced_deletion_do_not_create_stashes() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "base");
    let file = p.join("toolbar");
    fs::write(&file, "then").unwrap();
    let modified = file.metadata().unwrap().modified().unwrap();
    let review = repo.stash_review().unwrap();
    fs::write(&file, "next").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert!(
        review
            .save_selected(&repo, "", &["toolbar".into()])
            .is_err()
    );
    git(p, &["rm", "--cached", "toolbar"]);
    let error = repo
        .stash_review()
        .unwrap()
        .save_selected(&repo, "", &["toolbar".into()])
        .unwrap_err();
    assert!(error.to_string().contains("isolate"), "{error}");
    assert!(repo.stashes().unwrap().is_empty());
    assert_eq!(fs::read_to_string(file).unwrap(), "next");
    assert_eq!(git(p, &["diff", "--cached", "--name-status"]), "D\ttoolbar");
}

#[test]
fn preview_pins_the_older_stash_and_preserves_a_dirty_checkout_after_renumbering() {
    use luxogit_core::stash::Part;
    let dir = fixture();
    let p = dir.path();
    start(p, "base\n");
    let edit = |text| fs::write(p.join("toolbar"), text).unwrap();
    edit("first index\n");
    git(p, &["add", "toolbar"]);
    edit("first disk\n");
    git(p, &["stash", "push", "-m", "similar"]);
    edit("newer\n");
    git(p, &["stash", "push", "-m", "similar"]);
    edit("advanced\n");
    git(p, &["commit", "-am", "Advance"]);
    let repo = Repository::open(p).unwrap();
    let older = repo.stashes().unwrap().remove(1);
    edit("external\n");
    git(p, &["stash", "push"]);
    edit("local index\n");
    git(p, &["add", "toolbar"]);
    edit("local work\n");
    let before = repo.stash_review().unwrap();
    let patches = older.preview(&repo, Path::new("toolbar")).unwrap();
    assert_eq!(patches.len(), 2);
    assert_eq!(patches[0].part, Part::Staged);
    assert_eq!(patches[1].part, Part::Unstaged);
    assert!(
        patches[0]
            .text
            .as_ref()
            .unwrap()
            .contains("-base\n+first index")
    );
    assert!(
        patches[1]
            .text
            .as_ref()
            .unwrap()
            .contains("-first index\n+first disk")
    );
    assert_eq!(repo.stash_review().unwrap(), before);
}

#[test]
fn previews_show_index_only_edits_untracked_additions_and_deleted_binary_or_large_files() {
    use luxogit_core::stash::Part;
    let dir = fixture();
    let p = dir.path();
    fs::write(p.join("old.txt"), "gone\n").unwrap();
    git(p, &["add", "old.txt"]);
    let repo = start(p, "base\n");
    fs::write(p.join("toolbar"), "saved index\n").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "base\n").unwrap();
    fs::remove_file(p.join("old.txt")).unwrap();
    fs::write(p.join("bin"), [1, 0, 3]).unwrap();
    fs::write(p.join("large"), "x".repeat(513 * 1024)).unwrap();
    fs::write(p.join("notes[1]"), "scratch\n").unwrap();
    git(p, &["stash", "push", "-u"]);
    let entry = repo.stashes().unwrap().remove(0);
    let read = |name: &str| entry.preview(&repo, Path::new(name)).unwrap();
    assert!(entry.files(&repo).unwrap().contains(&"toolbar".into()));
    let both = read("toolbar");
    assert_eq!(both.len(), 2);
    assert!(both[0].text.as_ref().unwrap().contains("+saved index"));
    assert!(
        both[1]
            .text
            .as_ref()
            .unwrap()
            .contains("-saved index\n+base")
    );
    let addition = read("notes[1]");
    assert_eq!(addition[0].part, Part::Untracked);
    assert_eq!(addition[0].status, 'A');
    assert!(addition[0].text.as_ref().unwrap().contains("+scratch"));
    let deleted = read("old.txt");
    assert_eq!(deleted[0].status, 'D');
    assert!(deleted[0].text.as_ref().unwrap().contains("-gone"));
    for (name, reason) in [("bin", "Binary"), ("large", "512 KiB")] {
        assert!(
            read(name)[0]
                .text
                .as_ref()
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
    }
}
