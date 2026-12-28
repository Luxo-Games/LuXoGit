use super::*;

fn output(ui: &BranchUi, args: &[&str]) -> String {
    let result = git(ui._dir.path()).args(args).output().unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

// Publish from another local branch through an ordinary fetch mapping.
// The differently named upstream makes the direction observable.
fn local_upstream(diverged: bool) -> (BranchUi, String, String) {
    let ui = BranchUi::new();
    let before = output(&ui, &["rev-parse", "HEAD"]);
    output(&ui, &["config", "user.name", "Folio Tester"]);
    output(&ui, &["config", "user.email", "test@example.org"]);
    output(&ui, &["config", "core.autocrlf", "false"]);
    output(&ui, &["remote", "add", "origin", "."]);
    output(
        &ui,
        &[
            "switch",
            "-qc",
            "trunk",
            if diverged { "HEAD~1" } else { "HEAD" },
        ],
    );
    output(&ui, &["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    std::fs::write(ui._dir.path().join("guide.md"), "Guide\n").unwrap();
    output(&ui, &["add", "guide.md"]);
    output(&ui, &["commit", "-qm", "Write guide"]);
    let incoming = output(&ui, &["rev-parse", "HEAD"]);
    output(&ui, &["switch", "-q", "main"]);
    output(&ui, &["branch", "--set-upstream-to=origin/trunk"]);
    (ui, before, incoming)
}

fn pull(diverged: bool, preview: bool) -> (BranchUi, String, String) {
    pull_with_options(diverged, preview, false)
}

fn pull_with_options(diverged: bool, preview: bool, immediate: bool) -> (BranchUi, String, String) {
    let (mut ui, before, incoming) = local_upstream(diverged);
    ui.app.settings.view.pull_immediately = immediate;
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    ui.app.settings.view.always_preview_merges = preview;
    let started = Instant::now();
    loop {
        ui.frame(vec![]);
        if ui.app.tabs[0].sync.commit_disabled().is_none() {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(10));
    }
    ui.click_icon("Pull");
    ui.wait_for_operation();
    if immediate && !diverged && !preview {
        return (ui, before, incoming);
    }
    ui.wait("origin/trunk → main");
    ui.wait(if diverged {
        "1 incoming · 1 outgoing"
    } else {
        "1 incoming · 0 outgoing"
    });
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), before);
    assert_eq!(
        output(&ui, &["rev-parse", "refs/remotes/origin/trunk"]),
        incoming
    );
    (ui, before, incoming)
}

#[test]
fn local_pull_ignores_connected_https_push_remote_and_opens_review_by_default() {
    let (mut ui, before, incoming) = local_upstream(false);
    let url = "https://git.example/team/notes.git";
    output(&ui, &["remote", "add", "publish", url]);
    output(&ui, &["config", "branch.main.pushRemote", "publish"]);
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    let accounts = &mut ui.app.settings.view.accounts;
    *accounts = serde_json::from_str(
        r#"{
            "hosts": {"https://git.example": ["alex"]},
            "connected": {"https://git.example@alex": 35},
            "checkouts": {}, "projects": {}
        }"#,
    )
    .unwrap();
    accounts.assign(&ui.app.tabs[0].repo.root, url, "alex");
    assert!(accounts.connection(url, Some("alex")).is_some());
    ui.wait("@alex");
    assert_eq!(ui.app.tabs[0].sync.account_endpoint(), Some(url));

    ui.click_icon("Pull");
    ui.wait_for_operation();
    ui.wait("Pull · Review incoming commits");
    ui.wait("origin/trunk → main");
    ui.wait("1 incoming · 0 outgoing");
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), before);
    assert_eq!(output(&ui, &["rev-parse", "origin/trunk"]), incoming);
}

#[test]
fn immediate_pull_only_applies_clean_fast_forwards_without_preview() {
    let (mut ui, before, incoming) = pull_with_options(false, false, true);
    ui.wait(&format!(
        "Fast-forwarded main   {} → {}",
        &before[..8],
        &incoming[..8]
    ));
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), incoming);
    let (mut ui, _, _) = pull_with_options(true, false, true);
    ui.wait("Review rebase");
    let (mut ui, _, _) = pull_with_options(false, true, true);
    ui.wait("Review fast-forward");
}

#[test]
fn pull_fast_forward_requires_one_explicit_confirmation_and_respects_preview() {
    let (mut ui, _, incoming) = pull(false, false);
    ui.click("Fast-forward");
    ui.wait_for_operation();
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), incoming);
    assert!(ui._dir.path().join("guide.md").exists());
    let (mut ui, before, _) = pull(false, true);
    ui.click("Review fast-forward");
    ui.wait("Fast-forward main");
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), before);
}

#[test]
fn diverged_pull_explicit_clean_merge_records_both_parents() {
    let (mut ui, before, incoming) = pull(true, false);
    ui.wait("Review rebase");
    ui.click("Merge");
    ui.wait_for_operation();
    assert_eq!(
        output(&ui, &["show", "--format=%P", "-s", "HEAD"]),
        format!("{before} {incoming}")
    );
    assert_eq!(output(&ui, &["rev-parse", "trunk"]), incoming);
}

#[test]
fn diverged_pull_rebase_reviews_and_only_rewrites_local_commits() {
    let (mut ui, before, incoming) = pull(true, false);
    ui.click("Review rebase");
    ui.wait("Rebase main onto Remote · origin/trunk");
    ui.wait("Start rebase");
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), before);
    ui.click("Start rebase");
    ui.wait_for_operation();
    ui.wait("Rebase complete");
    assert_eq!(output(&ui, &["rev-parse", "HEAD~1"]), incoming);
    assert_eq!(output(&ui, &["branch", "--show-current"]), "main");
    assert_eq!(
        output(&ui, &["rev-parse", "refs/remotes/origin/trunk"]),
        incoming
    );
    assert_eq!(output(&ui, &["show", "HEAD:toolbar.toml"]), "Print");
}
