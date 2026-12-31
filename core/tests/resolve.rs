mod support;

use luxogit_core::{MergeStep, Repository, Revision};
use std::{fs, path::Path, process::Command};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn fixture(conflict: bool) -> (tempfile::TempDir, Repository, Revision, Revision) {
    fixture_with_modes(conflict, false, false)
}

fn init(root: &Path) {
    git(root, &["init", "-b", "main"]);
    for (name, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.org"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
    ] {
        git(root, &["config", name, value]);
    }
}

fn fixture_with_modes(
    conflict: bool,
    executable: bool,
    change_mode: bool,
) -> (tempfile::TempDir, Repository, Revision, Revision) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root);
    fs::write(root.join("toolbar"), "Open\nSave\n").unwrap();
    git(root, &["add", "."]);
    if executable || change_mode {
        git(root, &["config", "core.filemode", "false"]);
    }
    if executable {
        git(root, &["add", "--chmod=+x", "toolbar"]);
    }
    git(root, &["commit", "-m", "Base"]);
    git(root, &["switch", "-c", "feature/share"]);
    fs::write(root.join("share.rs"), "Share\n").unwrap();
    if conflict {
        fs::write(root.join("toolbar"), "Open\nSave\nShare\n").unwrap();
    }
    git(root, &["add", "."]);
    if change_mode {
        git(root, &["add", "--chmod=+x", "toolbar"]);
    }
    git(root, &["commit", "-m", "Share"]);
    git(root, &["switch", "main"]);
    fs::write(root.join("toolbar"), "Open\nSave\nPrint\n").unwrap();
    git(root, &["commit", "-am", "Print"]);
    pair(dir, "feature/share", "main")
}

fn pair(
    dir: tempfile::TempDir,
    source: &str,
    target: &str,
) -> (tempfile::TempDir, Repository, Revision, Revision) {
    let repo = Repository::open(dir.path()).unwrap();
    let get = |name| {
        Revision::Named(
            repo.refs
                .iter()
                .find(|r| r.short() == name)
                .unwrap()
                .clone(),
        )
    };
    let (a, b) = (get(source), get(target));
    (dir, repo, a, b)
}

fn client(rules: &str, mode: &str) -> String {
    format!("rules = {rules}\nport = 80\nretries = 2\ntimeout = 5\nmode = {mode}\n")
}

fn back_merge(
    feature_client: String,
    main_mode: &str,
) -> (tempfile::TempDir, Repository, Revision, Revision) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root);
    fs::write(root.join("local.rules"), "rules\n").unwrap();
    fs::write(root.join("client"), client("local.rules", "default")).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Local rules"]);
    git(root, &["switch", "-c", "feature"]);
    fs::write(root.join("client"), feature_client).unwrap();
    fs::write(root.join("new-consumer"), "rules = local.rules\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Add another consumer"]);
    git(root, &["switch", "main"]);
    fs::create_dir(root.join("server")).unwrap();
    git(root, &["mv", "local.rules", "server/rules"]);
    fs::write(root.join("client"), client("/api/rules", main_mode)).unwrap();
    git(root, &["commit", "-am", "Serve rules from the API"]);
    git(root, &["switch", "feature"]);
    pair(dir, "main", "feature")
}

#[test]
fn clean_back_merge_matches_git_even_when_a_new_consumer_references_a_removed_file() {
    let (dir, repo, source, target) = back_merge(client("local.rules", "feature"), "default");
    let p = dir.path();
    git(p, &["switch", "-c", "native"]);
    git(p, &["merge", "--no-edit", "main"]);
    let tree = git(p, &["rev-parse", "HEAD^{tree}"]);
    git(p, &["switch", "feature"]);

    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD^{tree}"]), tree);
    assert_eq!(
        git(p, &["show", "-s", "--format=%P"]),
        format!("{} {}", target.id(), source.id())
    );
    assert_eq!(
        fs::read_to_string(p.join("client")).unwrap(),
        client("/api/rules", "feature")
    );
    assert_eq!(git(p, &["show", "HEAD:server/rules"]), "rules");
    assert!(!p.join("local.rules").exists());
    assert_eq!(
        git(p, &["show", "HEAD:new-consumer"]),
        "rules = local.rules"
    );
}

#[test]
fn back_merge_keeps_the_clean_reference_update_through_conflict_resolution() {
    let (dir, repo, source, target) = back_merge(client("local.rules", "feature"), "production");
    let p = dir.path();
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    let path = Path::new("client");
    let stages = git(p, &["ls-files", "-u"]);
    assert_eq!(stages.lines().count(), 3);
    let conflict = repo.resolution(path).unwrap();
    assert_eq!(conflict.current, client("local.rules", "feature"));
    assert_eq!(conflict.incoming, client("/api/rules", "production"));
    assert_eq!(conflict.draft, client("/api/rules", "feature"));
    let edited = conflict.draft.replace("feature", "production\ntrace = on");
    repo.save_resolution(&conflict, &edited).unwrap();
    assert_eq!(fs::read_to_string(p.join(path)).unwrap(), edited);
    assert_eq!(git(p, &["ls-files", "-u"]), stages);
    assert_eq!(repo.resolution(path).unwrap().draft, edited);
    let blob = git(p, &["hash-object", "--no-filters", "client"]);

    repo.stage_file(
        &repo.working_changes().unwrap(),
        path,
        luxogit_core::ChangeSide::Unstaged,
    )
    .unwrap();
    assert_eq!(git(p, &["rev-parse", ":client"]), blob);
    repo.commit_staged(&repo.working_changes().unwrap(), "Back-merge main", "")
        .unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD:client"]), blob);
    assert_eq!(
        git(p, &["show", "-s", "--format=%P"]),
        format!("{} {}", target.id(), source.id())
    );
    assert!(git(p, &["status", "--porcelain"]).is_empty());
}

#[test]
fn back_merge_defaults_to_current_when_the_rules_reference_itself_conflicts() {
    let (dir, repo, source, target) = back_merge(client("./local.rules", "default"), "production");
    let p = dir.path();
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    assert!(!p.join("local.rules").exists());
    let path = Path::new("client");
    let conflict = repo.resolution(path).unwrap();
    assert_eq!(conflict.current, client("./local.rules", "default"));
    assert_eq!(conflict.incoming, client("/api/rules", "production"));
    // The rules line still needs a decision, but Git already merged the mode.
    assert_eq!(conflict.draft, client("./local.rules", "production"));

    let chosen = conflict.draft.replace("./local.rules", "/api/rules");
    repo.save_resolution(&conflict, &chosen).unwrap();
    assert_eq!(fs::read_to_string(p.join(path)).unwrap(), conflict.incoming);
    assert!(!git(p, &["ls-files", "-u", "--", "client"]).is_empty());
}

#[test]
fn guarded_clean_merge_is_final_and_keeps_source() {
    let (dir, repo, source, target) = fixture(false);
    let p = dir.path();
    let preview = || {
        repo.review(&source, &target, true, 0)
            .unwrap()
            .plan
            .unwrap()
            .step
    };
    assert_eq!(preview(), Some(MergeStep::Merge));
    git(p, &["config", "merge.custom.driver", "echo test"]);
    assert_eq!(preview(), None);
    assert!(repo.merge_step(&source, &target, MergeStep::Merge).is_err());
    git(p, &["config", "--unset", "merge.custom.driver"]);
    fs::write(p.join(".git/info/exclude"), "share.rs\n").unwrap();
    fs::write(p.join("share.rs"), "local\n").unwrap();
    assert_eq!(preview(), None);
    assert!(repo.merge_step(&source, &target, MergeStep::Merge).is_err());
    assert_eq!(fs::read_to_string(p.join("share.rs")).unwrap(), "local\n");
    fs::remove_file(p.join("share.rs")).unwrap();
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    assert_eq!(
        git(p, &["show", "-s", "--format=%P"]),
        format!("{} {}", target.id(), source.id())
    );
    assert_eq!(
        git(p, &["show", "-s", "--format=%s"]),
        "Merge feature/share into main"
    );
    assert_eq!(git(p, &["rev-parse", "feature/share"]), source.id());
    assert!(git(p, &["status", "--porcelain"]).is_empty());
}

#[test]
fn staging_saved_text_preserves_executable_mode_without_filesystem_mode_bits() {
    use luxogit_core::ChangeSide::Unstaged;
    for (executable, mode) in [(true, "100755"), (false, "100644")] {
        for all in [false, true] {
            let (dir, repo, source, target) = fixture_with_modes(true, executable, false);
            let p = dir.path();
            git(p, &["config", "core.filemode", "false"]);
            repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
            let path = Path::new("toolbar");
            let stages = git(p, &["ls-files", "-u", "--", "toolbar"]);
            assert_eq!(stages.lines().count(), 3);
            assert!(stages.lines().all(|line| line.starts_with(mode)));
            let conflict = repo.resolution(path).unwrap();
            repo.save_resolution(&conflict, "resolved\n").unwrap();
            let id = git(p, &["hash-object", "--no-filters", "toolbar"]);
            let changes = repo.working_changes().unwrap();
            if all {
                repo.stage_group(&changes, Unstaged).unwrap();
            } else {
                repo.stage_file(&changes, path, Unstaged).unwrap();
            }
            assert_eq!(
                git(p, &["ls-files", "-s", "toolbar"]),
                format!("{mode} {id} 0\ttoolbar")
            );
            repo.commit_staged(&repo.working_changes().unwrap(), "Combined", "")
                .unwrap();
            assert_eq!(
                git(p, &["ls-tree", "HEAD", "toolbar"]),
                format!("{mode} blob {id}\ttoolbar")
            );
        }
    }
}

#[test]
fn conflicting_modes_require_external_resolution() {
    let (dir, repo, source, target) = fixture_with_modes(true, false, true);
    let p = dir.path();
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    let stages = git(p, &["ls-files", "-u"]);
    assert!(stages.contains("100755") && stages.contains("100644"));
    let path = Path::new("toolbar");
    let err = repo.resolution(path).unwrap_err();
    assert!(err.to_string().contains("file mode"));
    assert!(
        repo.stage_group(
            &repo.working_changes().unwrap(),
            luxogit_core::ChangeSide::Unstaged
        )
        .is_err()
    );
    assert_eq!(git(p, &["ls-files", "-u"]), stages);
}

#[test]
fn save_preserves_stages_and_reopens_after_staging() {
    let (dir, repo, source, target) = fixture(true);
    let root = dir.path();
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    let p = Path::new("toolbar");
    let conflict = repo.resolution(p).unwrap();
    assert_eq!(conflict.draft, "Open\nSave\nPrint\n");
    let stages = git(root, &["ls-files", "-u"]);
    assert!(!stages.is_empty());
    assert!(repo.save_resolution(&conflict, "<<<<<<< HEAD\n").is_err());
    let result = "Open\nSave\nPrint\n\nShare\n";
    repo.save_resolution(&conflict, result).unwrap();
    let repo = Repository::open(root).unwrap();
    assert!(repo.resolution_saved(p).unwrap());
    assert_eq!(git(root, &["ls-files", "-u"]), stages);
    git(root, &["add", "--", "toolbar"]);
    assert_eq!(repo.saved_resolutions().unwrap(), [p]);
    let edit = repo.resolution(p).unwrap();
    assert_eq!(edit.current, conflict.current);
    assert_eq!(edit.incoming, conflict.incoming);
    assert_eq!(edit.draft, result);
    repo.save_resolution(&edit, "Share only\n").unwrap();
    assert_eq!(git(root, &["show", ":toolbar"]), result.trim_end());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), target.id());
    git(root, &["add", "toolbar"]);
    assert!(repo.abort_merge(target.id()).is_err());
    repo.abort_merge(source.id()).unwrap();
    assert!(repo.saved_resolutions().unwrap().is_empty());
    assert!(git(root, &["status", "--porcelain"]).is_empty());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), target.id());
}

#[test]
fn hook_merge_abort_preserves_resolution_edited_during_approval() {
    let (dir, repo, source, target) = fixture(true);
    let p = dir.path();
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    let stages = git(p, &["ls-files", "-u"]);
    support::install_hook(p, "post-index-change", "exit 0");
    let file = p.join("toolbar");
    let (result, _) = luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "post-index-change");
            fs::write(&file, "new resolution\n")
        },
        || repo.abort_merge(source.id()),
    );
    assert!(result.is_err());
    assert_eq!(git(p, &["rev-parse", "MERGE_HEAD"]), source.id());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), target.id());
    assert_eq!(git(p, &["ls-files", "-u"]), stages);
    assert_eq!(
        fs::read_to_string(p.join("toolbar")).unwrap(),
        "new resolution\n"
    );
}

#[test]
fn markdown_underlines_outside_conflicts_survive_resolution() {
    use luxogit_core::ChangeSide::Unstaged;
    for (width, style) in [(7, "merge"), (5, "diff3")] {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        init(p);
        let path = Path::new("README.md");
        let rule = format!("README.md conflict-marker-size={width}\n");
        let attrs = p.join(".git/info/attributes");
        if width != 7 {
            fs::write(&attrs, &rule).unwrap();
        }
        git(p, &["config", "merge.conflictStyle", style]);
        let underline = "=".repeat(width);
        let text = |line: &str| format!("Heading\n{underline}\n\n{line}\n");
        fs::write(p.join(path), text("base")).unwrap();
        git(p, &["add", "README.md"]);
        git(p, &["commit", "-m", "Base"]);
        git(p, &["switch", "-c", "feature"]);
        fs::write(p.join(path), text("incoming")).unwrap();
        git(p, &["commit", "-am", "Incoming"]);
        git(p, &["switch", "main"]);
        fs::write(p.join(path), text("current")).unwrap();
        git(p, &["commit", "-am", "Current"]);
        let output = Command::new("git")
            .arg("-C")
            .arg(p)
            .args(["merge", "--no-edit", "feature"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let repo = Repository::open(p).unwrap();
        let input = repo.resolution(path).unwrap();
        assert_eq!(input.draft, text("current"));
        assert!(!input.has_conflict_markers(&input.draft));
        assert!(input.has_conflict_markers(input.disk_text()));
        assert!(repo.save_resolution(&input, input.disk_text()).is_err());
        for unsafe_draft in [text(&underline), text(&format!("Heading\n{underline}"))] {
            assert!(input.has_conflict_markers(&unsafe_draft));
            assert!(repo.save_resolution(&input, &unsafe_draft).is_err());
        }
        let result = text("current and incoming");
        fs::write(&attrs, "README.md conflict-marker-size=9\n").unwrap();
        assert!(repo.save_resolution(&input, &result).is_err());
        fs::write(&attrs, rule).unwrap();
        repo.save_resolution(&input, &result).unwrap();
        assert_eq!(repo.resolution(path).unwrap().draft, result);
        repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
            .unwrap();
        repo.commit_staged(&repo.working_changes().unwrap(), "Combined", "")
            .unwrap();
        assert_eq!(git(p, &["show", "HEAD:README.md"]), result.trim_end());
        assert_eq!(fs::read_to_string(p.join(path)).unwrap(), result);
        assert!(git(p, &["status", "--porcelain"]).is_empty());
    }
}

#[test]
fn configured_conflict_markers_are_parsed_and_cannot_be_saved() {
    use luxogit_core::ChangeSide::Unstaged;
    for (width, style) in [(5, "merge"), (7, "diff3"), (10, "diff3")] {
        let (dir, repo, _, _) = fixture(true);
        let p = dir.path();
        let path = Path::new("toolbar");
        let attrs = p.join(".git/info/attributes");
        let rule = format!("toolbar conflict-marker-size={width}\n");
        fs::write(&attrs, &rule).unwrap();
        git(p, &["config", "merge.conflictStyle", style]);
        let output = Command::new("git")
            .arg("-C")
            .arg(p)
            .args(["merge", "--no-edit", "feature/share"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let input = repo.resolution(path).unwrap();
        assert_eq!(input.draft, "Open\nSave\nPrint\n");
        assert!(
            input
                .disk_text()
                .contains(&format!("{} HEAD", "<".repeat(width)))
        );
        assert_eq!(
            input.disk_text().contains(&"|".repeat(width)),
            style == "diff3"
        );
        assert!(input.has_conflict_markers(input.disk_text()));
        assert!(repo.save_resolution(&input, input.disk_text()).is_err());
        assert!(!repo.resolution_saved(path).unwrap());
        assert!(
            repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
                .is_err()
        );
        let result = "Open\nSave\nPrint\nShare\n";
        fs::write(&attrs, "toolbar conflict-marker-size=8\n").unwrap();
        assert!(repo.save_resolution(&input, result).is_err());
        assert_eq!(fs::read_to_string(p.join(path)).unwrap(), input.disk_text());
        fs::write(&attrs, rule).unwrap();
        repo.save_resolution(&input, result).unwrap();
        repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
            .unwrap();
        repo.commit_staged(&repo.working_changes().unwrap(), "Combined", "")
            .unwrap();
        assert_eq!(
            git(p, &["rev-parse", "HEAD:toolbar"]),
            git(p, &["hash-object", "--no-filters", "toolbar"])
        );
        assert_eq!(fs::read_to_string(p.join(path)).unwrap(), result);
    }
}

#[test]
fn marker_width_changed_before_open_or_reopen_cannot_hide_a_conflict() {
    use luxogit_core::ChangeSide::Unstaged;
    for (original, current, reopen) in [(7, 5, false), (3, 10, true)] {
        let (dir, repo, source, target) = fixture(true);
        let p = dir.path();
        let path = Path::new("toolbar");
        let set_width = |width| {
            fs::write(
                p.join(".git/info/attributes"),
                format!("toolbar conflict-marker-size={width}\n"),
            )
            .unwrap();
        };
        set_width(original);
        repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
        let disk = fs::read_to_string(p.join(path)).unwrap();
        assert!(disk.contains(&format!("{} HEAD", "<".repeat(original))));
        if reopen {
            assert_eq!(repo.resolution(path).unwrap().draft, "Open\nSave\nPrint\n");
        }
        set_width(current);
        let input = repo.resolution(path).unwrap();
        let stages = git(p, &["ls-files", "-u"]);
        assert!(input.has_conflict_markers(&input.draft));
        assert!(repo.save_resolution(&input, &input.draft).is_err());
        let partial = disk.replace(&format!("{}\n", "=".repeat(original)), "");
        assert_ne!(partial, disk);
        assert!(input.has_conflict_markers(&partial));
        assert!(repo.save_resolution(&input, &partial).is_err());
        let pasted = "<< ours\r\nA\r\n|| base\r\nB\r\n==\r\nC\r\n>> theirs\r\n";
        assert!(input.has_conflict_markers(pasted));
        assert!(repo.save_resolution(&input, pasted).is_err());
        assert!(!repo.resolution_saved(path).unwrap());
        assert!(
            repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
                .is_err()
        );
        assert_eq!(git(p, &["ls-files", "-u"]), stages);
        assert_eq!(fs::read_to_string(p.join(path)).unwrap(), disk);

        let result = "Title\n=======\n> quote\n=\nOpen\nSave\nPrint\nShare\n";
        assert!(!input.has_conflict_markers(result));
        repo.save_resolution(&input, result).unwrap();
        repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
            .unwrap();
        assert_eq!(git(p, &["show", ":toolbar"]), result.trim_end());
    }
}

#[test]
fn external_edit_survives_and_old_merge_cannot_resume() {
    let (dir, repo, source, target) = fixture(true);
    let root = dir.path();
    let p = Path::new("toolbar");
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    let draft = repo.resolution(p).unwrap();
    fs::write(root.join(p), "other editor").unwrap();
    assert!(repo.save_resolution(&draft, "result").is_err());
    assert_eq!(fs::read_to_string(root.join(p)).unwrap(), "other editor");
    assert!(!repo.resolution_saved(p).unwrap());
    repo.abort_merge(source.id()).unwrap();
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    assert!(repo.save_resolution(&draft, "result").is_err());
    repo.abort_merge(source.id()).unwrap();
}

#[test]
fn commit_rejects_an_externally_swapped_stage_zero_even_if_git_hides_the_edit() {
    use luxogit_core::ChangeSide::Unstaged;
    let (dir, repo, source, target) = fixture(true);
    let root = dir.path();
    let path = Path::new("toolbar");
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    repo.save_resolution(&repo.resolution(path).unwrap(), "reviewed\n")
        .unwrap();
    let seen = repo.working_changes().unwrap();
    assert_eq!(repo.reviewed_resolutions(&seen).unwrap().pending, [path]);
    repo.stage_group(&seen, Unstaged).unwrap();
    let staged = repo.working_changes().unwrap();
    assert_eq!(staged.commit_blocker(), None);
    assert!(repo.resolution_saved(path).unwrap());

    // A replacement stage zero and assume-unchanged can make status look
    // ready to commit. The approved working bytes alone are insufficient.
    let other = git(root, &["rev-parse", "feature/share:toolbar"]);
    git(
        root,
        &["update-index", "--cacheinfo", "100644", &other, "toolbar"],
    );
    git(root, &["update-index", "--assume-unchanged", "toolbar"]);
    let replaced = repo.working_changes().unwrap();
    assert_eq!(replaced.commit_blocker(), None);
    let index = fs::read(root.join(".git/index")).unwrap();
    assert!(repo.commit_staged(&replaced, "Merge", "").is_err());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), target.id());
    assert_eq!(git(root, &["rev-parse", "MERGE_HEAD"]), source.id());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(root.join(path)).unwrap(), b"reviewed\n");
}

#[test]
fn saved_group_keeps_independent_decisions_and_rechecks_raw_bytes_and_stage_inputs() {
    use luxogit_core::{ChangeSide::Unstaged, ConflictChoice::Incoming};
    use std::{io::Write, process::Stdio};
    let (dir, _, _, _) = fixture(false);
    let root = dir.path();
    // Save in a different order than Git emits. Include a literal pathspec,
    // a non-ASCII name, a binary choice and an explicit deletion.
    let text = [
        "z ü.txt",
        "-todo [1].txt",
        #[cfg(unix)]
        "two\tlines\nhere.txt",
    ];
    fs::write(root.join(".gitattributes"), "*.txt text eol=crlf\n").unwrap();
    let write = |version: &str| {
        for name in text {
            fs::write(root.join(name), format!("{version} {name}\r\n")).unwrap();
        }
        fs::write(root.join("picture.bin"), format!("\0{version}")).unwrap();
        if version == "incoming" {
            fs::remove_file(root.join("obsolete")).unwrap();
        } else {
            fs::write(root.join("obsolete"), version).unwrap();
        }
        git(root, &["add", "-A"]);
        git(root, &["commit", "-m", version]);
        git(root, &["rev-parse", "HEAD"])
    };
    write("base");
    git(root, &["switch", "-c", "incoming"]);
    let theirs = write("incoming");
    git(root, &["switch", "main"]);
    let ours = write("current");
    let repo = Repository::open(root).unwrap();
    let branch = |short| {
        Revision::Named(
            repo.refs
                .iter()
                .find(|r| r.short() == short)
                .unwrap()
                .clone(),
        )
    };
    repo.merge_step(&branch("incoming"), &branch("main"), MergeStep::Merge)
        .unwrap();
    let count = text.len() + 2;
    let check = |saved: usize, pending: usize, unresolved: usize| {
        let changes = repo.working_changes().unwrap();
        let state = repo.reviewed_resolutions(&changes).unwrap();
        assert_eq!(state.saved.len(), saved, "{:?}", state.saved);
        assert_eq!(state.pending.len(), pending);
        assert_eq!(
            changes
                .reviews(&state.saved)
                .filter(|f| f.unmerged && !state.saved.contains(&f.path))
                .count(),
            unresolved
        );
        changes
    };
    check(0, 0, count);
    for (i, name) in text.iter().enumerate() {
        let review = repo.resolution(Path::new(name)).unwrap();
        repo.save_resolution(&review, &format!("choice {i}\r\n"))
            .unwrap();
    }
    check(text.len(), text.len(), 2);
    for name in ["picture.bin", "obsolete"] {
        let file = repo.file_conflict(Path::new(name)).unwrap();
        repo.save_file_conflict(&file, Incoming).unwrap();
    }
    let seen = check(count, count, 0);
    let index = fs::read(root.join(".git/index")).unwrap();
    let file = root.join(text[0]);
    let stamp = file.metadata().unwrap().modified().unwrap();
    fs::write(&file, "change 0\r\n").unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    let edited = check(count - 1, count - 1, 1);
    assert!(repo.stage_group(&seen, Unstaged).is_err());
    assert!(repo.stage_group(&edited, Unstaged).is_err());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(&file).unwrap(), b"change 0\r\n");
    fs::write(&file, "choice 0\r\n").unwrap();

    let update_ours = |id: &str| {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["update-index", "-z", "--index-info"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        write!(child.stdin.take().unwrap(), "100644 {id} 2\t{}\0", text[0]).unwrap();
        assert!(child.wait().unwrap().success());
    };
    let original = git(root, &["rev-parse", &format!(":2:{}", text[0])]);
    update_ours(&git(root, &["rev-parse", "HEAD:toolbar"]));
    let changed = check(count - 1, count - 1, 1);
    let replaced = fs::read(root.join(".git/index")).unwrap();
    assert!(repo.stage_group(&changed, Unstaged).is_err());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), replaced);
    update_ours(&original);
    repo.stage_group(&check(count, count, 0), Unstaged).unwrap();
    let ready = check(count, 0, 0);
    assert!(git(root, &["ls-files", "-u"]).is_empty());
    assert_eq!(ready.commit_blocker(), None);
    repo.commit_staged(&ready, "Finish merge", "").unwrap();
    assert_eq!(
        git(root, &["show", "-s", "--format=%P"]),
        format!("{ours} {theirs}")
    );
    for (i, name) in text.iter().enumerate() {
        assert_eq!(
            fs::read(root.join(name)).unwrap(),
            format!("choice {i}\r\n").as_bytes()
        );
        assert_eq!(
            git(root, &["show", &format!("HEAD:{name}")]),
            format!("choice {i}")
        );
    }
    assert_eq!(fs::read(root.join("picture.bin")).unwrap(), b"\0incoming");
    assert!(!root.join("obsolete").exists());
    assert!(git(root, &["status", "--porcelain"]).is_empty());
    let merged = Repository::open(root).unwrap();
    let clean = merged.working_changes().unwrap();
    assert!(clean.files.is_empty());
    assert!(
        merged
            .reviewed_resolutions(&clean)
            .unwrap()
            .saved
            .is_empty()
    );
}

#[test]
fn explicit_stage_and_finish_after_reopening_and_resaving() {
    use luxogit_core::ChangeSide::Unstaged;
    let (dir, repo, source, target) = fixture(true);
    let root = dir.path();
    let path = Path::new("toolbar");
    repo.merge_step(&source, &target, MergeStep::Merge).unwrap();
    let changes = repo.working_changes().unwrap();
    assert!(repo.stage_file(&changes, path, Unstaged).is_err());
    let first = repo.resolution(path).unwrap();
    repo.save_resolution(&first, "Print\nShare\n").unwrap();
    let changes = repo.working_changes().unwrap();
    assert!(changes.commit_blocker().is_some());
    repo.stage_file(&changes, path, Unstaged).unwrap();
    let edit = repo.resolution(path).unwrap();
    let result = "Open\nSave\nPrint\nShare\n";
    repo.save_resolution(&edit, result).unwrap();
    let changes = repo.working_changes().unwrap();
    assert!(changes.commit_blocker().is_some());
    repo.stage_file(&changes, path, Unstaged).unwrap();
    let ready = repo.working_changes().unwrap();
    assert_eq!(ready.commit_blocker(), None);
    assert!(repo.commit_staged(&ready, "", "").is_err());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), target.id());
    repo.commit_staged(&ready, "Share and print", "Keep both actions")
        .unwrap();
    assert_eq!(
        git(root, &["show", "-s", "--format=%P"]),
        format!("{} {}", target.id(), source.id())
    );
    assert_eq!(git(root, &["show", "HEAD:toolbar"]), result.trim_end());
    assert_eq!(git(root, &["show", "HEAD:share.rs"]), "Share");
    assert!(git(root, &["status", "--porcelain"]).is_empty());
}
