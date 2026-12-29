use super::*;
use std::fs;

fn external(root: &Path, args: &[&str]) {
    let output = git(root).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn until(ui: &mut BranchUi, ready: impl Fn(&Session) -> bool) {
    let start = Instant::now();
    loop {
        ui.frame(vec![]);
        if ready(&ui.app.tabs[ui.app.active]) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(25), "{:?}", ui.labels);
        std::thread::sleep(Duration::from_millis(12));
    }
}

#[test]
fn terminal_stage_and_commit_refresh_the_graph_without_losing_prompt_focus() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let original = ui.app.tabs[0].repo.head.clone();
    fs::write(root.join("toolbar.toml"), "Terminal edit\n").unwrap();
    until(&mut ui, |tab| tab.changes.counts() == Some((1, 0)));
    ui.click_icon("More");
    ui.click("Terminal");
    ui.wait(">");
    let prompt = Id::new("terminal command").with(&root);
    for (command, counts) in [
        ("git add -- toolbar.toml", (1, 1)),
        (
            "git -c user.name=Tester -c user.email=test@example.org -c commit.gpgsign=false -c core.hooksPath=.git/empty-hooks commit -qm FromTerminal",
            (0, 0),
        ),
    ] {
        assert!(ui.ctx.memory(|m| m.has_focus(prompt)));
        ui.frame(vec![Event::Text(command.into())]);
        ui.key(Key::Enter, Modifiers::NONE);
        until(&mut ui, |tab| {
            tab.changes.counts() == Some(counts) && (counts.0 != 0 || tab.repo.head != original)
        });
    }
    let tab = &ui.app.tabs[0];
    assert_eq!(
        tab.entries[tab.head_row.unwrap()].commit.subject,
        "FromTerminal"
    );
    assert!(ui.ctx.memory(|m| m.has_focus(prompt)));
}

#[test]
fn edits_index_and_commit_update_the_selected_worktree() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let file = root.join("toolbar.toml");
    let original = ui.app.tabs[0].repo.head.clone().unwrap();
    ui.app.tabs[0].select(&ui.ctx, 0, false);
    let selected = ui.app.tabs[0].entries[0].commit.id.clone();
    until(&mut ui, |tab| tab.changes.counts() == Some((0, 0)));
    fs::write(&file, "Print\nFirst\n").unwrap();
    ui.click("1 file · 0 staged");
    ui.click("toolbar.toml");
    ui.wait("+First");
    fs::write(&file, "Print\nSecond\n").unwrap();
    ui.wait("+Second");
    external(&root, &["add", "toolbar.toml"]);
    ui.wait("Unstage hunk");
    assert_eq!(ui.app.tabs[0].changes.counts(), Some((1, 1)));
    ui.click("Summary");
    ui.frame(vec![Event::Text("Keep".into())]);
    external(&root, &["commit", "-qm", "External commit"]);
    until(&mut ui, |tab| {
        tab.repo.head.as_ref() != Some(&original) && tab.changes.counts() == Some((0, 0))
    });
    let tab = &ui.app.tabs[0];
    assert_eq!(
        tab.entries[tab.head_row.unwrap()].commit.subject,
        "External commit"
    );
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, selected);
    assert!(
        tab.repo
            .refs
            .iter()
            .any(|r| r.short() == "main" && Some(&r.tip) == tab.repo.head.as_ref())
    );
    ui.frame(vec![Event::Text(" typing".into())]);
    assert_eq!(
        ui.app.tabs[0].changes.message_draft().as_deref(),
        Some("Keep typing")
    );
}

#[test]
fn editor_warns_before_save_and_keeps_keyboard_focus() {
    let mut ui = BranchUi::new();
    let file = ui.app.tabs[0].repo.root.join("toolbar.toml");
    fs::write(&file, "Working\n").unwrap();
    ui.click("1 file · 0 staged");
    let row = ui.wait("toolbar.toml");
    ui.click_at(row);
    ui.click_at(row);
    ui.click("Full file");
    ui.click("Working\n");
    ui.key(Key::End, Modifiers::COMMAND);
    ui.frame(vec![Event::Text(" draft".into())]);
    ui.wait("Unsaved edits");
    fs::write(&file, "External write\n").unwrap();
    ui.wait("File changed on disk. Your draft is still open. Review disk changes before saving.");
    ui.frame(vec![Event::Text(" kept".into())]);
    ui.wait("Working draft kept\n");
    ui.click("Copy draft");
    assert!(ui.copied.take().unwrap().contains("draft kept"));
    assert_eq!(fs::read_to_string(file).unwrap(), "External write\n");
}

#[test]
fn staged_full_file_tracks_the_index_without_following_unstaged_edits() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let file = root.join("toolbar.toml");
    fs::write(&file, "First index\n").unwrap();
    external(&root, &["add", "toolbar.toml"]);
    ui.click("1 file · 1 staged");
    let row = ui.wait("toolbar.toml");
    ui.click_at(row);
    ui.click_at(row);
    ui.click("Full file");
    ui.wait("First index\n");
    fs::write(&file, "Second index\n").unwrap();
    external(&root, &["add", "toolbar.toml"]);
    fs::write(&file, "Different on disk\n").unwrap();
    ui.wait("Second index\n");
    ui.wait("Staged · read-only");
}

#[test]
fn unavailable_root_warns_and_recovers_without_a_new_head_event() {
    let mut ui = BranchUi::new();
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("checkout");
    let renamed = parent.path().join("away");
    fs::create_dir(&root).unwrap();
    external(&root, &["init", "-q", "-b", "main"]);
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    until(&mut ui, |tab| tab.changes.counts() == Some((0, 0)));
    fs::write(root.join("one"), "1").unwrap();
    until(&mut ui, |tab| tab.changes.counts() == Some((1, 0)));
    fs::rename(&root, &renamed).unwrap();
    let start = Instant::now();
    while ui.app.watch.as_ref().unwrap().error.is_none() {
        assert!(start.elapsed() < Duration::from_secs(12));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(12));
    }
    assert_eq!(ui.app.tabs[0].changes.counts(), Some((1, 0)));
    fs::write(renamed.join("two"), "2").unwrap();
    fs::rename(&renamed, &root).unwrap();
    until(&mut ui, |tab| tab.changes.counts() == Some((2, 0)));
    assert!(ui.app.watch.as_ref().unwrap().error.is_none());
}

#[test]
fn switching_during_bursts_rechecks_linked_checkout_and_shared_refs() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let other = tempfile::tempdir().unwrap();
    let path = other.path().join("linked");
    external(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            path.to_str().unwrap(),
        ],
    );
    ui.app.tabs.push(Session::open(path.clone()).unwrap());
    for i in 0..15 {
        fs::write(root.join("one"), i.to_string()).unwrap();
        fs::write(path.join("two"), i.to_string()).unwrap();
        if i == 6 {
            ui.app.active = 1;
            ui.frame(vec![]);
        }
    }
    external(&path, &["add", "two"]);
    until(&mut ui, |tab| tab.changes.counts() == Some((1, 1)));
    assert_eq!(ui.app.active, 1);
    external(&path, &["commit", "-qm", "Linked tip"]);
    until(&mut ui, |tab| {
        tab.changes.counts() == Some((0, 0))
            && tab.entries[tab.head_row.unwrap()].commit.subject == "Linked tip"
    });
    let tip = ui.app.tabs[1].repo.head.clone().unwrap();
    ui.app.active = 0;
    until(&mut ui, |tab| {
        tab.changes.counts() == Some((1, 0))
            && tab
                .repo
                .refs
                .iter()
                .any(|r| r.short() == "linked" && r.tip == tip)
    });
    ui.click("1 file · 0 staged");
    ui.click("one");
    ui.wait("+14");
    assert_eq!(ui.app.active, 0);
}
