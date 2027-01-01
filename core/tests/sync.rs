use luxogit_core::{MergeStep, Repository, Revision, sync::Routes};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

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
            "user.name=Folio",
            "-c",
            "user.email=folio@example.org",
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

fn commit(dir: &Path, path: &str) -> String {
    fs::write(dir.join(path), path).unwrap();
    git(dir, &["add", "--", path]);
    git(dir, &["commit", "-m", path]);
    git(dir, &["rev-parse", "HEAD"])
}

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let fixture = tempfile::Builder::new()
        .prefix("Folio sync ")
        .tempdir()
        .unwrap();
    let local = fixture.path().join("checkout");
    let remote = fixture.path().join("bare");
    git(fixture.path(), &["init", "--bare", "-b", "trunk", "bare"]);
    git(fixture.path(), &["init", "-b", "main", "checkout"]);
    git(
        &local,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    commit(&local, "base");
    (fixture, local, remote)
}

fn publish(local: &Path) -> String {
    let repo = Repository::open(local).unwrap();
    let routes = Routes::read(&repo).unwrap();
    let route = routes.destination(&repo, "origin", "trunk", None).unwrap();
    route.push(&repo).unwrap()
}

#[test]
fn fetch_keeps_independent_single_branch_mappings_scoped_and_pinned() {
    use luxogit_core::tools::Action;
    let (fixture, source, _) = setup();
    let (_other, upstream, _) = setup();
    git(&upstream, &["branch", "extra"]);
    let upstream_tip = commit(&upstream, "upstream-only");
    git(fixture.path(), &["clone", source.to_str().unwrap(), "fork"]);
    let local = fixture.path().join("fork");
    let head = git(&local, &["rev-parse", "HEAD"]);
    let next = commit(&source, "next");
    git(
        &local,
        &[
            "remote",
            "add",
            "-t",
            "main",
            "upstream",
            upstream.to_str().unwrap(),
        ],
    );
    let repo = Repository::open(&local).unwrap();
    let routes = Routes::read(&repo).unwrap();
    assert_eq!(routes.remotes.len(), 2);
    assert_eq!(routes.upstream, Some(("origin".into(), "main".into())));
    assert_eq!(routes.preferred.as_deref(), Some("origin"));
    assert_eq!(
        routes.remote("upstream").unwrap().fetch_branch(),
        Some("main")
    );
    let key = "remote.upstream.fetch";
    let mapping = "+refs/heads/main:refs/remotes/upstream/main";
    Action::RenameRemote("origin".into(), "fork".into())
        .review(&repo)
        .unwrap();
    routes.fetch(&repo, "origin").unwrap();
    assert_eq!(git(&local, &["rev-parse", "origin/main"]), next);
    assert_eq!(git(&local, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&local, &["config", key]), mapping);
    assert_eq!(git(&local, &["for-each-ref", "refs/remotes/upstream"]), "");
    routes.fetch(&repo, "upstream").unwrap();
    assert_eq!(
        git(
            &local,
            &[
                "for-each-ref",
                "--format=%(objectname)",
                "refs/remotes/upstream"
            ]
        ),
        upstream_tip
    );
    assert!(
        routes
            .fetch_as(&repo, "upstream", None, Some("refs/remotes/upstream/extra"))
            .is_err()
    );
    assert!(
        routes
            .destination(&repo, "upstream", "extra", None)
            .is_err()
    );

    commit(&source, "late");
    git(
        &local,
        &[
            "config",
            key,
            "+refs/heads/extra:refs/remotes/upstream/extra",
        ],
    );
    assert!(routes.fetch(&repo, "origin").is_err());
    assert_eq!(git(&local, &["rev-parse", "origin/main"]), next);
    for bad in [
        "+refs/heads/main:refs/remotes/origin/main",
        "+refs/heads/main:refs/heads/main",
        "+refs/heads/*:refs/remotes/upstream/main",
    ] {
        git(&local, &["config", key, bad]);
        assert!(Routes::read(&repo).is_err());
    }
    git(&local, &["config", key, mapping]);
    git(&local, &["config", "--add", key, mapping]);
    assert!(Routes::read(&repo).is_err());
    git(&local, &["config", "--replace-all", key, mapping]);
    let fresh = Repository::open(&local).unwrap();
    Action::RemoveRemote("upstream".into())
        .review(&fresh)
        .unwrap()
        .apply(&fresh)
        .unwrap();
    let one = Routes::read(&fresh).unwrap();
    assert_eq!(one.remotes.len(), 1);
    assert_eq!(one.upstream, routes.upstream);
    one.fetch(&fresh, "origin").unwrap();
    assert_eq!(
        git(&local, &["rev-parse", "origin/main"]),
        git(&source, &["rev-parse", "HEAD"])
    );
}

#[test]
fn manual_fetch_batches_behind_tips_only_with_complete_history() {
    // Give this test its own Trace2 file without changing the environment
    // of other test threads. Count commands, never elapsed time.
    const CHILD: &str = "LUXOGIT_TEST_BATCH_FETCH";
    if std::env::var_os(CHILD).is_none() {
        let dir = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "manual_fetch_batches_behind_tips_only_with_complete_history",
            ])
            .env(CHILD, "1")
            .env("GIT_TRACE2_EVENT", dir.path().join("trace.jsonl"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        return;
    }

    let (fixture, source, _) = setup();
    let older = commit(&source, "first");
    let recent = commit(&source, "second");
    let incoming = commit(&source, "incoming");
    publish(&source);
    git(
        fixture.path(),
        &[
            "clone",
            "--no-local",
            "--no-single-branch",
            "--depth=3",
            "bare",
            "shallow",
        ],
    );
    let local = fixture.path().join("shallow");
    git(&local, &["branch", "--unset-upstream", "trunk"]);
    for (branch, id) in [("older", &older), ("recent", &recent), ("same", &recent)] {
        git(&local, &["branch", "--track", branch, "origin/trunk"]);
        git(&local, &["update-ref", &format!("refs/heads/{branch}"), id]);
    }
    let repo = Repository::open(&local).unwrap();
    let routes = Routes::read(&repo).unwrap();
    let fetch = || {
        routes
            .fetch_and_fast_forward(&repo, "origin", None, None, false)
            .unwrap()
    };
    let summary = fetch();
    assert_eq!(summary.updated, 0);
    assert!(summary.warning.unwrap().contains("complete history"));
    assert_eq!(git(&local, &["rev-parse", "older"]), older);
    assert_eq!(git(&local, &["rev-parse", "recent"]), recent);
    git(&local, &["fetch", "--unshallow"]);

    let trace = std::env::var_os("GIT_TRACE2_EVENT").unwrap();
    let offset = fs::metadata(&trace).unwrap().len() as usize;
    let summary = fetch();
    let events = fs::read_to_string(&trace).unwrap();
    assert_eq!(summary.updated, 3, "{summary:?}");
    assert!(summary.warning.is_none());
    for branch in ["older", "recent", "same"] {
        assert_eq!(git(&local, &["rev-parse", branch]), incoming);
    }
    let (mut walks, mut transactions) = (0, 0);
    for line in events[offset..].lines() {
        let event: serde_json::Value = serde_json::from_str(line).unwrap();
        if event["event"] == "start" {
            let args = event["argv"].as_array().unwrap();
            let has = |arg: &str| args.iter().any(|a| a == arg);
            if has("merge-base") || (has("for-each-ref") && has("--merged")) {
                walks += 1;
            }
            if has("update-ref") && has("--stdin") {
                transactions += 1;
            }
        }
    }
    assert_eq!((walks, transactions), (1, 1));
}

#[test]
fn manual_fetch_only_advances_live_upstreams_of_the_selected_remote() {
    let (fixture, local, _) = setup();
    publish(&local);
    let base = git(&local, &["rev-parse", "HEAD"]);
    git(&local, &["push", "origin", "HEAD:stationary"]);
    for branch in ["release", "topic/one", "busy", "changed"] {
        git(&local, &["branch", "--track", branch, "origin/trunk"]);
    }
    git(&local, &["branch", "untracked"]);
    git(
        &local,
        &["switch", "-c", "diverged", "--track", "origin/trunk"],
    );
    let private = commit(&local, "private");
    git(&local, &["branch", "ahead"]);
    git(
        &local,
        &["branch", "--set-upstream-to=origin/stationary", "ahead"],
    );
    git(&local, &["switch", "main"]);
    git(&local, &["worktree", "add", "../linked", "busy"]);
    let other = fixture.path().join("other");
    git(fixture.path(), &["clone", "bare", "other"]);
    let incoming = commit(&other, "incoming");
    git(&other, &["push"]);
    // Both tracking refs point to a descendant, but neither was advertised
    // by this fetch. --no-prune deliberately keeps origin/deleted.
    git(&local, &["fetch", "origin"]);
    git(&local, &["branch", "--track", "equal", "origin/trunk"]);
    git(
        &local,
        &["switch", "-c", "ahead-of-trunk", "--track", "origin/trunk"],
    );
    let ahead = commit(&local, "newer");
    git(&local, &["switch", "main"]);
    git(&local, &["remote", "add", "second", "."]);
    for (branch, upstream) in [("elsewhere", "second/trunk"), ("gone", "origin/deleted")] {
        git(
            &local,
            &["update-ref", &format!("refs/remotes/{upstream}"), &incoming],
        );
        git(&local, &["branch", branch]);
        git(
            &local,
            &["branch", &format!("--set-upstream-to={upstream}"), branch],
        );
    }
    let repo = Repository::open(&local).unwrap();
    let routes = Routes::read(&repo).unwrap();
    git(&local, &["branch", "--unset-upstream", "changed"]);
    let summary = routes
        .fetch_and_fast_forward(&repo, "origin", None, None, true)
        .unwrap();
    assert!(summary.warning.is_none(), "{summary:?}");
    assert_eq!(
        (
            summary.updated,
            summary.diverged,
            summary.in_use,
            summary.skipped
        ),
        (3, 1, 1, 2)
    );
    for branch in ["main", "release", "topic/one"] {
        assert_eq!(git(&local, &["rev-parse", branch]), incoming);
    }
    for branch in ["changed", "gone", "busy", "untracked", "elsewhere"] {
        assert_eq!(git(&local, &["rev-parse", branch]), base);
    }
    for branch in ["diverged", "ahead"] {
        assert_eq!(git(&local, &["rev-parse", branch]), private);
    }
    assert_eq!(git(&local, &["rev-parse", "equal"]), incoming);
    assert_eq!(git(&local, &["rev-parse", "ahead-of-trunk"]), ahead);
    assert!(local.join("incoming").exists());
    assert!(!fixture.path().join("linked/incoming").exists());
    assert_eq!(git(&local, &["status", "--short"]), "");
}

#[test]
fn manual_fetch_uses_real_ancestry_for_inactive_branches_despite_local_grafts() {
    let (fixture, local, _) = setup();
    publish(&local);
    git(&local, &["branch", "--unset-upstream", "main"]);
    git(&local, &["branch", "--track", "behind", "origin/trunk"]);
    git(
        &local,
        &["switch", "-c", "topic", "--track", "origin/trunk"],
    );
    let private = commit(&local, "unpublished");
    git(&local, &["switch", "main"]);
    git(fixture.path(), &["clone", "bare", "other"]);
    let other = fixture.path().join("other");
    let incoming = commit(&other, "incoming");
    git(&other, &["push"]);

    // Both branches track the same incoming tip. Only the graft makes
    // topic look merged. The real parent of incoming is behind's tip.
    fs::create_dir_all(local.join(".git/info")).unwrap();
    fs::write(
        local.join(".git/info/grafts"),
        format!("{incoming} {private}\n"),
    )
    .unwrap();
    let repo = Repository::open(&local).unwrap();
    let summary = Routes::read(&repo)
        .unwrap()
        .fetch_and_fast_forward(&repo, "origin", None, None, false)
        .unwrap();
    assert!(summary.warning.is_none(), "{summary:?}");
    assert_eq!(git(&local, &["rev-parse", "origin/trunk"]), incoming);
    assert_eq!(git(&local, &["rev-parse", "behind"]), incoming);
    assert_eq!(git(&local, &["rev-parse", "topic"]), private);
    assert_eq!(git(&local, &["rev-parse", "HEAD"]), repo.head.unwrap());
    assert_eq!(
        (
            summary.updated,
            summary.diverged,
            summary.in_use,
            summary.skipped
        ),
        (1, 1, 0, 0)
    );
}

#[test]
fn manual_fetch_preserves_branches_reserved_by_bisect_or_moved_since_loading() {
    let (fixture, local, _) = setup();
    commit(&local, "middle");
    let base = commit(&local, "tip");
    publish(&local);
    for branch in ["reserved", "moved", "available"] {
        git(&local, &["branch", "--track", branch, "origin/trunk"]);
    }
    git(&local, &["worktree", "add", "../bisect", "reserved"]);
    let linked = fixture.path().join("bisect");
    git(&linked, &["bisect", "start", "HEAD", "HEAD~2"]);
    assert_eq!(git(&linked, &["branch", "--show-current"]), "");
    git(fixture.path(), &["clone", "bare", "other"]);
    let incoming = commit(&fixture.path().join("other"), "incoming");
    git(&fixture.path().join("other"), &["push"]);
    let repo = Repository::open(&local).unwrap();
    git(&local, &["update-ref", "refs/heads/moved", "HEAD~1"]);
    let summary = Routes::read(&repo)
        .unwrap()
        .fetch_and_fast_forward(&repo, "origin", None, None, false)
        .unwrap();
    assert!(summary.warning.is_none(), "{summary:?}");
    assert_eq!(summary.in_use, 1);
    assert_eq!(summary.updated, 1);
    assert_eq!(git(&local, &["rev-parse", "available"]), incoming);
    assert_eq!(git(&local, &["rev-parse", "reserved"]), base);
    assert_eq!(
        git(&local, &["rev-parse", "moved"]),
        git(&local, &["rev-parse", "HEAD~1"])
    );
}

#[test]
fn manual_fetch_leaves_dirty_checkout_and_index_alone_while_advancing_idle_branch() {
    let (fixture, local, _) = setup();
    publish(&local);
    git(&local, &["branch", "--track", "idle", "origin/trunk"]);
    git(fixture.path(), &["clone", "bare", "other"]);
    let incoming = commit(&fixture.path().join("other"), "incoming");
    git(&fixture.path().join("other"), &["push"]);
    fs::write(local.join("base"), "staged").unwrap();
    git(&local, &["add", "base"]);
    fs::write(local.join("base"), "unstaged").unwrap();
    let repo = Repository::open(&local).unwrap();
    let index = fs::read(local.join(".git/index")).unwrap();
    let summary = Routes::read(&repo)
        .unwrap()
        .fetch_and_fast_forward(&repo, "origin", None, None, true)
        .unwrap();
    assert_eq!(summary.updated, 1, "{summary:?}");
    assert_eq!(summary.skipped, 1);
    assert!(summary.warning.unwrap().contains("Staged changes"));
    assert_eq!(git(&local, &["rev-parse", "idle"]), incoming);
    assert_eq!(git(&local, &["rev-parse", "HEAD"]), repo.head.unwrap());
    assert_eq!(fs::read(local.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read_to_string(local.join("base")).unwrap(), "unstaged");
    assert!(!local.join("incoming").exists());
}

#[test]
fn first_push_rechecks_edited_upstreams_and_preserves_local_tracking() {
    for late in [Some("main"), Some("origin/main"), None] {
        let (_fixture, local, remote) = setup();
        git(&local, &["push", "origin", "main"]);
        git(&local, &["switch", "-c", "feature", "--no-track", "main"]);
        git(&local, &["config", "branch.feature.pushRemote", "origin"]);
        let repo = Repository::open(&local).unwrap();
        let review = || {
            Routes::read(&repo)
                .unwrap()
                .destination(&repo, "origin", "feature", None)
                .unwrap()
        };
        let upstream = || git(&local, &["rev-parse", "--symbolic-full-name", "@{u}"]);
        let route = review();
        assert_eq!(Routes::read(&repo).unwrap().tracking_label(), None);
        if let Some(target) = late {
            git(&local, &["branch", "--set-upstream-to", target]);
            let before = upstream();
            let expected = if target == "main" {
                "local branch main"
            } else {
                target
            };
            assert_eq!(
                Routes::read(&repo).unwrap().tracking_label().as_deref(),
                Some(expected)
            );
            assert!(
                route
                    .push(&repo)
                    .unwrap_err()
                    .to_string()
                    .contains("review")
            );
            assert_eq!(upstream(), before);
            assert_eq!(
                git(&remote, &["for-each-ref", "--format=%(refname)"]),
                "refs/heads/main"
            );
            review().push(&repo).unwrap();
            assert_eq!(upstream(), before);
        } else {
            route.push(&repo).unwrap();
            assert_eq!(upstream(), "refs/remotes/origin/feature");
        }
        assert_eq!(git(&remote, &["rev-parse", "feature"]), repo.head.unwrap());
    }
}

#[test]
fn first_push_rechecks_tracking_after_the_transfer_before_setting_it() {
    let (_fixture, local, remote) = setup();
    git(&local, &["branch", "keep"]);
    git(&local, &["config", "branch.main.pushRemote", "origin"]);
    let repo = Repository::open(&local).unwrap();
    let route = Routes::read(&repo)
        .unwrap()
        .destination(&repo, "origin", "trunk", None)
        .unwrap();
    // Simulate another client editing tracking after the final pre-send check.
    install_push_hook(
        &local,
        "#!/bin/sh\ngit branch --set-upstream-to keep main\n",
    );
    let (result, _) = luxogit_core::with_hook_permissions(|_| Ok(()), || route.push(&repo));
    let message = result.unwrap_err().to_string();
    assert!(message.contains("Could not set the upstream"), "{message}");
    assert_eq!(
        git(&local, &["rev-parse", "--symbolic-full-name", "@{u}"]),
        "refs/heads/keep"
    );
    assert_eq!(git(&remote, &["rev-parse", "trunk"]), repo.head.unwrap());
}

#[test]
fn first_push_sets_renamed_upstream_and_sends_only_reviewed_tip() {
    let (_fixture, local, remote) = setup();
    git(&local, &["branch", "feature"]);
    commit(&local, "second");
    fs::write(local.join("base"), "index").unwrap();
    git(&local, &["add", "base"]);
    fs::write(local.join("base"), "worktree").unwrap();
    let index = fs::read(local.join(".git/index")).unwrap();
    assert!(publish(&local).contains("main → origin/trunk"));
    assert_eq!(
        git(&local, &["rev-parse", "--symbolic-full-name", "@{u}"]),
        "refs/remotes/origin/trunk"
    );
    assert_eq!(
        git(&remote, &["for-each-ref", "--format=%(refname)"]),
        "refs/heads/trunk"
    );
    assert_eq!(
        git(&remote, &["rev-parse", "trunk"]),
        git(&local, &["rev-parse", "main"])
    );
    assert!(publish(&local).contains("Already up to date"));
    assert_eq!(index, fs::read(local.join(".git/index")).unwrap());
    assert_eq!(fs::read_to_string(local.join("base")).unwrap(), "worktree");
}

#[test]
fn fetch_then_reviewed_pull_and_divergence_preserve_both_tips() {
    let (_fixture, local, remote) = setup();
    publish(&local);
    let other = local.with_file_name("other");
    git(local.parent().unwrap(), &["clone", "bare", "other"]);
    let incoming = commit(&other, "incoming");
    git(&other, &["push"]);
    let stale = Repository::open(&local).unwrap();
    let stale_routes = Routes::read(&stale).unwrap();
    let dest = stale_routes
        .destination(&stale, "origin", "trunk", None)
        .unwrap();
    assert!(dest.push(&stale).unwrap_err().to_string().contains("Fetch"));
    stale_routes.fetch(&stale, "origin").unwrap();
    assert_eq!(git(&local, &["rev-parse", "HEAD"]), stale.head.unwrap());
    assert!(!local.join("incoming").exists());
    let forward = || {
        let repo = Repository::open(&local).unwrap();
        let routes = Routes::read(&repo).unwrap();
        let from = repo
            .refs
            .iter()
            .find(|r| r.name == "refs/remotes/origin/trunk")
            .unwrap();
        (
            routes.counts(&repo),
            repo.merge_step(
                &Revision::Named(from.clone()),
                &Revision::Named(repo.refs[0].clone()),
                MergeStep::FastForward,
            ),
        )
    };
    let (counts, result) = forward();
    assert_eq!(counts, Some((0, 1)));
    result.unwrap();
    assert_eq!(git(&local, &["rev-parse", "main"]), incoming);
    let local_tip = commit(&local, "local");
    let remote_tip = commit(&other, "other");
    git(&other, &["push"]);
    let repo = Repository::open(&local).unwrap();
    Routes::read(&repo).unwrap().fetch(&repo, "origin").unwrap();
    let (counts, result) = forward();
    assert_eq!(counts, Some((1, 1)));
    assert!(result.is_err());
    let repo = Repository::open(&local).unwrap();
    let dest = Routes::read(&repo)
        .unwrap()
        .destination(&repo, "origin", "trunk", None)
        .unwrap();
    let error = dest.push(&repo).unwrap_err().to_string();
    assert!(
        error.contains("rejected") && error.contains("origin/trunk"),
        "{error}"
    );
    assert_eq!(git(&remote, &["rev-parse", "trunk"]), remote_tip);
    assert_eq!(git(&local, &["rev-parse", "main"]), local_tip);

    // A replacement history in this checkout must not turn a divergent
    // Commit & Push into a force push against the matching server ID.
    let next = commit(&local, "next");
    fs::write(
        local.join(".git/info/grafts"),
        format!("{local_tip} {remote_tip}\n"),
    )
    .unwrap();
    let fresh = Repository::open(&local).unwrap();
    let error = dest.push_commit(&fresh, &next).unwrap_err().to_string();
    assert!(error.contains("rejected"), "{error}");
    assert_eq!(git(&remote, &["rev-parse", "trunk"]), remote_tip);
    assert_eq!(git(&local, &["rev-parse", "main"]), next);
}

#[test]
fn commit_and_push_binds_both_the_parent_and_result() {
    let (_fixture, local, remote) = setup();
    let repo = Repository::open(&local).unwrap();
    let dest = Routes::read(&repo)
        .unwrap()
        .destination(&repo, "origin", "trunk", None)
        .unwrap();
    dest.validate(&repo).unwrap();
    let tip = commit(&local, "publish");
    let fresh = Repository::open(&local).unwrap();
    assert!(dest.push(&fresh).is_err());
    assert!(
        dest.push_commit(&fresh, repo.head.as_ref().unwrap())
            .is_err()
    );
    dest.push_commit(&fresh, &tip).unwrap();
    assert_eq!(git(&remote, &["rev-parse", "trunk"]), tip);
    let dest = Routes::read(&fresh)
        .unwrap()
        .destination(&fresh, "origin", "trunk", None)
        .unwrap();
    assert!(dest.validate(&fresh).is_err());
    let next = commit(&local, "fast-forward");
    assert!(publish(&local).contains("Pushed"));
    assert_eq!(git(&remote, &["rev-parse", "trunk"]), next);
}

#[test]
fn refuses_unsafe_routes_and_changed_configuration_without_sending() {
    let (_fixture, local, remote) = setup();
    let repo = Repository::open(&local).unwrap();
    let routes = Routes::read(&repo).unwrap();
    for bad in [
        "+main:other",
        "x:y",
        "-f",
        "refs/heads/other",
        "*",
        "HEAD",
        "",
    ] {
        assert!(routes.destination(&repo, "origin", bad, None).is_err());
    }
    let dest = routes.destination(&repo, "origin", "trunk", None).unwrap();
    fs::write(local.join(".git/hooks/pre-push"), "exit 1").unwrap();
    assert!(
        dest.validate(&repo)
            .unwrap_err()
            .to_string()
            .contains("pre-push")
    );
    fs::remove_file(local.join(".git/hooks/pre-push")).unwrap();
    git(&local, &["config", "remote.origin.mirror", "true"]);
    assert!(dest.validate(&repo).is_err());
    git(&local, &["config", "--unset", "remote.origin.mirror"]);
    git(
        &local,
        &[
            "config",
            "remote.origin.url",
            "https://name:secret@example.invalid/repo",
        ],
    );
    assert!(
        !Routes::read(&repo)
            .unwrap_err()
            .to_string()
            .contains("secret")
    );
    git(
        &local,
        &[
            "config",
            "remote.origin.url",
            "git@example.invalid:repo.git",
        ],
    );
    let current = Routes::read(&repo).unwrap();
    assert_eq!(current.remotes[0].host(), Some("example.invalid"));
    assert!(current.remotes[0].method().contains("unverified"));
    assert!(dest.validate(&repo).is_err());
    git(&local, &["switch", "--detach"]);
    let detached = Repository::open(&local).unwrap();
    assert!(
        Routes::read(&detached)
            .unwrap()
            .destination(&detached, "origin", "trunk", None)
            .is_err()
    );
    assert!(git(&remote, &["for-each-ref"]).is_empty());
}

#[test]
fn pull_does_not_integrate_deleted_upstream_or_mismatched_ref() {
    let (_fixture, local, remote) = setup();
    publish(&local);
    let repo = Repository::open(&local).unwrap();
    let routes = Routes::read(&repo).unwrap();
    let upstream = Some("refs/remotes/origin/trunk");
    routes.fetch_as(&repo, "origin", None, upstream).unwrap();
    assert!(
        routes
            .fetch_as(&repo, "origin", None, Some("refs/heads/main"))
            .is_err()
    );
    git(&remote, &["update-ref", "-d", "refs/heads/trunk"]);
    let error = routes
        .fetch_as(&repo, "origin", None, upstream)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Could not fetch origin. Check whether the upstream branch still exists."
    );
    let route = routes.destination(&repo, "origin", "trunk", None).unwrap();
    assert!(route.push(&repo).is_err());
    assert_eq!(git(&local, &["rev-parse", "HEAD"]), repo.head.unwrap());
    assert!(git(&remote, &["for-each-ref"]).is_empty());
}

fn install_push_hook(local: &Path, script: &str) {
    let hook = local.join(".git/hooks/pre-push");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn hook_push_receives_stdin_and_can_reject_publication() {
    let (_fixture, local, remote) = setup();
    let repo = Repository::open(&local).unwrap();
    let route = Routes::read(&repo)
        .unwrap()
        .destination(&repo, "origin", "trunk", None)
        .unwrap();
    install_push_hook(&local, "#!/bin/sh\ncat > .git/push-input\nexit 1\n");
    let (outcome, _) = luxogit_core::with_hook_permissions(
        |h| {
            assert_eq!(h.name, "pre-push");
            Ok(())
        },
        || route.push(&repo),
    );
    assert!(outcome.is_err());
    let input = fs::read_to_string(local.join(".git/push-input")).unwrap();
    assert!(input.contains("refs/heads/trunk"));
    assert!(input.contains(repo.head.as_ref().unwrap()));
    assert!(git(&remote, &["for-each-ref"]).is_empty());
}
