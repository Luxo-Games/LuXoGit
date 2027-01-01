use luxogit_core::{
    Checkout, Diff, Forecast, MergeKind, MergeStep, RebaseKind, RebasePreview, RefKind, Repository,
    Revision, StepStatus, WorktreeInUse, graph::Layout,
};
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
        .args([
            "-c",
            "user.name=Folio Tester",
            "-c",
            "user.email=folio@example.org",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("Folio checkout ")
        .tempdir()
        .unwrap();
    git(dir.path(), &["init", "-b", "main"]);
    dir
}

fn commit(dir: &Path, path: &str, content: &str, subject: &str) -> String {
    fs::write(dir.join(path), content).unwrap();
    git(dir, &["add", "--", path]);
    git(dir, &["commit", "-m", subject]);
    git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn empty_then_root_and_non_repository() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Repository::open(dir.path()).is_err());
    let dir = fixture();
    let path = dir.path();
    let empty = Repository::open(path).unwrap();
    assert!(empty.head.is_none());
    assert_eq!(empty.branch.as_deref(), Some("refs/heads/main"));
    assert!(empty.history().unwrap().next_page(2).unwrap().is_empty());
    let root = commit(path, "hello world.txt", "welcome\n", "Café | first");
    let repo = Repository::open(path).unwrap();
    let commits = repo.history().unwrap().next_page(2).unwrap();
    assert_eq!(commits.len(), 1);
    let c = &commits[0];
    assert_eq!(c.id, root);
    assert_eq!(c.subject, "Café | first");
    assert_eq!(c.author, "Folio Tester");
    assert!(c.committed.contains('T'));
    assert!(c.parents.is_empty());
    let files = repo.changes(c, 0).unwrap();
    assert_eq!(files[0].status, 'A');
    assert_eq!(files[0].path, Path::new("hello world.txt"));
    assert!(repo.patch(c, 0, &files[0]).unwrap().contains("+welcome"));
}

#[test]
fn paged_fork_merge_and_inspection_are_read_only() {
    let dir = fixture();
    let p = dir.path();
    fs::create_dir(p.join("config")).unwrap();
    let root = commit(p, "config/base", "init\n", "Root");
    git(p, &["branch", "feature/share"]);
    let print = commit(p, "print", "print\n", "Print");
    git(p, &["switch", "feature/share"]);
    let share = commit(p, "config/share café.txt", "share\n", "Share");
    git(p, &["switch", "main"]);
    git(
        p,
        &["merge", "--no-ff", "-m", "Merge feature", "feature/share"],
    );
    let merge = git(p, &["rev-parse", "HEAD"]);
    git(p, &["tag", "-a", "v1", "-m", "version"]);
    git(p, &["remote", "add", "origin", "."]);
    git(p, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(p, &["branch", "-u", "origin/main"]);
    fs::write(p.join("print"), "staged\n").unwrap();
    git(p, &["add", "print"]);
    fs::write(p.join("print"), "working copy\n").unwrap();
    let snapshot = || {
        (
            git(p, &["show-ref", "--head"]),
            fs::read(p.join(".git/HEAD")).unwrap(),
            fs::read(p.join(".git/index")).unwrap(),
            fs::read(p.join("print")).unwrap(),
            fs::read(p.join("config/share café.txt")).unwrap(),
        )
    };
    let before = snapshot();
    let repo = Repository::open(&p.join("config")).unwrap();
    assert_eq!(repo.branch.as_deref(), Some("refs/heads/main"));
    assert_eq!(
        repo.refs[0].upstream.as_deref(),
        Some("refs/remotes/origin/main")
    );
    assert!(
        repo.refs
            .iter()
            .any(|r| r.kind == RefKind::Remote && r.tip == merge)
    );
    assert!(
        repo.refs
            .iter()
            .any(|r| r.kind == RefKind::Tag && r.tip == merge)
    );
    let mut history = repo.history().unwrap();
    let c = history.next_page(1).unwrap().pop().unwrap();
    assert_eq!(c.id, merge);
    assert_eq!(c.parents, [print, share]);
    let mut graph = Layout::default();
    assert_eq!(graph.push(&c.id, &c.parents).parents.as_slice(), [0, 1]);
    let page = history.next_page(10).unwrap();
    assert_eq!(page.len(), 3);
    assert_eq!(page[2].id, root);
    let rows: Vec<_> = page.iter().map(|c| graph.push(&c.id, &c.parents)).collect();
    assert_eq!(rows[2].joins.as_slice(), [1]);
    assert!(history.next_page(2).unwrap().is_empty());
    let files = repo.changes(&c, 0).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, Path::new("config/share café.txt"));
    assert!(repo.patch(&c, 0, &files[0]).unwrap().contains("+share"));
    let files = repo.changes(&c, 1).unwrap();
    assert_eq!(files[0].path, Path::new("print"));
    assert!(repo.patch(&c, 1, &files[0]).unwrap().contains("+print"));
    assert_eq!(before, snapshot());
}

#[test]
fn detached_and_unmerged_tips_are_pinned_until_refresh() {
    let dir = fixture();
    let p = dir.path();
    let root = commit(p, "file", "root", "Root");
    let main = commit(p, "other", "other", "Other");
    git(p, &["switch", "--detach", &root]);
    let detached = commit(p, "file", "new", "Detached");
    let repo = Repository::open(p).unwrap();
    assert_eq!(repo.branch, None);
    assert_eq!(repo.head.as_ref(), Some(&detached));
    git(p, &["switch", "main"]);
    let later = commit(p, "other", "later", "Later");
    let history = repo.history().unwrap().next_page(10).unwrap();
    let ids: Vec<_> = history.into_iter().map(|c| c.id).collect();
    assert!(ids.contains(&main) && ids.contains(&detached));
    assert_eq!(ids.last(), Some(&root));
    assert!(!ids.contains(&later));
}

#[test]
fn changes_keep_rename_paths_binary_markers_and_literal_names() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "old name", "source\n", "Root");
    git(p, &["mv", "old name", "café file"]);
    fs::write(p.join("image.bin"), [0u8, 2, 4, 8]).unwrap();
    fs::write(p.join("file1"), "wrong match\n").unwrap();
    fs::write(p.join("file[1]"), "literal\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "New files"]);
    let repo = Repository::open(p).unwrap();
    let commit = repo.history().unwrap().next_page(1).unwrap().pop().unwrap();
    let files = repo.changes(&commit, 0).unwrap();
    let renamed = files.iter().find(|f| f.status == 'R').unwrap();
    assert_eq!(renamed.from.as_deref(), Some(Path::new("old name")));
    assert_eq!(renamed.path, Path::new("café file"));
    let patch = |name| {
        let file = files.iter().find(|f| f.path == Path::new(name)).unwrap();
        repo.patch(&commit, 0, file).unwrap()
    };
    assert!(patch("image.bin").contains("Binary files"));
    assert!(patch("file[1]").contains("+literal"));
    assert!(!patch("file[1]").contains("wrong match"));
}

fn named(repo: &Repository, name: &str) -> Revision {
    Revision::Named(
        repo.refs
            .iter()
            .find(|r| r.short() == name)
            .unwrap()
            .clone(),
    )
}

fn forward_fixture() -> tempfile::TempDir {
    let dir = fixture();
    let p = dir.path();
    commit(p, "notes", "base", "Start");
    git(p, &["switch", "-c", "feature/share"]);
    commit(p, "added.txt", "incoming", "Add share");
    commit(p, "notes", "updated", "Update notes");
    git(p, &["switch", "main"]);
    dir
}

fn preview_forward(repo: &Repository) -> luxogit_core::MergePlan {
    repo.review(
        &named(repo, "feature/share"),
        &named(repo, "main"),
        true,
        10,
    )
    .unwrap()
    .plan
    .unwrap()
}

#[test]
fn grafts_cannot_reclassify_a_merge_or_redirect_undo() {
    let dir = forward_fixture();
    let p = dir.path();
    let base = git(p, &["rev-parse", "HEAD"]);
    let main = commit(p, "only-main", "keep", "Diverge");
    let repo = Repository::open(p).unwrap();
    let source = named(&repo, "feature/share");
    let target = named(&repo, "main");
    let grafts = p.join(".git/info/grafts");
    fs::write(&grafts, format!("{} {base} {main}\n", source.id())).unwrap();
    assert_eq!(preview_forward(&repo).kind, MergeKind::TwoParents);
    assert!(
        repo.merge_step(&source, &target, MergeStep::FastForward)
            .is_err()
    );
    assert_eq!(git(p, &["rev-parse", "HEAD"]), main);
    assert_eq!(fs::read(p.join("only-main")).unwrap(), b"keep");

    let sibling = format!("{main} {}\n", source.id());
    fs::write(&grafts, sibling).unwrap();
    let review = repo.review_tip(luxogit_core::TipEdit::Undo).unwrap();
    assert_eq!(review.parents, std::slice::from_ref(&base));
    let changed = format!("{main}\n");
    fs::write(&grafts, &changed).unwrap();
    repo.reset_tip(&review).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), base);
    assert_eq!(git(p, &["status", "--short"]), "A  only-main");
    assert_eq!(fs::read_to_string(grafts).unwrap(), changed);
}

#[test]
fn fast_forward_moves_only_the_destination_and_creates_no_commit() {
    let dir = forward_fixture();
    let p = dir.path();
    git(p, &["config", "merge.ff", "false"]);
    let repo = Repository::open(p).unwrap();
    let (a, b) = (named(&repo, "feature/share"), named(&repo, "main"));
    let index = fs::read(p.join(".git/index")).unwrap();
    let log = git(p, &["reflog", "show", "HEAD"]);
    let plan = preview_forward(&repo);
    assert_eq!(plan.step, Some(MergeStep::FastForward), "{plan:?}");
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(git(p, &["reflog", "show", "HEAD"]), log);
    assert!(!p.join("added.txt").exists());
    repo.merge_step(&a, &b, MergeStep::FastForward).unwrap();
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
    assert_eq!(git(p, &["rev-parse", "main"]), a.id());
    assert_eq!(git(p, &["rev-parse", "feature/share"]), a.id());
    assert_eq!(git(p, &["rev-parse", "main@{1}"]), b.id());
    assert_eq!(git(p, &["rev-list", "--all", "--count"]), "3");
    assert_eq!(fs::read_to_string(p.join("added.txt")).unwrap(), "incoming");
    assert_eq!(fs::read_to_string(p.join("notes")).unwrap(), "updated");
    assert!(git(p, &["status", "--porcelain"]).is_empty());
    let fresh = Repository::open(p).unwrap();
    assert_eq!(preview_forward(&fresh).kind, MergeKind::UpToDate);
    assert!(preview_forward(&fresh).step.is_none());
    assert!(repo.merge_step(&a, &b, MergeStep::FastForward).is_err());
}

#[test]
fn fast_forward_rechecks_dirty_files_operations_and_ignored_collisions() {
    let dir = forward_fixture();
    let p = dir.path();
    let repo = Repository::open(p).unwrap();
    let (a, b) = (named(&repo, "feature/share"), named(&repo, "main"));
    let blocked = || {
        let plan = preview_forward(&repo);
        assert!(plan.step.is_none(), "{plan:?}");
        assert!(repo.merge_step(&a, &b, MergeStep::FastForward).is_err());
        assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
        plan.blockers.join(" ")
    };
    fs::write(p.join("draft"), "local").unwrap();
    assert!(blocked().contains("Untracked"));
    git(p, &["add", "draft"]);
    assert!(blocked().contains("Staged"));
    git(p, &["restore", "--staged", "draft"]);
    fs::remove_file(p.join("draft")).unwrap();
    fs::write(p.join("notes"), "edit").unwrap();
    assert!(blocked().contains("Unstaged"));
    assert_eq!(fs::read_to_string(p.join("notes")).unwrap(), "edit");
    fs::write(p.join("notes"), "base").unwrap();
    let unchanged = fs::read(p.join(".git/index")).unwrap();
    assert_eq!(preview_forward(&repo).step, Some(MergeStep::FastForward));
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), unchanged);
    fs::write(p.join(".git/MERGE_HEAD"), a.id()).unwrap();
    assert!(blocked().contains("Merge in progress"));
    fs::remove_file(p.join(".git/MERGE_HEAD")).unwrap();
    fs::write(p.join(".git/info/exclude"), "added.txt\n").unwrap();
    fs::write(p.join("added.txt"), "keep this").unwrap();
    let reason = blocked();
    assert!(reason.contains("added.txt"), "{reason}");
    assert_eq!(
        fs::read_to_string(p.join("added.txt")).unwrap(),
        "keep this"
    );
    assert!(git(p, &["stash", "list"]).is_empty());
}

#[test]
fn fast_forward_ignored_directories_only_block_real_collisions() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "notes", "base", "Start");
    git(p, &["switch", "-c", "feature/share"]);
    fs::create_dir(p.join("output")).unwrap();
    commit(p, "output/new", "incoming", "Include generated file");
    git(p, &["switch", "main"]);
    fs::write(p.join(".git/info/exclude"), "/output/\n").unwrap();
    fs::create_dir_all(p.join("output")).unwrap();
    fs::write(p.join("output/other"), "keep").unwrap();
    let repo = Repository::open(p).unwrap();
    assert_eq!(preview_forward(&repo).step, Some(MergeStep::FastForward));
    fs::write(p.join("output/new"), "mine").unwrap();
    assert!(preview_forward(&repo).step.is_none());
    assert!(
        repo.merge_step(
            &named(&repo, "feature/share"),
            &named(&repo, "main"),
            MergeStep::FastForward
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(p.join("output/new")).unwrap(), "mine");
    assert_eq!(fs::read_to_string(p.join("output/other")).unwrap(), "keep");
}

#[test]
fn merge_review_uses_the_targets_worktree_only_when_there_are_incoming_commits() {
    let dir = forward_fixture();
    let p = dir.path();
    git(p, &["switch", "feature/share"]);
    git(p, &["worktree", "add", "linked copy", "main"]);
    let repo = Repository::open(p).unwrap();
    let plan = preview_forward(&repo);
    let target = plan.target_worktree.unwrap();
    assert_eq!(target.branch(), "main");
    assert!(plan.step.is_none());
    assert!(plan.blockers.is_empty());
    let linked = target.open().unwrap();
    assert_eq!(preview_forward(&linked).step, Some(MergeStep::FastForward));
    let reverse = linked
        .review(
            &named(&linked, "main"),
            &named(&linked, "feature/share"),
            true,
            10,
        )
        .unwrap()
        .plan
        .unwrap();
    assert_eq!(reverse.kind, MergeKind::UpToDate);
    assert!(reverse.target_worktree.is_none());
    assert!(reverse.step.is_none());
    assert!(reverse.blockers.is_empty());
}

#[test]
fn fast_forward_checkout_is_separate_and_rejects_stale_pairs() {
    let dir = forward_fixture();
    let p = dir.path();
    git(p, &["switch", "feature/share"]);
    let repo = Repository::open(p).unwrap();
    let (a, b) = (named(&repo, "feature/share"), named(&repo, "main"));
    assert_eq!(preview_forward(&repo).step, Some(MergeStep::Checkout));
    assert!(repo.merge_step(&a, &b, MergeStep::FastForward).is_err());
    assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
    repo.merge_step(&a, &b, MergeStep::Checkout).unwrap();
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
    assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
    assert!(repo.merge_step(&a, &b, MergeStep::FastForward).is_err());
    let repo = Repository::open(p).unwrap();
    git(p, &["branch", "-f", "feature/share", "feature/share~1"]);
    assert!(repo.merge_step(&a, &b, MergeStep::FastForward).is_err());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
    git(p, &["switch", "-c", "third"]);
    assert!(repo.merge_step(&a, &b, MergeStep::Checkout).is_err());
    let repo = Repository::open(p).unwrap();
    let source = named(&repo, "feature/share");
    git(p, &["branch", "-f", "feature/share", a.id()]);
    assert!(repo.merge_step(&source, &b, MergeStep::Checkout).is_err());
    assert_eq!(git(p, &["branch", "--show-current"]), "third");
}

#[test]
fn fast_forward_never_runs_custom_merge_behavior_or_merges_diverged_tips() {
    let dir = forward_fixture();
    let p = dir.path();
    let repo = Repository::open(p).unwrap();
    let (a, b) = (named(&repo, "feature/share"), named(&repo, "main"));
    git(p, &["config", "branch.main.mergeOptions", "--squash"]);
    assert!(preview_forward(&repo).step.is_none());
    assert!(repo.merge_step(&a, &b, MergeStep::FastForward).is_err());
    git(p, &["config", "--unset", "branch.main.mergeOptions"]);
    git(p, &["config", "core.hooksPath", ".git/custom"]);
    fs::create_dir(p.join(".git/custom")).unwrap();
    fs::write(
        p.join(".git/custom/post-merge"),
        "#!/bin/sh\necho ran > flag\n",
    )
    .unwrap();
    assert_eq!(preview_forward(&repo).step, Some(MergeStep::FastForward));
    assert!(repo.merge_step(&a, &b, MergeStep::FastForward).is_err());
    assert!(!p.join("flag").exists());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
    fs::remove_file(p.join(".git/custom/post-merge")).unwrap();
    let diverged = commit(p, "different", "main", "Diverge");
    let repo = Repository::open(p).unwrap();
    assert_eq!(preview_forward(&repo).kind, MergeKind::TwoParents);
    assert_eq!(preview_forward(&repo).step, Some(MergeStep::Merge));
    assert!(
        repo.merge_step(&a, &named(&repo, "main"), MergeStep::FastForward)
            .is_err()
    );
    assert_eq!(git(p, &["rev-parse", "HEAD"]), diverged);
    assert!(!p.join(".git/MERGE_HEAD").exists());
}

#[test]
fn merge_commit_pages_match_a_full_review_and_keep_the_original_write_checks() {
    use std::{collections::HashSet, io::Write, process::Stdio};

    let dir = fixture();
    let root = dir.path();
    let base = commit(root, "notes", "base", "Start");
    git(root, &["config", "user.name", "Folio Tester"]);
    git(root, &["config", "user.email", "folio@example.org"]);
    let mut import = Command::new("git")
        .current_dir(root)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = import.stdin.take().unwrap();
    for (branch, total) in [("incoming", 227), ("current", 121)] {
        for i in 1..=total {
            let subject = format!("{branch} {i}");
            writeln!(input, "commit refs/heads/{branch}\ncommitter Test <test@example.org> 1700000000 +0000\ndata {}\n{subject}", subject.len()).unwrap();
            if i == 1 {
                writeln!(input, "from {base}").unwrap();
            }
            writeln!(input).unwrap();
        }
    }
    drop(input);
    assert!(import.wait().unwrap().success());
    git(root, &["switch", "current"]);
    let repo = Repository::open(root).unwrap();
    let source = named(&repo, "incoming");
    let target = named(&repo, "current");
    let mut seen = repo.review(&source, &target, true, 100).unwrap();
    let step = seen.plan.as_ref().unwrap().step.unwrap();
    assert_eq!(step, MergeStep::Merge);
    assert_eq!((seen.incoming.count, seen.current.count), (227, 121));
    for count in [100, 27] {
        let rows = repo
            .review_commits(&source, &target, seen.incoming.commits.len(), count)
            .unwrap();
        seen.incoming.commits.extend(rows);
        assert_eq!(seen.current.commits.len(), 100);
    }
    seen.current
        .commits
        .extend(repo.review_commits(&target, &source, 100, 21).unwrap());
    let full = repo.review(&source, &target, true, 500).unwrap();
    for (side, expected) in [
        (&seen.incoming, &full.incoming),
        (&seen.current, &full.current),
    ] {
        assert_eq!(side.count, expected.count);
        assert_eq!(side.commits, expected.commits);
        assert_eq!(
            side.commits
                .iter()
                .map(|(id, _)| id)
                .collect::<HashSet<_>>()
                .len(),
            side.count
        );
    }

    fs::write(root.join("notes"), "dirty").unwrap();
    assert!(repo.merge_step(&source, &target, step).is_err());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), target.id());
    assert_eq!(fs::read_to_string(root.join("notes")).unwrap(), "dirty");
    git(root, &["restore", "notes"]);
    git(root, &["branch", "-f", "incoming", &base]);
    for (tip, other) in [(&source, &target), (&target, &source)] {
        let error = repo.review_commits(tip, other, 100, 1).unwrap_err();
        assert!(error.to_string().contains("moved"), "{error}");
    }
    assert!(repo.merge_step(&source, &target, step).is_err());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), target.id());
}

#[test]
fn folio_preview_keeps_objects_index_refs_and_files_intact() {
    let dir = fixture();
    let p = dir.path();
    fs::create_dir(p.join("config")).unwrap();
    fs::create_dir(p.join("src")).unwrap();
    let toolbar = "config/toolbar.toml";
    let base = commit(p, toolbar, "Open Save\n", "Start");
    git(p, &["branch", "feature/share"]);
    commit(p, toolbar, "Open Save Print\n", "Print");
    git(p, &["switch", "feature/share"]);
    commit(p, "src/targets.rs", "targets\n", "Add targets");
    fs::write(p.join("src/share.rs"), "share\n").unwrap();
    git(p, &["add", "src/share.rs"]);
    commit(p, toolbar, "Open Save Share\n", "Share");
    git(p, &["switch", "main"]);
    let snapshot = || {
        (
            git(p, &["show-ref", "--head"]),
            git(p, &["count-objects", "-v"]),
            fs::read(p.join(".git/HEAD")).unwrap(),
            fs::read(p.join(".git/index")).unwrap(),
            fs::read(p.join(toolbar)).unwrap(),
            git(p, &["ls-files", "-o"]),
        )
    };
    let before = snapshot();
    let repo = Repository::open(p).unwrap();
    let a = named(&repo, "feature/share");
    let b = named(&repo, "main");
    let replay = repo.rebase_preview(&a, &b, 100).unwrap();
    assert_eq!(replay.kind, RebaseKind::Replay);
    assert_eq!(replay.base.as_ref(), Some(&base));
    assert_eq!(replay.blockers, ["feature/share is not checked out"]);
    assert_eq!(replay.total, 2);
    assert_eq!(replay.steps[0].subject, "Add targets");
    assert_eq!(replay.steps[0].status, StepStatus::Clean, "{replay:?}");
    assert_eq!(replay.steps[1].id, a.id());
    assert_eq!(
        replay.steps[1].status,
        StepStatus::Conflicts(vec![toolbar.into()]),
        "{replay:?}"
    );
    let reverse = repo.rebase_preview(&b, &a, 10).unwrap();
    assert_eq!(reverse.total, 1);
    assert_eq!(reverse.steps[0].subject, "Print");
    assert!(reverse.blockers.is_empty());
    let review = repo.review(&a, &b, true, 100).unwrap();
    assert_eq!(review.bases, std::slice::from_ref(&base));
    assert_eq!((review.incoming.count, review.current.count), (2, 1));
    assert_eq!(review.incoming.commits[1].1, "Add targets");
    assert_eq!(review.current.commits[0].1, "Print");
    let plan = review.plan.unwrap();
    assert_eq!(plan.kind, MergeKind::TwoParents);
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let Forecast::Conflicts(paths) = plan.forecast else {
        panic!("{:?}", plan.forecast)
    };
    assert_eq!(paths, [Path::new(toolbar)]);
    let incoming = Diff::between(&base, a.id());
    let files = incoming.changes(&repo).unwrap();
    assert_eq!(files.len(), 3);
    assert!(
        incoming
            .patch(&repo, &files[0])
            .unwrap()
            .contains("-Open Save\n")
    );
    let tips = Diff::between(b.id(), a.id());
    let patch = tips.patch(&repo, &files[0]).unwrap();
    assert!(patch.contains("-Open Save Print") && patch.contains("+Open Save Share"));
    let swapped = repo.review(&b, &a, false, 1).unwrap();
    assert!(swapped.plan.is_none());
    assert_eq!(swapped.current.count, 2);
    assert_eq!(swapped.current.commits.len(), 1);
    assert!(
        Diff::between(a.id(), b.id())
            .patch(&repo, &files[0])
            .unwrap()
            .contains("+Open Save Print")
    );
    assert_eq!(before, snapshot());
    git(p, &["branch", "-f", "feature/share", &base]);
    assert!(
        repo.rebase_preview(&a, &b, 10)
            .unwrap_err()
            .to_string()
            .contains("moved")
    );
    assert!(
        repo.review(&a, &b, true, 10)
            .unwrap_err()
            .to_string()
            .contains("moved")
    );
}

#[test]
fn outcomes_cover_containment_detached_head_and_unrelated_roots() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "one", "one", "First");
    git(p, &["branch", "old"]);
    commit(p, "two", "two", "Second");
    git(p, &["branch", "same"]);
    git(p, &["switch", "--orphan", "other"]);
    commit(p, "three", "three", "Independent");
    git(p, &["switch", "--detach", "main"]);
    let repo = Repository::open(p).unwrap();
    let preview = |a, b| {
        repo.review(&named(&repo, a), &named(&repo, b), true, 20)
            .unwrap()
            .plan
            .unwrap()
    };
    assert_eq!(preview("old", "main").kind, MergeKind::UpToDate);
    assert_eq!(preview("same", "main").kind, MergeKind::UpToDate);
    let ff = preview("main", "old");
    assert_eq!(ff.kind, MergeKind::FastForward);
    assert!(ff.blockers.contains(&"Detached HEAD".into()));
    assert_eq!(preview("other", "main").kind, MergeKind::NoSharedBase);
    git(p, &["tag", "-a", "v1", "old", "-m", "annotated"]);
    git(p, &["update-ref", "refs/remotes/origin/main", "main"]);
    let repo = Repository::open(p).unwrap();
    let tag = named(&repo, "v1");
    let remote = named(&repo, "origin/main");
    let replay = |a, b| {
        repo.rebase_preview(&named(&repo, a), &named(&repo, b), 10)
            .unwrap()
    };
    assert_eq!(replay("old", "main").kind, RebaseKind::FastForward);
    assert_eq!(replay("main", "old").kind, RebaseKind::UpToDate);
    assert_eq!(replay("main", "same").kind, RebaseKind::UpToDate);
    assert!(matches!(
        replay("other", "main").kind,
        RebaseKind::CompareOnly(_)
    ));
    assert!(repo.rebase_preview(&tag, &named(&repo, "main"), 1).is_err());
    assert!(
        repo.rebase_preview(&named(&repo, "main"), &remote, 1)
            .is_err()
    );
    assert!(repo.review(&tag, &remote, true, 10).is_err());
    assert_eq!(
        repo.review(&tag, &remote, false, 10).unwrap().current.count,
        1
    );
}

#[test]
fn replay_order_publication_and_skipped_patches_survive_paging() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "base", "a", "Base");
    git(p, &["branch", "feature"]);
    commit(p, "shared", "b", "Already on main");
    git(p, &["switch", "feature"]);
    let first = commit(p, "shared", "b", "Original subject");
    git(p, &["update-ref", "refs/remotes/team/topic", &first]);
    let second = commit(p, "extra", "one", "Second");
    let third = commit(p, "extra", "two", "Third");
    let repo = Repository::open(p).unwrap();
    let (a, b) = (named(&repo, "feature"), named(&repo, "main"));
    let mut state = RebasePreview::default();
    let mut preview = |limit| {
        repo.rebase_page(&a, &b, limit, Some(&mut state), || false)
            .unwrap()
    };
    let page = preview(1);
    assert_eq!((page.steps.len(), page.total, page.published), (1, 3, 1));
    assert_eq!(page.steps[0].id, first);
    assert_eq!(page.steps[0].status, StepStatus::AlreadyApplied);
    let partial = preview(2);
    assert_eq!(partial.steps[1].status, StepStatus::Clean);
    git(p, &["update-ref", "refs/remotes/team/topic", &second]);
    let all = preview(10);
    assert_eq!(all, repo.rebase_preview(&a, &b, 10).unwrap());
    assert_eq!(all.published, 2);
    assert_eq!(all.steps[0].status, StepStatus::AlreadyApplied);
    assert_eq!(all.steps[1].id, second);
    assert_eq!(all.steps[2].id, third);
    assert!(
        all.steps[1..].iter().all(|s| s.status == StepStatus::Clean),
        "{all:?}"
    );
    assert_eq!(preview(2).steps[1].status, StepStatus::Clean);
    git(p, &["config", "merge.private.driver", "false"]);
    fs::write(p.join("extra"), "dirty").unwrap();
    let blocked = preview(10);
    assert!(blocked.blockers.iter().any(|b| b == "Unstaged changes"));
    assert!(
        blocked
            .unavailable
            .unwrap()
            .contains("Custom merge drivers")
    );
    assert_eq!(blocked.steps[1].status, StepStatus::Unchecked);
}

#[test]
fn replay_resumes_after_a_skipped_parent_and_stops_at_the_first_conflict() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "file", "base\n", "Base");
    git(p, &["branch", "feature"]);
    commit(p, "file", "target\n", "Target");
    commit(p, "shared", "same\n", "Applied");
    git(p, &["switch", "feature"]);
    commit(p, "extra", "one\n", "First");
    commit(p, "shared", "same\n", "Equivalent");
    // Applying this against the first parent would be an add/add conflict.
    commit(p, "shared", "changed\n", "Edit the skipped patch");
    commit(p, "file", "source\n", "Conflict");
    commit(p, "file", "base\n", "Restore");
    let repo = Repository::open(p).unwrap();
    let (a, b) = (named(&repo, "feature"), named(&repo, "main"));
    let index = fs::read(p.join(".git/index")).unwrap();
    let objects = git(p, &["count-objects", "-v"]);
    let refs = git(p, &["show-ref"]);
    let mut state = RebasePreview::default();
    for limit in [2, 3, 4, 5] {
        let page = repo
            .rebase_page(&a, &b, limit, Some(&mut state), || false)
            .unwrap();
        assert_eq!(page, repo.rebase_preview(&a, &b, limit).unwrap());
        assert_eq!(page.steps[0].status, StepStatus::Clean);
        assert_eq!(page.steps[1].status, StepStatus::AlreadyApplied);
        if limit >= 3 {
            assert_eq!(page.steps[2].status, StepStatus::Clean);
        }
        if limit >= 4 {
            assert_eq!(
                page.steps[3].status,
                StepStatus::Conflicts(vec!["file".into()])
            );
        }
        if limit == 5 {
            assert_eq!(page.steps[4].status, StepStatus::Unchecked);
        }
    }
    assert_eq!(git(p, &["show-ref"]), refs);
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(git(p, &["count-objects", "-v"]), objects);
    assert!(git(p, &["status", "--porcelain"]).is_empty());
}

#[test]
fn replay_rechecks_attributes_after_a_conflict_and_rejects_moved_tips() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "file", "base\n", "Base");
    git(p, &["branch", "feature"]);
    commit(p, "file", "target\n", "Target");
    git(p, &["switch", "feature"]);
    commit(p, "file", "source\n", "Source");
    commit(p, "extra", "one\n", "Next");
    commit(p, "extra", "two\n", "Last");
    let repo = Repository::open(p).unwrap();
    let (a, b) = (named(&repo, "feature"), named(&repo, "main"));
    let mut state = RebasePreview::default();
    let page = repo
        .rebase_page(&a, &b, 1, Some(&mut state), || false)
        .unwrap();
    assert!(matches!(page.steps[0].status, StepStatus::Conflicts(_)));
    fs::write(p.join(".git/info/attributes"), "file merge=union\n").unwrap();
    let page = repo
        .rebase_page(&a, &b, 2, Some(&mut state), || false)
        .unwrap();
    assert_eq!(page, repo.rebase_preview(&a, &b, 2).unwrap());
    assert!(page.steps.iter().all(|s| s.status == StepStatus::Clean));
    fs::write(p.join(".git/info/attributes"), "file -merge\n").unwrap();
    let page = repo
        .rebase_page(&a, &b, 3, Some(&mut state), || false)
        .unwrap();
    assert_eq!(page, repo.rebase_preview(&a, &b, 3).unwrap());
    assert!(matches!(page.steps[0].status, StepStatus::Conflicts(_)));
    assert_eq!(page.steps[1].status, StepStatus::Unchecked);

    repo.rebase_page(&a, &b, 1, Some(&mut state), || false)
        .unwrap();
    git(p, &["branch", "-f", "main", "HEAD~1"]);
    assert!(
        repo.rebase_page(&a, &b, 2, Some(&mut state), || false)
            .is_err()
    );
    let repo = Repository::open(p).unwrap();
    let b = named(&repo, "main");
    let page = repo
        .rebase_page(&a, &b, 2, Some(&mut state), || false)
        .unwrap();
    assert_eq!(page, repo.rebase_preview(&a, &b, 2).unwrap());
    assert_eq!(page.kind, RebaseKind::UpToDate);
}

#[test]
fn an_intermediate_conflict_stops_replay_even_when_the_tip_merge_is_clean() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "toolbar", "Open\n", "Start");
    git(p, &["branch", "feature"]);
    commit(p, "toolbar", "Print\n", "Print");
    git(p, &["switch", "feature"]);
    commit(p, "toolbar", "Share\n", "Share");
    commit(p, "toolbar", "Open\n", "Restore original");
    let repo = Repository::open(p).unwrap();
    let (a, b) = (named(&repo, "feature"), named(&repo, "main"));
    let merge = repo.review(&a, &b, true, 10).unwrap().plan.unwrap();
    assert!(matches!(merge.forecast, Forecast::Clean));
    let replay = repo.rebase_preview(&a, &b, 10).unwrap();
    assert_eq!(
        replay.steps[0].status,
        StepStatus::Conflicts(vec!["toolbar".into()])
    );
    assert_eq!(replay.steps[1].status, StepStatus::Unchecked);
}

#[test]
fn merge_commits_outside_the_visible_page_are_comparison_only() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "base", "a", "Base");
    git(p, &["branch", "feature"]);
    git(p, &["branch", "extra"]);
    commit(p, "main", "b", "On main");
    git(p, &["switch", "extra"]);
    commit(p, "extra", "c", "Extra");
    git(p, &["switch", "feature"]);
    commit(p, "feature", "d", "Feature");
    git(p, &["merge", "-m", "Two parents", "extra"]);
    let repo = Repository::open(p).unwrap();
    let plan = repo
        .rebase_preview(&named(&repo, "feature"), &named(&repo, "main"), 1)
        .unwrap();
    assert!(matches!(plan.kind, RebaseKind::CompareOnly(_)));
    assert!(plan.steps.is_empty());
}

#[test]
fn forecast_distinguishes_clean_history_from_dirty_worktree_and_unsupported_driver() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "file", "one", "Root");
    git(p, &["branch", "side"]);
    commit(p, "left", "two", "Left");
    git(p, &["switch", "side"]);
    commit(p, "right", "three", "Right");
    fs::write(p.join("file"), "staged").unwrap();
    git(p, &["add", "file"]);
    fs::write(p.join("file"), "unstaged").unwrap();
    fs::write(p.join("scratch"), "untracked").unwrap();
    let index = fs::read(p.join(".git/index")).unwrap();
    let repo = Repository::open(p).unwrap();
    let preview = || {
        repo.review(&named(&repo, "side"), &named(&repo, "main"), true, 10)
            .unwrap()
            .plan
            .unwrap()
    };
    let plan = preview();
    assert!(matches!(plan.forecast, Forecast::Clean), "{plan:?}");
    assert_eq!(
        plan.blockers,
        [
            "main is not checked out",
            "Staged changes",
            "Unstaged changes",
            "Untracked files"
        ]
    );
    git(p, &["config", "merge.custom.driver", "false"]);
    assert!(matches!(preview().forecast, Forecast::Unavailable(_)));
    fs::create_dir(p.join(".git/rebase-merge")).unwrap();
    assert!(
        preview()
            .blockers
            .contains(&"Rebase in progress".to_owned())
    );
    assert_eq!(index, fs::read(p.join(".git/index")).unwrap());
    assert_eq!(fs::read_to_string(p.join("file")).unwrap(), "unstaged");
}

#[test]
fn checking_status_skips_repository_filters() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "file", "initial\n", "Root");
    git(p, &["branch", "side"]);
    fs::write(p.join(".gitattributes"), "file filter=example\n").unwrap();
    git(
        p,
        &[
            "config",
            "filter.example.clean",
            "echo called > filter-ran && cat",
        ],
    );
    fs::write(p.join("file"), "changed\n").unwrap();
    let repo = Repository::open(p).unwrap();
    let plan = repo
        .review(&named(&repo, "side"), &named(&repo, "main"), true, 10)
        .unwrap()
        .plan
        .unwrap();
    assert!(!p.join("filter-ran").exists());
    assert!(
        plan.blockers.contains(&"Unstaged changes".into()),
        "{plan:?}"
    );
}

#[test]
fn exact_commit_checkout_detaches_even_at_the_same_tip_and_can_name_new_work() {
    let dir = fixture();
    let p = dir.path();
    let base = commit(p, "file", "base", "Start");
    let tip = commit(p, "file", "main", "Tip");
    let detach = |id: &str| Checkout::Detached(Revision::Commit(id.into()));
    let repo = Repository::open(p).unwrap();
    repo.checkout(&detach(&tip)).unwrap();
    assert!(git(p, &["branch", "--show-current"]).is_empty());
    assert!(
        repo.checkout(&detach(&base)).is_err(),
        "stale attached HEAD"
    );
    Repository::open(p)
        .unwrap()
        .checkout(&detach(&base))
        .unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), base);
    assert_eq!(fs::read_to_string(p.join("file")).unwrap(), "base");
    let work = commit(p, "file", "new work", "Detached work");
    let repo = Repository::open(p).unwrap();
    assert!(repo.checkout(&detach(&tip)).is_err());
    let create = |id: &str| Checkout::Create {
        name: "rescue/work".into(),
        at: Revision::Commit(id.into()),
    };
    assert!(repo.checkout(&create(&tip)).is_err());
    repo.checkout(&create(&work)).unwrap();
    assert_eq!(git(p, &["branch", "--show-current"]), "rescue/work");
    assert_eq!(git(p, &["rev-parse", "rescue/work"]), work);
    assert_eq!(git(p, &["rev-parse", "main"]), tip);
    switch(&Repository::open(p).unwrap(), "main").unwrap();
    assert_eq!(git(p, &["rev-parse", "rescue/work"]), work);
}

#[test]
fn new_branch_is_atomic_and_never_resets_a_branch_or_discards_an_edit() {
    let dir = fixture();
    let p = dir.path();
    let base = commit(p, "file", "base", "Start");
    let tip = commit(p, "file", "main", "Tip");
    let repo = Repository::open(p).unwrap();
    let create = |name: &str| Checkout::Create {
        name: name.into(),
        at: Revision::Commit(base.clone()),
    };
    for name in [
        "",
        "HEAD",
        "-f",
        "@{-1}",
        "refs/heads/topic",
        "a..b",
        "bad name",
        "bad/.name",
        "a.lock",
        "main",
    ] {
        assert!(repo.checkout(&create(name)).is_err(), "{name}");
    }
    git(p, &["branch", "taken"]);
    assert!(repo.checkout(&create("taken")).is_err());
    assert_eq!(git(p, &["rev-parse", "taken"]), tip);
    fs::write(p.join("file"), "my edit").unwrap();
    assert!(repo.checkout(&create("fresh")).is_err());
    assert!(
        repo.checkout(&Checkout::Detached(Revision::Commit(base.clone())))
            .is_err()
    );
    assert!(git(p, &["branch", "--list", "fresh"]).is_empty());
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
    assert_eq!(fs::read_to_string(p.join("file")).unwrap(), "my edit");
    fs::write(p.join("file"), "main").unwrap();
    repo.checkout(&create("fresh")).unwrap();
    assert_eq!(git(p, &["branch", "--show-current"]), "fresh");
    assert_eq!(git(p, &["rev-parse", "HEAD"]), base);
    assert_eq!(git(p, &["rev-parse", "main"]), tip);
}

#[test]
fn commit_checkout_revalidates_tags_and_requires_full_commit_ids() {
    let dir = fixture();
    let p = dir.path();
    let base = commit(p, "file", "one", "Start");
    git(p, &["tag", "-a", "v1", "-m", "Published"]);
    let tip = commit(p, "file", "two", "Next");
    let repo = Repository::open(p).unwrap();
    let tagged = named(&repo, "v1");
    for id in [
        "HEAD".to_owned(),
        base[..8].to_owned(),
        "0".repeat(40),
        git(p, &["rev-parse", "HEAD^{tree}"]),
    ] {
        assert!(
            repo.checkout(&Checkout::Detached(Revision::Commit(id)))
                .is_err()
        );
    }
    git(p, &["tag", "-f", "v1", "main"]);
    assert!(repo.checkout(&Checkout::Detached(tagged.clone())).is_err());
    assert!(
        repo.checkout(&Checkout::Create {
            name: "topic".into(),
            at: tagged
        })
        .is_err()
    );
    assert_eq!(git(p, &["rev-parse", "HEAD"]), tip);
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
    git(p, &["tag", "-f", "-a", "v1", "-m", "Released", &base]);
    repo.checkout(&Checkout::Detached(named(&repo, "v1")))
        .unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), base);
    assert!(git(p, &["branch", "--show-current"]).is_empty());
}

fn switch(repo: &Repository, name: &str) -> std::io::Result<()> {
    let Revision::Named(branch) = named(repo, name) else {
        unreachable!()
    };
    repo.checkout_local(&branch)
}

#[test]
fn checkout_attaches_by_name_even_when_tips_match_and_keeps_unrelated_edits() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "notes", "old", "Start");
    let base = commit(p, "file", "base", "Base");
    git(p, &["branch", "feature/share"]);
    git(p, &["branch", "other"]);
    git(p, &["tag", "v1"]);
    git(p, &["update-ref", "refs/remotes/origin/main", "main"]);
    commit(p, "file", "main", "Main");
    fs::write(p.join("notes"), "unfinished").unwrap();
    let repo = Repository::open(p).unwrap();
    assert!(switch(&repo, "v1").is_err());
    assert!(switch(&repo, "origin/main").is_err());
    switch(&repo, "feature/share").unwrap();
    assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
    assert_eq!(git(p, &["rev-parse", "HEAD"]), base);
    assert_eq!(fs::read_to_string(p.join("file")).unwrap(), "base");
    assert_eq!(fs::read_to_string(p.join("notes")).unwrap(), "unfinished");
    assert!(
        switch(&repo, "other")
            .unwrap_err()
            .to_string()
            .contains("HEAD changed")
    );
    switch(&Repository::open(p).unwrap(), "other").unwrap();
    assert_eq!(git(p, &["branch", "--show-current"]), "other");
}

#[test]
fn checkout_refuses_overwrites_including_ignored_files_and_unfinished_operations() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "file", "base", "Base");
    git(p, &["branch", "side"]);
    git(p, &["switch", "side"]);
    commit(p, "generated", "tracked", "Add generated");
    commit(p, "file", "side", "Edit");
    git(p, &["switch", "main"]);
    let repo = Repository::open(p).unwrap();
    fs::write(p.join(".git/MERGE_HEAD"), git(p, &["rev-parse", "side"])).unwrap();
    assert!(
        switch(&repo, "side")
            .unwrap_err()
            .to_string()
            .contains("Merge in progress")
    );
    fs::remove_file(p.join(".git/MERGE_HEAD")).unwrap();
    fs::write(p.join("generated"), "local").unwrap();
    assert!(switch(&repo, "side").is_err());
    fs::write(p.join(".git/info/exclude"), "/generated\n").unwrap();
    assert!(switch(&repo, "side").is_err());
    assert_eq!(fs::read_to_string(p.join("generated")).unwrap(), "local");
    fs::remove_file(p.join("generated")).unwrap();
    fs::write(p.join("file"), "my edit").unwrap();
    assert!(switch(&repo, "side").is_err());
    git(p, &["add", "file"]);
    assert!(switch(&repo, "side").is_err());
    assert_eq!(git(p, &["show", ":file"]), "my edit");
    assert_eq!(fs::read_to_string(p.join("file")).unwrap(), "my edit");
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
    assert!(git(p, &["stash", "list"]).is_empty());
}

#[test]
fn checkout_rejects_moved_targets_and_respects_linked_worktree_ownership() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "file", "base", "Start");
    git(p, &["branch", "side"]);
    commit(p, "file", "two", "Next");
    let repo = Repository::open(p).unwrap();
    git(p, &["branch", "-f", "side", "main"]);
    assert!(
        switch(&repo, "side")
            .unwrap_err()
            .to_string()
            .contains("moved")
    );
    git(p, &["worktree", "add", "linked copy", "side"]);
    let err = switch(&Repository::open(p).unwrap(), "side").unwrap_err();
    assert!(err.to_string().contains("linked copy"), "{err}");
    let target = err
        .get_ref()
        .unwrap()
        .downcast_ref::<WorktreeInUse>()
        .unwrap();
    assert_eq!(target.branch(), "side");
    let linked = target.open().unwrap();
    assert_eq!(linked.root, target.path());
    assert_eq!(linked.branch.as_deref(), Some("refs/heads/side"));
    assert_eq!(git(p, &["branch", "--show-current"]), "main");

    // The main checkout can be the destination too. Replacing the linked
    // folder with a separate repo on the same branch must invalidate the offer.
    let other = switch(&linked, "main").unwrap_err();
    let main = other
        .get_ref()
        .unwrap()
        .downcast_ref::<WorktreeInUse>()
        .unwrap();
    assert_eq!(main.open().unwrap().root, repo.root);
    git(p, &["worktree", "remove", "linked copy"]);
    assert!(target.open().is_err());
    git(p, &["init", "-b", "side", "linked copy"]);
    assert!(target.open().is_err());
}

#[test]
fn checkout_protects_a_detached_commit_until_it_has_a_ref() {
    let dir = fixture();
    let p = dir.path();
    let base = commit(p, "file", "base", "Start");
    let main = commit(p, "main", "main", "Main work");
    git(p, &["switch", "--detach", &base]);
    let detached = commit(p, "file", "save this", "Unattached");
    let repo = Repository::open(p).unwrap();
    fs::write(
        p.join(".git/info/grafts"),
        format!("{main} {base} {detached}\n"),
    )
    .unwrap();
    assert!(
        switch(&repo, "main")
            .unwrap_err()
            .to_string()
            .contains("detached")
    );
    assert_eq!(git(p, &["rev-parse", "HEAD"]), detached);
    assert_eq!(fs::read_to_string(p.join("file")).unwrap(), "save this");
    git(p, &["branch", "keep"]);
    switch(&Repository::open(p).unwrap(), "main").unwrap();
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
    assert_eq!(git(p, &["rev-parse", "keep"]), detached);
}

#[test]
fn checkout_does_not_run_repository_hooks_or_smudge_commands() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "file", "base", "Start");
    git(p, &["switch", "-c", "side"]);
    commit(p, ".gitattributes", "file filter=example\n", "Attributes");
    commit(p, "file", "other", "Other");
    git(p, &["switch", "main"]);
    git(p, &["config", "core.hooksPath", "custom-hooks"]);
    fs::create_dir(p.join("custom-hooks")).unwrap();
    let hook = p.join("custom-hooks/post-checkout");
    fs::write(&hook, "#!/bin/sh\necho called > hook-ran\n").unwrap();
    let repo = Repository::open(p).unwrap();
    assert!(
        switch(&repo, "side")
            .unwrap_err()
            .to_string()
            .contains("hook")
    );
    fs::remove_file(hook).unwrap();
    git(
        p,
        &[
            "config",
            "filter.example.smudge",
            "echo called > filter-ran && cat",
        ],
    );
    assert!(
        switch(&repo, "side")
            .unwrap_err()
            .to_string()
            .contains("filter")
    );
    assert!(!p.join("filter-ran").exists() && !p.join("hook-ran").exists());
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
}

#[test]
fn checkout_hook_requires_consent_and_reports_failure_after_switch() {
    let dir = fixture();
    let p = dir.path();
    let old = commit(p, "file", "base", "Start");
    git(p, &["switch", "-c", "side"]);
    let new = commit(p, "file", "other", "Other");
    git(p, &["switch", "main"]);
    git(p, &["config", "core.hooksPath", "custom hooks"]);
    fs::create_dir(p.join("custom hooks")).unwrap();
    let hook = p.join("custom hooks/post-checkout");
    fs::write(&hook, "#!/bin/sh\necho \"$@\" >> ran\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let repo = Repository::open(p).unwrap();
    let Revision::Named(branch) = named(&repo, "side") else {
        unreachable!()
    };
    let request = Checkout::Branch(branch);
    repo.checkout_with_hook(&request, &|_| Err(std::io::Error::other("cancel")))
        .unwrap_err();
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
    assert!(!p.join("ran").exists());
    let err = repo
        .checkout_with_hook(&request, &|h| {
            assert_eq!(h.contents, fs::read(&hook)?);
            Ok(())
        })
        .unwrap_err();
    assert!(err.to_string().contains("Checkout completed"), "{err}");
    assert_eq!(git(p, &["branch", "--show-current"]), "side");
    assert_eq!(
        fs::read_to_string(p.join("ran")).unwrap().trim(),
        format!("{old} {new} 1")
    );
}

#[test]
fn checkout_hook_replaced_by_target_is_skipped() {
    let dir = fixture();
    let p = dir.path();
    fs::create_dir(p.join("hooks")).unwrap();
    let path = "hooks/post-checkout";
    commit(p, path, "#!/bin/sh\nexit 0\n", "Start");
    git(p, &["update-index", "--chmod=+x", path]);
    git(p, &["commit", "--allow-empty", "-m", "Executable"]);
    git(p, &["switch", "-c", "side"]);
    commit(p, path, "#!/bin/sh\ntouch ran\n", "Changed");
    git(p, &["switch", "main"]);
    git(p, &["config", "core.hooksPath", "hooks"]);
    let repo = Repository::open(p).unwrap();
    let Revision::Named(branch) = named(&repo, "side") else {
        unreachable!()
    };
    let err = repo
        .checkout_with_hook(&Checkout::Branch(branch), &|_| Ok(()))
        .unwrap_err();
    assert!(err.to_string().contains("skipped"), "{err}");
    assert!(!p.join("ran").exists());
}

#[test]
fn hook_merge_preview_is_silent_and_apply_forwards_arguments() {
    let dir = forward_fixture();
    let p = dir.path();
    let repo = Repository::open(p).unwrap();
    let (a, b) = (named(&repo, "feature/share"), named(&repo, "main"));
    let folder = ".git/hook files' dir";
    git(p, &["config", "core.hooksPath", folder]);
    fs::create_dir(p.join(folder)).unwrap();
    for (name, body) in [
        ("post-merge", "echo \"$1\" >> .git/merged"),
        (
            "reference-transaction",
            "echo \"$1\" >> .git/transactions\ncat >> .git/transactions",
        ),
    ] {
        let file = p.join(folder).join(name);
        fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    assert_eq!(preview_forward(&repo).step, Some(MergeStep::FastForward));
    assert!(!p.join(".git/merged").exists());
    assert!(!p.join(".git/transactions").exists());
    fs::write(p.join(".git/info/exclude"), "added.txt\n").unwrap();
    let path = p.join("added.txt");
    let (result, _) = luxogit_core::with_hook_permissions(
        move |_| fs::write(&path, "local"),
        || repo.merge_step(&a, &b, MergeStep::FastForward),
    );
    assert!(result.unwrap_err().to_string().contains("ignored file"));
    assert_eq!(git(p, &["rev-parse", "HEAD"]), b.id());
    assert_eq!(fs::read(p.join("added.txt")).unwrap(), b"local");
    fs::remove_file(p.join("added.txt")).unwrap();
    let (result, warnings) = luxogit_core::with_hook_permissions(
        |_| Ok(()),
        || repo.merge_step(&a, &b, MergeStep::FastForward),
    );
    result.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        fs::read_to_string(p.join(".git/merged")).unwrap().trim(),
        "0"
    );
    let tx = fs::read_to_string(p.join(".git/transactions")).unwrap();
    assert!(
        tx.contains("prepared") && tx.contains("committed") && tx.contains("refs/heads/main"),
        "{tx}"
    );
}
