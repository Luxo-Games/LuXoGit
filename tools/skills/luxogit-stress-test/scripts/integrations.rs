//! Extra repository tools. These probes never need a live server or a real identity.
use super::*;
use luxogit_core::tools::{self, Access, Action, External, Target};

// Paired runs compile the same probe against both revisions. Only clients
// predating Repository::delete_branches need the original desktop loop.
#[allow(dead_code)]
trait LegacyCleanup {
    fn delete_branches(
        &self,
        selected: &[luxogit_core::Ref],
        target: &luxogit_core::Ref,
    ) -> Vec<std::io::Result<()>>;
}

impl LegacyCleanup for Repository {
    fn delete_branches(
        &self,
        selected: &[luxogit_core::Ref],
        target: &luxogit_core::Ref,
    ) -> Vec<std::io::Result<()>> {
        selected
            .iter()
            .map(|branch| self.delete_branch(branch, target))
            .collect()
    }
}

// Same call as the desktop bulk action. Keep the unmerged and checked-out
// branches visible in every picker, including the one after deletion.
#[test]
fn bulk_branch_cleanup() {
    for n in [1, 8, 32] {
        let dir = init();
        let root = dir.path();
        let head = operations::change(root, "base", "trunk\n");
        run(root, &["switch", "-qc", "keep"]);
        let keep = operations::change(root, "only-here", "separate\n");
        run(root, &["switch", "-q", "main"]);
        for i in 0..n {
            run(root, &["branch", &format!("integrated/{i}")]);
        }
        let repo = Repository::open(root).unwrap();
        let main = repo
            .refs
            .iter()
            .find(|r| r.name == "refs/heads/main")
            .unwrap();
        let review = time(&format!("cleanup_review_{n}_ms"), || {
            repo.cleanup_candidates(main).unwrap()
        });
        assert_eq!(review.len(), n + 2);
        let selected = review
            .iter()
            .filter(|c| c.blocked.is_none())
            .map(|c| c.branch.clone())
            .collect::<Vec<_>>();
        assert_eq!(selected.len(), n);
        assert!(
            selected
                .iter()
                .all(|r| r.name.starts_with("refs/heads/integrated/"))
        );
        let results = time(&format!("cleanup_apply_{n}_ms"), || {
            repo.delete_branches(&selected, main)
        });
        assert_eq!(results.len(), n);
        for result in results {
            result.unwrap();
        }
        assert_eq!(
            run(root, &["for-each-ref", "--format=%(refname)", "refs/heads"]),
            "refs/heads/keep\nrefs/heads/main"
        );
        assert_eq!(run(root, &["rev-parse", "HEAD"]), head);
        assert_eq!(run(root, &["rev-parse", "keep"]), keep);
        assert!(run(root, &["status", "--short"]).is_empty());
    }
}

#[test]
fn local_push_lease() {
    let dir = init();
    let root = dir.path();
    let main = operations::change(root, "base", "original\n");
    let server = tempfile::tempdir().unwrap();
    run(server.path(), &["init", "--bare", "-q", "-b", "main"]);
    let access = Access {
        name: "origin".into(),
        endpoint: server.path().to_str().unwrap().into(),
        ..Default::default()
    };
    run(root, &["remote", "add", "origin", &access.endpoint]);
    run(root, &["switch", "-qc", "other"]);
    let push = || run(root, &["push", "origin", "HEAD:main"]);
    let old = operations::change(root, "peer", "first\n");
    push();
    run(root, &["switch", "-q", "main"]);
    let repo = Repository::open(root).unwrap();
    let action = Action::Publish {
        access,
        target: Target::ForceBranch("main".into()),
    };
    let plan = time("lease_initial_review_ms", || {
        action.clone().review(&repo).unwrap()
    });
    assert!(plan.summary().contains(&old));
    run(root, &["switch", "-q", "other"]);
    let competing = operations::change(root, "peer", "second\n");
    push();
    run(root, &["switch", "-q", "main"]);
    run(root, &["fetch", "origin"]);
    assert!(time("lease_stale_refusal_ms", || plan.apply(&repo)).is_err());
    let tip = || run(server.path(), &["rev-parse", "main"]);
    assert_eq!(tip(), competing);
    operations::apply(&repo, "lease_refreshed", action);
    assert_eq!(tip(), main);
    assert_eq!(run(root, &["rev-parse", "other"]), competing);
}

#[test]
fn cached_submodule() {
    let (parent, source) = (init(), init());
    let root = parent.path();
    operations::change(root, "base", "base\n");
    let base = operations::change(source.path(), "lib", "base\n");
    let tip = operations::change(source.path(), "lib", "new\n");
    run(
        root,
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            source.path().to_str().unwrap(),
            "child",
        ],
    );
    let child = root.join("child");
    // All objects are already present. The fixture forbids network protocols.
    let url = "https://example.invalid/fixture/child.git";
    run(&child, &["remote", "set-url", "origin", url]);
    fs::write(
        root.join(".gitmodules"),
        format!("[submodule \"child\"]\n\tpath = child\n\turl = {url}\n"),
    )
    .unwrap();
    commit(root, "Pin child");
    run(&child, &["switch", "--detach", &base]);
    let repo = Repository::open(root).unwrap();
    let before = time("submodule_status_ms", || tools::submodules(&repo).unwrap());
    assert!(before.contains("child"));
    let action = Action::External(External::Submodule("child".into()));
    let review = time("submodule_review_ms", || action.review(&repo).unwrap());
    assert!(review.summary().contains(&base) && review.summary().contains(&tip));
    time("submodule_apply_ms", || review.apply(&repo).unwrap());
    assert_eq!(run(&child, &["rev-parse", "HEAD"]), tip);
    assert_eq!(fs::read_to_string(child.join("lib")).unwrap(), "new\n");
    assert!(run(root, &["status", "--short"]).is_empty());
}

#[test]
#[ignore = "requires Git LFS"]
fn lfs_pointers() {
    let dir = init();
    let root = dir.path();
    operations::change(root, "base", "base\n");
    let repo = Repository::open(root).unwrap();
    operations::apply(
        &repo,
        "lfs_track",
        Action::External(External::LfsTrack("*.sample".into())),
    );
    assert!(
        fs::read_to_string(root.join(".gitattributes"))
            .unwrap()
            .contains("*.sample filter=lfs")
    );
    for n in [1, 128, 1024] {
        for i in 0..n {
            fs::write(
                root.join(format!("{i}.sample")),
                format!(
                    "version https://git-lfs.github.com/spec/v1\noid sha256:{:064x}\nsize 100\n",
                    i + 1
                ),
            )
            .unwrap();
        }
        run(root, &["add", "--", ".gitattributes", "*.sample"]);
        let summary = time(&format!("lfs_missing_{n}_ms"), || {
            tools::lfs_files(&repo).unwrap()
        });
        assert_eq!(summary.matches("Missing in standard cache").count(), n);
        assert!(summary.contains(&format!("{}.sample", n - 1)));
    }
}

#[test]
#[ignore = "requires ssh-keygen"]
fn ephemeral_signing() {
    let (dir, signer) = (init(), tempfile::tempdir().unwrap());
    let root = dir.path();
    let base = operations::change(root, "base", "first\n");
    let key = signer.path().join("test");
    let allowed = signer.path().join("allowed");
    assert!(
        Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key)
            .status()
            .unwrap()
            .success()
    );
    let public = fs::read_to_string(key.with_extension("pub")).unwrap();
    fs::write(&allowed, format!("benchmark@example.org {public}")).unwrap();
    run(root, &["config", "gpg.format", "ssh"]);
    run(root, &["config", "gpg.ssh.program", "ssh-keygen"]);
    run(
        root,
        &[
            "config",
            "gpg.ssh.allowedSignersFile",
            allowed.to_str().unwrap(),
        ],
    );
    fs::write(root.join("base"), "second\n").unwrap();
    run(root, &["add", "base"]);
    let repo = Repository::open(root).unwrap();
    let receipt = operations::apply(
        &repo,
        "ssh_sign",
        Action::Sign {
            key: key.to_str().unwrap().into(),
            message: "Fixture".into(),
        },
    );
    assert!(receipt.contains("Signature status   G"));
    assert_eq!(run(root, &["rev-parse", "HEAD^"]), base);
    assert!(run(root, &["status", "--short"]).is_empty());
}

#[test]
fn external_tools() {
    // A small local process checks the argument order and edits only the copy it is given.
    let helper = tempfile::tempdir().unwrap();
    let source = helper.path().join("editor.rs");
    let exe = helper
        .path()
        .join(format!("test editor{}", std::env::consts::EXE_SUFFIX));
    fs::write(
        &source,
        r#"
        use std::{env,fs};
        fn main(){
            let files: Vec<_> = env::args_os().skip(1).collect();
            let read = |i: usize| fs::read_to_string(&files[i]).unwrap();
            assert_eq!(read(0),"base\n");
            assert_eq!(read(1),"left\n");
            if files.len()==4 {
                assert_eq!(read(2),"right\n");
                assert!(read(3).contains("<<<<<<<"));
            } else {
                assert_eq!(files.len(),2);
            }
            fs::write(files.last().unwrap(),"done\n").unwrap();
        }
    "#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .arg(source)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap()
            .success()
    );
    let dir = init();
    let root = dir.path();
    operations::change(root, "doc", "base\n");
    run(root, &["switch", "-qc", "topic"]);
    operations::change(root, "doc", "right\n");
    run(root, &["switch", "-q", "main"]);
    operations::change(root, "doc", "left\n");
    let repo = Repository::open(root).unwrap();
    let response = operations::apply(
        &repo,
        "external_diff",
        Action::External(External::Diff {
            program: exe.clone(),
            file: "doc".into(),
            old: "HEAD^".into(),
            new: "HEAD".into(),
        }),
    );
    assert!(response.ends_with('0'));
    let path = root.join("doc");
    assert_eq!(fs::read_to_string(&path).unwrap(), "left\n");
    assert_eq!(
        git(root)
            .args(["merge", "topic"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    let before = fs::read(&path).unwrap();
    let stages = run(root, &["ls-files", "-u"]);
    let preview = time("external_merge_open_ms", || {
        tools::MergeResult::open(&repo, &exe, Path::new("doc")).unwrap()
    });
    assert_eq!(preview.text, "done\n");
    assert_eq!(fs::read(&path).unwrap(), before);
    time("external_merge_save_ms", || preview.save(&repo).unwrap());
    assert_eq!(fs::read_to_string(path).unwrap(), "done\n");
    assert_eq!(run(root, &["ls-files", "-u"]), stages);
}

pub(super) fn press(ui: &mut BranchUi, text: &str) {
    ui.wait(text);
    ui.frame(vec![]);
    ui.frame(vec![]);
    ui.click(text);
}

#[test]
fn scheduled_local_fetch() {
    let mut ui = BranchUi::new();
    let path = ui.app.tabs[0].repo.root.clone();
    let server = tempfile::tempdir().unwrap();
    run(server.path(), &["init", "--bare", "-q", "-b", "main"]);
    let endpoint = server.path().to_str().unwrap();
    run(&path, &["remote", "add", "origin", endpoint]);
    ui.app.tabs[0] = Session::open(path.clone()).unwrap();
    let start = Instant::now();
    while ui.app.tabs[0].sync.routes().is_none() {
        assert!(start.elapsed() < Duration::from_secs(8));
        ui.frame(vec![]);
    }
    let menu = |ui: &mut BranchUi| {
        ui.click_icon("More");
        press(ui, "Repository tools…");
        press(ui, "Automatic fetch");
    };
    menu(&mut ui);
    press(&mut ui, "Enable automatic fetch");
    assert!(ui.app.settings.view.fetch_schedules.contains_key(&path));
    ui.key(Key::Escape, Modifiers::NONE);
    let unchanged = ui.app.tabs[0].repo.head.clone();
    run(&path, &["push", endpoint, "feature/share:main"]);
    time("scheduled_fetch_due_to_refresh_ms", || {
        ui.app.tools.fetch_now(path.clone());
        ui.frame(vec![]);
        ui.frame(vec![]);
        ui.wait_for_operation("Automatic fetch");
    });
    let remote = ui.app.tabs[0]
        .repo
        .refs
        .iter()
        .find(|r| r.name == "refs/remotes/origin/main")
        .unwrap();
    assert_eq!(remote.tip, run(server.path(), &["rev-parse", "main"]));
    assert_eq!(unchanged, ui.app.tabs[0].repo.head);
    assert_eq!(
        fs::read_to_string(path.join("toolbar.toml")).unwrap(),
        "Print\n"
    );
    menu(&mut ui);
    press(&mut ui, "Pause");
    assert!(!ui.app.settings.view.fetch_schedules.contains_key(&path));
    ui.key(Key::Escape, Modifiers::NONE);
    ui.app.tools.fetch_now(path);
    ui.frame(vec![]);
    ui.frame(vec![]);
    assert!(ui.app.operation.is_none());
}

#[test]
fn stash_apply_and_drop() {
    use luxogit_core::stash::Action;
    let dir = init();
    let root = dir.path();
    let head = operations::change(root, "doc", "before\n");
    let repo = Repository::open(root).unwrap();
    for message in ["keep", "selected"] {
        fs::write(root.join("doc"), format!("{message}\n")).unwrap();
        let review = repo.stash_review().unwrap();
        review.save(&repo, message, false).unwrap();
    }
    let review = repo.stash_review().unwrap();
    assert_eq!(review.entries.len(), 2);
    let keep = review.entries[1].id();
    time("stash_drop_ms", || {
        review.restore(&repo, 0, Action::Drop).unwrap()
    });
    assert_eq!(fs::read_to_string(root.join("doc")).unwrap(), "before\n");
    let review = repo.stash_review().unwrap();
    assert_eq!(review.entries.len(), 1);
    assert_eq!(review.entries[0].id(), keep);
    time("stash_apply_ms", || {
        review.restore(&repo, 0, Action::Apply).unwrap()
    });
    assert_eq!(repo.stashes().unwrap()[0].id(), keep);
    assert_eq!(fs::read_to_string(root.join("doc")).unwrap(), "keep\n");
    assert_eq!(run(root, &["rev-parse", "HEAD"]), head);
}
