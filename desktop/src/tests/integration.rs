use super::*;

fn output(ui: &BranchUi, args: &[&str]) -> String {
    let result = git(ui._dir.path()).args(args).output().unwrap();
    assert!(result.status.success(), "{args:?} {:?}", result.stderr);
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

#[test]
fn merge_commit_columns_expand_independently_and_recheck_restarts_both() {
    use crate::{
        branches::{Mode, Pair},
        review::ReviewView,
    };
    use luxogit_core::Revision;

    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    let mut import = git(&root)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = import.stdin.take().unwrap();
    for (branch, base) in [("incoming", "feature/share"), ("current", "main")] {
        for i in 1..=102 {
            let subject = format!("{branch} {i}");
            writeln!(input, "commit refs/heads/{branch}\ncommitter Test <test@example.org> 1700000000 +0000\ndata {}\n{subject}", subject.len()).unwrap();
            if i == 1 {
                writeln!(input, "from refs/heads/{base}").unwrap();
            }
            writeln!(input).unwrap();
        }
    }
    drop(input);
    assert!(import.wait().unwrap().success());
    output(&ui, &["switch", "-q", "current"]);
    ui.app.tabs[0] = Session::open(root).unwrap();
    let repo = ui.app.tabs[0].repo.clone();
    let named = |name| {
        Revision::Named(
            repo.refs
                .iter()
                .find(|r| r.short() == name)
                .unwrap()
                .clone(),
        )
    };
    let pair = Pair {
        source: named("incoming"),
        target: named("current"),
    };
    ui.size = vec2(1280.0, 5400.0);
    ui.app.tabs[0].branches.review = Some(ReviewView::new(&ui.ctx, &repo, pair, Mode::Merge));
    ui.click("Commits");
    ui.wait("incoming 3");
    ui.wait("current 3");
    ui.click("Show more commits");
    ui.wait("incoming 1");
    assert!(!ui.labels.iter().any(|(s, _)| s == "current 1"));
    ui.click("Show more commits");
    ui.wait("current 1");
    ui.wait("incoming 1");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Show more commits"));
    ui.click("Recheck");
    ui.click("Commits");
    let more = ui.wait("Show more commits");
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| s == "incoming 1" || s == "current 1")
    );
    output(&ui, &["branch", "-f", "incoming", "main"]);
    ui.click_at(more);
    ui.wait("Refresh preview");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Start merge"));
    assert_eq!(
        output(&ui, &["rev-parse", "HEAD"]),
        repo.head.as_deref().unwrap()
    );
}

#[test]
fn explicit_merge_fast_forwards_without_opening_a_preview() {
    let mut ui = BranchUi::forward_with_preference(true, false);
    ui.wait_for_operation("Fast-forward via Merge");
    assert!(ui.app.tabs[0].branches.review.is_none());
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), ui.commit_id("Share"));
    assert_eq!(output(&ui, &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(
        std::fs::read_to_string(ui._dir.path().join("toolbar.toml"))
            .unwrap()
            .trim(),
        "Share"
    );
}

#[test]
fn shift_merge_previews_once_and_leaves_the_preference_off() {
    let mut ui = BranchUi::new();
    output(&ui, &["switch", "-q", "feature/share"]);
    output(&ui, &["branch", "-f", "main", "HEAD~1"]);
    output(&ui, &["switch", "-q", "main"]);
    ui.app.tabs[0] = Session::open(ui._dir.path().to_owned()).unwrap();
    ui.frame(vec![]);
    ui.frame(vec![]);
    ui.drag(ui.pill("feature/share"), ui.pill("main"));
    let pos = ui.wait("Merge feature/share into main");
    for pressed in [true, false] {
        ui.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::SHIFT,
            },
        ]);
    }
    ui.wait("Fast-forward main");
    assert!(!ui.app.settings.view.always_preview_merges);
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), ui.commit_id("Start"));
    assert!(ui.app.operation.is_none());
}

#[test]
fn explicit_merge_creates_both_parents_only_after_a_clean_forecast() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_path_buf();
    // The test Git helper ignores system config. Give both Git processes
    // the same line-ending policy, including after checking out guide.md.
    output(&ui, &["config", "core.autocrlf", "false"]);
    output(&ui, &["config", "user.name", "Folio Tester"]);
    output(&ui, &["config", "user.email", "folio@example.org"]);
    output(&ui, &["switch", "-qc", "docs/export", "HEAD~1"]);
    std::fs::write(root.join("guide.md"), "Export\n").unwrap();
    output(&ui, &["add", "guide.md"]);
    output(&ui, &["commit", "-qm", "Add export guide"]);
    let source = output(&ui, &["rev-parse", "HEAD"]);
    output(&ui, &["switch", "-q", "main"]);
    let target = output(&ui, &["rev-parse", "HEAD"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.frame(vec![]);
    ui.frame(vec![]);
    ui.drag(ui.pill("docs/export"), ui.pill("main"));
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), target);
    ui.click("Merge docs/export into main");
    ui.wait_for_operation("Merge docs/export into main");
    ui.wait("Merged docs/export into main");
    assert!(ui.app.tabs[0].branches.review.is_none());
    assert_eq!(
        output(&ui, &["show", "--format=%P", "-s", "HEAD"]),
        format!("{target} {source}")
    );
    assert_eq!(output(&ui, &["rev-parse", "docs/export"]), source);
    assert_eq!(output(&ui, &["status", "--porcelain"]), "");
    assert!(root.join("guide.md").exists());
}

#[test]
fn blocked_merge_does_not_run_on_recheck() {
    let mut ui = BranchUi::new();
    let target = output(&ui, &["rev-parse", "HEAD"]);
    let path = ui._dir.path().join("toolbar.toml");
    std::fs::write(&path, "Print draft\n").unwrap();
    ui.drag(ui.pill("feature/share"), ui.pill("main"));
    ui.click("Merge feature/share into main");
    ui.wait_for_operation("Merge feature/share into main");
    ui.wait("Unstaged changes");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Print draft\n");
    std::fs::write(&path, "Print\n").unwrap();
    ui.click("Recheck");
    ui.wait("Start merge");
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), target);
    assert!(!ui._dir.path().join(".git/MERGE_HEAD").exists());
}

#[test]
fn git_confirmation_defaults_and_saved_preferences() {
    let mut ui = BranchUi::new();
    let defaults = &ui.app.settings.view;
    assert!(defaults.fetch_immediately && defaults.pull_immediately && defaults.push_immediately);
    assert!(!defaults.always_preview_merges);
    ui.click("Settings");
    ui.click("Git");
    ui.click("Fetch immediately");
    ui.click("Pull immediately");
    ui.click("Push immediately");
    ui.click("Merges");
    ui.click("Always preview merges");
    ui.click("Done");
    let json = serde_json::to_string(&ui.app.settings.view).unwrap();
    let saved: crate::profile::Profile = serde_json::from_str(&json).unwrap();
    assert!(saved.always_preview_merges);
    assert!(!saved.fetch_immediately && !saved.pull_immediately && !saved.push_immediately);
    let old: crate::profile::Profile = serde_json::from_str("{}").unwrap();
    assert!(!old.always_preview_merges);
    assert!(old.fetch_immediately && old.pull_immediately && old.push_immediately);
}

fn shared_tip_item(name: &str) -> (BranchUi, Pos2) {
    let mut ui = BranchUi::new();
    output(&ui, &["branch", "alias", "main"]);
    output(&ui, &["update-ref", "refs/remotes/origin/shared", "main"]);
    output(&ui, &["tag", "v1", "main"]);
    ui.app.tabs[0] = Session::open(ui._dir.path().to_owned()).unwrap();
    ui.click("+3");
    let title = ui.wait(&format!("Refs at {}", &ui.commit_id("Print")[..7]));
    let pos = ui
        .labels
        .iter()
        .rev()
        .find(|(t, p)| t == name && p.y > title.y)
        .unwrap()
        .1;
    (ui, pos)
}

#[test]
fn shared_tip_click_checks_out_the_named_branch_in_one_step() {
    let (mut ui, pos) = shared_tip_item("alias");
    ui.click_at(pos);
    ui.wait_for_operation("Checkout branch at shared tip");
    ui.wait_for_branch("alias");
    assert_eq!(output(&ui, &["branch", "--show-current"]), "alias");
}

#[test]
fn shared_tip_right_click_opens_actions_without_switching() {
    let (mut ui, pos) = shared_tip_item("alias");
    ui.context(pos);
    ui.wait("Checkout alias");
    assert!(ui.app.operation.is_none());
    assert_eq!(output(&ui, &["branch", "--show-current"]), "main");
    ui.click("Checkout alias");
    ui.wait_for_operation("Checkout alias");
    ui.wait_for_branch("alias");
}

#[test]
fn shared_tip_keyboard_menu_returns_focus_to_the_dropdown() {
    let (mut ui, pos) = shared_tip_item("alias");
    ui.frame(vec![Event::PointerMoved(pos)]);
    ui.ctx
        .interaction_snapshot(|s| s.hovered.clone())
        .into_iter()
        .filter_map(|id| ui.ctx.read_response(id))
        .find(|hit| hit.sense.senses_click())
        .unwrap()
        .request_focus();
    ui.key(Key::F10, Modifiers::SHIFT);
    ui.wait("Checkout alias");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.frame(vec![]);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait(&format!("Refs at {}", &ui.commit_id("Print")[..7]));
    assert!(ui.app.operation.is_none());
}

#[test]
fn shared_tip_click_on_current_branch_just_closes_the_dropdown() {
    let (mut ui, pos) = shared_tip_item("main");
    ui.click_at(pos);
    ui.frame(vec![]);
    assert!(!Popup::is_any_open(&ui.ctx));
    assert!(!ui.app.tabs[0].branches.busy());
    assert!(ui.app.operation.is_none());
}

#[test]
fn shared_tip_remote_and_tag_still_require_confirmation() {
    for (name, title) in [("origin/shared", "Track origin/shared"), ("v1", "Tag v1")] {
        let (mut ui, pos) = shared_tip_item(name);
        ui.click_at(pos);
        ui.wait(title);
        assert!(ui.app.operation.is_none());
        assert_eq!(output(&ui, &["branch", "--show-current"]), "main");
    }
}

#[test]
fn graph_cherry_pick_sequence_uses_search_keyboard_reordering_and_explicit_review() {
    let mut ui = BranchUi::new();
    ui.size = vec2(1500., 960.);
    let root = ui._dir.path().to_owned();
    output(&ui, &["config", "user.name", "Folio Tester"]);
    output(&ui, &["config", "user.email", "test@example.org"]);
    output(&ui, &["switch", "-c", "topic"]);
    for name in ["Alpha", "Spacer one", "Beta", "Spacer two", "Gamma"] {
        std::fs::write(root.join(name), name).unwrap();
        output(&ui, &["add", name]);
        output(&ui, &["commit", "-m", name]);
    }
    output(&ui, &["switch", "main"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    let before = output(&ui, &["rev-parse", "HEAD"]);
    let a = ui.commit_id("Alpha");
    let b = ui.commit_id("Beta");
    let c = ui.commit_id("Gamma");
    let menu = |ui: &mut BranchUi, subject| {
        let p = ui.wait(subject);
        ui.context(p);
        ui.wait("Commit actions");
    };
    menu(&mut ui, "Alpha");
    ui.click("Add to cherry-pick sequence");
    ui.wait(&format!("Destination · main · {}", &before[..8]));
    ui.wait(&format!("1. {}", &a[..8]));
    ui.click("Close");
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in history");
    ui.frame(vec![Event::Text("Beta".into())]);
    ui.wait("1 match");
    ui.key(Key::Enter, Modifiers::NONE);
    let tab = &ui.app.tabs[0];
    let row = tab.selected.unwrap();
    assert_eq!(tab.entries[row].commit.id, b);
    ui.ctx.memory_mut(|m| m.request_focus(tab.row_id(row)));
    ui.key(Key::F10, Modifiers::SHIFT);
    ui.click("Add to cherry-pick sequence");
    ui.wait(&format!("2. {}", &b[..8]));
    ui.click("Close");
    menu(&mut ui, "Gamma");
    ui.click("Add to cherry-pick sequence");
    ui.wait(&format!("3. {}", &c[..8]));
    ui.click("Close");
    menu(&mut ui, "Gamma");
    ui.click("Add to cherry-pick sequence");
    ui.wait(&format!("{} is already in this sequence.", &c[..8]));
    ui.click("Remove");
    ui.wait(&format!("1. {}", &b[..8]));
    ui.click("Down");
    ui.wait(&format!("1. {}", &c[..8]));
    ui.wait(&format!("2. {}", &b[..8]));
    ui.click("Review sequence");
    ui.wait("Start cherry-picks");
    ui.frame(vec![]);
    let order = ui
        .labels
        .iter()
        .filter_map(|(text, _)| {
            text.split_once(' ')
                .filter(|(id, _)| id.len() == 40 || id.len() == 64)
        })
        .collect::<Vec<_>>();
    assert_eq!(order, [(c.as_str(), "Gamma"), (b.as_str(), "Beta")]);
    assert!(!ui.labels.iter().any(|(s, _)| s.contains(&a)));
    ui.click("Close");
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), before);
    assert_eq!(output(&ui, &["status", "--short"]), "");
    menu(&mut ui, "Alpha");
    ui.click("Edit cherry-pick sequence (2)");
    ui.click("Review sequence");
    ui.click("Start cherry-picks");
    ui.wait_for_operation("Start cherry-picks");
    ui.click("Close");
    assert_eq!(output(&ui, &["log", "-2", "--format=%s"]), "Beta\nGamma");
    assert_eq!(ui.app.tabs[0].branches.picks.len(), 0);
    assert!(root.join("Beta").exists() && root.join("Gamma").exists());
    assert!(!root.join("Alpha").exists());
}

#[test]
fn graph_cherry_pick_sequence_survives_checkout_and_requires_its_original_destination() {
    let mut ui = BranchUi::new();
    output(&ui, &["config", "core.autocrlf", "false"]);
    ui.size.y = 980.;
    let main = ui.commit_id("Print");
    let share = ui.commit_id("Share");
    let start = ui.commit_id("Start");
    for subject in ["Share", "Start"] {
        let row = ui.wait(subject);
        ui.context(row);
        ui.click("Add to cherry-pick sequence");
        ui.wait("Review sequence");
        ui.click("Close");
    }
    let warning = "The destination branch or its tip changed. Return to the original checkout or clear this sequence and start again.";
    for branch in ["feature/share", "main"] {
        ui.frame(vec![]);
        let point = ui.pill(branch);
        ui.context(point);
        ui.click(&format!("Checkout {branch}"));
        ui.wait_for_operation("Checkout branch from graph");
        ui.wait_for_branch(branch);
        assert_eq!(ui.app.tabs[0].branches.picks.len(), 2);
        let row = ui.wait("Start");
        ui.context(row);
        ui.click("Edit cherry-pick sequence (2)");
        ui.wait(&format!("Destination · main · {}", &main[..8]));
        ui.wait(&format!("1. {}", &share[..8]));
        ui.wait(&format!("2. {}", &start[..8]));
        if branch == "main" {
            assert!(!ui.labels.iter().any(|(s, _)| s == warning));
            ui.click("Review sequence");
            ui.wait("Start cherry-picks");
        } else {
            ui.wait(warning);
            ui.click("Review sequence");
            assert!(!ui.app.tools.running());
            ui.wait(warning);
        }
        ui.click("Close");
    }
    assert_eq!(output(&ui, &["rev-parse", "HEAD"]), main);
    assert_eq!(output(&ui, &["status", "--short"]), "");
}
