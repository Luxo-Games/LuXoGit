use luxogit_core::{
    ChangeSide, Repository, ResolutionSource,
    tools::{self, Access, Action, Flow, Sequence, Target},
};
use std::{fs, path::Path, process::Command};

mod support;

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim_end().into()
}
fn init(dir: &Path) -> Repository {
    fs::create_dir(dir).unwrap();
    fs::write(dir.join("readme"), "hello\n").unwrap();
    let empty = tools::initialize(dir, "main").unwrap();
    assert!(empty.head.is_none());
    assert_eq!(git(dir, &["status", "--short"]), "?? readme");
    assert!(tools::initialize(dir, "other").is_err());
    for (key, value) in [
        ("user.name", "Example"),
        ("user.email", "tests@example.org"),
        ("commit.gpgSign", "false"),
        ("core.autocrlf", "false"),
    ] {
        git(dir, &["config", key, value]);
    }
    git(
        dir,
        &[
            "config",
            "core.hooksPath",
            dir.join(".git/hooks").to_str().unwrap(),
        ],
    );
    change(dir, "readme", "hello");
    Repository::open(dir).unwrap()
}
fn change(dir: &Path, file: &str, content: &str) -> String {
    fs::write(dir.join(file), format!("{content}\n")).unwrap();
    git(dir, &["add", "--", file]);
    git(dir, &["commit", "-m", content]);
    git(dir, &["rev-parse", "HEAD"])
}
fn apply(repo: &Repository, action: Action) -> String {
    action.review(repo).unwrap().apply(repo).unwrap()
}

fn reference_hook(repo: &Repository) {
    let hooks = repo.root.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let script = hooks.join("reference-transaction");
    fs::write(&script, "#!/bin/sh\necho ran >> .git/hook-log\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(script, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn worktree_removal_ignores_status_branch_but_not_ignored_files() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = init(&tmp.path().join("repo"));
    let other = tmp.path().join("linked");
    git(
        &repo.root,
        &["worktree", "add", "-b", "topic", other.to_str().unwrap()],
    );
    let remove = Action::RemoveWorktree(other.clone());
    for detached in [false, true] {
        if detached {
            git(&other, &["switch", "--detach"]);
        }
        for value in ["false", "true"] {
            git(&other, &["config", "status.branch", value]);
            remove.clone().review(&repo).unwrap();
            assert_eq!(git(&other, &["config", "status.branch"]), value);
        }
    }
    let git_dir = git(&other, &["rev-parse", "--absolute-git-dir"]);
    let marker = Path::new(&git_dir).join("MERGE_HEAD");
    fs::write(&marker, repo.head.as_deref().unwrap()).unwrap();
    assert!(remove.clone().review(&repo).is_err());
    fs::remove_file(marker).unwrap();
    fs::create_dir_all(repo.root.join(".git/info")).unwrap();
    fs::write(repo.root.join(".git/info/exclude"), "ignored\n").unwrap();
    fs::write(other.join("ignored"), "keep").unwrap();
    assert!(remove.clone().review(&repo).is_err());
    fs::remove_file(other.join("ignored")).unwrap();
    apply(&repo, remove);
    assert!(!other.exists());
    assert_eq!(git(&repo.root, &["config", "status.branch"]), "true");
}

#[test]
fn removing_a_detached_worktree_requires_a_retained_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = init(&tmp.path().join("repo"));
    let base = repo.head.unwrap();
    let main = change(&repo.root, "main", "main work");
    let repo = Repository::open(&repo.root).unwrap();
    let other = tmp.path().join("linked");
    git(
        &repo.root,
        &[
            "worktree",
            "add",
            "--detach",
            other.to_str().unwrap(),
            &base,
        ],
    );
    let tip = change(&other, "readme", "unreferenced");
    // The branch only appears to contain the detached tip via this graft.
    let grafts = repo.root.join(".git/info/grafts");
    let fake = format!("{main} {base} {tip}\n");
    fs::create_dir_all(repo.root.join(".git/info")).unwrap();
    fs::write(&grafts, &fake).unwrap();
    let action = Action::RemoveWorktree(other.clone());
    let registered = tools::worktrees(&repo).unwrap();
    let reflog = git(&other, &["reflog", "--format=%H %gs"]);
    let check = || {
        assert_eq!(tools::worktrees(&repo).unwrap(), registered);
        assert_eq!(git(&other, &["rev-parse", "HEAD"]), tip);
        assert_eq!(git(&other, &["reflog", "--format=%H %gs"]), reflog);
        assert_eq!(
            fs::read_to_string(other.join("readme")).unwrap(),
            "unreferenced\n"
        );
    };
    let error = action.clone().review(&repo).err().unwrap();
    assert!(error.to_string().contains("Create a branch"), "{error}");
    check();
    git(&repo.root, &["branch", "keep", &tip]);
    let reviewed = action.clone().review(&repo).unwrap();
    assert!(reviewed.summary().contains("refs/heads/keep"));
    git(&repo.root, &["update-ref", "-d", "refs/heads/keep", &tip]);
    let error = reviewed.apply(&repo).unwrap_err();
    assert!(error.to_string().contains("Create a branch"), "{error}");
    check();
    git(&repo.root, &["tag", "retained", &tip]);
    let reviewed = action.review(&repo).unwrap();
    assert!(reviewed.summary().contains("refs/tags/retained"));
    assert!(!reviewed.summary().contains("The branch stays"));
    reviewed.apply(&repo).unwrap();
    assert!(!other.exists());
    assert_eq!(git(&repo.root, &["rev-parse", "refs/tags/retained"]), tip);
    assert_eq!(fs::read_to_string(grafts).unwrap(), fake);
}

#[test]
fn hook_review_preserves_ignored_file_created_while_approving_worktree_removal() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = init(&tmp.path().join("repo"));
    let other = tmp.path().join("linked");
    git(
        &repo.root,
        &["worktree", "add", "-b", "topic", other.to_str().unwrap()],
    );
    fs::create_dir_all(repo.root.join(".git/info")).unwrap();
    fs::write(repo.root.join(".git/info/exclude"), "local.cache\n").unwrap();
    reference_hook(&repo);
    let plan = Action::RemoveWorktree(other.clone()).review(&repo).unwrap();
    let ignored = other.join("local.cache");
    let (result, _) = luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "reference-transaction");
            fs::write(&ignored, "keep me")
        },
        || plan.apply(&repo),
    );
    assert!(result.is_err(), "{result:?}");
    assert_eq!(
        fs::read_to_string(other.join("local.cache")).unwrap(),
        "keep me"
    );
    assert_eq!(git(&other, &["branch", "--show-current"]), "topic");
}

#[test]
fn hook_review_preserves_replaced_remote_and_tracking_refs() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = init(&tmp.path().join("repo"));
    git(
        &repo.root,
        &["remote", "add", "origin", "https://example.org/old.git"],
    );
    git(
        &repo.root,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    reference_hook(&repo);
    let plan = Action::RemoveRemote("origin".into()).review(&repo).unwrap();
    let root = repo.root.clone();
    let replacement = "https://example.org/new.git";
    let (result, _) = luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "reference-transaction");
            git(&root, &["config", "remote.origin.url", replacement]);
            Ok(())
        },
        || plan.apply(&repo),
    );
    assert!(result.is_err(), "{result:?}");
    assert_eq!(
        git(&repo.root, &["remote", "get-url", "origin"]),
        replacement
    );
    assert_eq!(
        git(&repo.root, &["rev-parse", "refs/remotes/origin/main"]),
        repo.head.unwrap()
    );
    assert!(!repo.root.join(".git/hook-log").exists());
}

#[test]
fn hook_review_rechecks_head_after_permission_even_if_the_snapshot_is_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = init(&tmp.path().join("repo"));
    git(&repo.root, &["branch", "other"]);
    git(&repo.root, &["tag", "keep"]);
    reference_hook(&repo);
    let plan = Action::DeleteTag("keep".into()).review(&repo).unwrap();
    let root = repo.root.clone();
    let (result, _) = luxogit_core::with_hook_permissions(
        move |_| {
            git(
                &root,
                &["-c", "core.hooksPath=.git/empty", "switch", "other"],
            );
            Ok(())
        },
        || plan.apply(&repo),
    );
    assert!(result.unwrap_err().to_string().contains("HEAD changed"));
    assert_eq!(git(&repo.root, &["branch", "--show-current"]), "other");
    assert_eq!(
        git(&repo.root, &["rev-parse", "refs/tags/keep"]),
        repo.head.unwrap()
    );
}

#[test]
fn hook_review_export_bypasses_blocked_ref_hook_but_tag_creation_does_not() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = init(&tmp.path().join("repo"));
    fs::write(repo.root.join("readme"), "export this\n").unwrap();
    git(&repo.root, &["add", "readme"]);
    reference_hook(&repo);
    let output = tmp.path().join("staged.patch");
    let export = Action::Export {
        path: output.clone(),
        commit: None,
        file: "readme".into(),
    };
    let tag = Action::Tag {
        name: "blocked".into(),
        commit: repo.head.clone().unwrap(),
        message: String::new(),
    };
    let prompts = std::rc::Rc::new(std::cell::Cell::new(0));
    let calls = prompts.clone();
    luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "reference-transaction");
            calls.set(calls.get() + 1);
            Err(std::io::Error::other("blocked"))
        },
        || {
            apply(&repo, export);
            assert_eq!(prompts.get(), 0);
            assert!(
                fs::read_to_string(&output)
                    .unwrap()
                    .contains("+export this")
            );
            assert_eq!(
                tag.review(&repo)
                    .unwrap()
                    .apply(&repo)
                    .unwrap_err()
                    .to_string(),
                "blocked"
            );
        },
    );
    assert_eq!(prompts.get(), 1);
    assert!(git(&repo.root, &["tag", "--list", "blocked"]).is_empty());
    assert!(!repo.root.join(".git/hook-log").exists());
}

fn access(remote: &Path) -> Access {
    Access {
        name: "origin".into(),
        endpoint: remote.to_str().unwrap().into(),
        ..Default::default()
    }
}

#[test]
fn failed_signer_keeps_the_index_and_an_ephemeral_ssh_identity_can_sign() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let repo = init(&p);
    git(&p, &["config", "gpg.format", "ssh"]);
    git(&p, &["config", "gpg.ssh.program", "ssh-keygen"]);
    fs::write(p.join("readme"), "signed\n").unwrap();
    git(&p, &["add", "readme"]);
    let key = tmp.path().join("ephemeral");
    let action = Action::Sign {
        key: key.to_str().unwrap().into(),
        message: "Sign this change".into(),
    };
    assert!(action.clone().review(&repo).unwrap().apply(&repo).is_err());
    assert_eq!(git(&p, &["show", ":readme"]), "signed");
    assert_eq!(
        git(&p, &["rev-parse", "HEAD"]),
        *repo.head.as_ref().unwrap()
    );
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .status();
    if matches!(&status,Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
        return;
    }
    assert!(status.unwrap().success());
    let allowed = tmp.path().join("allowed");
    fs::write(
        &allowed,
        format!(
            "tests@example.org {}",
            fs::read_to_string(key.with_extension("pub")).unwrap()
        ),
    )
    .unwrap();
    git(
        &p,
        &[
            "config",
            "gpg.ssh.allowedSignersFile",
            allowed.to_str().unwrap(),
        ],
    );
    let receipt = apply(&repo, action);
    assert!(receipt.contains("Signature status   G"), "{receipt}");
    assert!(git(&p, &["status", "--short"]).is_empty());
}

#[test]
fn git_flow_finishes_on_the_destination_or_switches_to_it_and_keeps_the_feature() {
    for on_destination in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("repo");
        let base = init(&p).head.unwrap();
        git(&p, &["switch", "-c", "feature/docs"]);
        change(&p, "a", "first");
        let topic = change(&p, "b", "second");
        if on_destination {
            git(&p, &["switch", "main"]);
        }
        let repo = Repository::open(&p).unwrap();
        let plan = finish_flow(false).review(&repo).unwrap();
        assert!(plan.summary().contains(&base) && plan.summary().contains(&topic));
        let receipt = plan.apply(&repo).unwrap();
        assert!(receipt.contains("kept the source branch"));
        assert_eq!(git(&p, &["branch", "--show-current"]), "main");
        for name in ["main", "feature/docs"] {
            assert_eq!(git(&p, &["rev-parse", name]), topic);
        }
        assert!(git(&p, &["status", "--short"]).is_empty());
    }
}

fn finish_flow(release: bool) -> Action {
    Action::Flow(Flow {
        develop: if release { "develop" } else { "main" }.into(),
        production: "main".into(),
        prefix: if release { "release/" } else { "feature/" }.into(),
        name: if release { "1.2" } else { "docs" }.into(),
        release,
        finish: true,
    })
}

#[test]
fn git_flow_refuses_a_moved_source_or_destination_and_preserves_late_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    git(&p, &["switch", "-c", "feature/docs"]);
    let topic = change(&p, "a", "feature");
    git(&p, &["switch", "main"]);
    let repo = Repository::open(&p).unwrap();
    let plan = finish_flow(false).review(&repo).unwrap();
    git(&p, &["branch", "-f", "feature/docs", "main"]);
    assert!(plan.apply(&repo).is_err());
    assert_eq!(git(&p, &["rev-parse", "main"]), base);
    git(&p, &["branch", "-f", "feature/docs", &topic]);

    let plan = finish_flow(false).review(&repo).unwrap();
    fs::write(p.join("readme"), "late edit").unwrap();
    assert!(plan.apply(&repo).is_err());
    assert_eq!(fs::read_to_string(p.join("readme")).unwrap(), "late edit");
    assert_eq!(git(&p, &["rev-parse", "main"]), base);
    fs::write(p.join("readme"), "hello\n").unwrap();
    git(&p, &["switch", "feature/docs"]);
    let repo = Repository::open(&p).unwrap();
    let plan = finish_flow(false).review(&repo).unwrap();
    git(&p, &["branch", "-f", "main", &topic]);
    assert!(plan.apply(&repo).is_err());
    assert_eq!(git(&p, &["branch", "--show-current"]), "feature/docs");
    assert_eq!(git(&p, &["rev-parse", "main"]), topic);
}

#[test]
fn git_flow_rechecks_the_source_after_checkout_hook_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["switch", "-c", "feature/docs"]);
    change(&p, "a", "feature");
    git(&p, &["switch", "-c", "other", "main"]);
    let repo = Repository::open(&p).unwrap();
    support::install_hook(&p, "post-checkout", "echo ran > .git/hook-log");
    let plan = || finish_flow(false).review(&repo).unwrap();
    assert!(
        plan()
            .apply(&repo)
            .unwrap_err()
            .to_string()
            .contains("post-checkout")
    );
    let checkout = p.clone();
    let (result, _) = luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "post-checkout");
            git(&checkout, &["branch", "-f", "feature/docs", "main"]);
            Ok(())
        },
        || plan().apply(&repo),
    );
    assert!(result.is_err());
    assert!(!p.join(".git/hook-log").exists());
    assert_eq!(git(&p, &["branch", "--show-current"]), "other");
}

#[test]
fn git_flow_rechecks_dirty_targets_even_when_the_topic_is_already_merged() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    git(&p, &["switch", "-c", "feature/docs"]);
    let repo = Repository::open(&p).unwrap();
    let plan = finish_flow(false).review(&repo).unwrap();
    support::install_hook(&p, "post-checkout", "echo local > readme");
    let (result, _) = luxogit_core::with_hook_permissions(|_| Ok(()), || plan.apply(&repo));
    let error = result.unwrap_err().to_string();
    assert!(
        error.contains("stopped at main") && error.contains("Unstaged changes"),
        "{error}"
    );
    assert_eq!(git(&p, &["rev-parse", "main"]), base);
    assert_eq!(
        fs::read_to_string(p.join("readme")).unwrap().trim(),
        "local"
    );
}

#[test]
fn git_flow_fast_forward_requires_merge_hook_consent_and_rechecks_after_the_write() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    git(&p, &["switch", "-c", "feature/docs"]);
    let topic = change(&p, "a", "feature");
    git(&p, &["switch", "main"]);
    let repo = Repository::open(&p).unwrap();
    let plan = || finish_flow(false).review(&repo).unwrap();
    support::install_hook(
        &p,
        "post-merge",
        "git update-ref refs/heads/feature/docs HEAD^",
    );
    assert!(
        plan()
            .apply(&repo)
            .unwrap_err()
            .to_string()
            .contains("post-merge")
    );
    assert_eq!(git(&p, &["rev-parse", "main"]), base);
    assert_eq!(git(&p, &["rev-parse", "feature/docs"]), topic);
    let file = p.join("readme");
    let (result, _) = luxogit_core::with_hook_permissions(
        move |_| fs::write(&file, "edited while waiting"),
        || plan().apply(&repo),
    );
    assert!(result.is_err());
    assert_eq!(git(&p, &["rev-parse", "main"]), base);
    assert_eq!(
        fs::read_to_string(p.join("readme")).unwrap(),
        "edited while waiting"
    );
    fs::write(p.join("readme"), "hello\n").unwrap();
    let (result, _) = luxogit_core::with_hook_permissions(|_| Ok(()), || plan().apply(&repo));
    let error = result.unwrap_err().to_string();
    assert!(
        error.contains("feature/docs") && error.contains(&topic),
        "{error}"
    );
    assert_eq!(git(&p, &["rev-parse", "main"]), topic);
    assert_eq!(git(&p, &["rev-parse", "feature/docs"]), base);
}

#[test]
fn git_flow_stops_when_a_post_merge_hook_switches_to_the_topic_at_the_same_tip() {
    for (release, destination) in [(false, "main"), (true, "main"), (true, "develop")] {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("repo");
        let base = init(&p).head.unwrap();
        let topic = if release {
            "release/1.2"
        } else {
            "feature/docs"
        };
        if release {
            git(&p, &["branch", "develop"]);
        }
        git(&p, &["switch", "-c", topic]);
        let tip = change(&p, "notes", "topic");
        git(&p, &["switch", "main"]);
        let repo = Repository::open(&p).unwrap();
        let plan = finish_flow(release).review(&repo).unwrap();
        support::install_hook(
            &p,
            "post-merge",
            &format!(
                r#"
if test "$(git symbolic-ref HEAD)" = refs/heads/{destination}; then
    git switch -q -- {topic}
fi"#
            ),
        );
        let (result, warnings) = luxogit_core::with_hook_permissions(
            |hook| {
                assert_eq!(hook.name, "post-merge");
                Ok(())
            },
            || plan.apply(&repo),
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(git(&p, &["branch", "--show-current"]), topic);
        for name in ["HEAD", topic, destination] {
            assert_eq!(git(&p, &["rev-parse", name]), tip);
        }
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains(&format!("stopped at {destination}")) && error.contains("HEAD changed"),
            "{error}"
        );
        assert!(!error.contains("Integrated"), "{error}");
        if destination == "develop" {
            assert!(error.contains("Created tag 1.2"), "{error}");
            assert_eq!(git(&p, &["rev-parse", "refs/tags/1.2^{}"]), tip);
        } else if release {
            assert_eq!(git(&p, &["rev-parse", "develop"]), base);
            assert!(git(&p, &["tag", "--list"]).is_empty());
        }
    }
}

#[test]
fn git_flow_distinguishes_a_same_tip_checkout_switch_from_changed_merge_parents() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    git(&p, &["branch", "develop"]);
    git(&p, &["switch", "-c", "release/1.2"]);
    let topic = change(&p, "notes", "topic");
    git(&p, &["switch", "main"]);
    let previous = change(&p, "production", "independent");
    let repo = Repository::open(&p).unwrap();
    let plan = finish_flow(true).review(&repo).unwrap();
    // Keep the new merge commit and its parents intact. Only the name
    // checked out at that commit changes.
    support::install_hook(
        &p,
        "post-merge",
        "git update-ref refs/heads/same-tip HEAD && git symbolic-ref HEAD refs/heads/same-tip",
    );
    let (result, warnings) = luxogit_core::with_hook_permissions(|_| Ok(()), || plan.apply(&repo));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(git(&p, &["branch", "--show-current"]), "same-tip");
    assert_eq!(
        git(&p, &["rev-parse", "HEAD"]),
        git(&p, &["rev-parse", "main"])
    );
    assert_eq!(
        git(&p, &["log", "-1", "--format=%P"]),
        format!("{previous} {topic}")
    );
    assert_eq!(git(&p, &["rev-parse", "develop"]), base);
    assert!(git(&p, &["tag", "--list"]).is_empty());
    let error = result.unwrap_err().to_string();
    assert!(
        error.contains("stopped at main") && error.contains("HEAD changed"),
        "{error}"
    );
}

#[test]
fn git_flow_release_preserves_the_topic_and_updates_both_branches_and_tag() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["branch", "develop"]);
    let repo = Repository::open(&p).unwrap();
    let mut flow = Flow {
        develop: "develop".into(),
        production: "main".into(),
        prefix: "release/".into(),
        name: "1.2".into(),
        release: true,
        finish: false,
    };
    apply(&repo, Action::Flow(flow.clone()));
    let tip = change(&p, "notes", "release notes");
    flow.finish = true;
    let receipt = apply(&Repository::open(&p).unwrap(), Action::Flow(flow));
    assert!(
        receipt.contains("Created tag 1.2") && receipt.contains(&tip),
        "{receipt}"
    );
    assert_eq!(git(&p, &["branch", "--show-current"]), "develop");
    assert_eq!(git(&p, &["cat-file", "-t", "refs/tags/1.2"]), "tag");
    for rev in ["main", "develop", "release/1.2", "refs/tags/1.2^{}"] {
        assert_eq!(git(&p, &["rev-parse", rev]), tip);
    }
}

#[test]
fn git_flow_release_preserves_a_late_tag_and_reports_the_completed_production_step() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    git(&p, &["branch", "develop"]);
    git(&p, &["switch", "-c", "release/1.2"]);
    let tip = change(&p, "notes", "release");
    let repo = Repository::open(&p).unwrap();
    let plan = finish_flow(true).review(&repo).unwrap();
    support::install_hook(&p, "post-merge", "git update-ref refs/tags/1.2 HEAD^");
    let (result, _) = luxogit_core::with_hook_permissions(|_| Ok(()), || plan.apply(&repo));
    let error = result.unwrap_err().to_string();
    assert!(
        error.contains("stopped at tag 1.2")
            && error.contains(&format!("Finished main at {tip}"))
            && !error.contains("Created tag"),
        "{error}"
    );
    assert_eq!(git(&p, &["branch", "--show-current"]), "main");
    for name in ["main", "release/1.2"] {
        assert_eq!(git(&p, &["rev-parse", name]), tip);
    }
    for name in ["develop", "refs/tags/1.2"] {
        assert_eq!(git(&p, &["rev-parse", name]), base);
    }
}

#[test]
fn git_flow_release_keeps_the_worktree_handoff_when_development_is_in_use() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    let linked = tmp.path().join("linked");
    git(
        &p,
        &[
            "worktree",
            "add",
            "-b",
            "develop",
            linked.to_str().unwrap(),
            "main",
        ],
    );
    git(&p, &["switch", "-c", "release/1.2"]);
    let tip = change(&p, "notes", "release");
    let repo = Repository::open(&p).unwrap();
    let error = finish_flow(true)
        .review(&repo)
        .unwrap()
        .apply(&repo)
        .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("stopped at develop")
            && message.contains(&tip)
            && message.contains("Created tag 1.2"),
        "{message}"
    );
    let owner = error
        .get_ref()
        .unwrap()
        .downcast_ref::<luxogit_core::WorktreeInUse>()
        .unwrap();
    assert_eq!(owner.branch(), "develop");
    assert_eq!(owner.open().unwrap().head, Some(base));
    assert_eq!(git(&p, &["branch", "--show-current"]), "main");
    assert_eq!(git(&p, &["rev-parse", "refs/tags/1.2^{}"]), tip);
}

#[test]
fn git_flow_release_tags_the_production_merge_and_reports_a_later_development_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["switch", "-c", "develop"]);
    let development = change(&p, "readme", "development");
    git(&p, &["switch", "-c", "release/1.2", "main"]);
    let topic = change(&p, "readme", "release");
    git(&p, &["switch", "main"]);
    let production = change(&p, "production", "independent");
    let repo = Repository::open(&p).unwrap();
    let plan = finish_flow(true).review(&repo).unwrap();
    let error = plan.apply(&repo).unwrap_err().to_string();
    let merged = git(&p, &["rev-parse", "main"]);
    assert_eq!(
        git(&p, &["log", "-1", "--format=%P", "main"]),
        format!("{production} {topic}")
    );
    assert!(
        error.contains("stopped at develop")
            && error.contains(&merged)
            && error.contains("Created tag 1.2"),
        "{error}"
    );
    assert_eq!(git(&p, &["rev-parse", "refs/tags/1.2^{}"]), merged);
    assert_eq!(git(&p, &["rev-parse", "release/1.2"]), topic);
    assert_eq!(git(&p, &["rev-parse", "develop"]), development);
    assert_eq!(git(&p, &["branch", "--show-current"]), "develop");
    assert!(git(&p, &["status", "--short"]).is_empty());
    assert!(!p.join(".git/MERGE_HEAD").exists());
}

#[test]
fn lfs_review_preserves_attributes_until_confirmation_and_detects_a_missing_object() {
    if !Command::new("git")
        .args(["lfs", "version"])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let repo = init(&p);
    let action = Action::External(tools::External::LfsTrack("*.sample".into()));
    let plan = action.review(&repo).unwrap();
    assert!(!p.join(".gitattributes").exists());
    plan.apply(&repo).unwrap();
    assert!(
        fs::read_to_string(p.join(".gitattributes"))
            .unwrap()
            .contains("*.sample filter=lfs")
    );
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 100\n",
        "a".repeat(64)
    );
    fs::write(p.join("sample.sample"), pointer).unwrap();
    git(&p, &["add", ".gitattributes", "sample.sample"]);
    assert!(
        tools::lfs_files(&repo)
            .unwrap()
            .contains("Missing in standard cache")
    );
}

#[test]
fn submodule_review_matches_one_raw_gitlink_with_or_without_path_quoting() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    let id = init(&root).head.unwrap();
    let names = ["lib-ü", "vendor/space here", "vendor/日本語 [1]"];
    let mut modules = String::new();
    for (i, path) in names.iter().enumerate() {
        modules.push_str(&format!(
            "[submodule \"lib{i}\"]\npath = {path}\nurl = https://example.invalid/lib{i}.git\n"
        ));
        git(
            &root,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{id},{path}"),
            ],
        );
    }
    fs::write(root.join(".gitmodules"), &modules).unwrap();
    git(&root, &["add", ".gitmodules"]);
    git(&root, &["commit", "-m", "Record gitlinks"]);
    let repo = Repository::open(&root).unwrap();
    let review =
        |path: &str| Action::External(tools::External::Submodule(path.into())).review(&repo);
    for value in ["true", "false"] {
        git(&root, &["config", "core.quotePath", value]);
        let config = fs::read(root.join(".git/config")).unwrap();
        for (i, path) in names.iter().enumerate() {
            let plan = review(path).unwrap();
            assert!(plan.summary().contains(&format!("160000 {id} 0\t{path}")));
            assert!(
                plan.summary()
                    .contains(&format!("https://example.invalid/lib{i}.git"))
            );
        }
        for path in [
            "readme",
            "vendor",
            "../lib-ü",
            "/outside",
            "vendor/../lib-ü",
        ] {
            assert!(review(path).is_err(), "{path}");
        }
        assert_eq!(fs::read(root.join(".git/config")).unwrap(), config);
    }
    modules
        .push_str("[submodule \"other\"]\npath = lib-ü\nurl = https://example.invalid/other.git\n");
    fs::write(root.join(".gitmodules"), modules).unwrap();
    assert!(review("lib-ü").is_err());
}

#[test]
fn submodule_update_reviews_the_gitlink_and_refuses_new_local_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    init(&root);
    let original = tmp.path().join("child");
    let base = init(&original).head.unwrap();
    let tip = change(&original, "local.cache", "recorded");
    git(
        &root,
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            original.to_str().unwrap(),
            "lib",
        ],
    );
    let child = root.join("lib");
    let url = "https://example.invalid/fixture/lib.git";
    git(&child, &["remote", "set-url", "origin", url]);
    fs::write(
        root.join(".gitmodules"),
        format!("[submodule \"lib\"]\n\tpath = lib\n\turl = {url}\n"),
    )
    .unwrap();
    git(&root, &["add", ".gitmodules", "lib"]);
    git(&root, &["commit", "-m", "Add library"]);
    git(&child, &["switch", "--detach", &base]);
    let repo = Repository::open(&root).unwrap();
    let action = Action::External(tools::External::Submodule("lib".into()));
    git(&child, &["config", "status.branch", "false"]);
    action.clone().review(&repo).unwrap();
    git(&child, &["config", "status.branch", "true"]);
    let plan = action.clone().review(&repo).unwrap();
    assert!(plan.summary().contains(&tip) && plan.summary().contains(&base));
    fs::write(child.join("readme"), "draft").unwrap();
    assert!(plan.apply(&repo).is_err());
    assert_eq!(fs::read_to_string(child.join("readme")).unwrap(), "draft");
    git(&child, &["restore", "readme"]);
    git(&child, &["config", "status.showUntrackedFiles", "no"]);
    let index = git(&child, &["write-tree"]);
    fs::create_dir_all(child.join(".git/info")).unwrap();
    fs::write(child.join(".git/info/exclude"), "local.cache\n").unwrap();
    for path in ["local.cache", "untracked"] {
        let plan = action.clone().review(&repo).unwrap();
        fs::write(child.join(path), "local work").unwrap();
        assert!(action.clone().review(&repo).is_err());
        assert!(plan.apply(&repo).is_err());
        assert_eq!(git(&child, &["rev-parse", "HEAD"]), base);
        assert_eq!(git(&child, &["write-tree"]), index);
        assert_eq!(git(&root, &["rev-parse", ":lib"]), tip);
        assert_eq!(fs::read(child.join(path)).unwrap(), b"local work");
        fs::remove_file(child.join(path)).unwrap();
    }
    apply(&repo, action);
    assert_eq!(git(&child, &["rev-parse", "HEAD"]), tip);
    assert_eq!(git(&child, &["config", "status.showUntrackedFiles"]), "no");
    assert_eq!(git(&child, &["config", "status.branch"]), "true");
}

#[test]
fn external_tools_receive_copies_and_merge_requires_an_unchanged_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    // A real process exercises the argument order and the lifetime of the
    // temporary files on both Windows and Unix without an installed GUI.
    let source = tmp.path().join("editor.rs");
    let program = tmp
        .path()
        .join(format!("test editor{}", std::env::consts::EXE_SUFFIX));
    fs::write(
        &source,
        r#"
        use std::{env, fs};
        fn main() {
            let args: Vec<_> = env::args_os().skip(1).collect();
            let read = |i: usize| fs::read_to_string(&args[i]).unwrap();
            if args.len() == 2 {
                assert_eq!((read(0), read(1)), ("hello\n".into(), "ours\n".into()));
                fs::write(&args[1], "on a copy").unwrap();
            } else {
                assert_eq!(read(0), "hello\n");
                assert_eq!(read(1), "ours\n");
                assert_eq!(read(2), "theirs\n");
                assert!(read(3).contains("<<<<<<<"));
                fs::write(&args[3], "resolved\n").unwrap();
            }
        }"#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .arg(&source)
            .arg("-o")
            .arg(&program)
            .status()
            .unwrap()
            .success()
    );
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["switch", "-c", "incoming"]);
    change(&p, "readme", "theirs");
    git(&p, &["switch", "main"]);
    change(&p, "readme", "ours");
    let repo = Repository::open(&p).unwrap();
    let result = apply(
        &repo,
        Action::External(tools::External::Diff {
            program: program.clone(),
            file: "readme".into(),
            old: "HEAD^".into(),
            new: "HEAD".into(),
        }),
    );
    assert!(result.ends_with('0'), "{result}");
    assert_eq!(fs::read_to_string(p.join("readme")).unwrap(), "ours\n");
    let merge = Command::new("git")
        .current_dir(&p)
        .args(["-c", "rerere.enabled=false", "merge", "incoming"])
        .output()
        .unwrap();
    assert_eq!(merge.status.code(), Some(1));
    let conflict = p.join("readme");
    let original = fs::read(&conflict).unwrap();
    let stages = git(&p, &["ls-files", "-u"]);
    let open = || tools::MergeResult::open(&repo, &program, Path::new("readme")).unwrap();
    let preview = open();
    assert_eq!(preview.text, "resolved\n");
    drop(preview);
    assert_eq!(fs::read(&conflict).unwrap(), original);
    let stale = open();
    fs::write(&conflict, "another editor\n").unwrap();
    assert!(stale.save(&repo).is_err());
    assert_eq!(fs::read_to_string(&conflict).unwrap(), "another editor\n");
    fs::write(&conflict, original).unwrap();
    open().save(&repo).unwrap();
    assert_eq!(fs::read_to_string(&conflict).unwrap(), "resolved\n");
    assert_eq!(git(&p, &["ls-files", "-u"]), stages);
}

#[test]
fn custom_program_uses_the_worktree_and_reports_its_status() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = init(&tmp.path().join("repo"));
    let action = tools::External::Custom {
        name: "Test list".into(),
        program: std::env::current_exe().unwrap(),
        args: vec!["--list".into()],
    };
    let plan = Action::External(action).review(&repo).unwrap();
    assert!(plan.summary().contains(&repo.root.display().to_string()));
    assert!(
        plan.apply(&repo)
            .unwrap()
            .contains("custom_program_uses_the_worktree")
    );
}

#[test]
fn init_identity_remote_and_tag_lifecycle() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let repo = init(&p);
    let server = tmp.path().join("server");
    git(
        tmp.path(),
        &["init", "--bare", "-b", "main", server.to_str().unwrap()],
    );
    let access = access(&server);
    apply(
        &repo,
        Action::Identity(Some(("Folio".into(), "folio@example.org".into()))),
    );
    assert!(tools::identity(&repo).unwrap().contains("Folio"));
    apply(
        &repo,
        Action::AddRemote("local".into(), access.endpoint.clone()),
    );
    apply(&repo, Action::RenameRemote("local".into(), "origin".into()));
    apply(
        &repo,
        Action::EditRemote("origin".into(), access.endpoint.clone()),
    );
    for (name, msg) in [("snapshot", ""), ("v1", "First release")] {
        apply(
            &repo,
            Action::Tag {
                name: name.into(),
                commit: "HEAD".into(),
                message: msg.into(),
            },
        );
        assert_eq!(
            git(&p, &["cat-file", "-t", name]),
            if msg.is_empty() { "commit" } else { "tag" }
        );
    }
    let publish = |target| Action::Publish {
        access: access.clone(),
        target,
    };
    apply(&repo, publish(Target::PushTag("v1".into())));
    apply(&repo, Action::DeleteTag("v1".into()));
    assert_eq!(git(&server, &["tag"]), "v1");
    apply(&repo, publish(Target::DeleteTag("v1".into())));
    assert_eq!(git(&server, &["tag"]), "");
    assert_eq!(git(&p, &["tag"]), "snapshot");
    apply(&repo, Action::RemoveRemote("origin".into()));
    assert!(git(&p, &["remote"]).is_empty());
    apply(&repo, Action::Identity(None));
    assert!(
        !tools::identity(&repo)
            .unwrap()
            .contains("folio@example.org")
    );
}

#[test]
fn annotated_tags_keep_the_reviewed_message_and_target() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let target = init(&p).head.unwrap();
    git(&p, &["branch", "release"]);
    change(&p, "next", "later");
    let repo = Repository::open(&p).unwrap();
    let tag = |name: &str, message: &str| Action::Tag {
        name: name.into(),
        commit: "release".into(),
        message: message.into(),
    };
    for (name, prefix, message) in [
        ("heading", "#", "# Release notes\n\nFixes dark mode\n#125"),
        ("issue", "#", "#125"),
        ("custom", "!", "!Important\n\nBody"),
        ("plain", "!", "First line\nSecond line"),
    ] {
        git(&p, &["config", "core.commentChar", prefix]);
        let plan = tag(name, message).review(&repo).unwrap();
        assert!(plan.summary().contains(message));
        plan.apply(&repo).unwrap();
        let object = git(&p, &["cat-file", "tag", &format!("refs/tags/{name}")]);
        assert!(object.starts_with(&format!("object {target}\ntype commit\ntag {name}\n")));
        assert_eq!(object.split_once("\n\n").unwrap().1, message);
        assert_eq!(git(&p, &["config", "core.commentChar"]), prefix);
    }
    assert!(tag("issue", "replacement").review(&repo).is_err());
    apply(&repo, tag("light", ""));
    assert_eq!(git(&p, &["rev-parse", "refs/tags/light"]), target);
    let stale = tag("moved", "#125").review(&repo).unwrap();
    git(&p, &["branch", "-f", "release", "HEAD"]);
    assert!(stale.apply(&repo).is_err());
    assert_eq!(git(&p, &["tag", "--list", "moved"]), "");
}

// A adds readme, B adds only b, and C adds only c. In the clone B appears
// parentless. Use an unrelated destination to make any extra addition visible.
fn shallow_history(dir: &Path) -> (Repository, [String; 3]) {
    let source = dir.join("source");
    let a = init(&source).head.unwrap();
    let b = change(&source, "b", "second");
    let c = change(&source, "c", "third");
    git(
        dir,
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "--no-local",
            "--no-single-branch",
            "--depth=2",
            source.to_str().unwrap(),
            "copy",
        ],
    );
    let copy = dir.join("copy");
    for (key, value) in [
        ("user.name", "Example"),
        ("user.email", "tests@example.org"),
        ("commit.gpgSign", "false"),
    ] {
        git(&copy, &["config", key, value]);
    }
    git(&copy, &["switch", "--orphan", "destination"]);
    change(&copy, "destination", "untouched");
    assert_eq!(git(&copy, &["log", "-1", "--format=%P", &b]), "");
    (Repository::open(&copy).unwrap(), [a, b, c])
}

#[test]
fn shallow_sequence_rejects_a_hidden_parent_anywhere_and_rechecks_before_writing() {
    let tmp = tempfile::tempdir().unwrap();
    let (repo, [a, b, c]) = shallow_history(tmp.path());
    let p = &repo.root;
    let sequence = |ids| Action::Sequence(Sequence::CherryPick(ids));
    let picks = sequence(vec![b.clone(), c.clone()]);
    let index = fs::read(p.join(".git/index")).unwrap();
    // Both graph IDs and the typed revisions accepted in Repository tools.
    for action in [picks.clone(), sequence(vec!["main".into(), "main~".into()])] {
        let err = action.review(&repo).err().unwrap();
        assert!(err.to_string().contains("--deepen"), "{err}");
    }
    git(p, &["fetch", "--unshallow", "origin"]);
    sequence(vec![a, b]).review(&repo).unwrap(); // a genuine root
    let plan = picks.clone().review(&repo).unwrap();
    git(p, &["fetch", "--depth=2", "origin"]);
    let err = plan.apply(&repo).unwrap_err();
    assert!(err.to_string().contains("--deepen"), "{err}");
    assert_eq!(
        git(p, &["rev-parse", "HEAD"]),
        repo.head.as_deref().unwrap()
    );
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(git(p, &["status", "--short"]), "");
    assert!(!p.join(".git/sequencer").exists());
    assert!(!p.join(".git/CHERRY_PICK_HEAD").exists());

    git(p, &["fetch", "--deepen=1", "origin"]);
    apply(&repo, picks);
    assert_eq!(
        git(p, &["ls-tree", "--name-only", "HEAD"]),
        "b\nc\ndestination"
    );
    assert_eq!(git(p, &["log", "-2", "--format=%s"]), "third\nsecond");
}

#[test]
fn shallow_patch_export_requires_the_actual_parent_even_for_one_path() {
    let tmp = tempfile::tempdir().unwrap();
    let (repo, [a, b, _]) = shallow_history(tmp.path());
    let p = &repo.root;
    let path = tmp.path().join("export.patch");
    let export = |id: &str, file: &str| Action::Export {
        path: path.clone(),
        commit: Some(id.into()),
        file: file.into(),
    };
    for file in ["", "b", "readme"] {
        let err = export(&b, file).review(&repo).err().unwrap();
        assert!(err.to_string().contains("--deepen"), "{err}");
    }
    git(p, &["fetch", "--unshallow", "origin"]);
    let whole = export(&b, "").review(&repo).unwrap();
    let single = export(&b, "b").review(&repo).unwrap();
    git(p, &["fetch", "--depth=2", "origin"]);
    for plan in [whole, single] {
        let err = plan.apply(&repo).unwrap_err();
        assert!(err.to_string().contains("--deepen"), "{err}");
        assert!(!path.exists());
    }
    git(p, &["fetch", "--deepen=1", "origin"]);
    assert!(export(&b, "readme").review(&repo).is_err());
    let root = export(&a, "").review(&repo).unwrap();
    assert!(root.summary().contains("+hello"));
    apply(&repo, export(&b, ""));
    let patch = fs::read_to_string(path).unwrap();
    assert!(patch.contains("+second"));
    assert!(!patch.contains("readme"));
}

#[test]
fn merge_export_compares_against_the_first_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["switch", "-c", "topic"]);
    change(&p, "topic-file", "from topic");
    git(&p, &["switch", "main"]);
    change(&p, "main-file", "already on main");
    git(&p, &["merge", "--no-edit", "topic"]);
    let repo = Repository::open(&p).unwrap();
    for file in ["", "topic-file"] {
        let plan = Action::Export {
            path: tmp.path().join("merge.patch"),
            commit: repo.head.clone(),
            file: file.into(),
        }
        .review(&repo)
        .unwrap();
        assert!(plan.summary().contains("+from topic"));
        assert!(!plan.summary().contains("main-file"));
    }
}

#[test]
fn shallow_force_push_never_reviews_an_incomplete_displaced_set() {
    let tmp = tempfile::tempdir().unwrap();
    let (repo, ids) = shallow_history(tmp.path());
    let p = &repo.root;
    let force = Action::Publish {
        access: access(Path::new(&git(p, &["remote", "get-url", "origin"]))),
        target: Target::ForceBranch("main".into()),
    };
    let err = force.clone().review(&repo).err().unwrap();
    assert!(err.to_string().contains("--unshallow"), "{err}");
    git(p, &["fetch", "--unshallow", "origin"]);
    let plan = force.review(&repo).unwrap();
    for id in &ids {
        assert!(plan.summary().contains(id));
    }
    git(p, &["fetch", "--depth=2", "origin"]);
    let err = plan.apply(&repo).unwrap_err();
    assert!(err.to_string().contains("--unshallow"), "{err}");
    assert_eq!(
        git(&tmp.path().join("source"), &["rev-parse", "main"]),
        ids[2]
    );
}

#[test]
fn large_force_push_review_bounds_the_display_for_long_subjects() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let source = init(&p).head.unwrap();
    import_subjects(&p, &source, 8192, |n| {
        format!("{n:04} {}", "x".repeat(1019))
    });
    git(&p, &["switch", "-c", "replacement", &source]);
    git(&p, &["remote", "add", "origin", p.to_str().unwrap()]);
    let repo = Repository::open(&p).unwrap();
    let publish = Action::Publish {
        access: access(&p),
        target: Target::ForceBranch("main".into()),
    };
    let mut plan = publish.clone().review(&repo).unwrap();
    let size = plan.summary().len();
    let rows = plan.summary().lines().count();
    eprintln!("8,192 displaced commits, 1,024-byte subjects: {size} bytes, {rows} rows");
    assert!(size < 20 * 1024 && rows < 80);
    assert!(plan.summary().contains("8192"));
    assert!(plan.summary().contains("8192 xxx"));
    assert!(!plan.summary().contains("0001 xxx"));
    let page = plan.displaced_page().unwrap();
    assert_eq!((page.index, page.pages, page.total), (0, 128, 8192));
    let first = plan.summary().to_owned();
    let server = git(&p, &["rev-parse", "main"]);
    // A local graft that hides the server's parents must affect neither
    // the total in a fresh review nor the range in an existing one.
    fs::create_dir_all(p.join(".git/info")).unwrap();
    fs::write(p.join(".git/info/grafts"), format!("{server}\n")).unwrap();
    assert_eq!(publish.review(&repo).unwrap().summary(), first);
    git(&p, &["update-ref", "refs/heads/main", &source]);
    // Neither end of the range follows a branch when paging, even after
    // both branches have moved. The final confirmation must still fail.
    change(&p, "local", "new local tip");
    plan.show_displaced_page(127).unwrap();
    assert!(plan.summary().contains(&server) && plan.summary().contains(&source));
    assert!(plan.summary().contains("8129–8192 of 8192"));
    assert!(plan.summary().contains("0001 xxx"));
    assert!(!plan.summary().contains("0065 xxx"));
    assert!(plan.show_displaced_page(128).is_err());
    plan.show_displaced_page(0).unwrap();
    assert_eq!(plan.summary(), first);
    assert!(plan.apply(&repo).is_err());
    assert_eq!(git(&p, &["rev-parse", "main"]), source);
}

#[test]
fn force_push_uses_the_reviewed_lease_from_the_last_partial_page() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let source = init(&p).head.unwrap();
    import_steps(&p, &source, 65);
    let server = tmp.path().join("server");
    git(tmp.path(), &["init", "--bare", "-b", "main", "server"]);
    git(&p, &["remote", "add", "origin", server.to_str().unwrap()]);
    git(&p, &["push", "origin", "main"]);
    git(&p, &["switch", "-c", "replacement", &source]);
    let repo = Repository::open(&p).unwrap();
    let mut plan = Action::Publish {
        access: access(&server),
        target: Target::ForceBranch("main".into()),
    }
    .review(&repo)
    .unwrap();
    assert!(plan.summary().contains("1–64 of 65"));
    plan.show_displaced_page(1).unwrap();
    assert!(plan.summary().contains("65–65 of 65"));
    assert!(plan.summary().ends_with(" Step 1"));
    plan.apply(&repo).unwrap();
    assert_eq!(git(&server, &["rev-parse", "main"]), source);
}

#[test]
fn lease_stays_pinned_even_after_a_fetch() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let repo = init(&p);
    let server = tmp.path().join("server");
    git(
        tmp.path(),
        &["init", "--bare", "-b", "main", server.to_str().unwrap()],
    );
    let access = access(&server);
    apply(
        &repo,
        Action::AddRemote("origin".into(), access.endpoint.clone()),
    );
    git(&p, &["switch", "-c", "other"]);
    let old = change(&p, "remote", "first");
    git(&p, &["push", "origin", "HEAD:main"]);
    git(&p, &["switch", "main"]);
    let action = Action::Publish {
        access,
        target: Target::ForceBranch("main".into()),
    };
    let plan = action.clone().review(&repo).unwrap();
    assert!(plan.summary().contains(&old));
    git(&p, &["switch", "other"]);
    let competing = change(&p, "remote", "second");
    git(&p, &["push", "origin", "HEAD:main"]);
    git(&p, &["switch", "main"]);
    git(&p, &["fetch", "origin"]);
    assert!(plan.apply(&repo).is_err());
    assert_eq!(git(&server, &["rev-parse", "main"]), competing);
    apply(&repo, action);
    assert_eq!(git(&server, &["rev-parse", "main"]), repo.head.unwrap());
}

#[test]
fn linked_worktree_removal_rechecks_hidden_edits_in_the_target_index() {
    for (flags, tag) in [
        (&["--assume-unchanged"][..], "h"),
        (&["--skip-worktree"][..], "S"),
        (&["--skip-worktree", "--assume-unchanged"][..], "s"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init(&tmp.path().join("repo"));
        let other = tmp.path().join("linked");
        git(
            &repo.root,
            &["worktree", "add", "-b", "topic", other.to_str().unwrap()],
        );
        let name = "user notes.txt";
        let tip = change(&other, name, "original");
        let remove = Action::RemoveWorktree(other.clone());
        let plan = remove.clone().review(&repo).unwrap();
        for flag in flags {
            git(&other, &["update-index", flag, "--", name]);
        }
        fs::write(other.join(name), "private edit").unwrap();
        assert!(git(&other, &["status", "--short"]).is_empty());
        let registered = tools::worktrees(&repo).unwrap();
        let check = |error: std::io::Error| {
            let reason = error.to_string();
            assert!(reason.contains(name), "{reason}");
            for flag in flags {
                assert!(reason.contains(&flag[2..]), "{reason}");
            }
            assert_eq!(tools::worktrees(&repo).unwrap(), registered);
            assert_eq!(git(&repo.root, &["rev-parse", "refs/heads/topic"]), tip);
            assert_eq!(fs::read(other.join(name)).unwrap(), b"private edit");
            assert_eq!(
                git(&other, &["ls-files", "-v", "--", name]),
                format!("{tag} {name}")
            );
        };
        check(
            remove
                .review(&repo)
                .err()
                .expect("hidden edit passed review"),
        );
        check(plan.apply(&repo).unwrap_err());
    }
}

#[test]
fn linked_worktree_refuses_dirty_removal_and_patch_rechecks_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let repo = init(&p);
    let other = tmp.path().join("second checkout");
    git(&p, &["branch", "topic"]);
    apply(
        &repo,
        Action::AddWorktree {
            path: other.clone(),
            branch: "topic".into(),
        },
    );
    let target = Repository::open(&other).unwrap();
    let remove = Action::RemoveWorktree(other.clone());
    let deletion = remove.clone().review(&repo).unwrap();
    fs::write(p.join("readme"), "modified\n").unwrap();
    git(&p, &["add", "readme"]);
    let patch = tmp.path().join("sample.patch");
    apply(
        &repo,
        Action::Export {
            path: patch.clone(),
            file: "readme".into(),
            commit: None,
        },
    );
    let import = Action::Apply(patch.clone());
    let plan = import.clone().review(&target).unwrap();
    let original = fs::read(&patch).unwrap();
    fs::write(&patch, "invalid").unwrap();
    assert!(plan.apply(&target).is_err());
    fs::write(&patch, original).unwrap();
    apply(&target, import.clone());
    assert_eq!(
        fs::read_to_string(other.join("readme")).unwrap(),
        "modified\n"
    );
    assert!(import.review(&target).is_err());
    assert!(deletion.apply(&repo).is_err());
    git(&other, &["restore", "readme"]);
    git(&other, &["bisect", "start"]);
    assert!(remove.clone().review(&repo).is_err());
    git(&other, &["bisect", "reset"]);
    // A flag in the requesting checkout does not affect a clean target.
    git(&p, &["update-index", "--assume-unchanged", "--", "readme"]);
    apply(&repo, remove);
    assert!(!other.exists());
    assert_eq!(
        git(&p, &["rev-parse", "refs/heads/topic"]),
        target.head.unwrap()
    );
}

#[test]
fn patch_exports_round_trip_middle_edits_even_with_zero_display_context() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["config", "diff.context", "0"]);
    change(&p, "readme", "a\nb\nc\nd\ne");
    let patch = tmp.path().join("edit.patch");
    for edit in ["a\nb\nNEW\nc\nd\ne\n", "a\nb\nreplaced\nc\nd\ne\n"] {
        let before = fs::read(p.join("readme")).unwrap();
        fs::write(p.join("readme"), edit).unwrap();
        git(&p, &["add", "readme"]);
        let staged = git(&p, &["write-tree"]);
        let repo = Repository::open(&p).unwrap();
        // A third-party zero-context patch must not silently append the
        // insertion at EOF. The same guard applies to replacements.
        git(
            &p,
            &["diff", "--cached", "--output", patch.to_str().unwrap()],
        );
        fs::write(p.join("readme"), &before).unwrap();
        let err = Action::Apply(patch.clone()).review(&repo).err().unwrap();
        assert!(err.to_string().contains("context"), "{err}");
        fs::remove_file(&patch).unwrap();
        for committed in [false, true] {
            if committed {
                git(&p, &["commit", "-m", "Middle edit"]);
            }
            let repo = Repository::open(&p).unwrap();
            for file in ["", "readme"] {
                apply(
                    &repo,
                    Action::Export {
                        path: patch.clone(),
                        file: file.into(),
                        commit: committed.then(|| "HEAD".into()),
                    },
                );
                fs::write(p.join("readme"), &before).unwrap();
                apply(&repo, Action::Apply(patch.clone()));
                assert_eq!(fs::read(p.join("readme")).unwrap(), edit.as_bytes());
                assert_eq!(git(&p, &["write-tree"]), staged);
                fs::remove_file(&patch).unwrap();
            }
        }
    }
    assert_eq!(git(&p, &["config", "diff.context"]), "0");
}

#[test]
fn patch_review_keeps_whole_files_and_context_at_either_edge() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = init(&tmp.path().join("repo"));
    let p = &repo.root;
    let patch = tmp.path().join("edges.patch");
    let edges = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\n";
    change(p, "edges", edges.trim_end());
    let repo = Repository::open(p).unwrap();
    let changed = edges.replace('a', "first").replace('k', "last");
    fs::write(p.join("edges"), &changed).unwrap();
    fs::write(p.join("new"), "new mode 100755\nindex a..b 160000\n").unwrap();
    fs::remove_file(p.join("readme")).unwrap();
    git(p, &["add", "-A"]);
    apply(
        &repo,
        Action::Export {
            path: patch.clone(),
            commit: None,
            file: String::new(),
        },
    );
    git(
        p,
        &["restore", "--source=HEAD", "--staged", "--worktree", "."],
    );
    let index = git(p, &["write-tree"]);
    apply(&repo, Action::Apply(patch));
    assert_eq!(git(p, &["write-tree"]), index);
    assert_eq!(fs::read_to_string(p.join("edges")).unwrap(), changed);
    assert_eq!(
        fs::read_to_string(p.join("new")).unwrap(),
        "new mode 100755\nindex a..b 160000\n"
    );
    assert!(!p.join("readme").exists());
}

#[test]
fn patch_exports_preserve_gitlinks_and_worktree_apply_refuses_even_mixed_patches() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    let lib = p.join("lib");
    let child = tmp.path().join("child");
    let a = init(&child).head.unwrap();
    let b = change(&child, "readme", "second");
    git(
        &p,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--",
            child.to_str().unwrap(),
            "lib",
        ],
    );
    git(&lib, &["switch", "--detach", &a]);
    git(&p, &["add", "lib"]);
    git(&p, &["commit", "-m", "Record A"]);
    let base = git(&p, &["rev-parse", "HEAD"]);
    git(&lib, &["switch", "--detach", &b]);
    git(&p, &["add", "lib"]);
    let pointer_tree = git(&p, &["write-tree"]);
    let pointer_patch = tmp.path().join("pointer.patch");
    let mixed_patch = tmp.path().join("mixed.patch");
    let export = |path, commit, file: &str| Action::Export {
        path,
        commit,
        file: file.into(),
    };
    let repo = Repository::open(&p).unwrap();
    apply(&repo, export(pointer_patch.clone(), None, ""));
    fs::write(p.join("readme"), "changed\n").unwrap();
    git(&p, &["add", "readme"]);
    let mixed_tree = git(&p, &["write-tree"]);
    let verify = tmp.path().join("verify");
    git(
        &p,
        &[
            "worktree",
            "add",
            "--detach",
            verify.to_str().unwrap(),
            &base,
        ],
    );
    let verify_tree = |patch: &Path, expected: &str| {
        git(&verify, &["read-tree", &base]);
        git(&verify, &["apply", "--cached", patch.to_str().unwrap()]);
        assert_eq!(git(&verify, &["rev-parse", ":lib"]), b);
        assert_eq!(git(&verify, &["write-tree"]), expected);
    };
    verify_tree(&pointer_patch, &pointer_tree);
    for committed in [false, true] {
        if committed {
            git(&p, &["commit", "-m", "Update pointer and text"]);
        }
        let repo = Repository::open(&p).unwrap();
        for (format, ignore) in [("log", "none"), ("short", "all")] {
            git(&p, &["config", "diff.submodule", format]);
            git(&p, &["config", "diff.ignoreSubmodules", ignore]);
            for (file, tree) in [("lib", &pointer_tree), ("", &mixed_tree)] {
                let path = tmp
                    .path()
                    .join(format!("{format}-{committed}-{file}.patch"));
                apply(
                    &repo,
                    export(path.clone(), committed.then(|| "HEAD".into()), file),
                );
                verify_tree(&path, tree);
                if file.is_empty() {
                    fs::copy(path, &mixed_patch).unwrap();
                }
            }
            assert_eq!(git(&p, &["config", "diff.submodule"]), format);
            assert_eq!(git(&p, &["config", "diff.ignoreSubmodules"]), ignore);
            assert_eq!(git(&p, &["write-tree"]), mixed_tree);
            assert_eq!(git(&lib, &["rev-parse", "HEAD"]), b);
        }
    }

    git(&p, &["switch", "--detach", &base]);
    git(&lib, &["switch", "--detach", &a]);
    let repo = Repository::open(&p).unwrap();
    for patch in [pointer_patch, mixed_patch] {
        let err = Action::Apply(patch).review(&repo).err().unwrap();
        assert!(err.to_string().contains("submodule pointer"), "{err}");
        assert_eq!(git(&p, &["rev-parse", ":lib"]), a);
        assert_eq!(git(&lib, &["rev-parse", "HEAD"]), a);
        assert_eq!(fs::read(p.join("readme")).unwrap(), b"hello\n");
        assert_eq!(
            git(&p, &["status", "--short", "--ignore-submodules=none"]),
            ""
        );
    }
}

#[test]
fn patch_review_refuses_executable_bit_changes_ignored_by_the_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let repo = init(&p);
    git(&p, &["config", "core.filemode", "false"]);
    let index = git(&p, &["write-tree"]);
    git(&p, &["update-index", "--chmod=+x", "readme"]);
    let patch = tmp.path().join("mode.patch");
    apply(
        &repo,
        Action::Export {
            path: patch.clone(),
            commit: None,
            file: String::new(),
        },
    );
    git(&p, &["restore", "--staged", "readme"]);
    let err = Action::Apply(patch).review(&repo).err().unwrap();
    assert!(err.to_string().contains("executable bit"), "{err}");
    assert_eq!(git(&p, &["write-tree"]), index);
    assert_eq!(fs::read(p.join("readme")).unwrap(), b"hello\n");
    assert_eq!(git(&p, &["status", "--short"]), "");
}

#[test]
fn patch_export_checks_the_exact_byte_limit_again_before_creating_a_file() {
    const LIMIT: usize = 8 * 1024 * 1024;
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let repo = init(&p);
    git(&p, &["config", "core.bigFileThreshold", "16m"]);
    let stage = |size| {
        let mut contents = vec![b'x'; size];
        contents[size - 1] = b'\n';
        fs::write(p.join("readme"), contents).unwrap();
        git(&p, &["add", "readme"]);
    };
    // A single replacement line keeps the hunk header the same size.
    // Let Git determine the overhead for this repository's object format.
    stage(2);
    let diff = Command::new("git")
        .arg("-C")
        .arg(&p)
        .args([
            "diff",
            "--cached",
            "--binary",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ])
        .output()
        .unwrap();
    assert!(diff.status.success());
    let overhead = diff.stdout.len() - 2;
    let export = |path, commit| Action::Export {
        path,
        commit,
        file: "readme".into(),
    };
    for size in [LIMIT - 1, LIMIT] {
        stage(size - overhead);
        let file = tmp.path().join(format!("{size}.patch"));
        apply(&repo, export(file.clone(), None));
        assert_eq!(file.metadata().unwrap().len(), size as u64);
    }

    let output = tmp.path().join("unreviewed.patch");
    let plan = export(output.clone(), None).review(&repo).unwrap();
    stage(LIMIT + 1 - overhead);
    let check = |error: std::io::Error| {
        assert!(error.to_string().contains("8 MiB"), "{error}");
        assert!(!output.exists());
    };
    check(plan.apply(&repo).unwrap_err());
    check(export(output.clone(), None).review(&repo).err().unwrap());
    git(&p, &["commit", "-m", "Oversized patch"]);
    let repo = Repository::open(&p).unwrap();
    check(
        export(output.clone(), repo.head.clone())
            .review(&repo)
            .err()
            .unwrap(),
    );
}

fn import_steps(p: &Path, root: &str, count: usize) {
    import_subjects(p, root, count, |n| format!("Step {n}"));
}

fn import_subjects(p: &Path, root: &str, count: usize, subject: impl Fn(usize) -> String) {
    use std::{io::Write, process::Stdio};

    let mut import = Command::new("git")
        .arg("-C")
        .arg(p)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = import.stdin.take().unwrap();
    for n in 1..=count {
        let subject = subject(n);
        writeln!(
            input,
            "commit refs/heads/main\ncommitter Example <test@example.org> 1600000000 +0000\ndata {}\n{subject}",
            subject.len()
        ).unwrap();
        if n == 1 {
            writeln!(input, "from {root}").unwrap();
        }
        writeln!(input).unwrap();
    }
    drop(input);
    assert!(import.wait().unwrap().success());
}

#[test]
fn interactive_todo_preserves_each_revision_and_rejects_oversized_or_merged_ranges() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let root = init(&p).head.unwrap();
    import_steps(&p, &root, 4096);
    let repo = Repository::open(&p).unwrap();
    for count in [1, 255, 256] {
        let base = format!("HEAD~{count}");
        let expected = git(
            &p,
            &[
                "log",
                "--reverse",
                "--format=pick %H %s",
                &format!("{base}..HEAD"),
                "--",
            ],
        );
        let todo = tools::todo(&repo, &base).unwrap();
        assert_eq!(todo.lines().count(), count);
        assert_eq!(todo, expected);
    }
    for base in ["HEAD", "HEAD~257", &root] {
        let error = tools::todo(&repo, base).unwrap_err();
        assert!(error.to_string().contains("256 commits"), "{error}");
    }

    git(&p, &["switch", "-c", "topic"]);
    git(&p, &["commit", "--allow-empty", "-m", "Topic"]);
    git(&p, &["switch", "main"]);
    git(&p, &["merge", "--no-ff", "-m", "Join", "topic"]);
    let error = tools::todo(&Repository::open(&p).unwrap(), "HEAD~1").unwrap_err();
    assert!(error.to_string().contains("linear range"), "{error}");
}

#[test]
fn interactive_sequence_preserves_checkout_on_interruption_or_a_moved_base_during_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["branch", "start"]);
    let a = change(&p, "a", "first");
    let b = change(&p, "b", "second");
    let repo = Repository::open(&p).unwrap();
    reference_hook(&repo);
    let action = Action::Sequence(Sequence::Interactive {
        base: "start".into(),
        todo: format!("pick {b}\npick {a}"),
    });
    let index = fs::read(p.join(".git/index")).unwrap();
    let canceled = action.clone().review(&repo).unwrap();
    let (result, _) = luxogit_core::with_hook_permissions(
        |_| Err(std::io::ErrorKind::Interrupted.into()),
        || canceled.apply(&repo),
    );
    assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
    let plan = action.review(&repo).unwrap();
    let root = p.clone();
    let (result, _) = luxogit_core::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "reference-transaction");
            git(
                &root,
                &[
                    "-c",
                    "core.hooksPath=.git/no-hooks",
                    "branch",
                    "-f",
                    "start",
                    &a,
                ],
            );
            Ok(())
        },
        || plan.apply(&repo),
    );
    assert!(result.is_err(), "{result:?}");
    assert_eq!(
        git(&p, &["rev-parse", "start"]),
        git(&p, &["rev-parse", "HEAD~"])
    );
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), b);
    assert_eq!(git(&p, &["branch", "--show-current"]), "main");
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read_to_string(p.join("a")).unwrap(), "first\n");
    assert_eq!(fs::read_to_string(p.join("b")).unwrap(), "second\n");
    assert!(!p.join(".git/rebase-merge").exists());
    assert!(!p.join(".git/hook-log").exists());
}

#[test]
fn interactive_reorder_fixup_and_drop_only_the_reviewed_list() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    let a = change(&p, "a", "one");
    let b = change(&p, "b", "two");
    let c = change(&p, "c", "three");
    let repo = Repository::open(&p).unwrap();
    let action = |todo| {
        Action::Sequence(Sequence::Interactive {
            base: base.clone(),
            todo,
        })
    };
    assert!(
        action(format!("pick {a}\nexec {b}\ndrop {c}"))
            .review(&repo)
            .is_err()
    );
    let result = apply(&repo, action(format!("pick {b}\nfixup {a}\ndrop {c}")));
    assert_eq!(git(&p, &["log", "--format=%s"]), "two\nhello", "{result}");
    assert!(p.join("a").exists() && p.join("b").exists() && !p.join("c").exists());
}

#[test]
fn interactive_sequence_checks_the_base_and_kept_steps_but_not_dropped_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    let add = change(&p, "generated", "incoming");
    git(&p, &["rm", "generated"]);
    git(&p, &["commit", "-m", "remove"]);
    let remove = git(&p, &["rev-parse", "HEAD"]);
    let kept = change(&p, "kept", "kept");
    fs::create_dir_all(p.join(".git/info")).unwrap();
    fs::write(p.join(".git/info/exclude"), "generated\n").unwrap();
    fs::write(p.join("generated"), "local").unwrap();
    let repo = Repository::open(&p).unwrap();
    let run = |base: &str, todo| {
        Action::Sequence(Sequence::Interactive {
            base: base.into(),
            todo,
        })
        .review(&repo)
        .unwrap()
        .apply(&repo)
    };
    for (target, todo) in [
        (&base, format!("pick {add}\npick {remove}\npick {kept}")),
        (&add, format!("drop {remove}\npick {kept}")),
    ] {
        let err = run(target, todo).unwrap_err();
        assert!(err.to_string().contains("ignored file generated"), "{err}");
        assert_eq!(git(&p, &["rev-parse", "HEAD"]), kept);
    }
    run(&base, format!("drop {add}\ndrop {remove}\npick {kept}")).unwrap();
    assert_eq!(git(&p, &["log", "--format=%s"]), "kept\nhello");
    assert_eq!(fs::read_to_string(p.join("generated")).unwrap(), "local");
    assert_eq!(git(&p, &["status", "--short"]), "");
}

#[test]
fn reword_stop_can_amend_and_continue_or_abort() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    let a = change(&p, "a", "one");
    let b = change(&p, "b", "two");
    for abort in [true, false] {
        let repo = Repository::open(&p).unwrap();
        let pause = apply(
            &repo,
            Action::Sequence(Sequence::Interactive {
                base: base.clone(),
                todo: format!("reword {a}\npick {b}"),
            }),
        );
        assert!(pause.contains("Paused"), "{pause}");
        if !abort {
            apply(
                &Repository::open(&p).unwrap(),
                Action::Sequence(Sequence::AmendStop("updated".into())),
            );
        }
        apply(
            &Repository::open(&p).unwrap(),
            Action::Sequence(Sequence::Resume {
                rebase: true,
                abort,
            }),
        );
        if abort {
            assert_eq!(git(&p, &["rev-parse", "HEAD"]), b);
        }
    }
    assert_eq!(git(&p, &["log", "--format=%s"]), "two\nupdated\nhello");
}

fn review_paused_result(p: &Path, source: ResolutionSource, keep_current: bool) {
    let path = Path::new("readme");
    let repo = Repository::open(p).unwrap();
    let editor = repo.resolution(path).unwrap();
    let draft = if keep_current {
        &editor.current
    } else {
        "resolved\n"
    };
    repo.save_resolution(&editor, draft).unwrap();
    let changes = repo.working_changes().unwrap();
    assert_eq!(changes.resolution_source, Some(source));
    assert_eq!(repo.reviewed_resolutions(&changes).unwrap().pending, [path]);
    repo.stage_file(&changes, path, ChangeSide::Unstaged)
        .unwrap();

    let reopened = Repository::open(p).unwrap();
    let changes = reopened.working_changes().unwrap();
    assert_eq!(changes.resolution_source, Some(source));
    assert_eq!(changes.files.len(), usize::from(!keep_current));
    let reviewed = reopened.reviewed_resolutions(&changes).unwrap();
    assert_eq!(reviewed.saved, [path]);
    assert!(reviewed.pending.is_empty());
    let saved = reopened.resolution(path).unwrap();
    assert!(editor.base.is_some());
    assert_eq!(saved.base, editor.base);
    assert_eq!(saved.current, editor.current);
    assert_eq!(saved.incoming, editor.incoming);
    assert_eq!(saved.draft, draft);

    let resume = Action::Sequence(Sequence::Resume {
        rebase: source == ResolutionSource::InteractiveRebase,
        abort: false,
    });
    let stale = resume.clone().review(&reopened).unwrap();
    reopened.save_resolution(&saved, "revised\n").unwrap();
    let changes = reopened.working_changes().unwrap();
    assert_eq!(
        reopened.reviewed_resolutions(&changes).unwrap().pending,
        [path]
    );
    assert!(stale.apply(&reopened).is_err());
    assert!(resume.review(&reopened).is_err());
    assert_eq!(git(p, &["show", ":readme"]), draft.trim_end());
    reopened
        .stage_file(&changes, path, ChangeSide::Unstaged)
        .unwrap();
    let reviewed = reopened
        .reviewed_resolutions(&reopened.working_changes().unwrap())
        .unwrap();
    assert_eq!(reviewed.saved, [path]);
    assert!(reviewed.pending.is_empty());
}

fn finish_paused_sequence(p: &Path, rebase: bool, abort: bool) {
    let dir = if rebase { "rebase-merge" } else { "sequencer" };
    let records = p.join(".git").join(dir).join("LUXOGIT_RESOLUTIONS");
    assert!(records.is_file());
    apply(
        &Repository::open(p).unwrap(),
        Action::Sequence(Sequence::Resume { rebase, abort }),
    );
    assert!(!records.exists());
    let repo = Repository::open(p).unwrap();
    assert!(repo.working_changes().unwrap().resolution_source.is_none());
    assert!(repo.saved_resolutions().unwrap().is_empty());
    assert!(repo.resolution(Path::new("readme")).is_err());
    assert_eq!(git(p, &["status", "--short"]), "");
}

#[test]
fn sequence_abort_checks_the_restore_tree_instead_of_future_picks() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    change(&p, "restore", "original");
    git(&p, &["switch", "-c", "topic"]);
    git(&p, &["rm", "restore"]);
    git(&p, &["commit", "-m", "remove"]);
    let remove = git(&p, &["rev-parse", "HEAD"]);
    let conflict = change(&p, "readme", "incoming");
    let future = change(&p, "generated", "future");
    git(&p, &["switch", "main"]);
    let initial = change(&p, "readme", "ours");
    fs::create_dir_all(p.join(".git/info")).unwrap();
    fs::write(p.join(".git/info/exclude"), "generated\nrestore\n").unwrap();
    let pause = apply(
        &Repository::open(&p).unwrap(),
        Action::Sequence(Sequence::CherryPick(vec![remove, conflict, future])),
    );
    assert!(pause.contains("Paused"), "{pause}");
    let repo = Repository::open(&p).unwrap();
    let resume = |abort| {
        Action::Sequence(Sequence::Resume {
            rebase: false,
            abort,
        })
        .review(&repo)
        .unwrap()
    };
    let forward = resume(false);
    fs::write(p.join("generated"), "local").unwrap();
    let err = forward.apply(&repo).unwrap_err();
    assert!(err.to_string().contains("ignored file generated"), "{err}");
    let abort = resume(true);
    fs::write(p.join("restore"), "late").unwrap();
    let err = abort.apply(&repo).unwrap_err();
    assert!(err.to_string().contains("ignored file restore"), "{err}");
    assert_eq!(fs::read_to_string(p.join("restore")).unwrap(), "late");
    fs::remove_file(p.join("restore")).unwrap();
    resume(true).apply(&repo).unwrap();
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), initial);
    assert_eq!(fs::read_to_string(p.join("restore")).unwrap(), "original\n");
    assert_eq!(fs::read_to_string(p.join("generated")).unwrap(), "local");
    assert_eq!(fs::read_to_string(p.join("readme")).unwrap(), "ours\n");
    assert_eq!(git(&p, &["status", "--short"]), "");
}

#[test]
fn staged_binary_conflict_kept_as_ours_is_not_an_empty_sequence_pick() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["switch", "-c", "topic"]);
    fs::write(p.join("readme"), "binary\0incoming").unwrap();
    git(&p, &["commit", "-am", "incoming"]);
    let other = change(&p, "other", "other");
    git(&p, &["switch", "main"]);
    fs::write(p.join("readme"), "binary\0ours").unwrap();
    git(&p, &["commit", "-am", "ours"]);
    let initial = git(&p, &["rev-parse", "HEAD"]);
    let pause = apply(
        &Repository::open(&p).unwrap(),
        Action::Sequence(Sequence::CherryPick(vec!["topic~".into(), other])),
    );
    assert!(
        pause.contains("Paused") && !pause.contains("Skip empty pick"),
        "{pause}"
    );
    git(&p, &["add", "readme"]);
    assert_eq!(git(&p, &["status", "--short"]), "");
    let repo = Repository::open(&p).unwrap();
    assert!(
        Action::Sequence(Sequence::SkipEmptyPick)
            .review(&repo)
            .is_err()
    );
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), initial);
    assert!(!p.join("other").exists());
}

#[test]
fn empty_sequence_pick_can_be_reviewed_and_skipped_or_aborted_after_reopen() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["switch", "-c", "topic"]);
    let a = change(&p, "first", "first");
    let b = change(&p, "already", "already");
    let c = change(&p, "needed", "needed");
    git(&p, &["switch", "main"]);
    let initial = change(&p, "already", "already");
    assert_ne!(initial, b);
    fs::create_dir_all(p.join(".git/info")).unwrap();
    fs::write(p.join(".git/info/exclude"), "needed\n").unwrap();
    let start = || {
        let result = apply(
            &Repository::open(&p).unwrap(),
            Action::Sequence(Sequence::CherryPick(vec![a.clone(), b.clone(), c.clone()])),
        );
        assert!(
            result.contains("Skip empty pick") && result.contains(&b),
            "{result}"
        );
        assert_eq!(git(&p, &["rev-parse", "CHERRY_PICK_HEAD"]), b);
        assert_eq!(git(&p, &["status", "--short"]), "");
        assert!(!p.join("needed").exists());
        Repository::open(&p).unwrap()
    };
    let repo = start();
    let resume = |abort| {
        Action::Sequence(Sequence::Resume {
            rebase: false,
            abort,
        })
    };
    let err = resume(false).review(&repo).err().unwrap();
    assert!(err.to_string().contains("Skip empty pick"), "{err}");
    fs::remove_file(p.join(".git/AUTO_MERGE")).unwrap();
    apply(&repo, resume(true));
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), initial);
    assert!(!p.join("first").exists());
    let repo = start();
    let skip = || {
        Action::Sequence(Sequence::SkipEmptyPick)
            .review(&repo)
            .unwrap()
    };
    let plan = skip();
    assert!(
        plan.summary()
            .contains(&format!("Skip empty cherry-pick {b}"))
    );
    fs::write(p.join("readme"), "local").unwrap();
    assert!(plan.apply(&repo).is_err());
    assert_eq!(fs::read_to_string(p.join("readme")).unwrap(), "local");
    fs::write(p.join("readme"), "hello\n").unwrap();
    let plan = skip();
    let current = p.join(".git/CHERRY_PICK_HEAD");
    fs::write(&current, format!("{c}\n")).unwrap();
    assert!(plan.apply(&repo).is_err());
    fs::write(current, format!("{b}\n")).unwrap();
    let plan = skip();
    fs::write(p.join("needed"), "local").unwrap();
    let err = plan.apply(&repo).unwrap_err();
    assert!(err.to_string().contains("ignored file needed"), "{err}");
    assert_eq!(fs::read_to_string(p.join("needed")).unwrap(), "local");
    fs::remove_file(p.join("needed")).unwrap();
    let plan = skip();
    let shallow = p.join(".git/shallow");
    fs::write(&shallow, format!("{c}\n")).unwrap();
    let err = plan.apply(&repo).unwrap_err();
    assert!(err.to_string().contains("--deepen"), "{err}");
    fs::remove_file(shallow).unwrap();
    assert_eq!(
        git(&p, &["rev-parse", "HEAD"]),
        repo.head.as_deref().unwrap()
    );
    skip().apply(&repo).unwrap();
    assert_eq!(
        git(&p, &["log", "--format=%s", &format!("{initial}..HEAD")]),
        "needed\nfirst"
    );
    assert_eq!(
        git(&p, &["rev-parse", "HEAD~"]),
        repo.head.as_deref().unwrap()
    );
    assert_eq!(fs::read_to_string(p.join("needed")).unwrap(), "needed\n");
    assert!(!p.join(".git/sequencer").exists());
    assert_eq!(git(&p, &["status", "--short"]), "");
}

#[test]
fn cherry_pick_sequence_stops_on_second_and_can_abort_or_continue() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["switch", "-c", "topic"]);
    let a = change(&p, "a", "first");
    let b = change(&p, "readme", "conflicting");
    let c = change(&p, "c", "last");
    git(&p, &["switch", "main"]);
    let initial = change(&p, "readme", "ours");
    for abort in [true, false] {
        let repo = Repository::open(&p).unwrap();
        let result = apply(
            &repo,
            Action::Sequence(Sequence::CherryPick(vec![a.clone(), b.clone(), c.clone()])),
        );
        assert!(
            result.contains("first") && result.contains("Paused"),
            "{result}"
        );
        assert!(!result.contains("Skip empty pick"));
        assert!(
            Action::Sequence(Sequence::SkipEmptyPick)
                .review(&Repository::open(&p).unwrap())
                .is_err()
        );
        review_paused_result(&p, ResolutionSource::CherryPickSequence, abort);
        finish_paused_sequence(&p, false, abort);
        if abort {
            assert_eq!(git(&p, &["rev-parse", "HEAD"]), initial);
        }
    }
    assert!(p.join("a").exists() && p.join("c").exists());
    assert_eq!(fs::read_to_string(p.join("readme")).unwrap(), "revised\n");
}

#[test]
fn interactive_rebase_reopens_staged_results_until_continue_or_abort() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    let a = change(&p, "readme", "first");
    let b = change(&p, "readme", "second");
    let c = change(&p, "notes", "tail");
    for abort in [true, false] {
        let result = apply(
            &Repository::open(&p).unwrap(),
            Action::Sequence(Sequence::Interactive {
                base: base.clone(),
                todo: format!("drop {a}\npick {b}\npick {c}"),
            }),
        );
        assert!(result.contains("Paused"), "{result}");
        review_paused_result(&p, ResolutionSource::InteractiveRebase, abort);
        finish_paused_sequence(&p, true, abort);
        if abort {
            assert_eq!(git(&p, &["rev-parse", "HEAD"]), c);
        }
    }
    assert_eq!(git(&p, &["log", "--format=%s"]), "tail\nsecond\nhello");
    assert_eq!(fs::read_to_string(p.join("readme")).unwrap(), "revised\n");
}

#[test]
fn external_cherry_pick_sequence_does_not_offer_resolution_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["switch", "-c", "topic"]);
    let a = change(&p, "readme", "conflict");
    let b = change(&p, "notes", "tail");
    git(&p, &["switch", "main"]);
    change(&p, "readme", "ours");
    let pick = Command::new("git")
        .arg("-C")
        .arg(&p)
        .args(["cherry-pick", &a, &b])
        .output()
        .unwrap();
    assert_eq!(pick.status.code(), Some(1));
    let initial = git(&p, &["ls-files", "-u"]);
    assert!(!initial.is_empty());
    let repo = Repository::open(&p).unwrap();
    let changes = repo.working_changes().unwrap();
    assert!(changes.resolution_source.is_none());
    assert!(
        repo.reviewed_resolutions(&changes)
            .unwrap()
            .saved
            .is_empty()
    );
    assert!(repo.resolution(Path::new("readme")).is_err());
    assert!(repo.file_conflict(Path::new("readme")).is_err());
    assert!(
        Action::Sequence(Sequence::Resume {
            rebase: false,
            abort: false
        })
        .review(&repo)
        .is_err()
    );
    assert_eq!(git(&p, &["ls-files", "-u"]), initial);
}

#[test]
fn bisect_decisions_follow_candidates_and_reset_to_the_original_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let good = init(&p).head.unwrap();
    import_steps(&p, &good, 8);
    let history = git(&p, &["rev-list", "--reverse", "HEAD"]);
    let commits = history.lines().collect::<Vec<_>>();
    let decide = |step| apply(&Repository::open(&p).unwrap(), Action::Sequence(step));
    let current = || git(&p, &["rev-parse", "HEAD"]);
    git(&p, &["config", "status.branch", "true"]);
    decide(Sequence::BisectStart {
        good,
        bad: "HEAD".into(),
    });
    assert_eq!(current(), commits[4]);
    assert_eq!(git(&p, &["branch", "--show-current"]), "");

    // An unrelated edit made during approval cannot count as a decision.
    let repo = Repository::open(&p).unwrap();
    reference_hook(&repo);
    let plan = Action::Sequence(Sequence::Good).review(&repo).unwrap();
    let log = fs::read(p.join(".git/BISECT_LOG")).unwrap();
    let index = fs::read(p.join(".git/index")).unwrap();
    let file = p.join("readme");
    let (result, _) = luxogit_core::with_hook_permissions(
        move |_| fs::write(&file, "local edit\n"),
        || plan.apply(&repo),
    );
    assert!(result.is_err(), "{result:?}");
    assert_eq!(current(), commits[4]);
    assert_eq!(fs::read(p.join(".git/BISECT_LOG")).unwrap(), log);
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(
        fs::read_to_string(p.join("readme")).unwrap(),
        "local edit\n"
    );
    assert!(!p.join(".git/hook-log").exists());
    fs::remove_file(p.join(".git/hooks/reference-transaction")).unwrap();
    fs::write(p.join("readme"), "hello\n").unwrap();

    decide(Sequence::Good);
    assert_eq!(current(), commits[6]);
    decide(Sequence::Bad);
    assert_eq!(current(), commits[5]);
    let result = decide(Sequence::Good);
    assert!(result.contains(commits[6]), "{result}");
    assert_eq!(git(&p, &["rev-parse", "refs/bisect/bad"]), commits[6]);
    git(&p, &["config", "status.branch", "false"]);
    Action::Sequence(Sequence::Reset)
        .review(&Repository::open(&p).unwrap())
        .unwrap();
    git(&p, &["config", "status.branch", "true"]);
    decide(Sequence::Reset);
    assert_eq!(git(&p, &["config", "status.branch"]), "true");
    assert_eq!(git(&p, &["branch", "--show-current"]), "main");
    assert_eq!(current(), commits[8]);
    assert!(!p.join(".git/BISECT_LOG").exists());
}

#[test]
fn bisect_start_rejects_a_late_dirty_submodule_even_when_status_hides_it() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let good = init(&p).head.unwrap();
    let child = tmp.path().join("child");
    init(&child);
    git(
        &p,
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            child.to_str().unwrap(),
            "lib",
        ],
    );
    fs::write(
        p.join(".gitmodules"),
        "[submodule \"lib\"]\n\tpath = lib\n\turl = ../child\n\tignore = all\n",
    )
    .unwrap();
    git(&p, &["add", ".gitmodules", "lib"]);
    git(&p, &["commit", "-m", "Add library"]);
    let tip = change(&p, "other", "tip");
    let repo = Repository::open(&p).unwrap();
    let plan = Action::Sequence(Sequence::BisectStart {
        good,
        bad: tip.clone(),
    })
    .review(&repo)
    .unwrap();
    fs::write(p.join("lib/readme"), "child edit\n").unwrap();
    assert_eq!(git(&p, &["status", "--short"]), "");
    let err = plan.apply(&repo).unwrap_err();
    assert!(err.to_string().contains("Unstaged changes"), "{err}");
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), tip);
    assert_eq!(
        fs::read_to_string(p.join("lib/readme")).unwrap(),
        "child edit\n"
    );
    assert!(!p.join(".git/BISECT_LOG").exists());
}

#[test]
fn bisect_preserves_ignored_files_even_when_only_a_middle_revision_tracks_them() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let good = init(&p).head.unwrap();
    change(&p, "generated", "tracked temporarily");
    git(&p, &["rm", "generated"]);
    git(&p, &["commit", "-m", "last"]);
    fs::create_dir_all(p.join(".git/info")).unwrap();
    fs::write(p.join(".git/info/exclude"), "generated\n").unwrap();
    let repo = Repository::open(&p).unwrap();
    reference_hook(&repo);
    let action = Action::Sequence(Sequence::BisectStart {
        good,
        bad: "HEAD".into(),
    });
    let plan = action.clone().review(&repo).unwrap();
    let generated = p.join("generated");
    let (result, _) = luxogit_core::with_hook_permissions(
        move |_| fs::write(&generated, "keep me"),
        || plan.apply(&repo),
    );
    assert!(result.is_err(), "{result:?}");
    assert!(!p.join(".git/hook-log").exists());
    assert!(action.review(&repo).is_err());
    assert_eq!(fs::read_to_string(p.join("generated")).unwrap(), "keep me");
    assert!(!p.join(".git/BISECT_LOG").exists());
}

#[test]
fn flow_preview_and_bisect_return_to_the_selected_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let repo = init(&p);
    let base = repo.head.clone().unwrap();
    let mut flow = Flow {
        develop: "main".into(),
        production: "".into(),
        prefix: "feature/".into(),
        name: "docs".into(),
        release: false,
        finish: false,
    };
    apply(&repo, Action::Flow(flow.clone()));
    change(&p, "a", "first");
    let tip = change(&p, "b", "last");
    flow.finish = true;
    apply(&Repository::open(&p).unwrap(), Action::Flow(flow));
    let current = Repository::open(&p).unwrap();
    assert_eq!(current.head.as_ref(), Some(&tip));
    apply(
        &current,
        Action::Sequence(Sequence::BisectStart {
            good: base,
            bad: tip.clone(),
        }),
    );
    let result = apply(
        &Repository::open(&p).unwrap(),
        Action::Sequence(Sequence::Good),
    );
    assert!(result.contains(&tip), "{result}");
    apply(
        &Repository::open(&p).unwrap(),
        Action::Sequence(Sequence::Reset),
    );
    assert_eq!(git(&p, &["branch", "--show-current"]), "main");
}

#[test]
fn cherry_pick_sequence_reviews_256_nonadjacent_picks_and_rejects_257() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let root = init(&p).head.unwrap();
    import_steps(&p, &root, 257);
    let history = git(&p, &["log", "--format=%H", "--max-count=257"]);
    let ids = history.lines().collect::<Vec<_>>();
    assert_eq!(ids.len(), 257);
    let repo = Repository::open(&p).unwrap();
    let mut picks = vec![];
    let mut expected = format!("Cherry-pick onto main at {} in this order\n", ids[0]);
    // A coprime stride gives 257 distinct IDs in a deliberately mixed order.
    for n in 0..256 {
        let i = (17 * n + 1) % 257;
        picks.push(ids[i].to_owned());
        expected.push_str(&format!("{} Step {}\n", ids[i], 257 - i));
    }
    let index = fs::read(p.join(".git/index")).unwrap();
    let plan = Action::Sequence(Sequence::CherryPick(picks.clone()))
        .review(&repo)
        .unwrap();
    assert_eq!(plan.summary(), expected);
    drop(plan);
    picks.push(ids[(17 * 256 + 1) % 257].to_owned());
    let err = Action::Sequence(Sequence::CherryPick(picks))
        .review(&repo)
        .err()
        .unwrap();
    assert!(err.to_string().contains("2–256 commits"), "{err}");
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), ids[0]);
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read_to_string(p.join("readme")).unwrap(), "hello\n");
    assert_eq!(git(&p, &["status", "--short"]), "");
}

#[test]
fn cherry_pick_sequence_peels_aliases_and_rejects_ranges_missing_objects_and_duplicates() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let root = init(&p).head.unwrap();
    git(&p, &["switch", "-c", "topic"]);
    let other = change(&p, "other", "other");
    let a = change(&p, "a", "first  subject · café");
    git(
        &p,
        &["tag", "--no-sign", "-a", "highlight", "-m", "Tag message"],
    );
    let tag = git(&p, &["rev-parse", "highlight"]);
    git(
        &p,
        &["commit", "--allow-empty", "--allow-empty-message", "-m", ""],
    );
    let empty = git(&p, &["rev-parse", "HEAD"]);
    git(&p, &["switch", "main"]);
    let repo = Repository::open(&p).unwrap();
    let review = |ids| Action::Sequence(Sequence::CherryPick(ids)).review(&repo);
    let plan = review(vec![tag.clone(), root.to_ascii_uppercase(), "topic".into()]).unwrap();
    assert_eq!(
        plan.summary(),
        format!(
            "Cherry-pick onto main at {root} in this order\n{a} first  subject · café\n{root} hello\n{empty}\n"
        )
    );
    for alias in [
        tag,
        "topic~".into(),
        a[..12].to_owned(),
        a.to_ascii_uppercase(),
    ] {
        let err = review(vec![a.clone(), alias]).err().unwrap();
        assert!(err.to_string().contains("Duplicate commit"), "{err}");
    }
    for invalid in [
        "0".repeat(root.len()),
        "missing".into(),
        git(&p, &["rev-parse", "topic:a"]),
        git(&p, &["rev-parse", "topic^{tree}"]),
        "main..topic".into(),
        "--all".into(),
        "topic\nmain".into(),
    ] {
        assert!(
            review(vec![root.clone(), invalid.clone()]).is_err(),
            "{invalid}"
        );
    }
    // The replacement is still a valid distinct commit, but not the reviewed one.
    git(&p, &["branch", "-f", "topic", &other]);
    let before = fs::read(p.join(".git/index")).unwrap();
    let error = plan.apply(&repo).unwrap_err();
    assert!(
        error.to_string().contains("reviewed inputs changed"),
        "{error}"
    );
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), root);
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), before);
    assert_eq!(git(&p, &["status", "--short"]), "");
}

#[test]
fn sequence_checks_temporary_file_and_directory_collisions_after_hook_approval() {
    for (incoming, ignored) in [
        ("generated", "generated/cache"),
        ("generated/cache", "generated"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("repo");
        let initial = init(&p).head.unwrap();
        git(&p, &["switch", "-c", "topic"]);
        fs::create_dir_all(p.join(incoming).parent().unwrap()).unwrap();
        let add = change(&p, incoming, "incoming");
        git(&p, &["rm", incoming]);
        git(&p, &["commit", "-m", "remove"]);
        let remove = git(&p, &["rev-parse", "HEAD"]);
        let other = change(&p, "other", "first");
        git(&p, &["switch", "main"]);
        fs::create_dir_all(p.join(".git/info")).unwrap();
        fs::write(p.join(".git/info/exclude"), "generated\n").unwrap();
        let repo = Repository::open(&p).unwrap();
        reference_hook(&repo);
        let action = Action::Sequence(Sequence::CherryPick(vec![other, add, remove]));
        let cancelled = action.clone().review(&repo).unwrap();
        let (result, _) = luxogit_core::with_hook_permissions(
            |_| Err(std::io::ErrorKind::Interrupted.into()),
            || cancelled.apply(&repo),
        );
        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
        let plan = action.review(&repo).unwrap();
        let path = p.join(ignored);
        let (result, _) = luxogit_core::with_hook_permissions(
            move |_| {
                fs::create_dir_all(path.parent().unwrap())?;
                fs::write(&path, "local")
            },
            || plan.apply(&repo),
        );
        let err = result.unwrap_err();
        assert!(err.to_string().contains("ignored file generated"), "{err}");
        assert_eq!(git(&p, &["rev-parse", "HEAD"]), initial);
        assert_eq!(git(&p, &["status", "--short"]), "");
        assert_eq!(fs::read_to_string(p.join(ignored)).unwrap(), "local");
        assert!(!p.join(".git/hook-log").exists());
    }
}

#[test]
fn cherry_pick_sequence_reviews_distinct_commits_in_order_and_rechecks_the_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["switch", "-c", "topic"]);
    let a = change(&p, "a", "first");
    change(&p, "ignored", "skip");
    let b = change(&p, "b", "second");
    git(&p, &["switch", "-c", "combined", "main"]);
    git(&p, &["merge", "--no-ff", "-m", "combined", "topic"]);
    let merge = git(&p, &["rev-parse", "HEAD"]);
    git(&p, &["switch", "main"]);
    let repo = Repository::open(&p).unwrap();
    let sequence = |ids| Action::Sequence(Sequence::CherryPick(ids));
    for ids in [
        vec![a.clone()],
        vec![a.clone(), a.clone()],
        vec![a.clone(), merge],
        vec![a.clone(); Sequence::MAX_PICKS + 1],
    ] {
        assert!(sequence(ids).review(&repo).is_err());
    }
    let review = || sequence(vec![b.clone(), a.clone()]).review(&repo).unwrap();
    let plan = review();
    let summary = plan.summary();
    assert!(summary.contains("onto main at"));
    assert!(
        summary.ends_with(&format!("{b} second\n{a} first\n")),
        "{summary}"
    );
    git(&p, &["switch", "-c", "also-main"]);
    assert!(plan.apply(&repo).is_err());
    assert_eq!(
        git(&p, &["rev-parse", "HEAD"]),
        repo.head.as_deref().unwrap()
    );
    assert_eq!(git(&p, &["status", "--short"]), "");
    git(&p, &["switch", "main"]);
    let changed = review();
    fs::write(p.join("readme"), "staged\n").unwrap();
    git(&p, &["add", "readme"]);
    fs::write(p.join("readme"), "later edit\n").unwrap();
    let index = fs::read(p.join(".git/index")).unwrap();
    assert!(changed.apply(&repo).is_err());
    assert_eq!(
        git(&p, &["rev-parse", "HEAD"]),
        repo.head.as_deref().unwrap()
    );
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(
        fs::read_to_string(p.join("readme")).unwrap(),
        "later edit\n"
    );
    assert!(!p.join("a").exists() && !p.join("b").exists());
    fs::write(p.join("readme"), "hello\n").unwrap();
    git(&p, &["add", "readme"]);
    fs::create_dir_all(p.join(".git/info")).unwrap();
    fs::write(p.join(".git/info/exclude"), "ignored\n").unwrap();
    fs::write(p.join("ignored"), "local").unwrap();
    review().apply(&repo).unwrap();
    assert_eq!(
        git(&p, &["log", "--reverse", "--format=%s"]),
        "hello\nsecond\nfirst"
    );
    assert_eq!(fs::read_to_string(p.join("a")).unwrap(), "first\n");
    assert_eq!(fs::read_to_string(p.join("b")).unwrap(), "second\n");
    assert_eq!(fs::read_to_string(p.join("ignored")).unwrap(), "local");
}

#[test]
fn linked_worktrees_check_unchanged_files_for_content_filters_at_the_chosen_tip() {
    use luxogit_core::Revision;
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    let older = change(&p, ".gitattributes", "readme filter=content");
    git(&p, &["branch", "older"]);
    let head = change(&p, "next", "advance");
    git(&p, &["branch", "same"]);
    let repo = Repository::open(&p).unwrap();
    let before = tools::worktrees(&repo).unwrap();
    let branches = git(&p, &["show-ref", "--heads"]);
    let linked = tmp.path().join("linked");
    for (required, installed) in [("true", false), ("true", true), ("false", true)] {
        if installed {
            git(&p, &["config", "filter.content.smudge", "cat"]);
        }
        git(&p, &["config", "filter.content.required", required]);
        for (branch, id) in [("older", &older), ("same", &head)] {
            for action in [
                Action::AddWorktree {
                    path: linked.clone(),
                    branch: branch.into(),
                },
                Action::NewWorktree {
                    path: linked.clone(),
                    branch: "new-topic".into(),
                    start: Revision::Commit(id.clone()),
                },
            ] {
                let error = action
                    .review(&repo)
                    .unwrap()
                    .apply(&repo)
                    .unwrap_err()
                    .to_string();
                assert!(
                    error.contains("readme") && error.contains("content filter"),
                    "{error}"
                );
                assert!(!linked.exists());
                assert_eq!(git(&p, &["show-ref", "--heads"]), branches);
                assert_eq!(tools::worktrees(&repo).unwrap(), before);
            }
        }
    }

    // A configured but unused driver is fine. A different, uncommitted
    // attribute in the original checkout must not affect the new checkout.
    let tip = change(&p, ".gitattributes", "unused filter=content");
    fs::write(p.join(".gitattributes"), "readme filter=content\n").unwrap();
    git(&p, &["branch", "plain"]);
    let repo = Repository::open(&p).unwrap();
    let fresh = tmp.path().join("fresh");
    apply(
        &repo,
        Action::NewWorktree {
            path: fresh.clone(),
            branch: "new-topic".into(),
            start: Revision::Commit(tip.clone()),
        },
    );
    apply(
        &repo,
        Action::AddWorktree {
            path: linked.clone(),
            branch: "plain".into(),
        },
    );
    for path in [linked, fresh] {
        assert_eq!(git(&path, &["rev-parse", "HEAD"]), tip);
        assert_eq!(fs::read_to_string(path.join("readme")).unwrap(), "hello\n");
    }
}

#[test]
fn new_worktree_preserves_original_files_index_and_branch_at_an_older_start() {
    use luxogit_core::Revision;
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    let base = init(&p).head.unwrap();
    let head = change(&p, "next", "advance");
    fs::write(p.join("readme"), "staged\n").unwrap();
    git(&p, &["add", "readme"]);
    fs::write(p.join("readme"), "later\n").unwrap();
    let index = fs::read(p.join(".git/index")).unwrap();
    let repo = Repository::open(&p).unwrap();
    let linked = tmp.path().join("linked café [1]");
    let plan = Action::NewWorktree {
        path: linked.clone(),
        branch: "hotfix/older".into(),
        start: Revision::Commit(base.clone()),
    }
    .review(&repo)
    .unwrap();
    assert!(plan.summary().contains(&base));
    assert!(plan.summary().contains("hotfix/older"));
    plan.apply(&repo).unwrap();
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(git(&p, &["branch", "--show-current"]), "main");
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&p, &["show", ":readme"]), "staged");
    assert_eq!(fs::read_to_string(p.join("readme")).unwrap(), "later\n");
    assert_eq!(git(&linked, &["rev-parse", "HEAD"]), base);
    assert_eq!(git(&linked, &["branch", "--show-current"]), "hotfix/older");
    assert!(
        git(&p, &["worktree", "list", "--porcelain"]).contains("branch refs/heads/hotfix/older")
    );
    assert!(!linked.join("next").exists());
}

#[test]
fn new_worktree_rejects_moved_labels_existing_branches_and_late_folder_collisions() {
    use luxogit_core::Revision;
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("repo");
    init(&p);
    git(&p, &["branch", "topic"]);
    change(&p, "next", "advance");
    let repo = Repository::open(&p).unwrap();
    let topic = repo.refs.iter().find(|r| r.short() == "topic").unwrap();
    let linked = tmp.path().join("linked");
    let action = |branch: &str| Action::NewWorktree {
        path: linked.clone(),
        branch: branch.into(),
        start: Revision::Named(topic.clone()),
    };
    assert!(action("main").review(&repo).is_err());
    let before = tools::worktrees(&repo).unwrap();
    let canceled = action("canceled").review(&repo).unwrap();
    assert!(canceled.summary().contains(&topic.tip));
    drop(canceled);
    assert!(!linked.exists());
    let collision = action("existing").review(&repo).unwrap();
    git(&p, &["branch", "existing"]);
    assert!(collision.apply(&repo).is_err());
    assert!(!linked.exists());
    let occupied = action("occupied").review(&repo).unwrap();
    fs::create_dir(&linked).unwrap();
    assert!(occupied.apply(&repo).is_err());
    assert!(linked.is_dir());
    fs::write(linked.join("marker"), "keep").unwrap();
    assert!(action("occupied").review(&repo).is_err());
    assert_eq!(fs::read_to_string(linked.join("marker")).unwrap(), "keep");
    let moved = Action::NewWorktree {
        path: tmp.path().join("fresh"),
        branch: "moved".into(),
        start: Revision::Named(topic.clone()),
    }
    .review(&repo)
    .unwrap();
    git(&p, &["branch", "-f", "topic", "main"]);
    let error = moved.apply(&repo).unwrap_err();
    assert!(error.to_string().contains("moved"), "{error}");
    assert!(!tmp.path().join("fresh").exists());
    assert_eq!(tools::worktrees(&repo).unwrap(), before);
    assert_eq!(
        git(&p, &["branch", "--format=%(refname:short)"]),
        "existing\nmain\ntopic"
    );
}
