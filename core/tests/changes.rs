use luxogit_core::{
    ChangeSide::{self, Staged, Unstaged},
    ParentStage, Repository, WorkingDiff,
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
    init(dir.path());
    dir
}

fn init(p: &Path) {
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
}

fn start(p: &Path, content: &str) -> Repository {
    fs::write(p.join("toolbar"), content).unwrap();
    git(p, &["add", "toolbar"]);
    git(p, &["commit", "-m", "Root"]);
    Repository::open(p).unwrap()
}

#[test]
fn working_image_versions_are_raw_bounded_and_never_partially_stageable() {
    let dir = fixture();
    let p = dir.path();
    let file = Path::new("art.JPEG");
    let path = p.join(file);
    fs::write(&path, "red").unwrap();
    git(p, &["add", "art.JPEG"]);
    let repo = start(p, "start");
    fs::write(&path, "green").unwrap();
    git(p, &["add", "art.JPEG"]);
    fs::write(&path, "blue").unwrap();
    let read = |side| repo.working_diff(&repo.working_changes().unwrap(), file, side);
    let staged = read(Staged).unwrap();
    assert_eq!(
        staged.image_sides(),
        Some([Some(&b"red"[..]), Some(&b"green"[..])])
    );
    let disk = read(Unstaged).unwrap();
    assert_eq!(
        disk.image_sides(),
        Some([Some(&b"green"[..]), Some(&b"blue"[..])])
    );
    assert!(staged.lines.is_empty() && disk.lines.is_empty());
    assert!(
        repo.stage_selection(&disk, luxogit_core::StageSelection::Line(0))
            .is_err()
    );
    fs::write(&path, "gray").unwrap();
    assert!(repo.discard(&disk, None).is_err());
    assert_eq!(
        read(Unstaged).unwrap().image_sides().unwrap()[1],
        Some(&b"gray"[..])
    );
    assert_eq!(git(p, &["show", ":art.JPEG"]), "green");
    fs::remove_file(&path).unwrap();
    assert_eq!(read(Unstaged).unwrap().image_sides().unwrap()[1], None);
    fs::File::create(&path)
        .unwrap()
        .set_len(12 * 1024 * 1024 + 1)
        .unwrap();
    assert!(read(Unstaged).unwrap_err().to_string().contains("12 MiB"));
    assert_eq!(read(Staged).unwrap().image_sides(), staged.image_sides());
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

#[test]
fn nested_repositories_have_an_explicit_parent_stage_with_per_path_guidance() {
    let dir = fixture();
    let p = dir.path();
    let children = [
        "PCB A/.history",
        "PCB A/libraries/MX_V2",
        "PCB B/.history",
        "PCB B/libraries/MX_V2",
    ];
    for path in children {
        let child = p.join(path);
        fs::create_dir_all(&child).unwrap();
        init(&child);
        start(&child, "library");
        git(p, &["add", path]);
    }
    let repo = start(p, "original");
    for (i, path) in children.iter().enumerate() {
        let child = p.join(path);
        fs::write(child.join("toolbar"), "edit").unwrap();
        if i % 2 == 1 {
            git(&child, &["commit", "-qam", "Move library"]);
        }
    }
    let child_state = || {
        children.map(|path| {
            let child = p.join(path);
            (
                git(&child, &["rev-parse", "HEAD"]),
                git(&child, &["write-tree"]),
                git(&child, &["diff"]),
            )
        })
    };
    let before = child_state();
    fs::write(p.join("PCB A/board.kicad_pcb"), "layout").unwrap();
    fs::write(p.join("PCB B/board.kicad_pro"), "project").unwrap();
    for i in 0..149 {
        fs::write(p.join(format!("path-{i}")), "ordinary").unwrap();
    }
    let seen = repo.working_changes().unwrap().into();
    let review = ParentStage::review(&seen, None).unwrap();
    assert_eq!(review.remaining(), 151);
    assert_eq!(review.excluded().len(), 4);
    for (i, path) in children.iter().enumerate() {
        assert!(
            !seen
                .file_status(Path::new(path))
                .unwrap()
                .can_stop_tracking()
        );
        let hint = review.excluded()[Path::new(path)];
        assert!(
            hint.contains(if i % 2 == 0 {
                "Local edits"
            } else {
                "Different commit"
            }),
            "{hint}"
        );
    }
    let explicit = ["path-0".into(), children[0].into()];
    let error = repo.stage_files(&seen, Unstaged, &explicit).unwrap_err();
    assert!(error.to_string().contains(children[0]), "{error}");
    let only = children.map(std::path::PathBuf::from);
    let blocked = repo
        .stage_files(&seen, Unstaged, &only)
        .unwrap_err()
        .to_string();
    assert!(
        children.iter().all(|path| blocked.contains(path)),
        "{blocked}"
    );
    assert_eq!(git(p, &["diff", "--cached"]), "");
    repo.stage_parent(&review).unwrap();
    let staged = git(p, &["diff", "--cached", "--name-only"]);
    assert_eq!(staged.lines().count(), 151);
    assert!(staged.contains("board.kicad_pcb") && staged.contains("board.kicad_pro"));
    let tree = git(p, &["write-tree"]);
    let rest = ParentStage::review(&repo.working_changes().unwrap().into(), None).unwrap();
    assert_eq!(rest.remaining(), 0);
    assert_eq!(rest.excluded(), review.excluded());
    assert!(repo.stage_parent(&rest).is_err());
    assert_eq!(git(p, &["write-tree"]), tree);
    assert_eq!(child_state(), before);
}

#[test]
fn nested_repository_left_on_disk_after_staged_removal_is_excluded() {
    let dir = fixture();
    let p = dir.path();
    let child = p.join("vendor");
    fs::create_dir(&child).unwrap();
    init(&child);
    start(&child, "library");
    git(p, &["add", "vendor"]);
    let repo = start(p, "original");
    git(p, &["rm", "--cached", "vendor"]);
    fs::write(child.join("toolbar"), "local edit").unwrap();
    fs::write(p.join("board.kicad_pcb"), "layout").unwrap();

    let review = ParentStage::review(&repo.working_changes().unwrap().into(), None).unwrap();
    assert_eq!(review.remaining(), 1);
    assert!(review.excluded()[Path::new("vendor")].contains("Untracked repository"));
    repo.stage_parent(&review).unwrap();
    assert_eq!(git(p, &["show", ":board.kicad_pcb"]), "layout");
    assert_eq!(
        git(p, &["diff", "--cached", "--name-status", "--", "vendor"]),
        "D\tvendor"
    );
    assert_eq!(git(&child, &["show", ":toolbar"]), "library");
    assert_eq!(
        fs::read_to_string(child.join("toolbar")).unwrap(),
        "local edit"
    );
}

#[test]
fn unstage_nested_pointer_directs_the_user_to_the_parent() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    let child = p.join("vendor");
    fs::create_dir(&child).unwrap();
    init(&child);
    start(&child, "library");
    git(p, &["add", "vendor"]);
    fs::write(child.join("toolbar"), "local edit").unwrap();
    let tree = git(p, &["write-tree"]);
    let seen = repo.working_changes().unwrap();
    for result in [
        repo.stage_file(&seen, Path::new("vendor"), Staged),
        repo.stage_group(&seen, Staged),
    ] {
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains("unstage") && error.contains("parent"),
            "{error}"
        );
    }
    assert_eq!(git(p, &["write-tree"]), tree);
}

#[test]
fn nested_folder_review_checks_scope_staleness_and_preserves_partial_work() {
    let dir = fixture();
    let p = dir.path();
    let child = p.join("lib/vendor");
    fs::create_dir_all(&child).unwrap();
    init(&child);
    start(&child, "original");
    fs::write(child.join("toolbar"), "local edit").unwrap();
    git(p, &["add", "lib/vendor"]);
    let repo = start(p, "original");
    fs::write(p.join("toolbar"), "staged").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "working").unwrap();
    fs::write(p.join("lib/first"), "ok").unwrap();
    fs::write(p.join("lib/last"), "before").unwrap();
    let review = |folder: &str| {
        ParentStage::review(
            &repo.working_changes().unwrap().into(),
            Some(Path::new(folder)),
        )
    };
    let tree = git(p, &["write-tree"]);
    assert!(repo.stage_parent(&review("").unwrap()).is_err());
    assert!(review("other").is_none());
    let stale = review("lib").unwrap();
    assert_eq!(stale.remaining(), 2);
    let last = p.join("lib/last");
    let stamp = fs::metadata(&last).unwrap().modified().unwrap();
    fs::write(&last, "edited").unwrap();
    fs::File::options()
        .write(true)
        .open(&last)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    assert!(repo.stage_parent(&stale).is_err());
    fs::write(p.join(".gitattributes"), "lib/last filter=external\n").unwrap();
    let error = repo.stage_parent(&review("lib").unwrap()).unwrap_err();
    assert!(error.to_string().contains("content filter"), "{error}");
    assert_eq!(git(p, &["write-tree"]), tree);
    fs::remove_file(p.join(".gitattributes")).unwrap();
    let stale = review("lib").unwrap();
    git(&child, &["commit", "-qam", "Advance"]);
    assert!(repo.stage_parent(&stale).is_err());
    repo.stage_parent(&review("lib").unwrap()).unwrap();
    assert_eq!(git(p, &["show", ":lib/last"]), "edited");
    assert_eq!(git(p, &["show", ":toolbar"]), "staged");
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "working");
    assert_eq!(
        git(p, &["diff", "--cached", "--name-only"]),
        "lib/first\nlib/last\ntoolbar"
    );
}

#[test]
fn folder_staging_is_recursive_and_preserves_other_index_entries() {
    let dir = fixture();
    let p = dir.path();
    fs::create_dir_all(p.join("src/ui")).unwrap();
    fs::create_dir(p.join("src-old")).unwrap();
    fs::write(p.join("src/removed"), "original\n").unwrap();
    fs::write(p.join("src/ui/file"), "original\n").unwrap();
    git(p, &["add", "src"]);
    let repo = start(p, "original\n");
    fs::remove_file(p.join("src/removed")).unwrap();
    fs::write(p.join("src/new file"), "new\n").unwrap();
    fs::write(p.join("src/ui/file"), "staged\n").unwrap();
    fs::write(p.join("toolbar"), "staged\n").unwrap();
    git(p, &["add", "src/ui/file", "toolbar"]);
    fs::write(p.join("src/ui/file"), "working\n").unwrap();
    fs::write(p.join("toolbar"), "working\n").unwrap();
    fs::write(p.join("src-old/file"), "untracked\n").unwrap();

    let folder = Path::new("src");
    repo.stage_folder(&repo.working_changes().unwrap(), folder, Unstaged)
        .unwrap();
    assert_eq!(
        git(p, &["diff", "--cached", "--name-only"]),
        "src/new file\nsrc/removed\nsrc/ui/file\ntoolbar"
    );
    assert_eq!(git(p, &["show", ":src/ui/file"]), "working");
    assert_eq!(git(p, &["show", ":toolbar"]), "staged");
    repo.stage_folder(&repo.working_changes().unwrap(), folder, Staged)
        .unwrap();
    assert_eq!(git(p, &["diff", "--cached", "--name-only"]), "toolbar");
    assert_eq!(git(p, &["show", ":toolbar"]), "staged");
    assert_eq!(git(p, &["show", ":src/ui/file"]), "original");
    assert_eq!(
        fs::read_to_string(p.join("src/ui/file")).unwrap(),
        "working\n"
    );
    assert_eq!(fs::read_to_string(p.join("src/new file")).unwrap(), "new\n");
    assert!(!p.join("src/removed").exists());
}

#[test]
fn folder_staging_rejects_stale_or_blocked_groups_without_partial_writes() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original\n");
    fs::create_dir(p.join("src")).unwrap();
    fs::write(p.join("src/first"), "ok\n").unwrap();
    fs::write(p.join(".gitattributes"), "src/last filter=external\n").unwrap();
    let seen = repo.working_changes().unwrap();
    let folder = Path::new("src");
    fs::write(p.join("src/last"), "blocked\n").unwrap();
    assert!(repo.stage_folder(&seen, folder, Unstaged).is_err());
    let current = repo.working_changes().unwrap();
    let error = repo.stage_folder(&current, folder, Unstaged).unwrap_err();
    assert!(error.to_string().contains("content filter"), "{error}");
    assert_eq!(git(p, &["diff", "--cached", "--name-only"]), "");
    assert!(
        repo.stage_folder(&current, Path::new(""), Unstaged)
            .is_err()
    );
    assert!(repo.stage_folder(&current, folder, Staged).is_err());
}

#[test]
fn folder_replacements_round_trip_and_refuse_overlapping_unselected_entries() {
    let dir = fixture();
    let p = dir.path();
    fs::create_dir_all(p.join("src/old")).unwrap();
    fs::write(p.join("src/old/file"), "old child").unwrap();
    fs::write(p.join("src/new"), "old parent").unwrap();
    git(p, &["add", "src"]);
    let repo = start(p, "original");
    fs::write(p.join("toolbar"), "staged").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "remaining edit").unwrap();
    fs::remove_file(p.join("src/old/file")).unwrap();
    fs::remove_dir(p.join("src/old")).unwrap();
    fs::write(p.join("src/old"), "new parent").unwrap();
    fs::remove_file(p.join("src/new")).unwrap();
    fs::create_dir(p.join("src/new")).unwrap();
    fs::write(p.join("src/new/file"), "new child").unwrap();

    let folder = Path::new("src");
    let index = || fs::read(p.join(".git/index")).unwrap();
    let original = index();
    let before = repo.working_changes().unwrap();
    // A folder cannot silently stage the deletion of its namesake.
    assert!(
        repo.stage_folder(&before, Path::new("src/new"), Unstaged)
            .is_err()
    );
    assert_eq!(index(), original);
    repo.stage_folder(&before, folder, Unstaged).unwrap();
    assert_eq!(git(p, &["ls-files"]), "src/new/file\nsrc/old\ntoolbar");
    assert_eq!(git(p, &["show", ":src/new/file"]), "new child");
    assert_eq!(git(p, &["show", ":src/old"]), "new parent");
    assert_eq!(git(p, &["show", ":toolbar"]), "staged");
    assert_eq!(git(p, &["diff", "--name-only"]), "toolbar");

    let staged = index();
    let after = repo.working_changes().unwrap();
    for path in ["src/new", "src/old/file"] {
        assert!(repo.stage_files(&after, Staged, &[path.into()]).is_err());
        assert_eq!(index(), staged);
    }
    repo.stage_folder(&after, folder, Staged).unwrap();
    assert_eq!(repo.working_changes().unwrap(), before);
    assert_eq!(git(p, &["show", ":src/old/file"]), "old child");
    assert_eq!(git(p, &["show", ":src/new"]), "old parent");
    assert_eq!(git(p, &["show", ":toolbar"]), "staged");
    assert_eq!(fs::read(p.join("src/new/file")).unwrap(), b"new child");
    assert_eq!(fs::read(p.join("src/old")).unwrap(), b"new parent");
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"remaining edit");
}

#[test]
fn selection_stages_a_literal_name_and_a_deletion_without_the_replacement_directory() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    fs::remove_file(p.join("toolbar")).unwrap();
    fs::create_dir(p.join("toolbar")).unwrap();
    fs::write(p.join("toolbar/child"), "keep untracked").unwrap();
    fs::write(p.join("-a [1]"), b"one\0two").unwrap();
    fs::write(p.join("-a 1"), "unselected").unwrap();
    let paths = ["-a [1]", "toolbar"].map(Into::into);
    let before = repo.working_changes().unwrap();
    repo.stage_files(&before, Unstaged, &paths).unwrap();
    assert_eq!(git(p, &["ls-files", "-z"]), "-a [1]\0");
    assert_eq!(git(p, &["show", ":-a [1]"]), "one\0two");
    assert_eq!(
        git(p, &["ls-files", "--others", "-z"]),
        "-a 1\0toolbar/child\0"
    );
    repo.stage_files(&repo.working_changes().unwrap(), Staged, &paths)
        .unwrap();
    assert_eq!(repo.working_changes().unwrap(), before);
    assert_eq!(git(p, &["show", ":toolbar"]), "original");
    assert_eq!(
        fs::read(p.join("toolbar/child")).unwrap(),
        b"keep untracked"
    );
    assert_eq!(fs::read(p.join("-a [1]")).unwrap(), b"one\0two");
    assert_eq!(fs::read(p.join("-a 1")).unwrap(), b"unselected");
}

#[cfg(unix)]
#[test]
fn reviewing_a_literal_unix_name_never_expands_a_pathspec_or_hides_a_replacement() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    let literal = Path::new(":(glob)*");
    let path = p.join(literal);
    fs::write(&path, "before").unwrap();
    fs::write(p.join("another"), "outside the selection").unwrap();
    let seen = repo.working_changes().unwrap();
    let stamp = path.metadata().unwrap().modified().unwrap();
    fs::write(&path, "after!").unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    assert!(repo.stage_file(&seen, literal, Unstaged).is_err());
    assert_eq!(git(p, &["ls-files"]), "toolbar");
    repo.stage_files(
        &repo.working_changes().unwrap(),
        Unstaged,
        &[literal.to_owned()],
    )
    .unwrap();
    assert_eq!(git(p, &["ls-files"]), ":(glob)*\ntoolbar");
    assert_eq!(git(p, &["show", "::(glob)*"]), "after!");
    assert_eq!(git(p, &["ls-files", "--others"]), "another");
}

#[cfg(unix)]
#[test]
fn whole_file_staging_rechecks_the_literal_target_of_a_tracked_symlink() {
    use std::os::unix::fs::symlink;

    let dir = fixture();
    let p = dir.path();
    let link = p.join("link");
    git(p, &["config", "core.symlinks", "true"]);
    symlink("original", &link).unwrap();
    git(p, &["add", "link"]);
    let repo = start(p, "original");
    let replace = |target: &str| {
        fs::remove_file(&link).unwrap();
        symlink(target, &link).unwrap();
        assert!(
            Command::new("touch")
                .args(["-h", "-t", "202001010000.00"])
                .arg(&link)
                .status()
                .unwrap()
                .success()
        );
        fs::symlink_metadata(&link).unwrap().modified().unwrap()
    };

    // Both targets are dangling and compare equal as Paths. Git stores the
    // literal spelling, including every slash.
    let stamp = replace("a//b/c");
    fs::write(p.join("another"), "outside the selection").unwrap();
    let seen = repo.working_changes().unwrap();
    let index = fs::read(p.join(".git/index")).unwrap();
    assert_eq!(replace("a/b//c"), stamp);
    let path = Path::new("link");
    assert!(!seen.file_status(path).unwrap().can_stop_tracking());
    for action in [
        repo.stage_file(&seen, path, Unstaged),
        repo.stage_group(&seen, Unstaged),
    ] {
        let error = action.unwrap_err().to_string();
        assert!(error.contains("Refresh Changes"), "{error}");
        assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
        assert!(!p.join(".git/index.lock").exists());
        assert_eq!(fs::read_link(&link).unwrap().as_os_str(), "a/b//c");
    }

    let fresh = repo.working_changes().unwrap();
    assert_ne!(seen, fresh);
    repo.stage_file(&fresh, path, Unstaged).unwrap();
    assert_eq!(git(p, &["show", ":link"]), "a/b//c");
    assert_eq!(git(p, &["ls-files", "--others"]), "another");
}

#[test]
fn private_index_keeps_same_size_edits_with_a_matching_timestamp() {
    use std::time::{Duration, SystemTime};

    let dir = fixture();
    let p = dir.path();
    git(p, &["config", "core.trustctime", "false"]);
    git(p, &["config", "core.checkStat", "minimal"]);
    let stamp = |name| {
        fs::File::options()
            .write(true)
            .open(p.join(name))
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
            .unwrap();
    };
    fs::write(p.join("toolbar"), "a\n").unwrap();
    stamp("toolbar");
    git(p, &["add", "toolbar"]);
    git(p, &["commit", "-m", "Root"]);
    fs::write(p.join("toolbar"), "b\n").unwrap();
    stamp("toolbar");
    stamp(".git/index");
    // Stage another path first so Git rewrites the private index.
    fs::write(p.join("another"), "first\n").unwrap();
    let repo = Repository::open(p).unwrap();
    let changes = repo.working_changes().unwrap();
    assert_eq!(changes.files.len(), 2);
    repo.stage_group(&changes, Unstaged).unwrap();
    assert_eq!(git(p, &["show", ":toolbar"]), "b");
}

#[test]
fn whole_file_staging_rechecks_bytes_even_with_a_matching_timestamp() {
    for tracked in [true, false] {
        let dir = fixture();
        let p = dir.path();
        let path = Path::new("src/last");
        let first = Path::new("src/first");
        fs::create_dir(p.join("src")).unwrap();
        fs::write(p.join(".gitattributes"), "src/last text eol=lf\n").unwrap();
        git(p, &["add", ".gitattributes"]);
        if tracked {
            fs::write(p.join(path), "original\n").unwrap();
            git(p, &["add", "src/last"]);
        }
        let repo = start(p, "original\n");
        fs::write(p.join("toolbar"), "part staged\n").unwrap();
        git(p, &["add", "toolbar"]);
        fs::write(p.join("toolbar"), "part staged\nmore work\n").unwrap();
        fs::write(p.join(first), "first\n").unwrap();
        fs::write(p.join(path), "before\r\n").unwrap();
        let seen = repo.working_changes().unwrap();
        let diff = repo.working_diff(&seen, path, Unstaged).unwrap();
        let line = diff.lines.iter().find_map(|line| line.selection).unwrap();
        let index = fs::read(p.join(".git/index")).unwrap();
        let modified = fs::metadata(p.join(path)).unwrap().modified().unwrap();
        fs::write(p.join(path), "after!\r\n").unwrap();
        fs::File::options()
            .write(true)
            .open(p.join(path))
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(
            fs::metadata(p.join(path)).unwrap().modified().unwrap(),
            modified
        );

        let refused = |action: std::io::Result<()>| {
            let error = action.unwrap_err().to_string();
            assert!(error.contains("Refresh Changes"), "{error}");
            assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
            assert!(!p.join(".git/index.lock").exists());
            assert_eq!(fs::read(p.join(path)).unwrap(), b"after!\r\n");
            assert_eq!(
                fs::read(p.join("toolbar")).unwrap(),
                b"part staged\nmore work\n"
            );
        };
        // A metadata-only poll can reuse the old review, but cannot bless
        // different bytes, even if a diff hasn't been opened on that poll.
        let polled = repo.refresh_working_changes(Some(&seen)).unwrap();
        assert_eq!(polled, seen);
        assert!(repo.working_diff(&polled, path, Unstaged).is_err());
        refused(repo.stage_file(&polled, path, Unstaged));
        refused(repo.stage_files(&seen, Unstaged, &[first.into(), path.into()]));
        refused(repo.stage_folder(&seen, Path::new("src"), Unstaged));
        refused(repo.stage_group(&seen, Unstaged));
        refused(repo.stage_selection(&diff, line));
        // Unrelated same-time edits do not force a full content scan or
        // prevent staging the file whose review is still current.
        repo.stage_file(&seen, first, Unstaged).unwrap();
        assert_eq!(git(p, &["show", ":src/first"]), "first");
        let fresh = repo.working_changes().unwrap();
        let version = |changes: &luxogit_core::WorkingChanges| {
            changes
                .files
                .iter()
                .find(|f| f.path == path)
                .unwrap()
                .clone()
        };
        assert_ne!(version(&seen), version(&fresh));
        repo.stage_folder(&fresh, Path::new("src"), Unstaged)
            .unwrap();
        assert_eq!(git(p, &["show", ":src/first"]), "first");
        assert_eq!(git(p, &["show", ":toolbar"]), "part staged");
        assert_eq!(git(p, &["cat-file", "-s", ":src/last"]), "7");
        assert_eq!(git(p, &["show", ":src/last"]), "after!");
        assert_eq!(fs::read(p.join(path)).unwrap(), b"after!\r\n");
    }
}

#[test]
fn private_index_rechecks_reviewed_bytes_after_the_index_hook() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    fs::write(p.join("toolbar"), "before").unwrap();
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    for name in ["toolbar", ".git/reference-time"] {
        fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(p.join(name))
            .unwrap()
            .set_modified(stamp)
            .unwrap();
    }
    let seen = repo.working_changes().unwrap();
    let index = fs::read(p.join(".git/index")).unwrap();
    hook(
        p,
        "post-index-change",
        "printf 'after!' > toolbar && touch -r .git/reference-time toolbar",
    );
    let (result, warnings) =
        luxogit_core::with_hook_permissions(|_| Ok(()), || repo.stage_group(&seen, Unstaged));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(result.unwrap_err().to_string().contains("Refresh Changes"));
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"after!");
    assert_eq!(
        fs::metadata(p.join("toolbar")).unwrap().modified().unwrap(),
        stamp
    );
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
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
fn blank_context_survives_partial_staging_with_either_git_preference() {
    // The no-index diff is generated outside the repository. Isolate the
    // global setting in a subprocess so concurrent fixtures are unaffected.
    const SETTING: &str = "LUXOGIT_TEST_SUPPRESS_BLANK_EMPTY";
    let Ok(preference) = std::env::var(SETTING) else {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("global");
        for value in ["false", "true"] {
            let contents = format!("[diff]\n\tsuppressBlankEmpty = {value}\n");
            fs::write(&config, &contents).unwrap();
            let result = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "blank_context_survives_partial_staging_with_either_git_preference",
                ])
                .env(SETTING, value)
                .env("GIT_CONFIG_GLOBAL", &config)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(result.status.success(), "{value}: {result:?}");
            assert_eq!(fs::read_to_string(&config).unwrap(), contents);
        }
        return;
    };

    let dir = fixture();
    let p = dir.path();
    let base = "first\n\nold\nlast\n4\n5\n6\n7\n8\n9\n10\n";
    let repo = start(p, base);
    assert_eq!(git(p, &["config", "diff.suppressBlankEmpty"]), preference);
    let changed = base.replace("old", "new");
    let working = format!("{changed}unrelated\n");
    fs::write(p.join("toolbar"), &working).unwrap();
    let check = |expected: &str| {
        let blob = Command::new("git")
            .arg("-C")
            .arg(p)
            .args(["cat-file", "blob", ":toolbar"])
            .output()
            .unwrap();
        assert!(blob.status.success());
        assert_eq!(blob.stdout, expected.as_bytes());
        assert_eq!(fs::read(p.join("toolbar")).unwrap(), working.as_bytes());
    };
    apply(&repo, Unstaged, "+new");
    check(&base.replace("old", "old\nnew"));
    apply(&repo, Staged, "+new");
    check(base);
    apply(&repo, Unstaged, "@@");
    check(&changed);
    apply(&repo, Staged, "@@");
    check(base);
}

#[test]
fn partial_staging_matches_git_add_for_crlf_and_text_attributes() {
    let context = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
    for (attr, eol) in [
        ("", "\r\n"),
        ("", "\n"),
        ("text eol=crlf", "\n"),
        ("-text", "\r\n"),
    ] {
        let dir = fixture();
        let p = dir.path();
        if !attr.is_empty() {
            fs::write(p.join(".gitattributes"), format!("toolbar {attr}\n")).unwrap();
            git(p, &["add", ".gitattributes"]);
        }
        let before = format!("start\n{context}end\n");
        let repo = start(p, &before.replace('\n', eol));
        git(p, &["config", "core.autocrlf", "true"]);
        let path = p.join("toolbar");
        let working = format!("changed\n{context}end\n").replace('\n', "\r\n");
        fs::write(&path, &working).unwrap();
        git(p, &["add", "toolbar"]);
        let expected = git(p, &["rev-parse", ":toolbar"]);
        git(p, &["restore", "--staged", "--", "toolbar"]);
        let index = fs::read(p.join(".git/index")).unwrap();
        let view = diff(&repo, Unstaged);
        assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
        repo.stage_selection(&view, view.lines[0].selection.unwrap())
            .unwrap();
        assert_eq!(git(p, &["rev-parse", ":toolbar"]), expected);
        assert_eq!(git(p, &["status", "--short"]), "M  toolbar");
        assert_eq!(fs::read_to_string(&path).unwrap(), working);

        git(p, &["restore", "--staged", "--", "toolbar"]);
        let working = format!("added\nstart\n{context}updated\n").replace('\n', "\r\n");
        fs::write(&path, &working).unwrap();
        apply(&repo, Unstaged, "+added");
        let staged = Command::new("git")
            .arg("-C")
            .arg(p)
            .args(["cat-file", "blob", ":toolbar"])
            .output()
            .unwrap();
        assert!(staged.status.success());
        assert_eq!(
            staged.stdout,
            format!("added\n{before}").replace('\n', eol).as_bytes()
        );
        let remaining = diff(&repo, Unstaged);
        assert!(remaining.lines.iter().any(|line| line.text == "+updated"));
        assert!(!remaining.lines.iter().any(|line| line.text == "+added"));
        assert_eq!(fs::read_to_string(&path).unwrap(), working);
    }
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
#[cfg(unix)]
fn partial_add_matches_git_executable_mode() {
    use std::os::unix::fs::PermissionsExt;

    for (mode, expected) in [(0o645, "100644"), (0o700, "100755")] {
        let dir = fixture();
        let p = dir.path();
        git(p, &["config", "core.filemode", "true"]);
        let repo = Repository::open(p).unwrap();
        fs::write(p.join("toolbar"), "one\ntwo\n").unwrap();
        fs::set_permissions(p.join("toolbar"), fs::Permissions::from_mode(mode)).unwrap();
        apply(&repo, Unstaged, "+two");
        assert_eq!(git(p, &["show", ":toolbar"]), "two");
        assert!(git(p, &["ls-files", "--stage", "toolbar"]).starts_with(expected));
    }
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
    git(p, &["config", "core.commentChar", ";"]);
    let subject = "#123 Join changes";
    let body = "Keep both actions.\n#456 Track follow-up.";
    let message = format!("{subject}\n\n{body}");
    let output = Command::new("git")
        .arg("-C")
        .arg(p)
        .args(["merge", "-m", &message, "share"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let repo = Repository::open(p).unwrap();
    let path = Path::new("toolbar");
    let conflicts = repo.working_changes().unwrap();
    assert_eq!(conflicts.merge_message, message);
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
    assert_eq!(ready.merge_message, message);
    let (summary, description) = ready.merge_message.split_once("\n\n").unwrap();
    repo.commit_staged(&ready, summary, description).unwrap();
    assert_eq!(git(p, &["log", "-1", "--format=%B"]), message);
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
    git(p, &["config", "core.commentChar", "#"]);
    let message = "Retain Print\n\nKeep our action.\n; Review Share separately.";
    let output = Command::new("git")
        .arg("-C")
        .arg(p)
        .args(["merge", "-m", message, "share"])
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
    assert_eq!(ready.merge_message, message);
    let (summary, description) = ready.merge_message.split_once("\n\n").unwrap();
    repo.commit_staged(&ready, summary, description).unwrap();
    assert_eq!(git(p, &["log", "-1", "--format=%B"]), message);
    assert_eq!(
        git(p, &["log", "-1", "--format=%P"]),
        ready.merge_parents.join(" ")
    );
    assert_eq!(git(p, &["status", "--short"]), "?? scratch.txt");
}

#[test]
fn partial_discard_of_a_deleted_or_empty_file_restores_checkout_line_endings() {
    for (attr, indexed, checkout) in [
        ("", "\r\n", "\r\n"),
        ("", "\n", "\n"),
        ("text eol=crlf", "\n", "\r\n"),
    ] {
        let dir = fixture();
        let p = dir.path();
        let path = p.join("toolbar");
        let repo = start(p, "original\n");
        if !attr.is_empty() {
            fs::write(p.join(".git/info/attributes"), format!("toolbar {attr}\n")).unwrap();
        }
        fs::write(&path, format!("first{indexed}second{indexed}")).unwrap();
        git(p, &["add", "toolbar"]);
        // Start from Git's actual checkout, including its cached worktree size
        // when the index stores LF but the checkout uses CRLF.
        fs::remove_file(&path).unwrap();
        git(p, &["checkout-index", "--index", "--", "toolbar"]);
        let expected = fs::read(&path).unwrap();
        assert_eq!(
            expected,
            format!("first{checkout}second{checkout}").as_bytes()
        );
        fs::write(p.join("unrelated"), "keep me").unwrap();
        for empty in [true, false] {
            let clear = || {
                if empty {
                    fs::write(&path, "").unwrap();
                } else {
                    fs::remove_file(&path).unwrap();
                }
            };
            clear();
            let view = diff(&repo, Unstaged);
            let index = fs::read(p.join(".git/index")).unwrap();
            let hunk = view.lines[0].selection.unwrap();
            let line = view.lines[2].selection.unwrap();
            repo.discard(&view, Some(line)).unwrap();
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("second{checkout}")
            );
            assert!(repo.discard(&view, Some(hunk)).is_err());
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("second{checkout}")
            );

            clear();
            repo.discard(&diff(&repo, Unstaged), Some(hunk)).unwrap();
            assert_eq!(fs::read(&path).unwrap(), expected);
            let changes = repo.working_changes().unwrap();
            let file = changes.file_status(Path::new("toolbar")).unwrap();
            assert_eq!(file.unstaged, None);
            assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
            clear();
            repo.discard(&diff(&repo, Unstaged), None).unwrap();
            assert_eq!(fs::read(&path).unwrap(), expected);
            assert_eq!(fs::read(p.join("unrelated")).unwrap(), b"keep me");
        }
    }
}

#[test]
fn discard_only_reviewed_parts_preserves_index_and_separates_untracked_deletion() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "old\n");
    let context = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
    let staged = format!("staged\n{context}original\n");
    fs::write(p.join("toolbar"), &staged).unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(
        p.join("toolbar"),
        format!("staged\nextra\n{context}later\n"),
    )
    .unwrap();
    let view = diff(&repo, Unstaged);
    let line = view
        .lines
        .iter()
        .find(|l| l.text == "+extra")
        .unwrap()
        .selection;
    repo.discard(&view, line).unwrap();
    assert_eq!(
        fs::read_to_string(p.join("toolbar")).unwrap(),
        format!("staged\n{context}later\n")
    );
    assert!(repo.discard(&view, None).is_err());
    let view = diff(&repo, Unstaged);
    repo.discard(&view, view.lines[0].selection).unwrap();
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), staged);
    fs::remove_file(p.join("toolbar")).unwrap();
    repo.discard(&diff(&repo, Unstaged), None).unwrap();
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), staged);
    assert_eq!(git(p, &["show", ":toolbar"]), staged.trim_end());
    let extra = Path::new("tmp");
    fs::write(p.join(extra), b"\0binary").unwrap();
    let load = || {
        repo.working_diff(&repo.working_changes().unwrap(), extra, Unstaged)
            .unwrap()
    };
    let review = load();
    assert!(repo.discard(&review, None).is_err());
    fs::write(p.join(extra), b"\0edited").unwrap();
    assert!(repo.delete_untracked(&review).is_err());
    repo.delete_untracked(&load()).unwrap();
    assert!(!p.join(extra).exists());
}

#[test]
fn discard_files_restores_only_selected_index_versions_and_deletes_reviewed_untracked_files() {
    let dir = fixture();
    let p = dir.path();
    fs::write(p.join("missing file"), "restore me").unwrap();
    git(p, &["add", "missing file"]);
    let repo = start(p, "original");
    fs::remove_file(p.join("missing file")).unwrap();
    fs::write(p.join("toolbar"), "staged").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), vec![0; 600_000]).unwrap();
    fs::write(p.join("tmp[1]"), b"\0binary").unwrap();
    fs::write(p.join("tmp1"), "keep").unwrap();
    let paths = ["toolbar".into(), "tmp[1]".into(), "missing file".into()];
    let review = repo
        .review_discard(&repo.working_changes().unwrap(), &paths)
        .unwrap();
    assert_eq!(review.restore().collect::<Vec<_>>(), [&paths[2], &paths[0]]);
    assert_eq!(review.delete().collect::<Vec<_>>(), [&paths[1]]);
    let index = git(p, &["ls-files", "--stage"]);
    repo.discard_files(&review).unwrap();
    assert_eq!(git(p, &["ls-files", "--stage"]), index);
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"staged");
    assert_eq!(fs::read(p.join("missing file")).unwrap(), b"restore me");
    assert!(!p.join("tmp[1]").exists());
    assert_eq!(fs::read(p.join("tmp1")).unwrap(), b"keep");
    assert!(repo.discard_files(&review).is_err());
}

#[test]
fn discard_files_rechecks_all_contents_and_the_index_before_writing() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    let scratch = p.join("scratch");
    fs::write(p.join("toolbar"), "local").unwrap();
    fs::write(&scratch, "before").unwrap();
    let paths = ["toolbar".into(), "scratch".into()];
    let review = || {
        repo.review_discard(&repo.working_changes().unwrap(), &paths)
            .unwrap()
    };
    let seen = review();
    let modified = scratch.metadata().unwrap().modified().unwrap();
    fs::write(&scratch, "after!").unwrap();
    fs::File::options()
        .write(true)
        .open(&scratch)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert!(repo.discard_files(&seen).is_err());
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"local");
    assert_eq!(fs::read(&scratch).unwrap(), b"after!");

    let seen = review();
    git(p, &["add", "scratch"]);
    assert!(repo.discard_files(&seen).is_err());
    assert!(
        repo.review_discard(&repo.working_changes().unwrap(), &paths)
            .is_err()
    );
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"local");
    assert_eq!(fs::read(&scratch).unwrap(), b"after!");
}

#[test]
fn discard_files_rechecks_equal_size_edits_before_review_and_after_hook_approval() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    let tracked = p.join("toolbar");
    let scratch = p.join("scratch");
    fs::write(&tracked, "first").unwrap();
    fs::write(&scratch, "spare").unwrap();
    let paths = ["toolbar".into(), "scratch".into()];
    let rewrite = |file: &Path, text: &str| -> std::io::Result<()> {
        let time = file.metadata()?.modified()?;
        fs::write(file, text)?;
        fs::File::options()
            .write(true)
            .open(file)?
            .set_modified(time)?;
        assert_eq!(file.metadata()?.modified()?, time);
        Ok(())
    };

    let seen = repo.working_changes().unwrap();
    rewrite(&scratch, "later").unwrap();
    assert!(repo.review_discard(&seen, &paths).is_err());
    let review = repo
        .review_discard(&repo.working_changes().unwrap(), &paths)
        .unwrap();
    hook(p, "post-index-change", "exit 0");
    let (result, _) = luxogit_core::with_hook_permissions(
        move |request| {
            assert_eq!(request.name, "post-index-change");
            rewrite(&tracked, "other")
        },
        || repo.discard_files(&review),
    );
    assert!(result.is_err());
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"other");
    assert_eq!(fs::read(&scratch).unwrap(), b"later");
    assert_eq!(git(p, &["show", ":toolbar"]), "original");
}

#[test]
fn discard_files_rechecks_filters_before_restoring_or_deleting() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    fs::write(p.join("toolbar"), "local").unwrap();
    fs::write(p.join("scratch"), "unsaved").unwrap();
    let paths = ["toolbar".into(), "scratch".into()];
    let seen = repo.working_changes().unwrap();
    let review = repo.review_discard(&seen, &paths).unwrap();
    fs::write(p.join(".git/info/attributes"), "toolbar filter=external\n").unwrap();
    let error = repo.discard_files(&review).unwrap_err();
    assert!(error.to_string().contains("content filter"), "{error}");
    assert!(repo.review_discard(&seen, &paths).is_err());
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"local");
    assert_eq!(fs::read(p.join("scratch")).unwrap(), b"unsaved");
}

#[test]
fn discard_files_does_not_install_staged_edits_from_a_post_index_hook() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    fs::write(p.join("toolbar"), "local").unwrap();
    fs::write(p.join("other"), "keep unstaged").unwrap();
    let review = repo
        .review_discard(&repo.working_changes().unwrap(), &["toolbar".into()])
        .unwrap();
    hook(
        p,
        "post-index-change",
        "git -c core.hooksPath=.git/no-hooks add other",
    );
    let (result, _) =
        luxogit_core::with_hook_permissions(|_| Ok(()), || repo.discard_files(&review));
    assert!(result.unwrap_err().to_string().contains("original index"));
    assert_eq!(git(p, &["ls-files"]), "toolbar");
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"original");
    assert_eq!(fs::read(p.join("other")).unwrap(), b"keep unstaged");
}

#[test]
fn delete_and_ignore_requires_an_unchanged_untracked_file_and_rule_snapshot() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    fs::create_dir(p.join("log files")).unwrap();
    let path = Path::new("log files/[1].txt");
    let file = p.join(path);
    let rules = p.join(".gitignore");
    fs::write(&rules, "# existing\r\n*.tmp").unwrap();
    fs::write(&file, "before").unwrap();
    fs::write(p.join("log files/1.txt"), "keep").unwrap();
    fs::write(p.join("toolbar"), "staged").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "working").unwrap();
    let index = git(p, &["write-tree"]);
    let review = || {
        repo.ignore_review(&repo.working_changes().unwrap())
            .unwrap()
    };
    let seen = review();
    for invalid in [
        ".gitignore",
        "log files",
        "toolbar",
        "./log files/[1].txt",
        "missing",
    ] {
        assert!(
            repo.delete_and_ignore(&seen, Path::new(invalid)).is_err(),
            "{invalid}"
        );
    }
    let time = fs::metadata(&file).unwrap().modified().unwrap();
    fs::write(&file, "edited").unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert!(repo.delete_and_ignore(&seen, path).is_err());
    assert_eq!(fs::read_to_string(&rules).unwrap(), "# existing\r\n*.tmp");
    let seen = review();
    let rule_time = fs::metadata(&rules).unwrap().modified().unwrap();
    fs::write(&rules, "# external\r\n*.tmp").unwrap();
    fs::File::options()
        .write(true)
        .open(&rules)
        .unwrap()
        .set_modified(rule_time)
        .unwrap();
    assert!(repo.delete_and_ignore(&seen, path).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "edited");
    assert_eq!(fs::read_to_string(&rules).unwrap(), "# external\r\n*.tmp");
    let seen = review();
    git(p, &["--literal-pathspecs", "add", "log files/[1].txt"]);
    assert!(repo.delete_and_ignore(&seen, path).is_err());
    assert!(file.exists());
    git(
        p,
        &[
            "--literal-pathspecs",
            "rm",
            "--cached",
            "--",
            "log files/[1].txt",
        ],
    );
    repo.delete_and_ignore(&review(), path).unwrap();
    assert!(!file.exists());
    assert_eq!(
        fs::read_to_string(&rules).unwrap(),
        "# external\r\n*.tmp\r\n/log\\ files/\\[1\\].txt\r\n"
    );
    assert_eq!(git(p, &["write-tree"]), index);
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "working");
    fs::write(&file, "created again").unwrap();
    assert_eq!(
        git(
            p,
            &["ls-files", "--others", "--exclude-standard", "log files"]
        ),
        "log files/1.txt"
    );
}

#[test]
fn ignore_file_reports_only_overridden_literal_untracked_paths() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original");
    fs::write(p.join("toolbar"), "staged").unwrap();
    git(p, &["add", "toolbar"]);
    fs::create_dir(p.join("logs [1]")).unwrap();
    let exception = "logs [1]/trace[1].log";
    let sibling = "logs [1]/trace1.log";
    for path in [exception, sibling] {
        fs::write(p.join(path), "keep").unwrap();
    }
    let nested = p.join("logs [1]/.gitignore");
    let rules = "# local exception\n!trace\\[1\\].log\n";
    fs::write(&nested, rules).unwrap();
    let add = |path: &str, rule: &str| {
        let review = repo
            .ignore_review(&repo.working_changes().unwrap())
            .unwrap();
        repo.add_ignore_rule_for(&review, rule, Some(Path::new(path)))
            .unwrap()
    };
    assert!(add(exception, "*.cache").is_none());
    let note = add(exception, r"/logs\ \[1\]/trace\[1\].log").unwrap();
    assert!(
        note.contains("still visible") && note.contains(exception),
        "{note}"
    );
    assert!(
        note.contains("logs [1]/.gitignore:2") && note.contains(r"!trace\[1\].log"),
        "{note}"
    );
    assert!(add(sibling, r"/logs\ \[1\]/trace1.log").is_none());
    assert_eq!(
        git(
            p,
            &[
                "--literal-pathspecs",
                "ls-files",
                "--others",
                "--exclude-standard",
                "--",
                "logs [1]"
            ]
        ),
        "logs [1]/.gitignore\nlogs [1]/trace[1].log"
    );
    assert_eq!(fs::read_to_string(nested).unwrap(), rules);
    for path in [exception, sibling] {
        assert_eq!(fs::read(p.join(path)).unwrap(), b"keep");
    }
    assert_eq!(git(p, &["show", ":toolbar"]), "staged");
}

#[test]
fn delete_and_ignore_keeps_a_file_when_a_nested_negation_overrides_the_rule() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "base");
    fs::create_dir(p.join("logs")).unwrap();
    fs::write(p.join("logs/.gitignore"), "!trace.log\n").unwrap();
    let path = Path::new("logs/trace.log");
    fs::write(p.join(path), "keep").unwrap();
    let review = repo
        .ignore_review(&repo.working_changes().unwrap())
        .unwrap();
    let error = repo
        .delete_and_ignore(&review, path)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("Added /logs/trace.log") && error.contains("not ignored"),
        "{error}"
    );
    assert_eq!(
        fs::read_to_string(p.join(".gitignore")).unwrap(),
        "/logs/trace.log\n"
    );
    assert_eq!(fs::read_to_string(p.join(path)).unwrap(), "keep");
    assert_eq!(
        git(
            p,
            &[
                "ls-files",
                "--others",
                "--exclude-standard",
                "--",
                "logs/trace.log"
            ]
        ),
        "logs/trace.log"
    );
}

#[test]
fn delete_and_ignore_refuses_a_replacement_of_a_staged_deletion() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "tracked");
    git(p, &["rm", "--cached", "toolbar"]);
    let seen = repo
        .ignore_review(&repo.working_changes().unwrap())
        .unwrap();
    assert!(repo.delete_and_ignore(&seen, Path::new("toolbar")).is_err());
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "tracked");
    assert!(!p.join(".gitignore").exists());
    assert_eq!(git(p, &["diff", "--cached", "--name-status"]), "D\ttoolbar");
}

#[test]
fn ignore_escapes_literals_and_stop_tracking_is_a_separate_write() {
    use luxogit_core::IgnoreReview;
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "one");
    fs::create_dir(p.join("local")).unwrap();
    fs::write(p.join("local/a[1]"), "local").unwrap();
    fs::write(p.join("local/a1"), "other").unwrap();
    let rule = IgnoreReview::literal(Path::new("local/a[1]"), false).unwrap();
    let add = |rule: &str| {
        let review = repo
            .ignore_review(&repo.working_changes().unwrap())
            .unwrap();
        repo.add_ignore_rule(&review, rule).unwrap();
    };
    add(&rule);
    assert_eq!(
        git(p, &["ls-files", "--others", "--exclude-standard", "local"]),
        "local/a1"
    );
    add(&IgnoreReview::literal(Path::new("local"), true).unwrap());
    assert_eq!(
        git(p, &["ls-files", "--others", "--exclude-standard", "local"]),
        ""
    );
    add("*.tmp");
    let seen = repo
        .ignore_review(&repo.working_changes().unwrap())
        .unwrap();
    assert!(repo.add_ignore_rule(&seen, "*.txt\n*").is_err());
    add("/toolbar");
    assert!(repo.add_ignore_rule(&seen, "*").is_err());
    assert!(
        fs::read_to_string(p.join(".gitignore"))
            .unwrap()
            .ends_with("*.tmp\n/toolbar\n")
    );
    assert_eq!(git(p, &["ls-files", "toolbar"]), "toolbar");
    fs::write(p.join("toolbar"), "changed").unwrap();
    repo.stop_tracking(&repo.working_changes().unwrap(), Path::new("toolbar"))
        .unwrap();
    assert_eq!(git(p, &["diff", "--cached", "--name-status"]), "D\ttoolbar");
    assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "changed");
}

#[test]
fn stop_tracking_accepts_clean_exact_paths_and_rejects_directories() {
    let dir = fixture();
    let root = dir.path();
    let repo = start(root, "unchanged");
    let clean = repo.working_changes().unwrap();
    assert!(clean.files.is_empty());
    assert!(
        repo.stop_tracking(&clean, Path::new(".git/config"))
            .is_err()
    );
    assert!(repo.stop_tracking(&clean, Path::new(".")).is_err());
    repo.stop_tracking(&clean, Path::new("toolbar")).unwrap();
    assert_eq!(
        git(root, &["diff", "--cached", "--name-status"]),
        "D\ttoolbar"
    );
    assert_eq!(
        fs::read_to_string(root.join("toolbar")).unwrap(),
        "unchanged"
    );
}

#[test]
fn amendment_previews_exact_id_and_optional_staged_tree() {
    use luxogit_core::TipEdit;
    let dir = fixture();
    let p = dir.path();
    start(p, "root");
    fs::write(p.join("toolbar"), "original").unwrap();
    git(
        p,
        &[
            "commit",
            "-am",
            "Latest",
            "--author=Author <author@example.com>",
        ],
    );
    let parent = git(p, &["rev-parse", "HEAD^"]);
    fs::write(p.join("toolbar"), "staged").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "unstaged").unwrap();
    for staged in [false, true] {
        let repo = Repository::open(p).unwrap();
        let review = repo.review_tip(TipEdit::Amend).unwrap();
        let proposal = repo
            .plan_amendment(&review, "Corrected\n\nDetails", staged)
            .unwrap();
        assert_eq!(git(p, &["rev-parse", "HEAD"]), review.old);
        repo.amend_tip(&review, &proposal).unwrap();
        assert_eq!(git(p, &["rev-parse", "HEAD"]), proposal.id());
        assert_eq!(git(p, &["show", "-s", "--format=%an"]), "Author");
        assert_eq!(git(p, &["show", "-s", "--format=%P"]), parent);
        assert_eq!(
            git(p, &["show", "HEAD:toolbar"]),
            if staged { "staged" } else { "original" }
        );
        assert_eq!(git(p, &["show", ":toolbar"]), "staged");
        assert_eq!(fs::read_to_string(p.join("toolbar")).unwrap(), "unstaged");
    }
}

#[test]
fn undo_rechecks_publication_and_keeps_message_and_patch() {
    use luxogit_core::TipEdit;
    let dir = fixture();
    let p = dir.path();
    let first = start(p, "root").head.unwrap();
    fs::write(p.join("toolbar"), "latest").unwrap();
    git(p, &["commit", "-am", "Latest", "-m", "Body"]);
    let repo = Repository::open(p).unwrap();
    let review = repo.review_tip(TipEdit::Undo).unwrap();
    assert_eq!(review.message, "Latest\n\nBody");
    let remote = "refs/remotes/origin/main";
    git(p, &["update-ref", remote, "HEAD"]);
    assert!(repo.reset_tip(&review).is_err());
    assert!(repo.review_tip(TipEdit::Undo).unwrap().blocked.is_some());
    git(p, &["update-ref", remote, &first]);
    repo.reset_tip(&review).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), first);
    assert_eq!(git(p, &["status", "--short"]), "M  toolbar");
}

#[test]
fn reset_flags_a_published_ancestor_beneath_an_unpublished_tip() {
    use luxogit_core::{ResetMode, TipEdit};
    let dir = fixture();
    let p = dir.path();
    let target = start(p, "root").head.unwrap();
    git(p, &["commit", "--allow-empty", "-m", "Shared"]);
    git(p, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(p, &["commit", "--allow-empty", "-m", "Local"]);
    let repo = Repository::open(p).unwrap();
    assert_eq!(repo.review_tip(TipEdit::Undo).unwrap().published, 0);
    let plan = repo
        .review_tip(TipEdit::Reset(ResetMode::Soft, target))
        .unwrap();
    assert_eq!(plan.published, 1);
    git(p, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    assert!(repo.reset_tip(&plan).is_err());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), plan.old);
}

#[test]
fn hard_reset_rechecks_raw_edits_across_the_whole_review() {
    use luxogit_core::{ResetMode, TipEdit};
    let dir = fixture();
    let p = dir.path();
    let names = (0..24)
        .map(|n| format!("-résumé [{n}] with spaces"))
        .collect::<Vec<_>>();
    for name in &names {
        fs::write(p.join(name), "original").unwrap();
    }
    git(p, &["add", "-A"]);
    git(p, &["commit", "-qm", "Files"]);
    let repo = Repository::open(p).unwrap();
    for name in &names {
        fs::write(p.join(name), "change").unwrap();
    }
    let edit = TipEdit::Reset(ResetMode::Hard, repo.head.clone().unwrap());
    let review = repo.review_tip(edit.clone()).unwrap();
    assert_eq!(review.files().len(), names.len());
    let last = p.join(names.last().unwrap());
    let file = fs::File::options().write(true).open(&last).unwrap();
    let stamp = file.metadata().unwrap().modified().unwrap();
    fs::write(&last, "edited").unwrap();
    file.set_modified(stamp).unwrap();
    drop(file);
    assert!(repo.reset_tip(&review).is_err());
    assert_eq!(fs::read_to_string(&last).unwrap(), "edited");
    let fresh = repo.review_tip(edit).unwrap();
    repo.reset_tip(&fresh).unwrap();
    assert_eq!(fs::read_to_string(&last).unwrap(), "original");
}

#[test]
fn hard_reset_checks_filters_past_the_command_line_limit_and_rejects_hidden_entries() {
    use luxogit_core::{ResetMode, TipEdit};
    let dir = fixture();
    let p = dir.path();
    // Together the paths exceed Windows' command line limit. The filtered
    // name sorts last, beyond the first batch of ordinary changes.
    let mut names = (0..520)
        .map(|n| format!("{n:04}-{}", "x".repeat(66)))
        .collect::<Vec<_>>();
    names.push("z-last".into());
    #[cfg(unix)]
    names.push("line\nbreak\tname".into());
    for name in &names {
        fs::write(p.join(name), "original").unwrap();
    }
    git(p, &["add", "-A"]);
    git(p, &["commit", "-qm", "Many paths"]);
    let repo = Repository::open(p).unwrap();
    let edit = TipEdit::Reset(ResetMode::Hard, repo.head.clone().unwrap());
    for name in &names {
        fs::write(p.join(name), "changed").unwrap();
    }
    let last = p.join("z-last");
    let permissions = last.metadata().unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&last, readonly).unwrap();
    let review = repo.review_tip(edit.clone());
    fs::set_permissions(&last, permissions).unwrap();
    assert_eq!(review.unwrap().files().len(), names.len());
    let attrs = p.join(".git/info/attributes");
    fs::write(&attrs, "z-last filter=custom\n").unwrap();
    let err = repo.review_tip(edit.clone()).unwrap_err();
    assert!(err.to_string().contains("content filter"), "{err}");
    fs::remove_file(attrs).unwrap();
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        git(p, &["update-index", flag, "z-last"]);
        let err = repo.review_tip(edit.clone()).unwrap_err();
        assert!(err.to_string().contains("assume-unchanged"), "{err}");
        git(p, &["update-index", &flag.replace("--", "--no-"), "z-last"]);
    }
    assert_eq!(fs::read_to_string(last).unwrap(), "changed");
}

#[test]
fn hard_reset_rechecks_ignored_obstructions_for_both_directory_replacements() {
    use luxogit_core::{ResetMode, TipEdit};
    let dir = fixture();
    let p = dir.path();
    fs::create_dir(p.join("folder")).unwrap();
    fs::write(p.join("folder/item"), "tracked").unwrap();
    fs::write(p.join("file"), "tracked").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-qm", "Target"]);
    let target = git(p, &["rev-parse", "HEAD"]);
    git(p, &["rm", "-r", "folder", "file"]);
    git(p, &["commit", "-qm", "Remove paths"]);
    fs::write(p.join(".git/info/exclude"), "/file/\n/folder\n").unwrap();
    fs::create_dir(p.join("file")).unwrap();
    let repo = Repository::open(p).unwrap();
    let edit = TipEdit::Reset(ResetMode::Hard, target);
    let paths = [Path::new("file/child"), Path::new("folder")];
    for path in paths {
        fs::write(p.join(path), "local").unwrap();
    }
    for path in paths {
        let review = repo.review_tip(edit.clone()).unwrap();
        assert_eq!(review.obstructions, paths);
        let full = p.join(path);
        let stamp = full.metadata().unwrap().modified().unwrap();
        fs::write(&full, "other").unwrap();
        fs::File::options()
            .write(true)
            .open(&full)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        assert!(repo.reset_tip(&review).is_err());
        assert_eq!(git(p, &["rev-parse", "HEAD"]), review.old);
        assert_eq!(fs::read_to_string(full).unwrap(), "other");
    }
}

#[test]
fn reset_modes_preserve_only_the_reviewed_layers_and_detect_obstructions() {
    use luxogit_core::{ResetMode::*, TipEdit};
    for mode in [Soft, Mixed, Hard] {
        let dir = fixture();
        let p = dir.path();
        start(p, "root");
        fs::write(p.join("collision"), "tracked").unwrap();
        fs::write(p.join("ignored"), "tracked").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "Target"]);
        let target = git(p, &["rev-parse", "HEAD"]);
        git(p, &["rm", "collision", "ignored"]);
        fs::write(p.join("toolbar"), "latest").unwrap();
        git(p, &["commit", "-am", "Latest"]);
        let repo = Repository::open(p).unwrap();
        fs::write(p.join("toolbar"), "staged").unwrap();
        git(p, &["add", "toolbar"]);
        fs::write(p.join("toolbar"), "unstaged").unwrap();
        fs::write(p.join("collision"), "local").unwrap();
        fs::write(p.join(".git/info/exclude"), "ignored\n").unwrap();
        fs::write(p.join("ignored"), "local").unwrap();
        fs::write(p.join("keep"), "unrelated").unwrap();
        let edit = TipEdit::Reset(mode, target.clone());
        let review = repo.review_tip(edit.clone()).unwrap();
        if mode == Hard {
            assert_eq!(
                review.obstructions,
                [Path::new("collision"), Path::new("ignored")]
            );
            fs::write(p.join("ignored"), "new edit").unwrap();
            assert!(repo.reset_tip(&review).is_err());
            assert_eq!(git(p, &["rev-parse", "HEAD"]), review.old);
            assert_eq!(fs::read_to_string(p.join("ignored")).unwrap(), "new edit");
        }
        let review = repo.review_tip(edit).unwrap();
        repo.reset_tip(&review).unwrap();
        assert_eq!(git(p, &["rev-parse", "HEAD"]), target);
        assert_eq!(
            git(p, &["show", ":toolbar"]),
            if mode == Soft { "staged" } else { "root" }
        );
        assert_eq!(
            fs::read_to_string(p.join("toolbar")).unwrap(),
            if mode == Hard { "root" } else { "unstaged" }
        );
        assert_eq!(
            fs::read_to_string(p.join("collision")).unwrap(),
            if mode == Hard { "tracked" } else { "local" }
        );
        assert_eq!(fs::read_to_string(p.join("keep")).unwrap(), "unrelated");
    }
}

fn hook(p: &Path, name: &str, body: &str) {
    let file = p.join(".git/hooks").join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn hook_commit_preflight_veto_message_and_post_failure() {
    let dir = fixture();
    let p = dir.path();
    start(p, "root");
    fs::write(p.join("added"), "file").unwrap();
    git(p, &["add", "added"]);
    let repo = Repository::open(p).unwrap();
    let changes = repo.working_changes().unwrap();
    let apply = || repo.commit_staged(&changes, "reviewed", "");
    hook(p, "pre-commit", "echo called >> .git/log-hook\nexit 1");
    hook(p, "commit-msg", "echo edited >> \"$1\"");
    hook(p, "post-commit", "exit 1");
    let (result, _) = luxogit_core::with_hook_permissions(
        |h| {
            if h.name == "commit-msg" {
                Err(std::io::Error::other("blocked"))
            } else {
                Ok(())
            }
        },
        apply,
    );
    assert_eq!(result.unwrap_err().to_string(), "blocked");
    assert!(!p.join(".git/log-hook").exists());
    let (result, warnings) = luxogit_core::with_hook_permissions(|_| Ok(()), apply);
    assert!(result.is_err());
    assert!(
        warnings.iter().any(|w| w.contains("pre-commit")),
        "{warnings:?}"
    );
    assert_eq!(
        git(p, &["rev-parse", "HEAD"]),
        repo.head.as_ref().unwrap().as_str()
    );
    hook(p, "pre-commit", "exit 0");
    let (result, warnings) = luxogit_core::with_hook_permissions(|_| Ok(()), apply);
    result.unwrap();
    assert!(
        warnings.iter().any(|w| w.contains("post-commit")),
        "{warnings:?}"
    );
    assert!(git(p, &["log", "-1", "--format=%B"]).contains("edited"));
}

#[test]
fn hook_changed_during_prompt_is_never_run() {
    let dir = fixture();
    let p = dir.path();
    start(p, "root");
    fs::write(p.join("added"), "file").unwrap();
    git(p, &["add", "added"]);
    let repo = Repository::open(p).unwrap();
    let changes = repo.working_changes().unwrap();
    hook(p, "pre-commit", "exit 0");
    let path = p.to_owned();
    let (result, _) = luxogit_core::with_hook_permissions(
        move |_| {
            hook(&path, "pre-commit", "echo unsafe > .git/ran");
            Ok(())
        },
        || repo.commit_staged(&changes, "reviewed", ""),
    );
    assert!(result.is_err());
    assert!(!p.join(".git/ran").exists());
}

#[test]
fn hook_amend_checks_the_exact_message_and_reports_rewritten_ids() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "root");
    hook(p, "commit-msg", "echo unreviewed >> \"$1\"");
    hook(
        p,
        "post-rewrite",
        "echo \"$1\" > .git/rewrite\ncat >> .git/rewrite",
    );
    let review = repo.review_tip(luxogit_core::TipEdit::Amend).unwrap();
    let proposal = repo.plan_amendment(&review, "Corrected", false).unwrap();
    let amend = || repo.amend_tip(&review, &proposal);
    let (result, _) = luxogit_core::with_hook_permissions(|_| Ok(()), amend);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("reviewed amendment")
    );
    assert_eq!(git(p, &["rev-parse", "HEAD"]), review.old);
    hook(p, "commit-msg", "exit 0");
    let (result, warnings) = luxogit_core::with_hook_permissions(|_| Ok(()), amend);
    result.unwrap();
    assert!(warnings.is_empty());
    assert_eq!(
        fs::read_to_string(p.join(".git/rewrite")).unwrap(),
        format!("amend\n{} {}\n", review.old, proposal.id())
    );
}

#[test]
fn hook_stage_uses_one_approval_and_passes_index_flags() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "base");
    fs::write(p.join("toolbar"), "changed").unwrap();
    fs::write(p.join("another"), "new").unwrap();
    let changes = repo.working_changes().unwrap();
    hook(
        p,
        "post-index-change",
        "echo \"$1 $2\" >> .git/index-events",
    );
    hook(p, "reference-transaction", "exit 1");
    let (result, warnings) = luxogit_core::with_hook_permissions(
        |h| {
            assert_eq!(h.name, "post-index-change");
            Ok(())
        },
        || repo.stage_group(&changes, Unstaged),
    );
    result.unwrap();
    assert!(warnings.is_empty());
    let events = fs::read_to_string(p.join(".git/index-events")).unwrap();
    assert_eq!(events.lines().count(), 1);
    assert!(
        events
            .lines()
            .any(|e| matches!(e, "0 0" | "1 0" | "0 1" | "1 1"))
    );
    assert_eq!(git(p, &["show", ":toolbar"]), "changed");
    assert_eq!(git(p, &["show", ":another"]), "new");
}

#[test]
fn a_lock_or_a_file_deleted_during_the_private_batch_preserves_the_original_index() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "base");
    fs::write(p.join("toolbar"), "staged").unwrap();
    git(p, &["add", "toolbar"]);
    fs::write(p.join("toolbar"), "working").unwrap();
    fs::write(p.join("another"), "new").unwrap();
    let changes = repo.working_changes().unwrap();
    let stage = || repo.stage_files(&changes, Unstaged, &["another".into(), "toolbar".into()]);
    let index = || fs::read(p.join(".git/index")).unwrap();
    let original = index();
    let lock = p.join(".git/index.lock");
    fs::write(&lock, "busy").unwrap();
    assert!(stage().is_err());
    assert_eq!(fs::read(&lock).unwrap(), b"busy");
    assert_eq!(index(), original);
    fs::remove_file(&lock).unwrap();

    hook(p, "post-index-change", "rm -- another");
    let (result, _) = luxogit_core::with_hook_permissions(|_| Ok(()), stage);
    assert!(result.unwrap_err().to_string().contains("changed"));
    assert!(!p.join("another").exists());
    assert!(!lock.exists());
    assert_eq!(index(), original);
    assert_eq!(git(p, &["show", ":toolbar"]), "staged");
    assert_eq!(fs::read(p.join("toolbar")).unwrap(), b"working");
}

#[test]
fn selected_files_move_across_folders_without_touching_other_index_or_working_content() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original\n");
    let paths = ["left/a", "right/d"].map(Into::into);
    for folder in ["left", "right"] {
        fs::create_dir(p.join(folder)).unwrap();
    }
    for file in ["left/a", "left/b", "right/c", "right/d"] {
        fs::write(p.join(file), file).unwrap();
    }
    repo.stage_files(&repo.working_changes().unwrap(), Unstaged, &paths)
        .unwrap();
    assert_eq!(
        git(p, &["diff", "--cached", "--name-only"]),
        "left/a\nright/d"
    );
    git(p, &["add", "left/b"]);
    fs::write(p.join("left/a"), "edited after staging").unwrap();
    repo.stage_files(&repo.working_changes().unwrap(), Staged, &paths)
        .unwrap();
    assert_eq!(git(p, &["diff", "--cached", "--name-only"]), "left/b");
    assert_eq!(git(p, &["show", ":left/b"]), "left/b");
    assert_eq!(
        fs::read_to_string(p.join("left/a")).unwrap(),
        "edited after staging"
    );
    for file in ["left/b", "right/c", "right/d"] {
        assert_eq!(fs::read_to_string(p.join(file)).unwrap(), file);
    }
}

#[test]
fn selected_files_refuse_stale_wrong_side_missing_and_filtered_paths_as_one_batch() {
    let dir = fixture();
    let p = dir.path();
    let repo = start(p, "original\n");
    fs::write(p.join("toolbar"), "new").unwrap();
    fs::write(p.join("z"), "blocked").unwrap();
    fs::write(p.join(".gitattributes"), "z filter=external\n").unwrap();
    let first = repo.working_changes().unwrap();
    git(p, &["add", ".gitattributes"]);
    let both = ["toolbar", "z"].map(Into::into);
    let error = repo.stage_files(&first, Unstaged, &both).unwrap_err();
    assert!(error.to_string().contains("changed"), "{error}");
    let current = repo.working_changes().unwrap();
    let original = fs::read(p.join(".git/index")).unwrap();
    let error = repo.stage_files(&current, Unstaged, &both).unwrap_err();
    assert!(error.to_string().contains("content filter"), "{error}");
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), original);
    // Let Git process the first path, then fail conversion on the second.
    fs::write(
        p.join(".git/info/attributes"),
        "z -filter working-tree-encoding=UTF-16\n",
    )
    .unwrap();
    let error = repo.stage_files(&current, Unstaged, &both).unwrap_err();
    assert!(error.to_string().contains("UTF-16"), "{error}");
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), original);
    assert!(!p.join(".git/index.lock").exists());
    for other in ["toolbar", "missing", ".gitattributes"] {
        assert!(
            repo.stage_files(&current, Unstaged, &["toolbar".into(), other.into()])
                .is_err()
        );
    }
    assert_eq!(
        git(p, &["diff", "--cached", "--name-only"]),
        ".gitattributes"
    );
    assert_eq!(git(p, &["show", ":toolbar"]), "original");
}
