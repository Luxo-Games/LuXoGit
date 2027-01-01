use luxogit_core::{Ref, Repository, WorktreeInUse, branch_admin::RemoteAccess, sync::Routes};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

mod support;

fn git(path: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .arg("-C")
        .arg(path)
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
        result.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkout");
    let remote = dir.path().join("server");
    git(dir.path(), &["init", "--bare", "-b", "trunk", "server"]);
    git(dir.path(), &["init", "-b", "main", "checkout"]);
    git(
        &path,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::write(path.join("toolbar"), "base").unwrap();
    git(&path, &["add", "toolbar"]);
    git(&path, &["commit", "-m", "base"]);
    git(&path, &["switch", "-c", "feature/share"]);
    git(&path, &["commit", "--allow-empty", "-m", "share"]);
    git(&path, &["push", "-u", "origin", "feature/share"]);
    git(&path, &["branch", "alias"]);
    git(&path, &["switch", "main"]);
    (dir, path, remote)
}

fn branch<'a>(repo: &'a Repository, name: &str) -> &'a Ref {
    repo.refs.iter().find(|r| r.short() == name).unwrap()
}

fn selected(repo: &Repository, names: &[&str]) -> Vec<Ref> {
    names
        .iter()
        .map(|name| branch(repo, name).clone())
        .collect()
}

fn assert_deleted(selection: &[Ref], results: &[std::io::Result<()>], deleted: &[&str]) {
    assert_eq!(results.len(), selection.len());
    for (branch, result) in selection.iter().zip(results) {
        assert_eq!(
            result.is_ok(),
            deleted.contains(&branch.short()),
            "{} {result:?}",
            branch.name
        );
    }
}

fn access(repo: &Repository) -> RemoteAccess {
    RemoteAccess::new(&Routes::read(repo).unwrap(), "origin", None, None).unwrap()
}

fn merge(path: &Path) {
    git(path, &["merge", "--no-ff", "-m", "merged", "feature/share"]);
}

#[test]
fn grafts_cannot_offer_or_delete_a_divergent_branch_in_either_picker() {
    let (_dir, path, _) = setup();
    git(&path, &["branch", "merged"]);
    git(&path, &["branch", "also-merged"]);
    git(&path, &["commit", "--allow-empty", "-m", "main work"]);
    let repo = Repository::open(&path).unwrap();
    let main = branch(&repo, "main");
    let share = branch(&repo, "feature/share");
    let base = branch(&repo, "merged");
    let selection = selected(&repo, &["alias", "also-merged"]);
    let check_review = || {
        let outside = repo.review_deletion(share, main).unwrap().outside;
        assert_eq!(outside.count, 1);
        assert_eq!(outside.commits, [(share.tip.clone(), "share".into())]);
        assert_eq!(repo.review_deletion(base, main).unwrap().outside.count, 0);
        let rows = repo.cleanup_candidates(main).unwrap();
        for r in &selection {
            let row = rows.iter().find(|row| row.branch == *r).unwrap();
            assert_eq!(row.blocked.is_some(), r.short() == "alias");
        }
    };
    check_review();
    // Install a false extra parent between review and confirmation.
    fs::write(
        path.join(".git/info/grafts"),
        format!("{} {} {}\n", main.tip, base.tip, share.tip),
    )
    .unwrap();
    assert_eq!(
        git(&path, &["rev-list", "--count", "main..feature/share"]),
        "0"
    );
    check_review();
    assert!(repo.delete_branch(share, main).is_err());
    repo.delete_branch(base, main).unwrap();
    assert_deleted(
        &selection,
        &repo.delete_branches(&selection, main),
        &["also-merged"],
    );
    let fresh = Repository::open(&path).unwrap();
    assert_eq!(branch(&fresh, "feature/share").tip, share.tip);
    assert_eq!(branch(&fresh, "alias").tip, share.tip);
    assert!(
        fresh
            .refs
            .iter()
            .all(|r| !matches!(r.short(), "merged" | "also-merged"))
    );
}

#[test]
fn a_graft_after_review_cannot_bypass_the_separate_upstream_check() {
    let (_dir, path, _) = setup();
    git(&path, &["branch", "upstream"]);
    git(
        &path,
        &["branch", "--set-upstream-to=upstream", "feature/share"],
    );
    git(&path, &["branch", "--set-upstream-to=upstream", "alias"]);
    merge(&path);
    let repo = Repository::open(&path).unwrap();
    let main = branch(&repo, "main");
    let share = branch(&repo, "feature/share");
    let upstream = branch(&repo, "upstream");
    assert_eq!(repo.review_deletion(share, main).unwrap().outside.count, 0);
    let alias = selected(&repo, &["alias"]);
    assert!(
        repo.cleanup_candidates(main)
            .unwrap()
            .iter()
            .any(|r| r.branch == alias[0] && r.blocked.is_none())
    );
    fs::write(
        path.join(".git/info/grafts"),
        format!("{} {}\n{}\n", upstream.tip, share.tip, share.tip),
    )
    .unwrap();
    assert!(repo.delete_branch(share, main).is_err());
    assert_deleted(&alias, &repo.delete_branches(&alias, main), &[]);
    let fresh = Repository::open(&path).unwrap();
    assert_eq!(branch(&fresh, "feature/share").tip, share.tip);
    assert_eq!(branch(&fresh, "alias").tip, share.tip);
}

#[test]
fn b2_delete_only_the_reviewed_local_name_and_keep_index_files_and_server() {
    let (_dir, path, remote) = setup();
    merge(&path);
    fs::write(path.join("toolbar"), "index").unwrap();
    git(&path, &["add", "toolbar"]);
    fs::write(path.join("toolbar"), "working").unwrap();
    let index = fs::read(path.join(".git/index")).unwrap();
    let repo = Repository::open(&path).unwrap();
    let share = branch(&repo, "feature/share");
    let main = branch(&repo, "main");
    assert_eq!(repo.review_deletion(share, main).unwrap().outside.count, 0);
    repo.delete_branch(share, main).unwrap();
    let fresh = Repository::open(&path).unwrap();
    assert!(fresh.refs.iter().all(|r| r.name != share.name));
    assert_eq!(branch(&fresh, "alias").tip, share.tip);
    assert_eq!(git(&remote, &["rev-parse", "feature/share"]), share.tip);
    assert_eq!(repo.branch, fresh.branch);
    assert_eq!(repo.head, fresh.head);
    assert_eq!(fs::read(path.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read_to_string(path.join("toolbar")).unwrap(), "working");
}

#[test]
fn b3_current_and_occupied_branches_are_protected() {
    let (dir, path, _) = setup();
    merge(&path);
    git(&path, &["worktree", "add", "../other", "feature/share"]);
    let repo = Repository::open(&path).unwrap();
    let main = branch(&repo, "main");
    let share = branch(&repo, "feature/share");
    assert!(repo.delete_branch(main, share).is_err());
    let owner = repo.review_deletion(share, main).unwrap().occupied.unwrap();
    assert_eq!(owner.open().unwrap().root, dir.path().join("other"));
    let e = repo.delete_branch(share, main).unwrap_err();
    assert!(e.get_ref().unwrap().is::<WorktreeInUse>());
    assert!(repo.rename_branch(share, "renamed").is_err());
}

#[test]
fn b4_published_is_not_merged_and_neither_tip_can_move_after_review() {
    let (_dir, path, _) = setup();
    let repo = Repository::open(&path).unwrap();
    let main = branch(&repo, "main");
    let share = branch(&repo, "feature/share");
    let review = repo.review_deletion(share, main).unwrap();
    assert_eq!(review.outside.count, 1);
    assert_eq!(review.outside.commits[0].0, share.tip);
    assert!(repo.delete_branch(share, main).is_err());
    merge(&path);
    git(&path, &["branch", "target"]);
    let repo = Repository::open(&path).unwrap();
    let target = branch(&repo, "target");
    assert_eq!(
        repo.review_deletion(share, target).unwrap().outside.count,
        0
    );
    git(&path, &["branch", "-f", "target", "feature/share"]);
    assert!(repo.delete_branch(share, target).is_err());
    git(&path, &["branch", "-f", "feature/share", "main"]);
    assert!(repo.delete_branch(share, branch(&repo, "main")).is_err());
}

#[test]
fn b5_remote_delete_refuses_competing_update_then_removes_only_that_server_name() {
    let (dir, path, remote) = setup();
    let stale = Repository::open(&path).unwrap();
    let peer = dir.path().join("peer");
    git(
        dir.path(),
        &["clone", "-b", "feature/share", "server", "peer"],
    );
    git(&peer, &["commit", "--allow-empty", "-m", "competing"]);
    git(&peer, &["push"]);
    let tip = git(&peer, &["rev-parse", "HEAD"]);
    assert!(
        access(&stale)
            .delete_remote(&stale, branch(&stale, "origin/feature/share"))
            .is_err()
    );
    assert_eq!(git(&remote, &["rev-parse", "feature/share"]), tip);
    git(&path, &["fetch", "origin"]);
    let repo = Repository::open(&path).unwrap();
    let record = branch(&repo, "origin/feature/share");
    access(&repo).delete_remote(&repo, record).unwrap();
    assert!(git(&remote, &["for-each-ref", "refs/heads/feature/share"]).is_empty());
    assert_eq!(git(&path, &["remote"]), "origin");
    let fresh = Repository::open(&path).unwrap();
    assert!(fresh.refs.iter().all(|r| r.name != record.name));
    let local = branch(&fresh, "feature/share");
    assert_eq!(local.tip, branch(&repo, "feature/share").tip);
    assert_eq!(local.upstream.as_ref(), Some(&record.name));
    assert_eq!(fresh.tracking_counts(local), None);
}

#[test]
fn b6_prune_checks_absence_again_and_keeps_other_namespaces() {
    let (_dir, path, remote) = setup();
    git(&path, &["tag", "feature/share", "alias"]);
    git(
        &path,
        &["remote", "add", "mirror", remote.to_str().unwrap()],
    );
    git(&path, &["fetch", "mirror"]);
    git(&remote, &["branch", "-D", "feature/share"]);
    let repo = Repository::open(&path).unwrap();
    let access = access(&repo);
    let rows = access.preview_prune(&repo).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].short(), "origin/feature/share");
    git(&remote, &["branch", "feature/share", &rows[0].tip]);
    assert!(access.prune(&repo, &rows).is_err());
    git(&remote, &["branch", "-D", "feature/share"]);
    let offline = remote.with_file_name("offline");
    fs::rename(&remote, &offline).unwrap();
    assert!(access.preview_prune(&repo).is_err());
    assert!(access.prune(&repo, &rows).is_err());
    fs::rename(&offline, &remote).unwrap();
    assert_eq!(git(&path, &["rev-parse", &rows[0].name]), rows[0].tip);
    access.prune(&repo, &rows).unwrap();
    let fresh = Repository::open(&path).unwrap();
    for r in &repo.refs {
        assert_eq!(
            fresh
                .refs
                .iter()
                .any(|f| f.name == r.name && f.tip == r.tip),
            r.name != rows[0].name
        );
    }
}

#[test]
fn b7_rename_and_tracking_follow_current_branch_without_publishing() {
    let (_dir, path, remote) = setup();
    git(&path, &["push", "origin", "main:trunk"]);
    git(&path, &["switch", "feature/share"]);
    let server = git(&remote, &["show-ref"]);
    let repo = Repository::open(&path).unwrap();
    let share = branch(&repo, "feature/share");
    assert!(repo.rename_branch(share, "alias").is_err());
    repo.rename_branch(share, "feature/export").unwrap();
    let repo = Repository::open(&path).unwrap();
    let export = branch(&repo, "feature/export");
    assert_eq!(repo.branch.as_ref(), Some(&export.name));
    assert_eq!(export.tip, share.tip);
    assert_eq!(export.upstream, share.upstream);
    repo.change_upstream(export, Some(branch(&repo, "origin/trunk")))
        .unwrap();
    let repo = Repository::open(&path).unwrap();
    let routes = Routes::read(&repo).unwrap();
    assert_eq!(routes.upstream, Some(("origin".into(), "trunk".into())));
    assert_eq!(routes.counts(&repo), Some((1, 0)));
    repo.change_upstream(branch(&repo, "feature/export"), None)
        .unwrap();
    let repo = Repository::open(&path).unwrap();
    assert_eq!(Routes::read(&repo).unwrap().upstream, None);
    assert_eq!(server, git(&remote, &["show-ref"]));
}

#[test]
fn b8_bulk_candidates_exclude_in_use_and_unmerged_and_recheck_selected_tips() {
    let (_dir, path, _) = setup();
    git(&path, &["branch", "held"]);
    git(&path, &["worktree", "add", "../held", "held"]);
    git(&path, &["branch", "moving"]);
    git(&path, &["branch", "ready"]);
    let repo = Repository::open(&path).unwrap();
    let main = branch(&repo, "main");
    let rows = repo.cleanup_candidates(main).unwrap();
    let eligible = rows
        .iter()
        .filter(|row| row.blocked.is_none())
        .map(|r| r.branch.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        eligible.iter().map(|r| r.short()).collect::<Vec<_>>(),
        ["moving", "ready"]
    );
    git(&path, &["branch", "-f", "moving", "feature/share"]);
    let results = repo.delete_branches(&eligible, main);
    assert_deleted(&eligible, &results, &["ready"]);
    assert_eq!(
        git(&path, &["rev-parse", "moving"]),
        branch(&repo, "feature/share").tip
    );
}

#[test]
fn bulk_requires_the_exact_reviewed_refs_and_checkout_even_at_the_same_commit() {
    let (_dir, path, _) = setup();
    merge(&path);
    let repo = Repository::open(&path).unwrap();
    let target = branch(&repo, "main");
    let selection = selected(&repo, &["alias", "feature/share"]);
    let mut stale = selection.clone();
    stale[0].tip = target.tip.clone();
    stale[1].upstream = None;
    assert_deleted(&stale, &repo.delete_branches(&stale, target), &[]);

    git(&path, &["switch", "-c", "same-tip"]);
    let results = repo.delete_branches(&selection, target);
    assert_deleted(&selection, &results, &[]);
    let fresh = Repository::open(&path).unwrap();
    assert_eq!(fresh.head, repo.head);
    assert!(selection.iter().all(|r| fresh.refs.contains(r)));
}

#[test]
fn bulk_distinct_tips_keep_the_target_and_respect_gits_independent_upstream_check() {
    let (_dir, path, remote) = setup();
    git(&path, &["push", "origin", "main:trunk"]);
    git(&path, &["branch", "older"]);
    git(&path, &["branch", "older-extra"]);
    git(&path, &["branch", "held"]);
    git(
        &path,
        &["branch", "--set-upstream-to", "origin/trunk", "alias"],
    );
    merge(&path);
    git(&path, &["branch", "target"]);
    git(&path, &["tag", "feature/share", "refs/heads/feature/share"]);
    git(
        &path,
        &["commit", "--allow-empty", "-m", "only in current branch"],
    );
    git(&path, &["branch", "ahead"]);
    let repo = Repository::open(&path).unwrap();
    let target = branch(&repo, "target");
    let selection = selected(
        &repo,
        &[
            "main",
            "target",
            "ahead",
            "held",
            "older",
            "alias",
            "feature/share",
        ],
    );
    assert_ne!(
        branch(&repo, "older").tip,
        branch(&repo, "feature/share").tip
    );
    git(&path, &["worktree", "add", "../held", "held"]);
    fs::write(path.join("toolbar"), "index").unwrap();
    git(&path, &["add", "toolbar"]);
    fs::write(path.join("toolbar"), "working").unwrap();
    let index = fs::read(path.join(".git/index")).unwrap();
    let server = git(&remote, &["show-ref"]);

    let results = repo.delete_branches(&selection, target);
    assert_deleted(&selection, &results, &["older", "feature/share"]);
    let fresh = Repository::open(&path).unwrap();
    assert_eq!(repo.branch, fresh.branch);
    assert_eq!(repo.head, fresh.head);
    for r in &repo.refs {
        assert_eq!(
            fresh.refs.contains(r),
            r.name != "refs/heads/older" && r.name != "refs/heads/feature/share",
            "{}",
            r.name
        );
    }
    assert_eq!(git(&remote, &["show-ref"]), server);
    assert_eq!(fs::read(path.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read_to_string(path.join("toolbar")).unwrap(), "working");
}

#[test]
fn bulk_checks_each_name_again_after_an_earlier_hook_and_continues_after_a_veto() {
    let (_dir, path, _) = setup();
    merge(&path);
    let names = [
        "first", "moving", "symbolic", "prefix", "tracking", "held", "veto", "spelling", "last",
    ];
    for name in names {
        git(&path, &["branch", name, "alias"]);
    }
    let repo = Repository::open(&path).unwrap();
    let main = branch(&repo, "main");
    let selection = selected(&repo, &names);
    support::install_hook(
        &path,
        "reference-transaction",
        r#"
if test "$1" = prepared && grep -q ' refs/heads/veto$'; then exit 1; fi
if test "$1" = committed && ! test -f .git/changed; then
    set -e
    touch .git/changed
    edit() { git -c core.hooksPath=.git/no-hooks "$@"; }
    edit update-ref refs/heads/moving HEAD
    edit symbolic-ref refs/heads/symbolic refs/heads/alias
    edit update-ref -d refs/heads/prefix
    edit branch prefix/child alias
    edit update-ref -d refs/heads/spelling
    edit branch Spelling alias
    edit branch --set-upstream-to origin/feature/share tracking
    edit worktree add --quiet ../held held
fi"#,
    );
    let denied = repo.delete_branches(&selection[..1], main);
    assert!(
        denied[0]
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("reference-transaction")
    );
    assert!(!path.join(".git/changed").exists());
    let (results, warnings) = luxogit_core::with_hook_permissions(
        |hook| {
            assert_eq!(hook.name, "reference-transaction");
            Ok(())
        },
        || repo.delete_branches(&selection, main),
    );
    assert_deleted(&selection, &results, &["first", "last"]);
    assert!(warnings.iter().any(|w| w.contains("reference-transaction")));
    assert!(
        results[5]
            .as_ref()
            .unwrap_err()
            .get_ref()
            .unwrap()
            .is::<WorktreeInUse>()
    );
    assert_eq!(
        git(&path, &["symbolic-ref", "refs/heads/symbolic"]),
        "refs/heads/alias"
    );
    let fresh = Repository::open(&path).unwrap();
    assert_eq!(branch(&fresh, "moving").tip, main.tip);
    assert_eq!(branch(&fresh, "prefix/child").tip, selection[3].tip);
    assert_eq!(branch(&fresh, "Spelling").tip, selection[7].tip);
    assert_eq!(
        branch(&fresh, "tracking").upstream.as_deref(),
        Some("refs/remotes/origin/feature/share")
    );
    assert!(fresh.refs.contains(&selection[6]));
    assert!(
        fresh
            .refs
            .iter()
            .all(|r| !matches!(r.short(), "first" | "last"))
    );
}

#[test]
fn bulk_does_not_fall_back_to_head_when_an_earlier_deletion_removes_the_upstream() {
    let (_dir, path, _) = setup();
    git(&path, &["branch", "upstream"]);
    git(&path, &["branch", "--set-upstream-to", "upstream", "alias"]);
    merge(&path);
    let repo = Repository::open(&path).unwrap();
    let selection = selected(&repo, &["upstream", "alias", "feature/share"]);
    let results = repo.delete_branches(&selection, branch(&repo, "main"));
    assert_deleted(&selection, &results, &["upstream", "feature/share"]);
    assert_eq!(git(&path, &["rev-parse", "alias"]), selection[1].tip);
}

#[test]
fn bulk_keeps_a_refusal_when_a_hook_adds_an_upstream_and_replaces_head() {
    let (_dir, path, _) = setup();
    git(&path, &["branch", "first"]);
    git(&path, &["commit", "--allow-empty", "-m", "unrelated"]);
    git(&path, &["branch", "untracked", "alias"]);
    git(&path, &["config", "branch.alias.remote", "."]);
    git(&path, &["config", "branch.alias.merge", "refs/heads/late"]);
    let repo = Repository::open(&path).unwrap();
    let selection = selected(&repo, &["first", "alias", "untracked"]);
    let target = branch(&repo, "feature/share");
    assert_eq!(selection[1].upstream.as_deref(), Some("refs/heads/late"));
    assert!(repo.delete_branch(&selection[1], target).is_err());
    support::install_hook(
        &path,
        "reference-transaction",
        r#"
if test "$1" = committed; then
    git -c core.hooksPath=.git/no-hooks update-ref refs/heads/late refs/heads/feature/share
    git -c core.hooksPath=.git/no-hooks update-ref refs/replace/$(git rev-parse HEAD) refs/heads/feature/share
fi"#,
    );
    let (results, _) = luxogit_core::with_hook_permissions(
        |_| Ok(()),
        || repo.delete_branches(&selection, target),
    );
    assert_deleted(&selection, &results, &["first"]);
    let replacement = format!("refs/replace/{}", repo.head.as_deref().unwrap());
    assert_eq!(git(&path, &["rev-parse", &replacement]), target.tip);
    let fresh = Repository::open(&path).unwrap();
    assert_eq!(branch(&fresh, "late").tip, target.tip);
    assert!(fresh.refs.contains(&selection[1]));
    assert!(fresh.refs.contains(&selection[2]));
}

#[test]
fn bulk_rechecks_active_operations_after_hook_approval() {
    let (_dir, path, _) = setup();
    merge(&path);
    let repo = Repository::open(&path).unwrap();
    let selection = selected(&repo, &["alias", "feature/share"]);
    let target = branch(&repo, "main");
    support::install_hook(&path, "reference-transaction", "exit 0");
    let marker = path.join(".git/SQUASH_MSG");
    let (results, _) = luxogit_core::with_hook_permissions(
        move |_| fs::write(&marker, "started while waiting"),
        || repo.delete_branches(&selection, target),
    );
    assert_deleted(&selection, &results, &[]);
    assert_eq!(Repository::open(&path).unwrap().refs, repo.refs);
}

#[test]
fn bulk_rechecks_the_target_after_the_first_deletion() {
    let (_dir, path, _) = setup();
    merge(&path);
    git(&path, &["branch", "target"]);
    let repo = Repository::open(&path).unwrap();
    let selection = selected(&repo, &["alias", "feature/share"]);
    let target = branch(&repo, "target");
    support::install_hook(
        &path,
        "reference-transaction",
        r#"
if test "$1" = committed; then
    git -c core.hooksPath=.git/no-hooks update-ref refs/heads/target HEAD^1
fi"#,
    );
    let (results, _) = luxogit_core::with_hook_permissions(
        |_| Ok(()),
        || repo.delete_branches(&selection, target),
    );
    assert_deleted(&selection, &results, &["alias"]);
    assert!(
        results[1]
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("target")
    );
    let fresh = Repository::open(&path).unwrap();
    assert!(fresh.refs.contains(&selection[1]));
    assert_ne!(branch(&fresh, "target").tip, target.tip);
}

#[test]
fn push_named_branch_uses_its_own_tip_and_leaves_the_toolbar_and_tracking_unchanged() {
    let (_dir, path, remote) = setup();
    let repo = Repository::open(&path).unwrap();
    let alias = branch(&repo, "alias");
    let routes = Routes::read(&repo).unwrap();
    let dest = routes
        .branch_destination(&repo, alias, "origin", "review", None)
        .unwrap();
    assert!(dest.push(&repo).unwrap().contains("alias → origin/review"));
    assert_eq!(git(&remote, &["rev-parse", "review"]), alias.tip);
    let fresh = Repository::open(&path).unwrap();
    assert_eq!(fresh.branch, repo.branch);
    assert_eq!(fresh.head, repo.head);
    assert!(branch(&fresh, "alias").upstream.is_none());
    assert_eq!(routes, Routes::read(&fresh).unwrap());
}

#[test]
fn merged_deletion_respects_gits_separate_upstream_refusal() {
    let (_dir, path, _) = setup();
    git(&path, &["push", "origin", "main:trunk"]);
    git(
        &path,
        &[
            "branch",
            "--set-upstream-to",
            "origin/trunk",
            "feature/share",
        ],
    );
    merge(&path);
    let repo = Repository::open(&path).unwrap();
    let share = branch(&repo, "feature/share");
    let target = branch(&repo, "main");
    assert_eq!(
        repo.review_deletion(share, target).unwrap().outside.count,
        0
    );
    assert!(repo.delete_branch(share, target).is_err());
    assert_eq!(git(&path, &["rev-parse", &share.name]), share.tip);
}

#[test]
fn remote_cleanup_refuses_ambiguous_mappings_and_late_record_updates() {
    let (_dir, path, remote) = setup();
    git(&remote, &["branch", "-D", "feature/share"]);
    let repo = Repository::open(&path).unwrap();
    let access = access(&repo);
    let rows = access.preview_prune(&repo).unwrap();
    git(&path, &["update-ref", &rows[0].name, "main"]);
    assert!(access.prune(&repo, &rows).is_err());
    assert_eq!(
        git(&path, &["rev-parse", &rows[0].name]),
        repo.head.as_deref().unwrap()
    );
    // Modern Git prevents overlaps via remote add. A manually edited or
    // older configuration can still contain both mappings.
    git(
        &path,
        &["config", "remote.origin/team.url", remote.to_str().unwrap()],
    );
    git(
        &path,
        &[
            "config",
            "remote.origin/team.fetch",
            "+refs/heads/*:refs/remotes/origin/team/*",
        ],
    );
    let routes = Routes::read(&repo).unwrap();
    assert!(RemoteAccess::new(&routes, "origin", None, None).is_err());
    assert!(RemoteAccess::new(&routes, "origin/team", None, None).is_err());
    assert!(routes.fetch(&repo, "origin").is_err());
    assert!(routes.fetch(&repo, "origin/team").is_err());
    assert!(
        routes
            .destination(&repo, "origin", "team/main", None)
            .is_err()
    );
}
