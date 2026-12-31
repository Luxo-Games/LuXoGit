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
    ui.app.settings.view.always_preview_merges = preview;
    start_pull(&mut ui);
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

fn start_pull(ui: &mut BranchUi) {
    load_routes(ui);
    ui.click_icon("Pull");
    ui.wait_for_operation("Pull");
}

fn load_routes(ui: &mut BranchUi) {
    ui.app.tabs[0] = Session::open(ui._dir.path().into()).unwrap();
    let started = Instant::now();
    loop {
        ui.frame(vec![]);
        if ui.app.tabs[0].sync.commit_disabled().is_none() {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn set_preference(ui: &mut BranchUi, label: &str) {
    ui.size = vec2(1280., 900.);
    ui.app.manage_accounts(true);
    ui.wait("When branches diverge on pull");
    for _ in 0..3 {
        ui.frame(vec![]);
    }
    ui.click(label);
    ui.key(Key::Escape, Modifiers::NONE);
}

#[test]
fn manual_fetch_opt_in_persists_and_never_changes_scheduled_fetch() {
    use crate::profile::Profile;
    let (mut ui, before, incoming) = local_upstream(false);
    let root = ui.app.tabs[0].repo.root.clone();
    output(&ui, &["branch", "--track", "idle", "origin/trunk"]);
    load_routes(&mut ui);
    let legacy: Profile = serde_json::from_str("{}").unwrap();
    assert!(legacy.fast_forward_on_fetch.is_empty());
    ui.click_icon("Fetch");
    ui.wait_for_operation("Fetch");
    ui.wait("Fetched origin · Local files unchanged");
    assert_eq!(output(&ui, &["rev-parse", "origin/trunk"]), incoming);
    for branch in ["main", "idle"] {
        assert_eq!(output(&ui, &["rev-parse", branch]), before);
    }

    let label = "Fast-forward branches on manual fetch";
    set_preference(&mut ui, label);
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("graph.json");
    ui.app.settings.view.save(&profile).unwrap();
    ui.app.settings.view = Profile::load(&profile).unwrap();
    assert!(ui.app.settings.view.fast_forward_on_fetch.contains(&root));
    assert!(
        !ui.app
            .settings
            .view
            .fast_forward_on_fetch
            .contains(dir.path())
    );

    // Make the scheduled fetch do real work while both locals can advance.
    output(&ui, &["update-ref", "refs/remotes/origin/trunk", &before]);
    load_routes(&mut ui);
    ui.app.settings.view.fetch_schedules.insert(
        root.clone(),
        serde_json::from_str(r#"{"name":"origin","endpoint":".","minutes":5}"#).unwrap(),
    );
    ui.app.tools.fetch_now(root);
    ui.frame(vec![]);
    ui.wait_for_operation("Scheduled fetch");
    ui.wait("Fetched origin · Local files unchanged");
    assert_eq!(output(&ui, &["rev-parse", "origin/trunk"]), incoming);
    for branch in ["main", "idle"] {
        assert_eq!(output(&ui, &["rev-parse", branch]), before);
    }

    load_routes(&mut ui);
    ui.click_icon("Fetch");
    ui.wait_for_operation("Fetch");
    ui.wait("Fetched origin · 2 updated");
    ui.wait("Compare changes");
    for branch in ["main", "idle"] {
        assert_eq!(output(&ui, &["rev-parse", branch]), incoming);
    }
    assert!(ui._dir.path().join("guide.md").exists());
    set_preference(&mut ui, label);
    assert!(ui.app.settings.view.fast_forward_on_fetch.is_empty());
}

#[test]
fn manual_fetch_chooser_respects_both_current_branch_review_preferences() {
    for preview in [false, true] {
        let (mut ui, before, incoming) = local_upstream(false);
        output(&ui, &["remote", "add", "other", "."]);
        output(&ui, &["branch", "--track", "idle", "origin/trunk"]);
        let root = ui.app.tabs[0].repo.root.clone();
        ui.app.settings.view.fast_forward_on_fetch.insert(root);
        ui.app.settings.view.always_preview_merges = preview;
        ui.app.settings.view.pull_immediately = preview;
        load_routes(&mut ui);
        ui.click_icon("Fetch");
        ui.wait("Fetch remote branches");
        ui.wait("Fetch all branches on this remote and fast-forward eligible local branches. Checked-out branches stay in place.");
        ui.click("Fetch and fast-forward");
        ui.wait_for_operation("Fetch and fast-forward");
        ui.wait("Fetched origin · 1 updated · 1 skipped");
        assert_eq!(output(&ui, &["rev-parse", "idle"]), incoming);
        assert_eq!(output(&ui, &["rev-parse", "HEAD"]), before);
        assert!(!ui._dir.path().join("guide.md").exists());
    }
}

#[test]
fn repository_preferences_restore_and_switch_only_the_open_review() {
    use crate::profile::{Profile, PullPreference};
    let (mut merge, merge_tip, _) = local_upstream(true);
    let (mut rebase, rebase_tip, _) = local_upstream(true);
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("graph.json");
    set_preference(&mut merge, "Merge");
    merge.app.settings.view.save(&profile).unwrap();
    rebase.app.settings.view = Profile::load(&profile).unwrap();
    set_preference(&mut rebase, "Rebase");
    rebase.app.settings.view.save(&profile).unwrap();
    let saved = Profile::load(&profile).unwrap();
    assert_eq!(
        saved.pull_preferences[&merge.app.tabs[0].repo.root],
        PullPreference::Merge
    );
    assert_eq!(
        saved.pull_preferences[&rebase.app.tabs[0].repo.root],
        PullPreference::Rebase
    );

    for (ui, tip, preferred, switch, alternate) in [
        (
            &mut merge,
            merge_tip,
            "Start merge",
            "Review rebase",
            "Start rebase",
        ),
        (
            &mut rebase,
            rebase_tip,
            "Start rebase",
            "Review merge",
            "Start merge",
        ),
    ] {
        ui.app.settings.view = Profile::load(&profile).unwrap();
        ui.size = vec2(760., 480.);
        let index = output(ui, &["ls-files", "--stage"]);
        let file = ui._dir.path().join("toolbar.toml");
        let contents = std::fs::read(&file).unwrap();
        start_pull(ui);
        ui.wait(preferred);
        assert!(ui.app.operation.is_none());
        let button = ui.wait(switch);
        assert!(Rect::from_min_size(Pos2::ZERO, ui.size).contains(button));
        ui.click_at(button);
        ui.wait(alternate);
        ui.key(Key::Escape, Modifiers::NONE);
        assert!(ui.app.tabs[0].branches.review.is_none());
        assert_eq!(output(ui, &["rev-parse", "HEAD"]), tip);
        assert_eq!(output(ui, &["ls-files", "--stage"]), index);
        assert_eq!(std::fs::read(file).unwrap(), contents);
        assert_eq!(output(ui, &["status", "--porcelain"]), "");
        assert_eq!(
            ui.app.settings.view.pull_preferences,
            saved.pull_preferences
        );
    }
    set_preference(&mut merge, "Ask every time");
    merge.app.settings.view.save(&profile).unwrap();
    merge.app.settings.view = Profile::load(&profile).unwrap();
    assert_eq!(merge.app.settings.view.pull_preferences.len(), 1);
    start_pull(&mut merge);
    merge.wait("Review rebase");
    merge.wait("Merge");
    assert!(merge.app.tabs[0].branches.review.is_none());
}

#[test]
fn preferred_rebase_does_not_change_clean_fast_forward_controls() {
    for preview in [false, true] {
        let (mut ui, before, incoming) = local_upstream(false);
        set_preference(&mut ui, "Rebase");
        ui.app.settings.view.always_preview_merges = preview;
        start_pull(&mut ui);
        if preview {
            ui.wait("Review fast-forward");
            assert_eq!(output(&ui, &["rev-parse", "HEAD"]), before);
        } else {
            ui.wait(&format!(
                "Fast-forwarded main   {} → {}",
                &before[..8],
                &incoming[..8]
            ));
            assert_eq!(output(&ui, &["rev-parse", "HEAD"]), incoming);
        }
    }
}

#[test]
fn preferred_rebase_keeps_non_linear_history_compare_only() {
    let (mut ui, _, _) = local_upstream(true);
    output(
        &ui,
        &[
            "merge",
            "-q",
            "--no-ff",
            "-s",
            "ours",
            "-m",
            "Local merge",
            "feature/share",
        ],
    );
    let tip = output(&ui, &["rev-parse", "HEAD"]);
    set_preference(&mut ui, "Rebase");
    start_pull(&mut ui);
    ui.wait("Compare only");
    assert!(!ui.labels.iter().any(|(label, _)| label == "Start rebase"));
    ui.click("Review merge");
    ui.wait("Start merge");
    ui.click("Review rebase");
    ui.wait("Compare only");
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), tip);
}

#[test]
fn local_pull_ignores_connected_https_push_remote_and_fast_forwards_by_default() {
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
    ui.wait_for_operation("Pull");
    ui.wait(&format!(
        "Fast-forwarded main   {} → {}",
        &before[..8],
        &incoming[..8]
    ));
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), incoming);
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
    ui.wait_for_operation("Fast-forward");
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
    ui.wait_for_operation("Merge");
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
    ui.wait_for_operation("Start rebase");
    ui.wait("Rebase complete");
    assert_eq!(output(&ui, &["rev-parse", "HEAD~1"]), incoming);
    assert_eq!(output(&ui, &["branch", "--show-current"]), "main");
    assert_eq!(
        output(&ui, &["rev-parse", "refs/remotes/origin/trunk"]),
        incoming
    );
    assert_eq!(output(&ui, &["show", "HEAD:toolbar.toml"]), "Print");
}
