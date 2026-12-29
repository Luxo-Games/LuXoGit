//! Reviewed operations. Every write and transfer stays in temporary repositories.
use super::*;
use luxogit_core::{
    IgnoreReview, ResetMode, TipEdit, Transplant,
    branch_admin::RemoteAccess,
    tools::{self, Access, Action, Flow, Sequence, Target},
};

pub(super) fn apply(repo: &Repository, label: &str, action: Action) -> String {
    let plan = time(&format!("{label}_review_ms"), || {
        action.review(repo).unwrap()
    });
    time(&format!("{label}_apply_ms"), || plan.apply(repo).unwrap())
}

pub(super) fn change(root: &Path, file: &str, data: &str) -> String {
    fs::write(root.join(file), data).unwrap();
    commit(root, file)
}

#[test]
fn remotes_tags_and_tracking() {
    let (dir, peers) = (init(), tempfile::tempdir().unwrap());
    let root = dir.path();
    let first = change(root, "first", "start\n");
    let repo = Repository::open(root).unwrap();
    apply(
        &repo,
        "author",
        Action::Identity(Some(("Bench".into(), "fixture@example.org".into()))),
    );
    assert!(
        tools::identity(&repo)
            .unwrap()
            .contains("fixture@example.org")
    );
    let server = peers.path().join("peer.git");
    run(
        peers.path(),
        &["init", "--bare", "-q", "-b", "main", "peer.git"],
    );
    let access = Access {
        name: "origin".into(),
        endpoint: server.to_str().unwrap().into(),
        ..Default::default()
    };
    apply(
        &repo,
        "remote_add",
        Action::AddRemote("local".into(), access.endpoint.clone()),
    );
    apply(
        &repo,
        "remote_rename",
        Action::RenameRemote("local".into(), "origin".into()),
    );
    assert_eq!(run(root, &["remote"]), "origin");
    apply(
        &repo,
        "tag_create",
        Action::Tag {
            name: "v1".into(),
            commit: first.clone(),
            message: "Release".into(),
        },
    );
    apply(
        &repo,
        "tag_publish_local_peer",
        Action::Publish {
            access,
            target: Target::PushTag("v1".into()),
        },
    );
    apply(&repo, "tag_remove_local", Action::DeleteTag("v1".into()));
    assert!(run(root, &["tag"]).is_empty());
    assert_eq!(run(&server, &["rev-parse", "v1^{commit}"]), first);
    run(root, &["push", "origin", "main", "main:retired"]);
    let repo = Repository::open(root).unwrap();
    let find = |r: &Repository, name: &str| r.refs.iter().find(|f| f.name == name).unwrap().clone();
    time("track_branch_ms", || {
        repo.change_upstream(
            &find(&repo, "refs/heads/main"),
            Some(&find(&repo, "refs/remotes/origin/main")),
        )
        .unwrap()
    });
    assert_eq!(run(root, &["rev-parse", "@{upstream}"]), first);
    let repo = Repository::open(root).unwrap();
    time("unset_upstream_ms", || {
        repo.change_upstream(&find(&repo, "refs/heads/main"), None)
            .unwrap()
    });
    run(&server, &["branch", "-D", "retired"]);
    let repo = Repository::open(root).unwrap();
    let routes = Routes::read(&repo).unwrap();
    assert!(routes.upstream.is_none());
    let remote = RemoteAccess::new(&routes, "origin", None, None).unwrap();
    let rows = time("prune_preview_ms", || remote.preview_prune(&repo).unwrap());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "refs/remotes/origin/retired");
    time("prune_ms", || remote.prune(&repo, &rows).unwrap());
    assert_eq!(
        run(root, &["branch", "-r", "--format=%(refname)"]),
        "refs/remotes/origin/main"
    );
    assert_eq!(run(&server, &["rev-parse", "main"]), first);
    assert_eq!(run(root, &["rev-parse", "HEAD"]), first);
}

#[test]
fn patches_ignore_and_actions() {
    let (dir, other) = (init(), tempfile::tempdir().unwrap());
    let root = dir.path();
    change(root, "config.txt", "original\n");
    let repo = Repository::open(root).unwrap();
    run(
        other.path(),
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            root.to_str().unwrap(),
            "peer",
        ],
    );
    let peer = Repository::open(&other.path().join("peer")).unwrap();
    let text = "line\n".repeat(4096);
    fs::write(root.join("config.txt"), &text).unwrap();
    run(root, &["add", "config.txt"]);
    let path = other.path().join("change.patch");
    apply(
        &repo,
        "export_patch",
        Action::Export {
            path: path.clone(),
            commit: None,
            file: "config.txt".into(),
        },
    );
    apply(&peer, "apply_patch", Action::Apply(path));
    assert_eq!(
        fs::read_to_string(peer.root.join("config.txt")).unwrap(),
        text
    );
    let local = Path::new("tmp[1]");
    fs::write(root.join(local), "local").unwrap();
    let rule = IgnoreReview::literal(local, false).unwrap();
    let changes = repo.working_changes().unwrap();
    let review = time("ignore_review_ms", || repo.ignore_review(&changes).unwrap());
    time("ignore_add_ms", || {
        repo.add_ignore_rule(&review, &rule).unwrap()
    });
    assert_eq!(run(root, &["check-ignore", "tmp[1]"]), "tmp[1]");
    assert_eq!(
        run(root, &["diff", "--cached", "--name-only"]),
        "config.txt"
    );
    let action = tools::External::Custom {
        name: "List test cases".into(),
        program: std::env::current_exe().unwrap(),
        args: vec!["--list".into()],
    };
    let text = apply(&repo, "custom_local_list", Action::External(action));
    assert!(text.contains("patches_ignore_and_actions"));
}

#[test]
fn revert_reset_and_recover() {
    let dir = init();
    let root = dir.path();
    let first = change(root, "notes", "one\n");
    let second = change(root, "notes", "two\n");
    let repo = Repository::open(root).unwrap();
    let op = Transplant::Revert(None);
    let (from, to) = (
        Revision::Commit(second.clone()),
        named(&repo, "refs/heads/main"),
    );
    let plan = time("revert_preview_ms", || {
        repo.transplant_preview(&from, &to, op).unwrap()
    });
    assert!(plan.blockers.is_empty() && !plan.checkout);
    time("revert_ms", || {
        repo.transplant(&from, &to, op, false).unwrap()
    });
    assert_eq!(run(root, &["rev-parse", "HEAD^"]), second);
    assert_eq!(fs::read(root.join("notes")).unwrap(), b"one\n");
    let old = run(root, &["rev-parse", "HEAD"]);
    let repo = Repository::open(root).unwrap();
    let plan = time("reset_mixed_preview_ms", || {
        repo.review_tip(TipEdit::Reset(ResetMode::Mixed, first.clone()))
            .unwrap()
    });
    time("reset_mixed_ms", || repo.reset_tip(&plan).unwrap());
    assert_eq!(run(root, &["rev-parse", "HEAD"]), first);
    let repo = Repository::open(root).unwrap();
    let log = time("reflog_ms", || repo.head_reflog().unwrap());
    assert!(log.iter().any(|e| e.id == old));
    time("recover_ref_ms", || {
        repo.create_branch("recovered", &Revision::Commit(old.clone()))
            .unwrap()
    });
    assert_eq!(run(root, &["rev-parse", "recovered"]), old);
    assert_eq!(run(root, &["rev-parse", "HEAD"]), first);
    assert!(run(root, &["status", "--porcelain"]).is_empty());
}

#[test]
fn flow_finish_on_destination() {
    let dir = init();
    let root = dir.path();
    change(root, "base", "base\n");
    run(root, &["switch", "-qc", "feature/docs"]);
    change(root, "a", "one\n");
    let tip = change(root, "b", "two\n");
    run(root, &["switch", "-q", "main"]);
    let finish = Flow {
        develop: "main".into(),
        production: String::new(),
        prefix: "feature/".into(),
        name: "docs".into(),
        release: false,
        finish: true,
    };
    apply(
        &Repository::open(root).unwrap(),
        "flow_finish_active",
        Action::Flow(finish),
    );
    assert_eq!(run(root, &["branch", "--show-current"]), "main");
    assert_eq!(run(root, &["rev-parse", "main"]), tip);
    assert_eq!(run(root, &["rev-parse", "feature/docs"]), tip);
    assert!(run(root, &["status", "--porcelain"]).is_empty());
}

#[test]
fn flow_bisect_and_interactive() {
    let dir = init();
    let root = dir.path();
    let base = change(root, "base", "base\n");
    let mut flow = Flow {
        develop: "main".into(),
        production: String::new(),
        prefix: "feature/".into(),
        name: "docs".into(),
        release: false,
        finish: false,
    };
    let open = || Repository::open(root).unwrap();
    apply(&open(), "flow_start", Action::Flow(flow.clone()));
    assert_eq!(run(root, &["branch", "--show-current"]), "feature/docs");
    let a = change(root, "a", "one\n");
    let b = change(root, "b", "two\n");
    flow.finish = true;
    apply(&open(), "flow_finish", Action::Flow(flow));
    assert_eq!(run(root, &["branch", "--show-current"]), "main");
    assert_eq!(run(root, &["rev-parse", "feature/docs"]), b);
    assert!(run(root, &["status", "--porcelain"]).is_empty());
    assert_eq!(run(root, &["rev-parse", "HEAD"]), b);
    apply(
        &open(),
        "bisect_start",
        Action::Sequence(Sequence::BisectStart {
            good: base.clone(),
            bad: b.clone(),
        }),
    );
    assert_eq!(run(root, &["rev-parse", "HEAD"]), a);
    let result = apply(&open(), "bisect_good", Action::Sequence(Sequence::Good));
    assert!(result.contains(&b));
    apply(&open(), "bisect_reset", Action::Sequence(Sequence::Reset));
    assert_eq!(run(root, &["branch", "--show-current"]), "main");
    let c = change(root, "c", "three\n");
    apply(
        &open(),
        "interactive_rebase",
        Action::Sequence(Sequence::Interactive {
            base: base.clone(),
            todo: format!("pick {b}\nfixup {a}\ndrop {c}"),
        }),
    );
    assert_eq!(run(root, &["rev-parse", "HEAD^"]), base);
    assert_eq!(run(root, &["log", "-1", "--format=%s"]), "b");
    assert_eq!(run(root, &["ls-files"]), "a\nb\nbase");
    assert!(run(root, &["status", "--porcelain"]).is_empty());
}
