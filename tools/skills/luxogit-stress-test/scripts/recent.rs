//! Probes for the newer Changes, stash, viewer and conflict workflows.
use super::*;
use luxogit_core::stash::Action;

#[test]
fn selection_and_stash() {
    for n in [1, 16, 128] {
        let (dir, repo, files) = batch(n);
        let root = dir.path();
        let before = repo.working_changes().unwrap();
        time(&format!("stage_selected_{n}_ms"), || {
            repo.stage_files(&before, Unstaged, &files).unwrap()
        });
        check_keep(root);
        let staged = repo.working_changes().unwrap();
        assert_eq!(
            staged.files.iter().filter(|f| f.staged.is_some()).count(),
            n + 1
        );
        assert!(run(root, &["diff", "--name-only", "--", "batch"]).is_empty());
        time(&format!("unstage_selected_{n}_ms"), || {
            repo.stage_files(&staged, Staged, &files).unwrap()
        });
        assert_eq!(repo.working_changes().unwrap(), before);
        check_keep(root);
        let save = time(&format!("stash_review_{n}_ms"), || {
            repo.stash_review().unwrap()
        });
        time(&format!("stash_selected_{n}_ms"), || {
            save.save_selected(&repo, "Selected only", &files).unwrap()
        });
        assert!(run(root, &["status", "--porcelain", "--", "batch"]).is_empty());
        check_keep(root);
        let picker = time(&format!("stash_picker_{n}_ms"), || {
            repo.stash_picker().unwrap()
        });
        assert_eq!(picker.entries.len(), 1);
        let saved = &picker.entries[0];
        let listed = time(&format!("stash_list_files_{n}_ms"), || {
            saved.files(&repo).unwrap()
        });
        let mut expected = files.clone();
        expected.sort();
        assert_eq!(listed, expected);
        let patch = time(&format!("stash_preview_one_of_{n}_ms"), || {
            saved.preview(&repo, &files[0]).unwrap()
        });
        assert!(patch.iter().any(|p| {
            p.text
                .as_ref()
                .is_ok_and(|text| text.contains("+after batch"))
        }));
        // Pop requires a clean checkout. After verifying the unrelated changes,
        // restore only our synthetic control file to its fixture baseline.
        run(
            root,
            &[
                "restore",
                "--source=HEAD",
                "--staged",
                "--worktree",
                "--",
                "keep.txt",
            ],
        );
        let restore = repo.stash_review().unwrap();
        assert!(restore.changes.files.is_empty());
        time(&format!("stash_pop_{n}_ms"), || {
            restore.restore(&repo, 0, Action::Pop).unwrap()
        });
        assert_eq!(fs::read(root.join("keep.txt")).unwrap(), b"base\n");
        assert!(repo.stashes().unwrap().is_empty());
        for path in &files {
            assert_eq!(fs::read(root.join(path)).unwrap(), b"after batch\n");
        }
    }
}

#[test]
fn restore_and_commit() {
    let (dir, repo, _) = batch(16);
    let root = dir.path();
    let head = repo.head.as_deref().unwrap();
    let path = Path::new("keep.txt");
    let staged = run(root, &["write-tree"]);
    let review = time("restore_preview_ms", || {
        repo.preview_file_restore(head, path).unwrap()
    });
    time("restore_apply_ms", || review.apply(&repo).unwrap());
    assert_eq!(run(root, &["write-tree"]), staged);
    assert_eq!(fs::read(root.join(path)).unwrap(), b"base\n");
    let changes = repo.working_changes().unwrap();
    let next = time("commit_index_ms", || {
        repo.commit_staged(&changes, "Reviewed index", "").unwrap()
    });
    assert_eq!(run(root, &["rev-parse", "HEAD"]), next);
    assert_eq!(run(root, &["rev-parse", "HEAD^"]), head);
    assert_eq!(run(root, &["rev-parse", "HEAD^{tree}"]), staged);
    assert_eq!(run(root, &["diff", "--name-only"]).lines().count(), 17);
}

#[test]
fn find_in_file() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let path = root.join("toolbar.toml");
    let text = "Café and value\n".repeat(20_000);
    fs::write(&path, &text).unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("1 file · 0 staged");
    ui.click("toolbar.toml");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.click("Full file");
    ui.wait(&text);
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in file");
    time("find_20000_matches_ms", || {
        ui.frame(vec![Event::Text("Café".into())]);
        ui.wait("1 / 20000");
    });
    time("next_match_ms", || {
        ui.key(Key::Enter, Modifiers::NONE);
        ui.wait("2 / 20000");
    });
    frames(&mut ui, "find_with_20000_matches");
    assert_eq!(fs::read_to_string(path).unwrap(), text);
    assert!(run(&root, &["diff", "--cached", "--name-only"]).is_empty());
}

fn picture(width: u32, color: [u8; 3]) -> Vec<u8> {
    use ::image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    let mut data = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::from_pixel(width, 2048, Rgb(color)))
        .write_to(&mut data, ImageFormat::Png)
        .unwrap();
    data.into_inner()
}

#[test]
fn image_comparison() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let file = root.join("image.png");
    fs::write(&file, picture(2046, [200, 10, 20])).unwrap();
    commit(&root, "Red");
    let green = picture(2047, [20, 200, 30]);
    fs::write(&file, &green).unwrap();
    run(&root, &["add", "image.png"]);
    let blue = picture(2048, [20, 30, 200]);
    fs::write(&file, &blue).unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("1 file · 1 staged");
    time("index_vs_disk_ms", || {
        ui.click("image.png");
        ui.wait("Working copy · 2048 × 2048");
    });
    ui.wait("Index · 2047 × 2048");
    frames(&mut ui, "image_comparison");
    time("head_vs_index_ms", || {
        ui.click("Show staged");
        ui.wait("HEAD · 2046 × 2048");
    });
    ui.wait("Index · 2047 × 2048");
    assert_eq!(fs::read(&file).unwrap(), blue);
    assert_eq!(
        git(&root)
            .args(["show", ":image.png"])
            .output()
            .unwrap()
            .stdout,
        green
    );
}

#[test]
fn merge_conflicts() {
    for n in [1, 8] {
        let dir = init();
        let root = dir.path();
        let files: Vec<_> = (0..n)
            .map(|i| PathBuf::from(format!("conflict-{i}.txt")))
            .collect();
        let write = |text| {
            for file in &files {
                fs::write(root.join(file), text).unwrap();
            }
            commit(root, text)
        };
        write("base\n");
        run(root, &["switch", "-qc", "topic"]);
        let incoming = write("incoming\n");
        run(root, &["switch", "-q", "main"]);
        let current = write("current\n");
        let repo = Repository::open(root).unwrap();
        let (source, target) = (
            named(&repo, "refs/heads/topic"),
            named(&repo, "refs/heads/main"),
        );
        let plan = time(&format!("conflict_forecast_{n}_ms"), || {
            repo.review(&source, &target, true, 100)
                .unwrap()
                .plan
                .unwrap()
        });
        assert!(matches!(plan.forecast, Forecast::Conflicts(paths) if paths.len() == n));
        time(&format!("merge_into_conflicts_{n}_ms"), || {
            repo.merge_step(&source, &target, MergeStep::Merge).unwrap()
        });
        let stages = run(root, &["ls-files", "-u"]);
        assert_eq!(stages.lines().count(), 3 * n);
        time(&format!("read_and_save_{n}_ms"), || {
            for file in &files {
                let edit = repo.resolution(file).unwrap();
                repo.save_resolution(&edit, "current\nincoming\n").unwrap();
            }
        });
        assert_eq!(run(root, &["ls-files", "-u"]), stages);
        let seen = repo.working_changes().unwrap();
        let status = time(&format!("check_resolutions_{n}_ms"), || {
            repo.reviewed_resolutions(&seen).unwrap()
        });
        assert_eq!(status.pending.len(), n);
        time(&format!("stage_resolved_{n}_ms"), || {
            repo.stage_group(&seen, Unstaged).unwrap()
        });
        assert!(run(root, &["ls-files", "-u"]).is_empty());
        let staged = repo.working_changes().unwrap();
        time(&format!("finish_merge_{n}_ms"), || {
            repo.commit_staged(&staged, "Resolve", "").unwrap()
        });
        assert_eq!(
            run(root, &["show", "-s", "--format=%P"]),
            format!("{current} {incoming}")
        );
        assert!(run(root, &["status", "--porcelain"]).is_empty());
        for file in files {
            assert_eq!(fs::read(root.join(file)).unwrap(), b"current\nincoming\n");
        }
    }
}

#[test]
fn remote_picker_and_search_resume() {
    // Pack each known remote branch at a different commit on a disposable topic.
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    run(&root, &["remote", "add", "origin", "."]);
    let head = run(&root, &["rev-parse", "HEAD"]);
    let mut import = git(&root)
        .args(["fast-import", "--quiet", "--done"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = import.stdin.take().unwrap();
    for i in 1..=2048 {
        let subject = format!("Catalog batch {i:04}");
        let data = format!("catalog value {i:04}\n");
        writeln!(input,"commit refs/heads/catalog\nmark :{i}\ncommitter Test <test@example.org> {} +0000\ndata {}\n{subject}",1_700_000_000+i,subject.len()).unwrap();
        if i == 1 {
            writeln!(input, "from {head}").unwrap();
        }
        writeln!(
            input,
            "M 100644 inline catalog.txt\ndata {}\n{data}\n",
            data.len()
        )
        .unwrap();
        writeln!(input, "reset refs/remotes/origin/qa-{i:04}\nfrom :{i}\n").unwrap();
    }
    writeln!(input, "done").unwrap();
    drop(input);
    assert!(import.wait().unwrap().success());
    run(&root, &["pack-refs", "--all"]);
    let refs = run(&root, &["show-ref"]);
    let index = run(&root, &["write-tree"]);
    let expected = run(&root, &["rev-parse", "catalog~20"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    assert_eq!(ui.app.tabs[0].repo.refs.len(), 2051);
    time("picker_open_2048_ms", || {
        ui.click_icon("Branches");
        ui.wait("Filter branches…");
    });
    frames(&mut ui, "picker_2048");
    time("picker_find_remote_2048_ms", || {
        ui.frame(vec![Event::Text("qa-2047".into())]);
        ui.wait("origin/qa-2047");
    });
    ui.key(Key::Escape, Modifiers::NONE);
    let find = |ui: &mut BranchUi| {
        ui.app.tabs[0].workspace.focus_graph = true;
        ui.frame(vec![]);
        ui.key(Key::F, Modifiers::COMMAND);
        ui.wait("Find in history");
    };
    find(&mut ui);
    time("find_history_2048_ms", || {
        ui.frame(vec![Event::Text("Catalog batch".into())]);
        ui.wait("2048 matches");
    });
    frames(&mut ui, "find_history_2048");
    for _ in 0..20 {
        ui.key(Key::ArrowDown, Modifiers::NONE);
    }
    time("open_history_match_ms", || {
        ui.key(Key::Enter, Modifiers::NONE);
        ui.wait("+catalog value 2028");
    });
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, expected);
    time("resume_history_2048_ms", || {
        find(&mut ui);
        ui.wait("2048 matches");
        ui.wait(&expected[..8]);
    });
    assert_eq!(run(&root, &["show-ref"]), refs);
    assert_eq!(run(&root, &["write-tree"]), index);
    assert_eq!(run(&root, &["rev-parse", "HEAD"]), head);
    assert!(run(&root, &["status", "--porcelain"]).is_empty());
}

#[test]
fn competing_rename_and_image() {
    use luxogit_core::ConflictChoice::{Current, Incoming};
    let dir = init();
    let root = dir.path();
    let image = Path::new("cover.png");
    let guide = Path::new("guide.txt");
    let shared = "one\ntwo\nthree\nfour\nfive\nsix\nseven\n";
    fs::write(root.join("notes.txt"), shared).unwrap();
    fs::write(root.join(image), picture(2046, [200, 10, 20])).unwrap();
    commit(root, "Base");
    let ours = picture(2047, [20, 200, 30]);
    let theirs = picture(2048, [20, 30, 200]);
    run(root, &["switch", "-qc", "topic"]);
    run(root, &["mv", "notes.txt", "manual.txt"]);
    let wanted = format!("{shared}topic\n");
    fs::write(root.join("manual.txt"), &wanted).unwrap();
    fs::write(root.join(image), &theirs).unwrap();
    let incoming = commit(root, "Manual");
    run(root, &["switch", "-q", "main"]);
    run(root, &["mv", "notes.txt", "guide.txt"]);
    fs::write(root.join(guide), format!("{shared}main\n")).unwrap();
    fs::write(root.join(image), &ours).unwrap();
    let current = commit(root, "Guide");
    let status = git(root)
        .args(["merge", "--no-edit", "topic"])
        .output()
        .unwrap()
        .status;
    assert_eq!(status.code(), Some(1));
    let repo = Repository::open(root).unwrap();
    let stages = run(root, &["ls-files", "-u"]);
    assert_eq!(stages.lines().count(), 6);
    let review = time("rename_review_ms", || repo.rename_conflict(guide).unwrap());
    assert_eq!(review.original(), Path::new("notes.txt"));
    assert_eq!(review.destination(Incoming), Path::new("manual.txt"));
    time("rename_save_ms", || {
        repo.save_rename_conflict(&review, Current, Incoming)
            .unwrap()
    });
    assert_eq!(fs::read_to_string(root.join(guide)).unwrap(), wanted);
    assert!(!root.join("manual.txt").exists() && !root.join("notes.txt").exists());
    assert_eq!(run(root, &["ls-files", "-u"]), stages);
    let seen = repo.working_changes().unwrap();
    time("rename_stage_ms", || {
        repo.stage_file(&seen, guide, Unstaged).unwrap()
    });
    let remaining = run(root, &["ls-files", "-u"]);
    assert_eq!(remaining.lines().count(), 3);
    assert!(remaining.lines().all(|l| l.ends_with("cover.png")));
    let preview = time("image_conflict_review_ms", || {
        repo.file_conflict(image).unwrap()
    });
    let (a, b) = time("image_conflict_read_both_ms", || {
        (
            preview.preview_bytes(Current).unwrap(),
            preview.preview_bytes(Incoming).unwrap(),
        )
    });
    assert_eq!(a, ours);
    assert_eq!(b, theirs);
    time("image_conflict_save_ms", || {
        repo.save_file_conflict(&preview, Incoming).unwrap()
    });
    assert_eq!(fs::read(root.join(image)).unwrap(), theirs);
    assert_eq!(run(root, &["ls-files", "-u"]), remaining);
    let seen = repo.working_changes().unwrap();
    time("image_conflict_stage_ms", || {
        repo.stage_file(&seen, image, Unstaged).unwrap()
    });
    assert!(run(root, &["ls-files", "-u"]).is_empty());
    assert_eq!(
        run(root, &["rev-parse", ":cover.png"]),
        run(root, &["rev-parse", "topic:cover.png"])
    );
    assert_eq!(
        run(root, &["rev-parse", ":guide.txt"]),
        run(root, &["rev-parse", "topic:manual.txt"])
    );
    assert_eq!(run(root, &["rev-parse", "HEAD"]), current);
    assert_eq!(run(root, &["rev-parse", "MERGE_HEAD"]), incoming);
    repo.commit_staged(&repo.working_changes().unwrap(), "Merge topic", "")
        .unwrap();
    assert_eq!(
        run(root, &["show", "-s", "--format=%P"]),
        format!("{current} {incoming}")
    );
    assert_eq!(run(root, &["ls-files"]), "cover.png\nguide.txt");
    assert_eq!(fs::read_to_string(root.join(guide)).unwrap(), wanted);
    assert_eq!(fs::read(root.join(image)).unwrap(), theirs);
    assert!(run(root, &["status", "--porcelain"]).is_empty());
}

// The test provider returns two pages and a small diff. Never use a real account.
#[test]
fn simulated_request_browser() {
    use super::integrations::press;
    let mut ui = BranchUi::new();
    ui.size = vec2(1280., 1120.);
    let root = ui.app.tabs[0].repo.root.clone();
    let endpoint = "https://git.example/studio/Folio.git";
    run(&root, &["remote", "add", "origin", endpoint]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    let accounts = &mut ui.app.settings.view.accounts;
    *accounts = serde_json::from_value(serde_json::json!({
        "hosts": {"https://git.example": ["sam","alex"]},
        "connected": {"https://git.example@sam": 7, "https://git.example@alex": 8},
        "checkouts": {}, "projects": {}
    }))
    .unwrap();
    accounts.assign(&root, endpoint, "sam");
    ui.click_icon("More");
    press(&mut ui, "Repository tools…");
    press(&mut ui, "Integrations");
    press(&mut ui, "Pull / merge requests");
    press(&mut ui, "Inspect and review");
    let label = "#21   Change 21\ndev   ·   work → main";
    ui.wait("Browse open requests");
    time("mock_open_requests_ms", || {
        press(&mut ui, "Browse open requests");
        ui.wait("Page 1");
    });
    time("mock_next_page_ms", || {
        press(&mut ui, "Next");
        ui.wait(label);
    });
    time("mock_open_diff_ms", || {
        press(&mut ui, label);
        ui.wait("+diff for sam #21");
    });
    ui.app
        .settings
        .view
        .accounts
        .assign(&root, endpoint, "alex");
    ui.wait("alex");
    assert!(!ui.labels.iter().any(|(s, _)| s == "+diff for sam #21"));
    assert!(ui.app.operation.is_none());
}
