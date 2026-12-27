use luxogit_core::{Ref, Repository, WorktreeInUse, branch_admin::RemoteAccess, sync::Routes};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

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

fn access(repo: &Repository) -> RemoteAccess {
    RemoteAccess::new(&Routes::read(repo).unwrap(), "origin", None, None).unwrap()
}

fn merge(path: &Path) {
    git(path, &["merge", "--no-ff", "-m", "merged", "feature/share"]);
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
        .map(|r| &r.branch)
        .collect::<Vec<_>>();
    assert_eq!(
        eligible.iter().map(|r| r.short()).collect::<Vec<_>>(),
        ["moving", "ready"]
    );
    git(&path, &["branch", "-f", "moving", "feature/share"]);
    let results = eligible
        .iter()
        .map(|r| repo.delete_branch(r, main).is_ok())
        .collect::<Vec<_>>();
    assert_eq!(results, [false, true]);
    assert_eq!(
        git(&path, &["rev-parse", "moving"]),
        branch(&repo, "feature/share").tip
    );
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
}
