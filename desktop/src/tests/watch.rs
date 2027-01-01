use super::*;
use crate::watch::Initial;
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

fn add_other_tab(ui: &mut BranchUi) -> tempfile::TempDir {
    let other = tempfile::tempdir().unwrap();
    external(other.path(), &["init", "-q", "-b", "other"]);
    ui.app
        .tabs
        .push(Session::open(other.path().to_owned()).unwrap());
    other
}

fn activate(ui: &mut BranchUi, index: usize) {
    let name = ui.app.tabs[index]
        .repo
        .root
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    ui.click(&name);
    ui.frame(vec![]);
    assert_eq!(ui.app.active, index);
}

fn caught_up(ui: &mut BranchUi) {
    let start = Instant::now();
    loop {
        ui.frame(vec![]);
        let watch = ui.app.watch.as_ref().unwrap();
        let tab = &ui.app.tabs[ui.app.active];
        if watch.caught_up() && !tab.sync.loading_routes() && !tab.changes.reading() {
            assert!(watch.error.is_none(), "{:?}", watch.error);
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(25), "{:?}", ui.labels);
        std::thread::sleep(Duration::from_millis(12));
    }
}

pub(super) fn graph_stashes(tab: &Session) -> Vec<(usize, String)> {
    let rows = tab.graph_rows();
    (0..rows.visual(tab.entries.len()))
        .filter_map(|row| rows.stash(row))
        .map(|stash| (stash.index, stash.entry.commit.id.clone()))
        .collect()
}

fn open_first(
    ui: &mut BranchUi,
    initial: Initial,
) -> (Session, std::sync::mpsc::Sender<std::io::Result<Session>>) {
    let root = ui.app.tabs.pop().unwrap().repo.root.clone();
    let mut opening = Opening::foreground(None, root, initial);
    let result = opening.job.hold_result();
    ui.app.opening = Some(opening);
    result
}

fn released(live: std::sync::Weak<std::sync::OnceLock<Context>>) {
    // Platform watcher threads finish asynchronously after the handle drops.
    let start = Instant::now();
    while live.upgrade().is_some() {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn foreground_open_covered_before_refs_avoids_a_second_scan() {
    let mut ui = BranchUi::new();
    let mut initial = Initial::start(ui._dir.path());
    let live = initial.finish(false);
    let (session, release) = open_first(&mut ui, initial);
    let original = session.repo.clone();
    assert!(release.send(Ok(session)).is_ok());
    caught_up(&mut ui);
    assert!(live.upgrade().is_some());
    assert_eq!(ui.app.watch.as_ref().unwrap().scans, 0);
    assert_eq!(ui.app.tabs[0].changes.counts(), Some((0, 0)));
    assert!(Arc::ptr_eq(&original, &ui.app.tabs[0].repo));

    // Directory metadata noise on Windows must not mask child file edits.
    fs::write(original.root.join("scratch.txt"), "local").unwrap();
    until(&mut ui, |tab| tab.changes.counts() == Some((1, 0)));
    fs::write(original.root.join(".git/info/exclude"), "/scratch.txt\n").unwrap();
    until(&mut ui, |tab| tab.changes.counts() == Some((0, 0)));

    ui.app.remove_tab(0);
    ui.frame(vec![]);
    assert!(ui.app.watch.is_none());
    released(live);
}

#[test]
fn cancelled_foreground_open_releases_its_watch_while_git_result_is_held() {
    let mut ui = BranchUi::new();
    let mut initial = Initial::start(ui._dir.path());
    let live = initial.finish(false);
    let (session, release) = open_first(&mut ui, initial);
    assert!(live.upgrade().is_some());
    ui.app.opening = None;
    assert!(release.send(Ok(session)).is_err());
    released(live);
}

fn edit_during_open(root: &Path) {
    external(root, &["switch", "-qc", "during-open"]);
    for edit in 1..=12 {
        fs::write(root.join("toolbar.toml"), format!("edit {edit}\n")).unwrap();
        if edit == 6 {
            external(root, &["add", "toolbar.toml"]);
        }
    }
}

fn verify_open_edits(ui: &mut BranchUi) {
    until(ui, |tab| {
        tab.changes.counts() == Some((1, 1))
            && tab.repo.branch.as_deref() == Some("refs/heads/during-open")
            && tab.repo.refs.iter().any(|r| r.short() == "during-open")
    });
    caught_up(ui);
    assert_eq!(ui.app.watch.as_ref().unwrap().scans, 1);
    ui.click("1 file · 1 staged");
    ui.click("toolbar.toml");
    ui.wait("+edit 12");
    ui.wait("-edit 6");
}

#[test]
fn foreground_open_buffers_events_before_the_first_ui_frame() {
    let mut ui = BranchUi::new();
    let mut initial = Initial::start(ui._dir.path());
    let live = initial.finish(false);
    let (session, release) = open_first(&mut ui, initial);
    edit_during_open(&session.repo.root);
    assert!(release.send(Ok(session)).is_ok());
    verify_open_edits(&mut ui);
    assert!(live.upgrade().is_some());
}

#[test]
fn late_or_failed_registration_catches_changes_before_installation() {
    for fail in [false, true] {
        let mut ui = BranchUi::new();
        let (initial, register) = Initial::paused(ui._dir.path());
        let (session, release) = open_first(&mut ui, initial);
        edit_during_open(&session.repo.root);
        register.send(()).unwrap();
        let live = ui
            .app
            .opening
            .as_mut()
            .unwrap()
            .initial
            .as_mut()
            .unwrap()
            .finish(fail);
        assert!(release.send(Ok(session)).is_ok());
        verify_open_edits(&mut ui);
        assert_eq!(live.upgrade().is_some(), !fail);
    }
}

#[test]
fn opening_a_known_checkout_keeps_the_watch_for_the_existing_snapshot() {
    let mut ui = BranchUi::new();
    caught_up(&mut ui);
    let original = ui.app.tabs[0].repo.clone();
    let mut initial = Initial::start(&original.root);
    let live = initial.finish(false);
    let mut opening = Opening::foreground(None, original.root.clone(), initial);
    let (session, release) = opening.job.hold_result();
    ui.app.opening = Some(opening);
    assert!(release.send(Ok(session)).is_ok());
    ui.frame(vec![]);
    assert!(Arc::ptr_eq(&original, &ui.app.tabs[0].repo));
    released(live);
    fs::write(original.root.join("edit"), "retained").unwrap();
    until(&mut ui, |tab| tab.changes.counts() == Some((1, 0)));
}

#[test]
fn returning_to_a_tab_updates_stash_rows_and_sidebar_after_a_non_top_drop() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let _other = add_other_tab(&mut ui);
    ui.app.tabs[0].select(&ui.ctx, 1, false);
    let selected = ui.app.tabs[0].entries[1].commit.id.clone();
    ui.app.tabs[0].changes.open = true;
    ui.click("Stashes");
    ui.wait("      No saved stashes");
    ui.click("Summary");
    ui.frame(vec![Event::Text("Keep draft".into())]);

    activate(&mut ui, 1);
    for name in ["Older", "Newest"] {
        fs::write(root.join("toolbar.toml"), name).unwrap();
        external(&root, &["stash", "push", "-q", "-m", name]);
    }
    activate(&mut ui, 0);
    ui.click("Keep draft");
    ui.key(Key::End, Modifiers::NONE);
    let focus = ui.ctx.memory(|m| m.focused()).unwrap();
    caught_up(&mut ui);
    let fresh = || graph_stashes(&Session::open(root.clone()).unwrap());
    let before = fresh();
    assert_eq!(before.len(), 2);
    assert_eq!(graph_stashes(&ui.app.tabs[0]), before);
    ui.wait("Older");
    ui.wait("Newest");
    assert!(ui.ctx.memory(|m| m.has_focus(focus)));
    ui.frame(vec![Event::Text(" here".into())]);
    ui.wait("Keep draft here");

    activate(&mut ui, 1);
    external(&root, &["stash", "drop", "-q", "stash@{1}"]);
    activate(&mut ui, 0);
    caught_up(&mut ui);
    assert_eq!(graph_stashes(&ui.app.tabs[0]), fresh());
    assert_eq!(graph_stashes(&ui.app.tabs[0]), before[..1]);
    ui.wait("Newest");
    assert!(!ui.labels.iter().any(|(label, _)| label == "Older"));

    activate(&mut ui, 1);
    external(&root, &["stash", "drop", "-q", "stash@{0}"]);
    activate(&mut ui, 0);
    caught_up(&mut ui);
    ui.wait("      No saved stashes");
    let tab = &ui.app.tabs[0];
    assert!(graph_stashes(tab).is_empty());
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, selected);
    assert_eq!(
        tab.changes.message_draft().as_deref(),
        Some("Keep draft here")
    );
}

#[test]
fn returning_to_a_tab_rechecks_shallow_boundaries_in_the_shared_git_directory() {
    let mut ui = BranchUi::new();
    let origin = ui._dir.path();
    external(origin, &["commit", "-q", "--allow-empty", "-m", "New tip"]);
    let dir = tempfile::tempdir().unwrap();
    let clone = dir.path().join("shallow");
    let linked = dir.path().join("linked");
    external(
        dir.path(),
        &[
            "clone",
            "-q",
            "--no-local",
            "--depth=1",
            origin.to_str().unwrap(),
            "shallow",
        ],
    );
    external(
        &clone,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            linked.to_str().unwrap(),
        ],
    );
    for path in [&clone, &linked] {
        let tab = Session::open(path.clone()).unwrap();
        assert_eq!(tab.entries.len(), 1);
        ui.app.tabs.push(tab);
    }

    let shallow = clone.join(".git/shallow");
    let modified = shallow.metadata().unwrap().modified().unwrap();
    for (depth, option) in [(1, None), (2, Some("--deepen=1")), (3, Some("--unshallow"))] {
        activate(&mut ui, 0);
        if let Some(option) = option {
            external(&clone, &["fetch", "-q", option, "origin"]);
            if depth == 2 {
                // Deepening replaces one boundary ID with another of the same size.
                fs::File::options()
                    .write(true)
                    .open(&shallow)
                    .unwrap()
                    .set_modified(modified)
                    .unwrap();
            }
        }
        for index in [1, 2] {
            let before = ui.app.tabs[index].repo.clone();
            activate(&mut ui, index);
            caught_up(&mut ui);
            let tab = &ui.app.tabs[index];
            assert_eq!(tab.repo.head, before.head);
            assert_eq!(tab.repo.refs, before.refs);
            if option.is_none() {
                assert!(std::sync::Arc::ptr_eq(&before, &tab.repo));
            }
            let fresh = Session::open(tab.repo.root.clone()).unwrap();
            assert_eq!(fresh.entries.len(), depth);
            assert_eq!(tab.entries.len(), depth);
            for row in 0..depth {
                assert_eq!(tab.entries[row].commit, fresh.entries[row].commit);
            }
        }
    }
}

#[test]
fn returning_to_a_tab_refreshes_local_routes_without_fetching() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let _other = add_other_tab(&mut ui);
    caught_up(&mut ui);
    let original = ui.app.tabs[0].repo.clone();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let a = format!("https://{}/a.git", server.local_addr().unwrap());
    let b = a.replace("/a.git", "/b.git");
    for (command, expected) in [
        (vec!["remote", "add", "origin", &a], Some(a.as_str())),
        (vec!["remote", "set-url", "origin", &b], Some(b.as_str())),
        // A conflicting push URL must also invalidate the last good route.
        (vec!["config", "remote.origin.pushurl", &a], None),
        (
            vec!["config", "--unset", "remote.origin.pushurl"],
            Some(b.as_str()),
        ),
        (vec!["remote", "remove", "origin"], None),
    ] {
        activate(&mut ui, 1);
        external(&root, &command);
        activate(&mut ui, 0);
        caught_up(&mut ui);
        let tab = &ui.app.tabs[0];
        assert_eq!(tab.sync.remote_endpoint("origin"), expected);
        assert_eq!(
            tab.sync.routes(),
            luxogit_core::sync::Routes::read(&tab.repo).ok().as_ref()
        );
        // A live config event can request a full reload during registration.
        // The isolated catch-up test checks reuse without an OS event stream.
        assert_eq!(tab.repo.head, original.head, "{command:?}");
        assert_eq!(tab.repo.refs, original.refs, "{command:?}");
    }
    assert_eq!(
        server.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn returning_to_a_tab_detects_same_size_stash_replacement_with_restored_mtimes() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let _other = add_other_tab(&mut ui);
    let save = |name: &str| {
        fs::write(root.join("toolbar.toml"), name).unwrap();
        external(&root, &["stash", "push", "-q", "-m", name]);
    };
    save("First");
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    let old = graph_stashes(&ui.app.tabs[0]);
    activate(&mut ui, 1);
    let before = [".git/logs/refs/stash", ".git/refs/stash"].map(|name| {
        let path = root.join(name);
        let meta = path.metadata().unwrap();
        (path, meta.len(), meta.modified().unwrap())
    });
    external(&root, &["stash", "drop", "-q", "stash@{0}"]);
    save("Later");
    for (path, size, modified) in before {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(modified).unwrap();
        assert_eq!(file.metadata().unwrap().len(), size);
    }
    activate(&mut ui, 0);
    caught_up(&mut ui);
    let new = graph_stashes(&ui.app.tabs[0]);
    assert_ne!(new, old);
    assert_eq!(new, graph_stashes(&Session::open(root).unwrap()));
}

#[test]
fn linked_registration_catches_shared_stashes_and_per_worktree_included_routes() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let other = tempfile::tempdir().unwrap();
    let linked = other.path().join("linked");
    external(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            linked.to_str().unwrap(),
        ],
    );
    external(&root, &["config", "extensions.worktreeConfig", "true"]);
    let mut opening = Opening::read(None, linked.clone());
    let (session, release) = opening.job.hold_result();
    ui.app.opening = Some(opening);

    // The linked snapshot already exists, but its first watch hasn't started.
    fs::write(root.join("toolbar.toml"), "shared").unwrap();
    external(&root, &["stash", "push", "-q", "-m", "Shared"]);
    assert!(release.send(Ok(session)).is_ok());
    ui.frame(vec![]);
    assert_eq!(ui.app.active, 1);
    caught_up(&mut ui);
    assert_eq!(graph_stashes(&ui.app.tabs[1]).len(), 1);
    assert_eq!(ui.app.tabs[1].sync.remote_endpoint("origin"), None);
    let original = ui.app.tabs[1].repo.clone();
    let include = other.path().join("remotes.inc");
    for path in ["a", "b"] {
        activate(&mut ui, 0);
        caught_up(&mut ui);
        assert_eq!(ui.app.tabs[0].sync.remote_endpoint("origin"), None);
        let url = format!("https://example.invalid/{path}.git");
        fs::write(
            &include,
            format!("[remote \"origin\"]\n\turl = {url}\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n"),
        ).unwrap();
        if path == "a" {
            external(
                &linked,
                &[
                    "config",
                    "--worktree",
                    "include.path",
                    &include.to_str().unwrap().replace('\\', "/"),
                ],
            );
        }
        activate(&mut ui, 1);
        caught_up(&mut ui);
        let tab = &ui.app.tabs[1];
        assert_eq!(tab.sync.remote_endpoint("origin"), Some(url.as_str()));
        assert!(std::sync::Arc::ptr_eq(&original, &tab.repo));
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
    fs::write(root.join("tracked"), "base").unwrap();
    external(&root, &["add", "tracked"]);
    external(&root, &["commit", "-qm", "Base"]);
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
    fs::write(renamed.join("tracked"), "offline").unwrap();
    external(&renamed, &["stash", "push", "-q", "-m", "Offline"]);
    let remote = "https://example.invalid/offline.git";
    external(&renamed, &["remote", "add", "origin", remote]);
    fs::write(renamed.join("two"), "2").unwrap();
    fs::rename(&renamed, &root).unwrap();
    until(&mut ui, |tab| {
        tab.changes.counts() == Some((2, 0))
            && graph_stashes(tab).len() == 1
            && tab.sync.remote_endpoint("origin") == Some(remote)
    });
    // The fallback Git read may finish before the OS listener is available.
    caught_up(&mut ui);
    fs::write(root.join("three"), "3").unwrap();
    until(&mut ui, |tab| tab.changes.counts() == Some((3, 0)));
}

#[test]
fn switching_during_bursts_rechecks_linked_checkout_and_shared_refs() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let other = tempfile::tempdir().unwrap();
    let path = other.path().join("Édition liée");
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
    // Keep an inspected commit anchored while live History follows new tips.
    ui.app.tabs[0].select(&ui.ctx, 1, true);
    let selected = ui.app.tabs[0].entries[1].commit.id.clone();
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
    external(&path, &["mv", "toolbar.toml", "Toolbar.toml"]);
    // Changes requests --no-renames. Both sides must remain visible, even
    // when the filesystem resolves these spellings to the same file.
    until(&mut ui, |tab| tab.changes.counts() == Some((3, 3)));
    ui.click("3 files · 3 staged");
    ui.wait("Toolbar.toml");
    ui.wait("toolbar.toml");
    ui.key(Key::Escape, Modifiers::NONE);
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
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, selected);
    assert_eq!(tab.inspector.as_ref().unwrap().commit_id(), selected);
    ui.key(Key::Escape, Modifiers::NONE);
    ui.click("1 file · 0 staged");
    ui.click("one");
    ui.wait("+14");
    assert_eq!(ui.app.active, 0);
}
