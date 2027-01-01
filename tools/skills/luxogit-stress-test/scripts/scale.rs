//! Compiled only in the skill's disposable copy of desktop/src/tests.
use super::*;
use luxogit_core::{
    ChangeSide::{Staged, Unstaged},
    Diff, Forecast, MergeStep, RebaseKind, Repository, Revision, StepStatus,
    clone::{Progress, clone_repository},
    sync::Routes,
};
use std::fs;

mod integrations;
mod operations;

fn metric(key: &str, ms: f64) {
    println!("METRIC {key} {ms:.6}");
}

fn time<T>(key: &str, action: impl FnOnce() -> T) -> T {
    // Trace only explicitly requested diagnostics. Read the byte offsets outside the timer.
    let trace = std::env::var_os("GIT_TRACE2_EVENT");
    let offset = || {
        trace
            .as_ref()
            .and_then(|path| fs::metadata(path).ok())
            .map_or(0, |s| s.len())
    };
    let before = offset();
    let start = Instant::now();
    let result = action();
    let ms = start.elapsed().as_secs_f64() * 1000.;
    metric(key, ms);
    if trace.is_some() {
        println!("TRACE {key} {before} {}", offset());
    }
    result
}

fn run(root: &Path, args: &[&str]) -> String {
    let output = git(root).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn init() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), &["init", "-q", "-b", "main"]);
    run(dir.path(), &["config", "core.autocrlf", "false"]);
    dir
}

fn commit(root: &Path, subject: &str) -> String {
    run(root, &["add", "-A"]);
    run(root, &["commit", "-qm", subject]);
    run(root, &["rev-parse", "HEAD"])
}

fn named(repo: &Repository, name: &str) -> Revision {
    Revision::Named(repo.refs.iter().find(|r| r.name == name).unwrap().clone())
}

// Keep a partially staged path outside the selection at every batch size.
fn batch(size: usize) -> (tempfile::TempDir, Repository, Vec<PathBuf>) {
    let dir = init();
    let root = dir.path();
    let mut files = vec![];
    for bucket in ["a", "b"] {
        fs::create_dir_all(root.join("batch").join(bucket)).unwrap();
    }
    for i in 0..size {
        let path = PathBuf::from(format!(
            "batch/{}/{i:04}.txt",
            if i % 2 == 0 { "a" } else { "b" }
        ));
        fs::write(root.join(&path), "before\n").unwrap();
        files.push(path);
    }
    fs::write(root.join("keep.txt"), "base\n").unwrap();
    commit(root, "Before batch");
    fs::write(root.join("keep.txt"), "index\n").unwrap();
    run(root, &["add", "keep.txt"]);
    fs::write(root.join("keep.txt"), "disk\n").unwrap();
    for file in &files {
        fs::write(root.join(file), "after batch\n").unwrap();
    }
    let repo = Repository::open(root).unwrap();
    (dir, repo, files)
}

fn check_keep(root: &Path) {
    assert_eq!(run(root, &["show", ":keep.txt"]), "index");
    assert_eq!(fs::read(root.join("keep.txt")).unwrap(), b"disk\n");
    assert!(!root.join(".git/index.lock").exists());
}

#[test]
fn folder_and_discard() {
    for n in [1, 16, 128] {
        let (dir, repo, paths) = batch(n);
        let root = dir.path();
        let changes = time(&format!("status_{n}_ms"), || {
            repo.working_changes().unwrap()
        });
        assert_eq!(changes.files.len(), n + 1);
        let folder = Path::new("batch");
        time(&format!("stage_folder_{n}_ms"), || {
            repo.stage_folder(&changes, folder, Unstaged).unwrap()
        });
        assert_eq!(
            run(root, &["diff", "--cached", "--name-only"])
                .lines()
                .count(),
            n + 1
        );
        assert!(run(root, &["diff", "--name-only", "--", "batch"]).is_empty());
        check_keep(root);
        let staged = repo.working_changes().unwrap();
        time(&format!("unstage_folder_{n}_ms"), || {
            repo.stage_folder(&staged, folder, Staged).unwrap()
        });
        assert_eq!(run(root, &["diff", "--cached", "--name-only"]), "keep.txt");
        assert_eq!(repo.working_changes().unwrap(), changes);
        // Plain Git controls on known regular files. These commands do not
        // perform the client's review, validation or atomic publication.
        time(&format!("control_git_add_{n}_ms"), || {
            run(root, &["add", "-u", "--", "batch"]);
        });
        check_keep(root);
        assert!(run(root, &["diff", "--name-only", "--", "batch"]).is_empty());
        time(&format!("control_git_unstage_{n}_ms"), || {
            run(root, &["restore", "--staged", "--", "batch"]);
        });
        check_keep(root);
        assert_eq!(repo.working_changes().unwrap(), changes);
        let review = time(&format!("discard_review_{n}_ms"), || {
            repo.review_discard(&changes, &paths).unwrap()
        });
        assert_eq!(review.restore().len(), n);
        time(&format!("discard_batch_{n}_ms"), || {
            repo.discard_files(&review).unwrap()
        });
        assert!(run(root, &["status", "--porcelain", "--", "batch"]).is_empty());
        check_keep(root);
    }
}

#[test]
fn local_transfers() {
    let dir = init();
    let root = dir.path();
    let peers = tempfile::tempdir().unwrap();
    let remote = peers.path().join("remote.git");
    run(
        peers.path(),
        &["init", "--bare", "-q", "-b", "main", "remote.git"],
    );
    fs::write(root.join("base"), "base\n").unwrap();
    run(root, &["add", "base"]);
    run(root, &["commit", "-qm", "Base"]);
    run(root, &["remote", "add", "origin", remote.to_str().unwrap()]);
    let repo = Repository::open(root).unwrap();
    let routes = Routes::read(&repo).unwrap();
    let publish = routes.destination(&repo, "origin", "main", None).unwrap();
    time("push_first_ms", || publish.push(&repo).unwrap());
    assert_eq!(
        run(&remote, &["rev-parse", "main"]),
        *repo.head.as_ref().unwrap()
    );
    let other = time("clone_ms", || {
        clone_repository(
            remote.to_str().unwrap(),
            peers.path(),
            "other",
            None,
            &Progress::default(),
        )
        .unwrap()
    });
    fs::write(other.join("new"), "incoming\n").unwrap();
    let incoming = commit(&other, "Incoming");
    run(&other, &["push", "origin", "main"]);
    let repo = Repository::open(root).unwrap();
    let routes = Routes::read(&repo).unwrap();
    time("fetch_ms", || routes.fetch(&repo, "origin").unwrap());
    assert_eq!(
        run(root, &["rev-parse", "HEAD"]),
        *repo.head.as_ref().unwrap()
    );
    assert!(!root.join("new").exists());
    let repo = Repository::open(root).unwrap();
    assert_eq!(Routes::read(&repo).unwrap().counts(&repo), Some((0, 1)));
    let (from, to) = (
        named(&repo, "refs/remotes/origin/main"),
        named(&repo, "refs/heads/main"),
    );
    time("pull_fast_forward_after_fetch_ms", || {
        repo.merge_step(&from, &to, MergeStep::FastForward).unwrap()
    });
    assert_eq!(run(root, &["rev-parse", "HEAD"]), incoming);
    assert_eq!(fs::read(root.join("new")).unwrap(), b"incoming\n");
}

#[test]
fn watch_and_terminal() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let head = ui.app.tabs[0].repo.head.clone();
    let file = root.join("toolbar.toml");
    fs::write(&file, "Print\nFirst\n").unwrap();
    ui.click("1 file · 0 staged");
    ui.click("toolbar.toml");
    ui.wait("+First");
    for i in 0..50 {
        fs::write(&file, format!("Print\nBurst {i}\n")).unwrap();
    }
    time("last_save_to_visible_patch_ms", || ui.wait("+Burst 49"));
    ui.click_icon("More");
    time("terminal_open_to_prompt_ms", || {
        ui.click("Terminal");
        ui.wait(">");
    });
    ui.frame(vec![Event::Text("git add -- toolbar.toml".into())]);
    time("terminal_enter_to_staged_ms", || {
        ui.key(Key::Enter, Modifiers::NONE);
        let start = Instant::now();
        while ui.app.tabs[0].changes.counts() != Some((1, 1)) {
            assert!(start.elapsed() < Duration::from_secs(25));
            ui.frame(vec![]);
            std::thread::sleep(Duration::from_millis(8));
        }
    });
    assert_eq!(run(&root, &["show", ":toolbar.toml"]), "Print\nBurst 49");
    assert_eq!(ui.app.tabs[0].repo.head, head);
    assert!(
        ui.ctx
            .memory(|m| m.has_focus(Id::new("terminal command").with(&root)))
    );
}

// Measure only the actual egui update. BranchUi::frame also collects every
// label for test assertions, which is deliberately outside this timer.
fn frames(ui: &mut BranchUi, key: &str) {
    let mut samples = Vec::new();
    for frame in 0..65 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, ui.size)),
            ..Default::default()
        };
        let start = Instant::now();
        let output = ui.ctx.run(input, |ctx| ui.app.update(ctx, 0.));
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        assert!(!output.shapes.is_empty() && ui.app.error.is_none());
        if frame >= 5 {
            samples.push(elapsed);
        }
    }
    samples.sort_by(f64::total_cmp);
    metric(
        &format!("{key}_median_ms"),
        (samples[29] + samples[30]) / 2.,
    );
    metric(&format!("{key}_p95_ms"), samples[56]);
    metric(&format!("{key}_max_ms"), samples[59]);
}

#[test]
fn reset_review_layout() {
    use std::{io::Write, process::Stdio};

    for n in [100, 2_000, 10_000, 25_000] {
        let mut ui = BranchUi::new();
        let root = ui.app.tabs[0].repo.root.clone();
        let target = ui.commit_id("Print");
        let tree = run(&root, &["write-tree"]);
        let blob = run(&root, &["rev-parse", ":toolbar.toml"]);
        // Commit identical blobs directly in the index so fixture setup
        // doesn't need to write thousands of temporary working files.
        let mut index = git(&root)
            .args(["update-index", "--index-info"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        {
            let mut input = std::io::BufWriter::new(index.stdin.take().unwrap());
            for i in 0..n {
                writeln!(input, "100644 {blob}\tpatch/path-{i:05}.txt").unwrap();
            }
            input.flush().unwrap();
        }
        assert!(index.wait().unwrap().success());
        run(&root, &["commit", "-qm", "Populate paths"]);
        let head = run(&root, &["rev-parse", "HEAD"]);
        run(&root, &["rm", "-rq", "--cached", "patch"]);
        assert_eq!(
            run(
                &root,
                &["diff", "--cached", "--name-only", "--diff-filter=D"]
            )
            .lines()
            .count(),
            n
        );
        ui.app.tabs[0] = Session::open(root.clone()).unwrap();
        let pos = ui.wait("Print");
        ui.context(pos);
        ui.click("Reset to commit…");
        ui.wait(&format!("Proposed   {target}"));
        frames(&mut ui, &format!("reset_soft_{n}"));
        ui.click("Mixed");
        ui.wait("Staged paths");
        ui.wait("Staged   patch/path-00000.txt");
        frames(&mut ui, &format!("reset_mixed_{n}"));
        ui.click("Cancel");
        assert!(ui.app.operation.is_none());
        assert_eq!(run(&root, &["rev-parse", "HEAD"]), head);
        assert_eq!(run(&root, &["write-tree"]), tree);
    }
}

#[test]
fn changes_layout() {
    for n in [100, 2_000, 10_000, 25_000] {
        let mut ui = BranchUi::new();
        let root = ui.app.tabs[0].repo.root.clone();
        let index = run(&root, &["write-tree"]);
        for i in 0..n {
            let folder = root.join(format!("dir{:03}", i / 100));
            if i % 100 == 0 {
                fs::create_dir(&folder).unwrap();
            }
            fs::write(folder.join(format!("path-{i:05}.txt")), "new\n").unwrap();
        }
        let status = time(&format!("status_untracked_{n}_ms"), || {
            ui.app.tabs[0].repo.working_changes().unwrap()
        });
        assert_eq!(status.files.len(), n);
        ui.app.tabs[0] = Session::open(root.clone()).unwrap();
        ui.click(&format!("{n} files · 0 staged"));
        ui.wait(&format!("Unstaged   {n}"));
        ui.wait("path-00000.txt");
        frames(&mut ui, &format!("changes_tree_{n}"));
        ui.click_icon("List");
        ui.wait("dir000/path-00000.txt");
        frames(&mut ui, &format!("changes_list_{n}"));
        ui.click_icon("Filter");
        ui.click("Filter paths");
        time(&format!("filter_to_one_{n}_ms"), || {
            ui.frame(vec![Event::Text("path-00042".into())]);
            ui.wait("dir000/path-00042.txt");
        });
        let filtered = format!("Unstaged   1 of {n} visible");
        // Earlier checkouts show the matching count alone.
        assert!(
            ui.labels
                .iter()
                .any(|(s, _)| s == &filtered || s == "Unstaged   1")
        );
        assert!(!ui.labels.iter().any(|(s, _)| s == "dir000/path-00000.txt"));
        frames(&mut ui, &format!("changes_filtered_{n}"));
        assert_eq!(run(&root, &["write-tree"]), index);
    }
}

#[test]
fn text_viewer() {
    for n in [256, 4096, 20_000] {
        let mut ui = BranchUi::new();
        let root = ui.app.tabs[0].repo.root.clone();
        let text: String = (0..n).map(|i| format!("record {i:05} value\n")).collect();
        let file = Path::new("toolbar.toml");
        fs::write(root.join(file), &text).unwrap();
        ui.app.tabs[0] = Session::open(root.clone()).unwrap();
        let repo = &ui.app.tabs[0].repo;
        let seen = repo.working_changes().unwrap();
        let patch = time(&format!("working_diff_{n}_ms"), || {
            repo.working_diff(&seen, file, Unstaged).unwrap()
        });
        assert!(
            patch
                .lines
                .iter()
                .any(|line| line.text == format!("+record {:05} value", n - 1))
        );
        ui.click("1 file · 0 staged");
        time(&format!("click_to_patch_{n}_ms"), || {
            ui.click("toolbar.toml");
            ui.wait("+record 00000 value");
        });
        ui.key(Key::Enter, Modifiers::NONE);
        assert!(ui.app.tabs[0].viewer.is_some());
        // Before the Diff default, the toggle offered "Diff" on opening.
        if ui.labels.iter().any(|(label, _)| label == "Diff") {
            ui.click("Diff");
        }
        ui.wait("Full file");
        ui.wait("+record 00000 value");
        frames(&mut ui, &format!("viewer_diff_{n}"));
        time(&format!("open_full_file_{n}_ms"), || {
            ui.click("Full file");
            ui.wait(&text);
        });
        frames(&mut ui, &format!("viewer_full_{n}"));
        assert!(run(&root, &["diff", "--cached", "--name-only"]).is_empty());
        assert_eq!(fs::read_to_string(root.join(file)).unwrap(), text);
    }
}

#[test]
fn compare_and_rebase() {
    let dir = init();
    let root = dir.path();
    fs::write(root.join("base"), "start\n").unwrap();
    commit(root, "Common base");
    let base = run(root, &["rev-parse", "HEAD"]);
    // Set up a linear source in a single import, outside the measurements.
    let mut import = git(root)
        .args(["fast-import", "--quiet", "--done"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = import.stdin.take().unwrap();
    for i in 0..96 {
        let subject = format!("Add file {i}");
        let data = format!("value-{i}\n");
        writeln!(input, "commit refs/heads/topic\ncommitter Test <test@example.org> {} +0000\ndata {}\n{subject}", 1_700_000_000 + i,subject.len()).unwrap();
        if i == 0 {
            writeln!(input, "from {base}").unwrap();
        }
        writeln!(
            input,
            "M 100644 inline file-{i}\ndata {}\n{data}\n",
            data.len()
        )
        .unwrap();
    }
    writeln!(input, "done").unwrap();
    drop(input);
    assert!(import.wait().unwrap().success());
    fs::write(root.join("only-main"), "target\n").unwrap();
    commit(root, "Target");
    let repo = Repository::open(root).unwrap();
    let (source, target) = (
        named(&repo, "refs/heads/topic"),
        named(&repo, "refs/heads/main"),
    );
    let review = time("compare_96_ms", || {
        repo.review(&source, &target, false, 100).unwrap()
    });
    assert_eq!((review.incoming.count, review.current.count), (96, 1));
    let preview = time("merge_forecast_96_ms", || {
        repo.review(&source, &target, true, 100).unwrap()
    });
    assert!(matches!(preview.plan.unwrap().forecast, Forecast::Clean));
    let diff = Diff::between(target.id(), source.id());
    assert_eq!(
        time("tip_diff_97_ms", || diff.changes(&repo).unwrap()).len(),
        97
    );
    assert_eq!(
        time("line_counts_97_ms", || diff.line_counts(&repo).unwrap()).len(),
        97
    );
    let ids = run(root, &["rev-list", "--reverse", "main..topic"])
        .lines()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 96);
    // Control for reading subjects and parent IDs in supplied order. This
    // measures just the read. It does not replace the safety checks in review.
    let mut batch = vec!["log", "--no-walk=unsorted", "--format=%H%x00%P%x00%s"];
    batch.extend(ids.iter().map(String::as_str));
    let metadata = time("control_metadata_96_ms", || run(root, &batch));
    assert_eq!(metadata.lines().count(), 96);
    for (i, line) in metadata.lines().enumerate() {
        let parent = if i == 0 { &base } else { &ids[i - 1] };
        assert_eq!(line, format!("{}\0{}\0Add file {i}", ids[i], parent));
    }
    for limit in [2, 16, 96] {
        use luxogit_core::tools::{Action, Sequence};
        let action = Action::Sequence(Sequence::CherryPick(ids[..limit].to_vec()));
        let plan = time(&format!("pick_review_{limit}_ms"), || {
            action.review(&repo).unwrap()
        });
        let rows: Vec<_> = plan.summary().lines().skip(1).collect();
        assert_eq!(rows.len(), limit);
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(*row, format!("{} Add file {i}", ids[i]));
        }
        assert_eq!(run(root, &["rev-parse", "HEAD"]), target.id());
    }
    run(root, &["switch", "-q", "topic"]);
    let repo = Repository::open(root).unwrap();
    let index = run(root, &["write-tree"]);
    let mut preview = luxogit_core::RebasePreview::default();
    let mut page = |limit| repo.rebase_page(&source, &target, limit, Some(&mut preview), || false);
    for limit in [32, 64, 96] {
        let plan = time(&format!("rebase_prefix_{limit}_ms"), || {
            page(limit).unwrap()
        });
        assert_eq!(plan.kind, RebaseKind::Replay);
        assert!(
            plan.blockers.is_empty() && plan.unavailable.is_none(),
            "{plan:?}"
        );
        assert_eq!((plan.total, plan.steps.len()), (96, limit));
        assert!(plan.steps.iter().map(|step| &step.id).eq(&ids[..limit]));
        assert!(plan.steps.iter().all(|s| s.status == StepStatus::Clean));
    }
    assert_eq!(run(root, &["rev-parse", "HEAD"]), source.id());
    assert_eq!(run(root, &["rev-parse", "main"]), target.id());
    assert_eq!(run(root, &["write-tree"]), index);
    assert!(run(root, &["status", "--porcelain"]).is_empty());
}

// The large G4 fixture is shared only by the read-only history probes.
#[test]
fn history_100k() {
    let dir = PathBuf::from(std::env::var_os("LUXOGIT_BENCH_HISTORY").unwrap());
    let root = dir.as_path();
    let repo = time("open_refs_ms", || Repository::open(root).unwrap());
    assert_eq!(repo.refs.len(), 2001);
    let head = repo.head.as_deref().unwrap();
    let branch = repo
        .refs
        .iter()
        .find(|r| r.name == "refs/heads/main")
        .unwrap();
    let first_page = time("first_page_256_ms", || {
        let mut history = repo.history().unwrap();
        let page = history.next_page(256).unwrap();
        (history, page)
    });
    assert_eq!(first_page.1[0].id, head);
    assert_eq!(first_page.1.len(), 256);
    drop(first_page);
    let candidates = time("cleanup_1001_branches_ms", || {
        repo.cleanup_candidates(branch).unwrap()
    });
    assert_eq!(candidates.len(), 1001);
    assert_eq!(
        candidates.iter().filter(|c| c.blocked.is_none()).count(),
        1000
    );
    for (name, query, expected) in [("root", "change 000001", 1), ("broad", "Revise", 95_000)] {
        let mut matches = 0;
        let mut first = None;
        let start = Instant::now();
        repo.search_history(None, query, |page| {
            if !page.is_empty() && first.is_none() {
                first = Some(start.elapsed());
            }
            matches += page.len();
            true
        })
        .unwrap();
        metric(
            &format!("search_{name}_all_ms"),
            start.elapsed().as_secs_f64() * 1000.,
        );
        metric(
            &format!("search_{name}_first_ms"),
            first.unwrap().as_secs_f64() * 1000.,
        );
        assert_eq!(matches, expected);
    }
    let file = Path::new("config/toolbar.toml");
    let filter = luxogit_core::explore::Filters {
        path: Some(file.into()),
        patch: "revision = 99999".into(),
        ..Default::default()
    };
    let mut ids = Vec::new();
    time("patch_and_path_search_ms", || {
        repo.search_filtered(None, "", &filter, |page| {
            ids.extend(page.into_iter().map(|c| c.id));
            true
        })
        .unwrap();
    });
    let expected = run(root, &["rev-parse", "HEAD^1"]);
    assert!(ids.contains(&expected));
    let files = time("tree_ms", || repo.tracked_files(head).unwrap());
    // The merge follows the first parent’s tree. The side path is not in HEAD.
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, file);
    let revisions = time("file_history_ms", || repo.file_history(head, file).unwrap());
    // Git log --follow excludes the 5,000 merges and 10,000 side commits.
    assert_eq!(revisions.len(), 85_000);
    assert_eq!(revisions[0].id, run(root, &["rev-parse", "HEAD^1"]));
    let (text, blame) = time("blame_ms", || repo.file_blame(head, file).unwrap());
    assert_eq!(text, "revision = 100000\n");
    assert_eq!(blame[0].id, head);
    // The client uses --no-local. The source fixture remains read-only.
    let peer = tempfile::tempdir().unwrap();
    let clone = time("clone_100k_ms", || {
        clone_repository(
            root.to_str().unwrap(),
            peer.path(),
            "copy",
            None,
            &Progress::default(),
        )
        .unwrap()
    });
    let copy = Repository::open(&clone).unwrap();
    assert_eq!(copy.head.as_deref(), Some(head));
    assert_eq!(run(&clone, &["rev-list", "--all", "--count"]), "100000");
    let routes = Routes::read(&copy).unwrap();
    time("fetch_100k_up_to_date_ms", || {
        routes.fetch(&copy, "origin").unwrap()
    });
    assert_eq!(run(&clone, &["rev-parse", "HEAD"]), head);
    assert!(run(&clone, &["status", "--porcelain"]).is_empty());
    assert_eq!(run(root, &["rev-parse", "HEAD"]), head);
}

#[test]
fn branches_and_worktrees() {
    use luxogit_core::tools::{Action, initialize, worktrees};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = time("initialize_ms", || initialize(root, "main").unwrap());
    assert!(repo.head.is_none());
    fs::write(root.join("base"), "start\n").unwrap();
    let first = commit(root, "Base");
    let repo = Repository::open(root).unwrap();
    time("create_branch_ms", || {
        repo.create_branch("topic", &Revision::Commit(first.clone()))
            .unwrap()
    });
    let local =
        |r: &Repository, name: &str| r.refs.iter().find(|f| f.short() == name).unwrap().clone();
    let repo = Repository::open(root).unwrap();
    time("checkout_ms", || {
        repo.checkout_local(&local(&repo, "topic")).unwrap()
    });
    assert_eq!(run(root, &["branch", "--show-current"]), "topic");
    let repo = Repository::open(root).unwrap();
    time("rename_ms", || {
        repo.rename_branch(&local(&repo, "topic"), "moved").unwrap()
    });
    assert_eq!(run(root, &["branch", "--show-current"]), "moved");
    let repo = Repository::open(root).unwrap();
    let peer = tempfile::tempdir().unwrap();
    let linked = peer.path().join("linked");
    let add = Action::AddWorktree {
        path: linked.clone(),
        branch: "main".into(),
    };
    let plan = time("worktree_review_ms", || add.review(&repo).unwrap());
    time("worktree_add_ms", || plan.apply(&repo).unwrap());
    assert_eq!(run(&linked, &["rev-parse", "HEAD"]), first);
    assert_eq!(
        time("list_worktrees_ms", || worktrees(&repo).unwrap())
            .matches("worktree ")
            .count(),
        2
    );
    let main = local(&repo, "main");
    let target = local(&repo, "moved");
    assert!(
        repo.review_deletion(&main, &target)
            .unwrap()
            .occupied
            .is_some()
    );
    let remove = Action::RemoveWorktree(linked.clone())
        .review(&repo)
        .unwrap();
    time("worktree_remove_ms", || remove.apply(&repo).unwrap());
    assert!(!linked.exists());
    let review = time("delete_review_ms", || {
        repo.review_deletion(&main, &target).unwrap()
    });
    assert!(review.occupied.is_none() && review.outside.count == 0);
    time("delete_merged_ms", || {
        repo.delete_branch(&main, &target).unwrap()
    });
    assert_eq!(run(root, &["branch", "--format=%(refname:short)"]), "moved");
    assert_eq!(run(root, &["rev-parse", "HEAD"]), first);
    assert!(run(root, &["status", "--porcelain"]).is_empty());
}

#[test]
fn partial_commit_and_undo() {
    use luxogit_core::TipEdit;
    let dir = init();
    let root = dir.path();
    let path = Path::new("notes.txt");
    fs::write(root.join(path), "first\n").unwrap();
    let first = commit(root, "Base");
    fs::write(root.join(path), "first\nsecond\nthird\n").unwrap();
    let repo = Repository::open(root).unwrap();
    let changes = repo.working_changes().unwrap();
    let patch = repo.working_diff(&changes, path, Unstaged).unwrap();
    let pick = patch
        .lines
        .iter()
        .find(|s| s.text == "+second")
        .unwrap()
        .selection
        .unwrap();
    time("stage_one_line_ms", || {
        repo.stage_selection(&patch, pick).unwrap()
    });
    assert_eq!(run(root, &["show", ":notes.txt"]), "first\nsecond");
    let staged = repo.working_changes().unwrap();
    time("partial_commit_ms", || {
        repo.commit_staged(&staged, "Add second", "").unwrap()
    });
    assert_eq!(run(root, &["show", "HEAD:notes.txt"]), "first\nsecond");
    let repo = Repository::open(root).unwrap();
    let review = time("amend_review_ms", || {
        repo.review_tip(TipEdit::Amend).unwrap()
    });
    let plan = time("amend_plan_ms", || {
        repo.plan_amendment(&review, "Corrected", false).unwrap()
    });
    time("amend_ms", || repo.amend_tip(&review, &plan).unwrap());
    assert_eq!(run(root, &["rev-parse", "HEAD"]), plan.id());
    assert_eq!(run(root, &["rev-parse", "HEAD^"]), first);
    let repo = Repository::open(root).unwrap();
    assert_eq!(
        fs::read(root.join(path)).unwrap(),
        b"first\nsecond\nthird\n"
    );
    // Only the test's own unstaged third line should prevent Undo.
    assert!(repo.review_tip(TipEdit::Undo).unwrap().blocked.is_some());
    run(root, &["restore", "--worktree", "--", "notes.txt"]);
    let undo = time("undo_review_ms", || repo.review_tip(TipEdit::Undo).unwrap());
    time("undo_ms", || repo.reset_tip(&undo).unwrap());
    assert_eq!(run(root, &["rev-parse", "HEAD"]), first);
    assert_eq!(run(root, &["show", ":notes.txt"]), "first\nsecond");
    assert_eq!(fs::read(root.join(path)).unwrap(), b"first\nsecond\n");
}
