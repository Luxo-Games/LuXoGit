mod support;

use luxogit_core::{ChangeSide::Unstaged, RebaseAction::*, ReplayState, Repository, Revision};
use std::{fs, path::Path, process::Command};
use support::install_hook;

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
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-b", "main"]);
    for (name, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.org"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
    ] {
        git(root, &["config", name, value]);
    }
    fs::write(root.join("toolbar"), "Open\nSave\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Base"]);
    git(root, &["switch", "-c", "feature/share"]);
    fs::write(root.join("share.rs"), "Share\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Add target"]);
    fs::write(root.join("export.rs"), "Export\n").unwrap();
    if conflict {
        fs::write(root.join("toolbar"), "Open\nSave\nShare\n").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Share"]);
    git(root, &["switch", "main"]);
    fs::write(root.join("toolbar"), "Open\nSave\nPrint\n").unwrap();
    git(root, &["commit", "-am", "Print"]);
    let repo = Repository::open(root).unwrap();
    let get = |name| {
        Revision::Named(
            repo.refs
                .iter()
                .find(|r| r.short() == name)
                .unwrap()
                .clone(),
        )
    };
    let (a, b) = (get("feature/share"), get("main"));
    (dir, repo, a, b)
}

fn track_main(p: &Path) -> (Repository, Revision, Revision) {
    git(p, &["remote", "add", "origin", "."]);
    git(p, &["update-ref", "refs/remotes/origin/trunk", "main"]);
    git(p, &["switch", "feature/share"]);
    git(p, &["branch", "--set-upstream-to=origin/trunk"]);
    let repo = Repository::open(p).unwrap();
    let get = |name| Revision::Named(repo.refs.iter().find(|r| r.name == name).unwrap().clone());
    let pair = (
        get("refs/heads/feature/share"),
        get("refs/remotes/origin/trunk"),
    );
    (repo, pair.0, pair.1)
}

#[test]
fn pull_rebase_rejects_retargeting_and_never_rewrites_the_upstream() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    let (repo, local, upstream) = track_main(p);
    assert!(!upstream.can_rebase_onto(&local));
    assert!(repo.start_rebase(&upstream, &local, Start).is_err());
    let plan = repo.rebase_preview(&local, &upstream, 10).unwrap();
    assert_eq!(plan.total, 2);
    git(p, &["branch", "--unset-upstream"]);
    assert!(repo.start_rebase(&local, &upstream, Start).is_err());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), local.id());
    git(p, &["branch", "--set-upstream-to=origin/trunk"]);
    git(p, &["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    assert!(repo.start_rebase(&local, &upstream, Start).is_err());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), local.id());
    git(
        p,
        &["update-ref", "refs/remotes/origin/trunk", upstream.id()],
    );
    repo.start_rebase(&local, &upstream, Start).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD~2"]), upstream.id());
    assert_eq!(
        git(p, &["rev-parse", "refs/remotes/origin/trunk"]),
        upstream.id()
    );
    assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
}

fn paused_pull_rebase() -> (tempfile::TempDir, Repository, ReplayState) {
    let (dir, _, _, _) = fixture(true);
    let p = dir.path();
    let (repo, local, upstream) = track_main(p);
    repo.start_rebase(&local, &upstream, Start).unwrap();
    let paused = Repository::open(p).unwrap();
    let state = paused.replay_state().unwrap().unwrap();
    assert_eq!(state.onto, upstream.id());
    assert_eq!(state.original, local.id());
    (dir, paused, state)
}

fn assert_paused(repo: &Repository, state: &ReplayState) {
    assert_eq!(
        git(&repo.root, &["rev-parse", "feature/share"]),
        state.original
    );
    assert_eq!(repo.replay_state().unwrap().as_ref(), Some(state));
}

fn stage_resolution(p: &Path) {
    fs::write(p.join("toolbar"), "Open\nSave\nPrint\nShare\n").unwrap();
    git(p, &["add", "toolbar"]);
}

#[test]
fn stopped_pull_rebase_survives_reopen_and_allows_abort_after_upstream_moves() {
    let (dir, paused, state) = paused_pull_rebase();
    let p = dir.path();
    git(
        p,
        &["update-ref", "refs/remotes/origin/trunk", &state.original],
    );
    assert!(paused.resume_rebase(&state, Skip).is_err());
    assert_paused(&paused, &state);
    paused.resume_rebase(&state, Abort).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), state.original);
    assert_eq!(
        git(p, &["rev-parse", "refs/remotes/origin/trunk"]),
        state.original
    );
    assert!(git(p, &["status", "--porcelain"]).is_empty());
}

#[test]
fn hook_rebase_skip_preserves_edit_made_during_approval() {
    let (dir, paused, state) = paused_pull_rebase();
    let p = dir.path();
    install_hook(p, "post-rewrite", "exit 0");
    let file = p.join("share.rs");
    let (result, _) = luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "post-rewrite");
            fs::write(&file, "edited during approval\n")
        },
        || paused.resume_rebase(&state, Skip),
    );
    assert!(result.is_err());
    assert_paused(&paused, &state);
    assert_eq!(
        fs::read_to_string(p.join("share.rs")).unwrap(),
        "edited during approval\n"
    );
}

#[test]
fn hook_rebase_skip_rechecks_dirty_bytes_even_with_an_unchanged_timestamp() {
    let (dir, paused, state) = paused_pull_rebase();
    let p = dir.path();
    install_hook(p, "post-rewrite", "exit 0");
    let file = p.join("share.rs");
    fs::write(&file, "Before\n").unwrap();
    let stamp = fs::metadata(&file).unwrap().modified().unwrap();
    let (result, _) = luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "post-rewrite");
            fs::write(&file, "Latest\n")?;
            fs::File::options()
                .write(true)
                .open(&file)?
                .set_modified(stamp)
        },
        || paused.resume_rebase(&state, Skip),
    );
    assert!(result.is_err());
    assert_paused(&paused, &state);
    assert_eq!(fs::read_to_string(p.join("share.rs")).unwrap(), "Latest\n");
}

#[test]
fn hook_rebase_continue_preserves_file_staged_during_approval() {
    let (dir, paused, state) = paused_pull_rebase();
    let p = dir.path();
    stage_resolution(p);
    install_hook(p, "post-rewrite", "exit 0");
    let root = p.to_owned();
    let (result, _) = luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "post-rewrite");
            fs::write(root.join("late.txt"), "unrelated\n")?;
            git(&root, &["add", "late.txt"]);
            Ok(())
        },
        || paused.resume_rebase(&state, Continue),
    );
    assert!(result.is_err());
    assert_paused(&paused, &state);
    assert_eq!(git(p, &["show", ":late.txt"]), "unrelated");
    assert_eq!(git(p, &["show", ":toolbar"]), "Open\nSave\nPrint\nShare");
}

#[test]
fn hook_rebase_rechecks_upstream_before_skip_and_continue() {
    for action in [Skip, Continue] {
        let (dir, paused, state) = paused_pull_rebase();
        let p = dir.path();
        if action == Continue {
            stage_resolution(p);
        }
        install_hook(p, "post-rewrite", "exit 0");
        let root = p.to_owned();
        let moved = state.original.clone();
        let (result, _) = luxogit_core::with_hook_permissions(
            move |hook| {
                assert_eq!(hook.name, "post-rewrite");
                git(&root, &["update-ref", "refs/remotes/origin/trunk", &moved]);
                Ok(())
            },
            || paused.resume_rebase(&state, action),
        );
        assert!(result.is_err());
        assert_paused(&paused, &state);
        assert_eq!(
            git(p, &["rev-parse", "refs/remotes/origin/trunk"]),
            state.original
        );
        let (abort, _) =
            luxogit_core::with_hook_permissions(|_| Ok(()), || paused.resume_rebase(&state, Abort));
        abort.unwrap();
        assert_eq!(git(p, &["rev-parse", "HEAD"]), state.original);
    }
}

#[test]
fn intentional_empty_commit_survives_preview_conflict_and_reopen() {
    use luxogit_core::{RebasePreview, StepStatus};
    for action in [Continue, Abort] {
        let (dir, _, _, _) = fixture(false);
        let p = dir.path();
        git(p, &["commit", "--allow-empty", "-m", "Upstream marker"]);
        git(p, &["switch", "-c", "topic", "main~2"]);
        git(p, &["commit", "--allow-empty", "-m", "Topic marker"]);
        fs::write(p.join("toolbar"), "Open\nSave\nShare\n").unwrap();
        git(p, &["commit", "-am", "Topic change"]);
        git(p, &["commit", "--allow-empty", "-m", "Later marker"]);
        fs::write(p.join("tail"), "Later\n").unwrap();
        git(p, &["add", "tail"]);
        git(p, &["commit", "-m", "Next change"]);
        let repo = Repository::open(p).unwrap();
        let named = |name| {
            Revision::Named(
                repo.refs
                    .iter()
                    .find(|r| r.short() == name)
                    .unwrap()
                    .clone(),
            )
        };
        let (source, target) = (named("topic"), named("main"));
        let mut pages = RebasePreview::default();
        for limit in [1, 4] {
            let plan = repo
                .rebase_page(&source, &target, limit, Some(&mut pages), || false)
                .unwrap();
            assert_eq!(plan.steps[0].status, StepStatus::Clean);
            assert_eq!(plan.steps[0].subject, "Topic marker");
            if limit == 4 {
                assert!(matches!(plan.steps[1].status, StepStatus::Conflicts(_)));
                assert_eq!(plan.steps[2].status, StepStatus::Unchecked);
            }
        }
        repo.start_rebase(&source, &target, Start).unwrap();
        let repo = Repository::open(p).unwrap();
        let state = repo.replay_state().unwrap().unwrap();
        assert_eq!((state.current, state.total), (2, 4));
        assert_eq!(git(p, &["log", "-1", "--format=%s"]), "Topic marker");
        assert_eq!(
            git(p, &["rev-parse", "HEAD^{tree}"]),
            git(p, &["rev-parse", "main^{tree}"])
        );
        let todo = p.join(".git/rebase-merge/git-rebase-todo");
        let saved = fs::read(&todo).unwrap();
        fs::write(&todo, format!("pick {}\n", target.id())).unwrap();
        assert!(repo.replay_state().is_err());
        fs::write(todo, saved).unwrap();
        if action == Continue {
            let path = Path::new("toolbar");
            repo.save_resolution(&repo.resolution(path).unwrap(), "Open\nSave\nBoth\n")
                .unwrap();
            repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
                .unwrap();
        }
        repo.resume_rebase(&state, action).unwrap();
        assert_eq!(git(p, &["branch", "--show-current"]), "topic");
        assert!(git(p, &["status", "--porcelain"]).is_empty());
        if action == Continue {
            assert_eq!(
                git(p, &["log", "--format=%s", "main..topic"]),
                "Next change\nLater marker\nTopic change\nTopic marker"
            );
            assert_eq!(git(p, &["show", "HEAD:toolbar"]), "Open\nSave\nBoth");
        } else {
            assert_eq!(git(p, &["rev-parse", "HEAD"]), source.id());
        }
    }
}

#[test]
fn branch_switch_is_separate_and_clean_replay_changes_only_source() {
    let (dir, repo, source, target) = fixture(false);
    let p = dir.path();
    assert!(repo.start_rebase(&source, &target, Start).is_err());
    repo.start_rebase(&source, &target, Checkout).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), source.id());
    let repo = Repository::open(p).unwrap();
    repo.start_rebase(&source, &target, Start).unwrap();
    assert_eq!(git(p, &["rev-parse", "main"]), target.id());
    assert_eq!(git(p, &["rev-parse", "HEAD~2"]), target.id());
    assert_ne!(git(p, &["rev-parse", "HEAD"]), source.id());
    assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
}

#[test]
fn folio_pause_abort_skip_continue() {
    for action in [Abort, Skip, Continue] {
        let (dir, repo, source, target) = fixture(true);
        let p = dir.path();
        repo.start_rebase(&source, &target, Checkout).unwrap();
        let repo = Repository::open(p).unwrap();
        repo.start_rebase(&source, &target, Start).unwrap();
        let repo = Repository::open(p).unwrap();
        let state = repo.replay_state().unwrap().unwrap();
        assert_eq!((state.current, state.total), (2, 2));
        assert_eq!(state.patch, source.id());
        assert!(repo.resume_rebase(&state, Continue).is_err());
        if action == Continue {
            let path = Path::new("toolbar");
            let input = repo.resolution(path).unwrap();
            assert!(input.current.contains("Print"));
            assert!(input.incoming.contains("Share"));
            repo.save_resolution(&input, "Open\nSave\nPrint\nShare\n")
                .unwrap();
            repo.stage_file(&repo.working_changes().unwrap(), path, Unstaged)
                .unwrap();
        }
        repo.resume_rebase(&state, action).unwrap();
        assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
        assert_eq!(git(p, &["rev-parse", "main"]), target.id());
        assert!(git(p, &["status", "--porcelain"]).is_empty());
        match action {
            Abort => assert_eq!(git(p, &["rev-parse", "HEAD"]), source.id()),
            Skip => assert_eq!(git(p, &["rev-parse", "HEAD~1"]), target.id()),
            Continue => {
                assert_eq!(git(p, &["rev-parse", "HEAD~2"]), target.id());
                assert_eq!(
                    git(p, &["show", "HEAD:toolbar"]),
                    "Open\nSave\nPrint\nShare"
                );
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn replay_stops_for_an_empty_pick_after_a_squash_and_reopens_for_skip_or_abort() {
    for action in [Skip, Abort] {
        let (dir, _, _, _) = fixture(false);
        let p = dir.path();
        fs::write(p.join("share.rs"), "Share\n").unwrap();
        fs::write(p.join("other"), "Extra\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "Squashed upstream work"]);
        let (repo, source, target) = track_main(p);
        let first = git(p, &["rev-parse", "HEAD~1"]);
        repo.start_rebase(&source, &target, Start).unwrap();
        let reopened = Repository::open(p).unwrap();
        let state = reopened.replay_state().unwrap().unwrap();
        assert_eq!((state.current, state.total), (1, 2));
        assert!(state.empty_stop);
        assert_eq!(state.patch, first);
        let changes = reopened.working_changes().unwrap();
        assert_eq!(
            changes.resolution_source,
            Some(luxogit_core::ResolutionSource::Replay)
        );
        assert!(changes.files.is_empty());
        assert!(reopened.resume_rebase(&state, Continue).is_err());
        let pick = p.join(".git/CHERRY_PICK_HEAD");
        let saved = fs::read(&pick).unwrap();
        fs::write(&pick, format!("{}\n", source.id())).unwrap();
        assert!(reopened.resume_rebase(&state, action).is_err());
        fs::write(&pick, saved).unwrap();
        reopened.resume_rebase(&state, action).unwrap();
        assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
        assert!(git(p, &["status", "--porcelain"]).is_empty());
        assert_eq!(git(p, &["show", "HEAD:export.rs"]), "Export");
        assert!(!pick.exists());
        if action == Skip {
            assert_eq!(git(p, &["rev-parse", "HEAD~1"]), target.id());
            assert_eq!(git(p, &["show", "HEAD:other"]), "Extra");
        } else {
            assert_eq!(git(p, &["rev-parse", "HEAD"]), source.id());
            assert!(!p.join("other").exists());
        }
    }
}

#[test]
fn externally_edited_replay_stays_paused() {
    let (dir, repo, source, target) = fixture(true);
    let p = dir.path();
    repo.start_rebase(&source, &target, Checkout).unwrap();
    Repository::open(p)
        .unwrap()
        .start_rebase(&source, &target, Start)
        .unwrap();
    let repo = Repository::open(p).unwrap();
    let state = repo.replay_state().unwrap().unwrap();
    assert!(!state.empty_stop);
    let pick = p.join(".git/CHERRY_PICK_HEAD");
    fs::write(&pick, format!("{}\n", state.patch)).unwrap();
    assert!(repo.replay_state().is_err());
    fs::remove_file(pick).unwrap();
    fs::write(p.join(".git/rebase-merge/git-rebase-todo"), "break\n").unwrap();
    assert!(repo.resume_rebase(&state, Skip).is_err());
    assert!(p.join(".git/rebase-merge").exists());
    assert_eq!(git(p, &["rev-parse", "feature/share"]), source.id());
}

#[test]
fn first_stop_keeps_the_rest_of_the_reviewed_replay() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    fs::write(p.join("share.rs"), "Conflicting side\n").unwrap();
    git(p, &["add", "share.rs"]);
    git(p, &["commit", "-m", "Other action"]);
    git(p, &["switch", "feature/share"]);
    let repo = Repository::open(p).unwrap();
    let get = |name| {
        Revision::Named(
            repo.refs
                .iter()
                .find(|r| r.short() == name)
                .unwrap()
                .clone(),
        )
    };
    let source = get("feature/share");
    let target = get("main");
    repo.start_rebase(&source, &target, Start).unwrap();
    let repo = Repository::open(p).unwrap();
    let state = repo.replay_state().unwrap().unwrap();
    assert_eq!((state.current, state.total), (1, 2));
    repo.resume_rebase(&state, Skip).unwrap();
    assert_eq!(git(p, &["show", "HEAD:share.rs"]), "Conflicting side");
    assert_eq!(git(p, &["show", "HEAD:export.rs"]), "Export");
}

#[test]
fn resume_protects_ignored_files_added_after_a_rebase_pause() {
    for action in [Continue, Skip] {
        let (dir, _, _, _) = fixture(true);
        let p = dir.path();
        git(p, &["switch", "feature/share"]);
        fs::write(p.join(".git/info/exclude"), "output\nunrelated\n").unwrap();
        fs::write(p.join("output"), "committed\n").unwrap();
        git(p, &["add", "-f", "output"]);
        git(p, &["commit", "-m", "Temporary addition"]);
        git(p, &["mv", "output", "keep"]);
        git(p, &["commit", "-m", "Rename temporary file"]);
        let (repo, source, target) = track_main(p);
        repo.start_rebase(&source, &target, Start).unwrap();
        let paused = Repository::open(p).unwrap();
        let state = paused.replay_state().unwrap().unwrap();
        assert_eq!((state.current, state.total), (2, 4));
        if action == Continue {
            stage_resolution(p);
        }
        let stages = git(p, &["ls-files", "--stage"]);
        let file = fs::read(p.join("toolbar")).unwrap();
        let output = p.join("output");
        let bytes = b"generated\0locally\n";
        if action == Continue {
            fs::write(&output, bytes).unwrap();
        } else {
            install_hook(p, "post-rewrite", "exit 0");
        }
        let path = output.clone();
        let (result, _) = luxogit_core::with_hook_permissions(
            move |hook| {
                assert_eq!(hook.name, "post-rewrite");
                fs::write(&path, bytes)
            },
            || paused.resume_rebase(&state, action),
        );
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains("output") && error.contains("ignored"),
            "{error}"
        );
        assert_paused(&paused, &state);
        assert_eq!(git(p, &["ls-files", "--stage"]), stages);
        assert_eq!(fs::read(p.join("toolbar")).unwrap(), file);
        assert_eq!(fs::read(&output).unwrap(), bytes);
        fs::rename(output, p.join("unrelated")).unwrap();
        let (result, _) = luxogit_core::with_hook_permissions(
            |_| Ok(()),
            || paused.resume_rebase(&state, action),
        );
        result.unwrap();
        assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
        assert_eq!(git(p, &["show", "HEAD:keep"]), "committed");
        assert_eq!(fs::read(p.join("unrelated")).unwrap(), bytes);
        assert!(!p.join(".git/rebase-merge").exists());
    }
}

#[test]
fn temporary_addition_cannot_overwrite_ignored_content() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    git(p, &["switch", "feature/share"]);
    git(p, &["rm", "share.rs"]);
    git(p, &["commit", "-m", "Remove file"]);
    fs::write(p.join(".git/info/exclude"), "share.rs\n").unwrap();
    fs::write(p.join("share.rs"), "local\n").unwrap();
    let repo = Repository::open(p).unwrap();
    let get = |name| {
        Revision::Named(
            repo.refs
                .iter()
                .find(|r| r.short() == name)
                .unwrap()
                .clone(),
        )
    };
    let error = repo
        .start_rebase(&get("feature/share"), &get("main"), Start)
        .unwrap_err();
    assert!(error.to_string().contains("ignored"), "{error}");
    assert_eq!(fs::read_to_string(p.join("share.rs")).unwrap(), "local\n");
}

#[test]
fn hook_rebase_preserves_ignored_upstream_file_created_during_approval() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    let file = p.join("incoming.cfg");
    fs::write(&file, "upstream\n").unwrap();
    git(p, &["add", "incoming.cfg"]);
    git(p, &["commit", "-m", "Add upstream configuration"]);
    let (repo, local, upstream) = track_main(p);
    fs::write(p.join(".git/info/exclude"), "incoming.cfg\n").unwrap();
    install_hook(p, "pre-rebase", "exit 0");

    let (result, _) = luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "pre-rebase");
            fs::write(&file, "local only\n")
        },
        || repo.start_rebase(&local, &upstream, Start),
    );
    let error = result.unwrap_err();
    assert!(error.to_string().contains("ignored"), "{error}");
    assert_eq!(git(p, &["rev-parse", "HEAD"]), local.id());
    assert_eq!(git(p, &["branch", "--show-current"]), "feature/share");
    assert_eq!(
        fs::read_to_string(p.join("incoming.cfg")).unwrap(),
        "local only\n"
    );
}

#[test]
fn hook_rebase_veto_and_rewrite_mapping() {
    let (dir, _, _, _) = fixture(false);
    let p = dir.path();
    let (repo, local, upstream) = track_main(p);
    install_hook(p, "pre-rebase", "exit 1");
    install_hook(
        p,
        "post-rewrite",
        "echo \"$1\" > .git/rewrites\ncat >> .git/rewrites",
    );
    let apply = || repo.start_rebase(&local, &upstream, Start);
    let (result, warnings) = luxogit_core::with_hook_permissions(|_| Ok(()), apply);
    assert!(result.is_err());
    assert!(warnings.iter().any(|w| w.contains("pre-rebase")));
    assert_eq!(git(p, &["rev-parse", "HEAD"]), local.id());
    assert!(!p.join(".git/rewrites").exists());
    install_hook(p, "pre-rebase", "exit 0");
    let (result, warnings) = luxogit_core::with_hook_permissions(|_| Ok(()), apply);
    result.unwrap();
    assert!(warnings.is_empty());
    let mappings = fs::read_to_string(p.join(".git/rewrites")).unwrap();
    assert!(mappings.starts_with("rebase\n"));
    assert!(mappings.contains(local.id()));
    assert!(mappings.contains(&git(p, &["rev-parse", "HEAD"])));
}
