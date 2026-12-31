use super::*;
use crate::watch::GraphVersion;

fn run(dir: &Path, args: &[&str]) {
    let output = git(dir).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn save(dir: &Path, name: &str) {
    std::fs::write(dir.join(format!("{name}.txt")), name).unwrap();
    run(dir, &["stash", "push", "-q", "-u", "-m", name]);
}

#[test]
fn empty_graph_shortcut_requires_unambiguous_files_metadata() {
    let ui = BranchUi::new();
    let tab = &ui.app.tabs[0];
    let root = ui._dir.path();
    assert!(tab.graph_version.unwrap().no_stashes());
    assert_eq!(tab.entries.len(), 3);
    assert!(tab.warning.is_none());

    run(root, &["pack-refs", "--all"]);
    assert!(!GraphVersion::read(&tab.repo).unwrap().no_stashes());
    // An unexpected directory where a reflog would live is not a missing file.
    std::fs::create_dir_all(root.join(".git/logs/refs/stash")).unwrap();
    assert!(GraphVersion::read(&tab.repo).is_err());
}

#[test]
fn packed_stash_alone_keeps_its_history_root_reachable() {
    let ui = BranchUi::new();
    let root = ui._dir.path();
    save(root, "Only");
    let base = ui.app.tabs[0].repo.head.as_ref().unwrap();
    run(root, &["update-ref", "-d", "refs/heads/feature/share"]);
    run(root, &["update-ref", "-d", "refs/heads/main"]);
    run(root, &["pack-refs", "--all"]);
    assert!(!root.join(".git/refs/stash").exists());
    let tab = Session::open(root.to_owned()).unwrap();
    assert!(tab.repo.head.is_none() && tab.repo.refs.is_empty());
    assert_eq!(tab.entries.len(), 2);
    assert_eq!(&tab.entries[0].commit.id, base);
    assert_eq!(
        &tab.graph_rows().stash(0).unwrap().entry.commit.parents[0],
        base
    );
    assert!(tab.warning.is_none());
}

#[test]
fn reftable_stashes_use_git_even_without_loose_refs_or_logs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    run(root, &["init", "-q", "-b", "main", "--ref-format=reftable"]);
    run(root, &["commit", "-q", "--allow-empty", "-m", "Base"]);
    save(root, "Draft");
    assert!(!root.join(".git/logs/refs/stash").exists());
    assert!(!root.join(".git/refs/stash").exists());
    let tab = Session::open(root.to_owned()).unwrap();
    assert_eq!(tab.graph_rows().stash(0).unwrap().index, 0);
    assert!(tab.warning.is_none());
}

#[test]
fn unreadable_stash_list_warns_without_losing_normal_history() {
    let ui = BranchUi::new();
    let root = ui._dir.path();
    // A one-parent commit cannot represent a stash.
    run(
        root,
        &["update-ref", "--create-reflog", "refs/stash", "HEAD"],
    );
    let tab = Session::open(root.to_owned()).unwrap();
    assert_eq!(tab.entries.len(), 3);
    assert!(
        tab.warning
            .unwrap()
            .starts_with("Could not show stashes in history.")
    );
}

#[test]
fn refreshed_history_reveals_new_commits_and_stashes_but_keeps_an_unchanged_anchor() {
    let ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fixture(root);
    run(root, &["reset", "--hard", "HEAD"]);
    let open = || Session::open(root.to_owned()).unwrap();
    let mut original = open();
    original.select(&ui.ctx, 70, false);
    original.top = 60.25;
    let mut unchanged = open();
    unchanged.restore(&ui.ctx, &mut original);
    assert_eq!(unchanged.top, 60.25);
    assert_eq!(unchanged.selected, Some(70));

    run(root, &["commit", "--allow-empty", "-qm", "Newest commit"]);
    ui.ctx.memory_mut(|m| m.request_focus(unchanged.row_id(70)));
    let mut advanced = open();
    advanced.restore(&ui.ctx, &mut unchanged);
    assert_eq!(advanced.top, 0.);
    assert!(advanced.workspace.focus_graph);
    assert_eq!(advanced.selected, advanced.head_row);
    assert_eq!(
        advanced.entries[advanced.selected.unwrap()].commit.subject,
        "Newest commit"
    );

    advanced.load_more(&ui.ctx);
    wait_for_page(&mut advanced, &ui.ctx);
    advanced.select(&ui.ctx, 258, false);
    advanced.top = 240.25;
    std::fs::write(root.join("config/other.toml"), "unfinished").unwrap();
    run(root, &["stash", "push", "-qm", "Newest stash"]);
    let mut stashed = open();
    stashed.restore(&ui.ctx, &mut advanced);
    wait_for_page(&mut stashed, &ui.ctx);
    assert_eq!(stashed.top, 0.);
    assert_eq!(stashed.selected, Some(258));
    assert!(stashed.graph_rows().stash(0).is_some());
}

#[test]
fn graph_activation_uses_the_row_reached_in_the_same_frame() {
    let mut ui = BranchUi::new();
    for (from, direction, activate, to) in [
        (0, Key::ArrowDown, Key::Enter, 1),
        (2, Key::ArrowUp, Key::ArrowRight, 1),
        (2, Key::Home, Key::Enter, 0),
    ] {
        for together in [false, true] {
            focus_commit(&mut ui, from);
            if together {
                keys_together(&mut ui, direction, activate);
            } else {
                ui.key(direction, Modifiers::NONE);
                assert_eq!(
                    ui.app.tabs[0].selected,
                    Some(to),
                    "{direction:?} before activation"
                );
                ui.key(activate, Modifiers::NONE);
            }
            let tab = &ui.app.tabs[0];
            assert_eq!(
                tab.selected,
                Some(to),
                "{direction:?} {activate:?}, together={together}"
            );
            assert!(tab.showing_details());
            assert_eq!(
                tab.inspector.as_ref().unwrap().commit_id(),
                tab.entries[to].commit.id
            );
        }
    }
}

fn focus_commit(ui: &mut BranchUi, index: usize) {
    let tab = &mut ui.app.tabs[0];
    tab.select(&ui.ctx, index, false);
    ui.ctx.memory_mut(|m| m.request_focus(tab.row_id(index)));
    ui.frame(vec![]);
    ui.frame(vec![]);
    assert!(ui.ctx.memory(|m| m.has_focus(ui.app.tabs[0].row_id(index))));
}

fn keys_together(ui: &mut BranchUi, first: Key, second: Key) {
    for pressed in [true, false] {
        ui.frame(
            [first, second]
                .into_iter()
                .map(|key| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .collect(),
        );
    }
}

#[test]
fn graph_activation_leaves_home_and_enter_to_the_working_or_stash_row() {
    for working in [false, true] {
        let mut ui = BranchUi::new();
        let root = ui._dir.path();
        save(root, "Draft");
        if working {
            std::fs::write(root.join("toolbar.toml"), "unfinished").unwrap();
        }
        ui.app.tabs[0] = Session::open(root.to_owned()).unwrap();
        ui.wait(if working {
            "Working Changes"
        } else {
            "stash@{0}"
        });
        focus_commit(&mut ui, 1);
        keys_together(&mut ui, Key::Home, Key::Enter);
        let tab = &ui.app.tabs[0];
        assert_eq!(tab.selected, Some(1));
        assert!(!tab.showing_details());
        if working {
            assert!(tab.changes.open);
        } else {
            assert!(tab.stash.busy());
        }
    }
}

#[test]
fn graph_activation_can_navigate_from_a_stash_to_a_commit() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path();
    save(root, "Draft");
    ui.app.tabs[0] = Session::open(root.to_owned()).unwrap();
    ui.wait("stash@{0}");
    focus_commit(&mut ui, 2);
    ui.key(Key::Home, Modifiers::NONE);
    let stash = ui.app.tabs[0].graph_rows().stash(0).unwrap().id();
    assert!(ui.ctx.memory(|m| m.has_focus(stash)));
    keys_together(&mut ui, Key::ArrowDown, Key::Enter);
    let tab = &ui.app.tabs[0];
    assert_eq!(tab.selected, Some(0));
    assert!(tab.showing_details());
    assert!(!tab.stash.busy());
}

#[test]
fn graph_activation_does_not_consume_keys_in_the_find_input() {
    let mut ui = BranchUi::new();
    focus_commit(&mut ui, 1);
    ui.key(Key::F, Modifiers::COMMAND);
    ui.wait("Find in history");
    ui.frame(vec![Event::Text("missing result".into())]);
    ui.wait("No matching commits");
    keys_together(&mut ui, Key::Home, Key::Enter);
    ui.wait("Find in history");
    assert_eq!(ui.app.tabs[0].selected, Some(1));
    assert!(!ui.app.tabs[0].showing_details());
}

#[test]
fn working_row_above_newer_tip_and_stashes_opens_and_returns_to_the_top() {
    let mut ui = BranchUi::new();
    let dir = ui._dir.path();
    run(dir, &["switch", "--detach", "-q", "main~1"]);
    save(dir, "Draft");
    std::fs::write(dir.join("toolbar.toml"), "unfinished").unwrap();
    ui.app.tabs[0] = Session::open(dir.to_owned()).unwrap();
    let work = ui.wait("Working Changes");
    let stash = ui.wait("stash@{0}");
    let tip = ui.wait("Print");
    let head = ui.wait("Start");
    assert!(work.y < stash.y && stash.y < tip.y && tip.y < head.y);
    let tab = &ui.app.tabs[0];
    let rows = tab.graph_rows();
    assert_eq!(tab.entries.len(), 3);
    assert_eq!(rows.visual(0), 2);
    assert_eq!(rows.visual(3), 5);
    assert_eq!(
        rows.stash(1).unwrap().entry.commit.parents[0],
        tab.repo.head.clone().unwrap()
    );
    assert_eq!(tab.entries[tab.head_row.unwrap()].row.lane, 0);
    assert!((1..4).all(|i| rows.entry(i).unwrap().row.lane != 0));
    let stash_lane = rows.stash(1).unwrap().entry.row.lane;
    assert!((1..4).all(|i| rows.stash_edge(i, stash_lane)));
    assert!(!rows.stash_edge(4, stash_lane));
    let frame = ui.ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, ui.size)),
            ..Default::default()
        },
        |ctx| ui.app.update(ctx, 0.),
    );
    let dashes: Vec<_> = frame
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::LineSegment { points, stroke }
                if stroke.color == AMBER
                    && points[0].x == points[1].x
                    && (points[1].y - points[0].y - 4.).abs() < 0.1 =>
            {
                Some(*points)
            }
            _ => None,
        })
        .collect();
    let dots: Vec<_> = frame
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Circle(c) if c.fill == lanes::STASH && c.radius > 1. => Some(c.center),
            _ => None,
        })
        .collect();
    assert!(dots.len() > 10);
    assert!(
        dots.iter()
            .all(|p| p.y >= stash.y - 2. && p.y <= head.y + 2.)
    );
    assert!(dashes.len() >= 9);
    assert!(
        dashes
            .iter()
            .all(|[a, b]| a.y > work.y && b.y <= head.y && a.x == dashes[0][0].x)
    );
    assert!(
        dashes
            .windows(2)
            .all(|pair| (pair[1][0].y - pair[0][1].y - 4.).abs() < 0.1)
    );
    ui.click_at(work);
    assert!(ui.app.tabs[0].changes.open);
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.tabs[0].changes.open);
    assert_eq!(ui.app.tabs[0].top, 0.);
    ui.key(Key::ArrowDown, Modifiers::NONE);
    let stash_id = ui.app.tabs[0].graph_rows().stash(1).unwrap().id();
    assert!(ui.ctx.memory(|m| m.has_focus(stash_id)));
    ui.key(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(ui.app.tabs[0].selected, Some(0));
    ui.key(Key::Home, Modifiers::NONE);
    assert!(ui.ctx.memory(|m| m.has_focus(ui.app.tabs[0].working_id())));
    ui.key(Key::Enter, Modifiers::NONE);
    assert!(ui.app.tabs[0].changes.open);
}

#[test]
fn clean_checkout_draws_the_matching_stash_straight_down_to_head() {
    let mut ui = BranchUi::new();
    let dir = ui._dir.path();
    run(dir, &["switch", "-qc", "older", "main~1"]);
    save(dir, "Local draft");
    ui.app.tabs[0] = Session::open(dir.to_owned()).unwrap();
    let stash = ui.wait("stash@{0}");
    let head = ui.wait("Start");
    let frame = ui.ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, ui.size)),
            ..Default::default()
        },
        |ctx| ui.app.update(ctx, 0.),
    );
    let tab = &ui.app.tabs[0];
    let rows = tab.graph_rows();
    let source = rows.stash(0).unwrap().entry.row.lane;
    assert!(rows.source_lanes(0, 0..1).contains(&source));
    assert_eq!(rows.lane(0, source), 0);
    assert_eq!(rows.lane(1, tab.entries[0].row.lane), 1);
    let mut dots = Vec::new();
    let mut checkout = None;
    for shape in &frame.shapes {
        if let Shape::Circle(circle) = &shape.shape {
            if circle.fill == lanes::STASH && circle.radius > 1. {
                dots.push(circle.center);
            } else if circle.stroke.color == GREEN && (circle.center.y - head.y).abs() < 2. {
                checkout = Some(circle.center);
            }
        }
    }
    let checkout = checkout.unwrap();
    assert!(frame.shapes.iter().any(|s| matches!(&s.shape,
        Shape::LineSegment { points: [a, b], stroke }
        if stroke.color == lanes::STASH.gamma_multiply(0.55)
            && (a.y - stash.y).abs() < 2. && a.y == b.y && a.x < b.x && b.x == checkout.x - 8.
    )));
    assert!(dots.len() > 10);
    assert!(
        dots.iter()
            .all(|p| p.x == checkout.x && p.y >= stash.y - 2. && p.y < checkout.y)
    );

    // A status-only refresh must give the first lane back without reloading history.
    std::fs::write(ui._dir.path().join("toolbar.toml"), "unfinished").unwrap();
    let tab = &mut ui.app.tabs[0];
    tab.changes.refresh(&ui.ctx, &tab.repo);
    ui.wait("Working Changes");
    let rows = ui.app.tabs[0].graph_rows();
    assert_eq!(rows.lane(1, source), source);
    assert_ne!(source, 0);
}

#[test]
fn sharing_stacks_only_stashes_with_the_same_base_and_keeps_each_clickable() {
    let mut ui = BranchUi::new();
    let dir = ui._dir.path();
    run(dir, &["switch", "-q", "feature/share"]);
    save(dir, "Other");
    save(dir, "Another");
    run(dir, &["switch", "-q", "main"]);
    save(dir, "First");
    save(dir, "Second");
    save(dir, "Third");
    ui.app.tabs[0] = Session::open(dir.to_owned()).unwrap();
    ui.wait("stash@{4}");
    let tab = &ui.app.tabs[0];
    for changes in [false, true] {
        let start = usize::from(changes);
        let separate = tab.entries.graph_rows(changes);
        let shared = separate.with_shared_lines(true);
        assert!(shared.lane_count(tab.lane_count) < tab.lane_count);
        let mut original = std::collections::HashSet::new();
        let mut positions = Vec::new();
        for i in 0..5 {
            let item = start + i;
            let stash = shared.stash(item).unwrap();
            let raw = stash.entry.row.lane;
            assert_eq!(stash.index, i);
            assert!(original.insert(separate.lane(item, raw)));
            assert!(!separate.hidden_edge(item, raw));
            assert_eq!(shared.hidden_edge(item, raw), matches!(i, 1 | 2 | 4));
            positions.push(shared.lane(item, raw));
        }
        assert_eq!(positions, [start, start, start, start + 1, start + 1]);
        let last = shared.visual(tab.entries.len() - 1);
        assert!((0..tab.lane_count).all(|lane| !shared.hidden_edge(last, lane)));
    }

    let selected = tab.selected;
    let id = tab.graph_rows().stash(1).unwrap().id();
    for share in [true, false, true] {
        ui.app.settings.view.share_stash_lines = share;
        ui.wait("stash@{1}");
        let tab = &ui.app.tabs[0];
        assert_eq!(tab.selected, selected);
        assert_eq!(tab.graph_rows().stash(1).unwrap().id(), id);
    }
    let second = ui.wait("stash@{1}");
    ui.click_at(second);
    ui.wait("Second.txt");
}

#[test]
fn alternating_stash_joins_preserve_selection_across_pages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fixture(root);
    // Revision 4 ends the first page. Its ancestor, Revision 1, ends the next.
    for (i, base) in ["main~257", "main~255", "main~257", "main~255"]
        .into_iter()
        .enumerate()
    {
        run(root, &["switch", "-q", "--detach", base]);
        save(root, &format!("Draft{i}"));
    }
    run(root, &["switch", "-q", "main"]);
    let mut tab = Session::open(root.to_owned()).unwrap();
    let ctx = Context::default();
    tab.select(&ctx, 255, false);
    let key = tab.graph_rows().stash(3).unwrap().id();
    for loaded in [256, 259] {
        if loaded > 256 {
            tab.load_more(&ctx);
            wait_for_page(&mut tab, &ctx);
        }
        assert_eq!(tab.entries.len(), loaded);
        for share in [true, false] {
            let rows = tab.graph_rows().with_shared_lines(share);
            assert_eq!(tab.selected, Some(255));
            assert_eq!(rows.commit(rows.visual(255)), 255);
            assert_eq!(rows.stash(3).unwrap().id(), key);
            let lanes = [0, 1, 2, 3].map(|i| rows.stash(i).unwrap().entry.row.lane);
            for i in [2, 3] {
                assert_eq!(rows.lane(i, lanes[i]) == rows.lane(i, lanes[i - 2]), share);
            }
            let first = rows.visual(255);
            assert!(rows.stash_edge(first - 1, lanes[2]));
            assert!(!rows.stash_edge(first, lanes[2]));
            assert!(!rows.hidden_edge(first, lanes[2]));
            assert_eq!(rows.hidden_edge(first, lanes[3]), share);
            if loaded == 259 {
                let last = rows.visual(258);
                assert!(rows.stash_edge(last - 1, lanes[3]));
                assert!(!rows.stash_edge(last, lanes[3]));
                assert_eq!(rows.hidden_edge(last - 1, lanes[3]), share);
                assert!(!rows.hidden_edge(last, lanes[3]));
            }
        }
    }
}

#[test]
fn timeline_reviews_the_clicked_object_even_after_stash_numbers_change() {
    let mut ui = BranchUi::new();
    save(ui._dir.path(), "First");
    save(ui._dir.path(), "Second");
    ui.app.tabs[0] = Session::open(ui._dir.path().to_owned()).unwrap();
    let first = ui.wait("stash@{1}");
    assert!(ui.wait("stash@{0}").y < first.y);
    let rows = ui.app.tabs[0].graph_rows();
    assert!(!rows.changes);
    assert_eq!(rows.commit(0), 0);
    assert_eq!(rows.commit(1), 0);
    assert_eq!(rows.commit(2), 0);
    assert_eq!(rows.commit(3), 1);
    assert_eq!(rows.visual(0), 2);
    let first_lane = rows.stash(0).unwrap().entry.row.lane;
    let second_lane = rows.stash(1).unwrap().entry.row.lane;
    assert_eq!(rows.lane(0, first_lane), 0);
    assert_ne!(rows.lane(1, second_lane), 0);
    assert!(rows.stash_edge(0, first_lane));
    assert!(!rows.stash_edge(0, second_lane));
    assert!(rows.stash_edge(1, first_lane) && rows.stash_edge(1, second_lane));
    save(ui._dir.path(), "Third");
    ui.click_at(first);
    ui.click("First.txt");
    ui.wait("+First");
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(ui.app.tabs[0].repo.stashes().unwrap().len(), 3);
}

#[test]
fn stash_base_survives_branch_deletion_but_does_not_leak_into_a_filtered_branch() {
    let ui = BranchUi::new();
    let dir = ui._dir.path();
    run(dir, &["switch", "-q", "feature/share"]);
    save(dir, "Draft");
    run(dir, &["switch", "-q", "main"]);
    run(dir, &["branch", "-D", "feature/share"]);
    let mut tab = Session::open(dir.to_owned()).unwrap();
    let rows = tab.graph_rows();
    assert_eq!(tab.entries.len(), 3);
    let stash = rows.stash(0).unwrap();
    assert_ne!(rows.lane(0, stash.entry.row.lane), 0);
    let base = &stash.entry.commit.parents[0];
    assert!((0..tab.entries.len()).any(|i| &tab.entries[i].commit.id == base));
    tab.choose_scope(&ui.ctx, Some("refs/heads/main".into()));
    wait_for_page(&mut tab, &ui.ctx);
    assert_eq!(tab.entries.len(), 2);
    assert_eq!(tab.graph_rows().visual(2), 2);
}

#[test]
fn distant_head_and_dated_stash_keep_real_commit_pages_intact() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fixture(root);
    run(root, &["switch", "-q", "--detach", "main~257"]);
    std::fs::write(root.join("draft.txt"), "draft").unwrap();
    assert!(
        git(root)
            .env("GIT_COMMITTER_DATE", "1700000003 +0000")
            .args(["stash", "push", "-u", "-q", "-m", "At page break"])
            .status()
            .unwrap()
            .success()
    );
    save(root, "Spans both pages");
    std::fs::write(root.join("pending.txt"), "pending").unwrap();
    let ctx = Context::default();
    let mut tab = Session::open(root.to_owned()).unwrap();
    let start = Instant::now();
    while tab.changes.counts().is_none() {
        assert!(start.elapsed() < Duration::from_secs(10));
        tab.poll(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(tab.head_row, None);
    assert!(tab.has_changes_row());
    assert_eq!(tab.graph_rows().visual(256), 258);
    let long_lane = tab.graph_rows().stash(1).unwrap().entry.row.lane;
    assert!(tab.graph_rows().stash_edge(257, long_lane));
    assert_eq!(tab.entries.graph_rows(false).lane(256, long_lane), 0);
    tab.load_more(&ctx);
    wait_for_page(&mut tab, &ctx);
    let rows = tab.graph_rows();
    assert_eq!(tab.entries.len(), 259);
    assert!(
        rows.stash(258)
            .unwrap()
            .entry
            .commit
            .subject
            .ends_with("At page break")
    );
    assert_eq!(rows.visual(256), 259);
    assert_eq!(rows.commit(258), 256);
    let lane = rows.stash(258).unwrap().entry.row.lane;
    assert!(!rows.stash_edge(257, lane));
    assert!(rows.stash_edge(258, lane));
    assert!(rows.stash_edge(258, long_lane));
    let grouped = rows.with_shared_lines(true);
    assert_eq!(grouped.lane(258, lane), grouped.lane(1, long_lane));
    assert!(!grouped.hidden_edge(257, lane));
    assert!(grouped.hidden_edge(258, lane));
    assert!(!grouped.hidden_edge(rows.visual(tab.head_row.unwrap()), lane));
    assert!(!rows.stash_edge(rows.visual(tab.head_row.unwrap()), long_lane));
    let clean = tab.entries.graph_rows(false);
    let base = clean.visual(tab.head_row.unwrap());
    assert_eq!(clean.lane(base - 1, long_lane), 0);
    assert_eq!(clean.lane(base, long_lane), long_lane);
    assert!(!rows.stash_edge(rows.visual(tab.head_row.unwrap()), lane));
    assert_eq!(tab.entries[tab.head_row.unwrap()].row.lane, 0);
    for i in 0..=tab.entries.len() {
        assert_eq!(rows.commit(rows.visual(i)), i);
    }
}

#[test]
fn stash_review_can_keep_a_tracked_file_and_choose_one_untracked_path() {
    check_stash_selection(false);
}

#[test]
fn stash_nested_rows_keep_child_changes_on_disk_even_after_refresh() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    let vendor = root.join("vendor");
    let extra = root.join("extra");
    run(&root, &["config", "user.name", "Test"]);
    run(&root, &["config", "user.email", "test@example.org"]);
    for name in ["vendor", "extra"] {
        run(&root, &["init", "-q", name]);
        let path = root.join(name);
        std::fs::write(path.join("child"), "original").unwrap();
        run(&path, &["add", "child"]);
        run(&path, &["commit", "-qm", "Initial"]);
    }
    run(&root, &["add", "vendor"]);
    run(&root, &["commit", "-qm", "Record child"]);
    std::fs::write(vendor.join("child"), "child edit").unwrap();
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("Stash");
    ui.wait("Set aside 0 · Leave 2 on disk");
    ui.wait("Child edits");
    ui.wait("Untracked repository");
    ui.click("vendor");
    ui.click("extra/");
    ui.wait("Set aside 0 · Leave 2 on disk");
    ui.click("Stash changes");
    assert!(ui.app.operation.is_none());
    ui.wait("Set aside 0 · Leave 2 on disk");

    std::fs::write(root.join("toolbar.toml"), "parent edit").unwrap();
    std::fs::write(root.join("draft"), "draft").unwrap();
    run(&vendor, &["commit", "-qam", "Advance"]);
    ui.click("Refresh");
    ui.wait("Unstaged pointer");
    ui.wait("Set aside 0 · Leave 4 on disk");
    ui.click("Tracked (1)");
    ui.click("Include untracked files (1)");
    ui.wait("Set aside 2 · Leave 2 on disk");

    run(&root, &["add", "vendor"]);
    ui.click("Refresh");
    ui.wait("Staged pointer only");
    ui.wait("Set aside 2 · Leave 2 on disk");
    ui.click("vendor");
    ui.wait("Set aside 3 · Leave 1 on disk");
    run(&root, &["restore", "--staged", "vendor"]);
    ui.click("Refresh");
    ui.wait("Unstaged pointer");
    ui.wait("Set aside 2 · Leave 2 on disk");
    ui.click("Stash changes");
    ui.wait_for_operation("Stash ordinary files beside nested repositories");
    let repo = &ui.app.tabs[0].repo;
    assert_eq!(
        repo.stashes().unwrap()[0].files(repo).unwrap(),
        [Path::new("draft"), Path::new("toolbar.toml")]
    );
    assert_eq!(
        std::fs::read_to_string(vendor.join("child")).unwrap(),
        "child edit"
    );
    assert_eq!(
        std::fs::read_to_string(extra.join("child")).unwrap(),
        "original"
    );
}

#[test]
fn stash_refresh_preserves_the_saved_and_kept_paths_even_if_the_count_is_unchanged() {
    check_stash_selection(true);
}

fn check_stash_selection(refresh: bool) {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    run(&root, &["config", "user.name", "Folio Tester"]);
    run(&root, &["config", "user.email", "test@example.org"]);
    for name in ["toolbar.toml", "draft[1].txt", "leave.txt"] {
        std::fs::write(root.join(name), name).unwrap();
    }
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    for confirm in [false, true] {
        ui.click("Stash");
        ui.wait("Set aside 1 · Leave 2 on disk");
        ui.click("toolbar.toml");
        ui.wait("Set aside 0 · Leave 3 on disk");
        ui.click("draft[1].txt");
        ui.wait("Set aside 1 · Leave 2 on disk");
        if refresh {
            ui.click("Refresh");
            ui.wait("Set aside 1 · Leave 2 on disk");
        }
        if confirm {
            ui.click("Stash changes");
            ui.wait_for_operation("Stash changes");
        } else {
            ui.click("Cancel");
            assert!(ui.app.tabs[0].repo.stashes().unwrap().is_empty());
            assert!(root.join("draft[1].txt").exists());
        }
    }
    let repo = &ui.app.tabs[0].repo;
    assert_eq!(
        repo.stashes().unwrap()[0].files(repo).unwrap(),
        [Path::new("draft[1].txt")]
    );
    assert!(!root.join("draft[1].txt").exists());
    for name in ["toolbar.toml", "leave.txt"] {
        assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), name);
    }
}

#[test]
fn stash_refresh_handles_new_moved_and_vanished_rows_without_selecting_new_edits() {
    let mut ui = BranchUi::new();
    let root = ui._dir.path().to_owned();
    run(&root, &["config", "user.name", "Test"]);
    run(&root, &["config", "user.email", "test@example.org"]);
    std::fs::write(root.join("a.txt"), "base").unwrap();
    run(&root, &["add", "a.txt"]);
    run(&root, &["commit", "-qm", "Second tracked file"]);
    for name in ["toolbar.toml", "draft.txt", "gone.txt"] {
        std::fs::write(root.join(name), name).unwrap();
    }
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.click("Stash");
    ui.wait("Set aside 1 · Leave 2 on disk");
    ui.click("toolbar.toml");
    ui.click("draft.txt");
    ui.click("gone.txt");
    ui.wait("Set aside 2 · Leave 1 on disk");
    // Two new changes sort before the chosen row. The tracked one must
    // stay on disk even though it would be selected in a new dialog.
    std::fs::write(root.join("a.txt"), "new edit").unwrap();
    std::fs::write(root.join("b.txt"), "new file").unwrap();
    std::fs::write(root.join("draft.txt"), "revised draft").unwrap();
    std::fs::remove_file(root.join("gone.txt")).unwrap();
    ui.click("Refresh");
    ui.click("Refresh");
    ui.wait("Set aside 1 · Leave 3 on disk");
    std::fs::write(root.join("gone.txt"), "replacement").unwrap();
    ui.click("Refresh");
    ui.wait("Set aside 1 · Leave 4 on disk");
    ui.click("Stash changes");
    ui.wait_for_operation("Stash changes after the file list changed");
    let repo = &ui.app.tabs[0].repo;
    assert_eq!(
        repo.stashes().unwrap()[0].files(repo).unwrap(),
        [Path::new("draft.txt")]
    );
    assert!(!root.join("draft.txt").exists());
    let saved = git(&root)
        .args(["show", "refs/stash^3:draft.txt"])
        .output()
        .unwrap();
    assert!(saved.status.success());
    assert_eq!(saved.stdout, b"revised draft");
    for (name, bytes) in [
        ("a.txt", "new edit"),
        ("b.txt", "new file"),
        ("toolbar.toml", "toolbar.toml"),
        ("gone.txt", "replacement"),
    ] {
        assert_eq!(std::fs::read(root.join(name)).unwrap(), bytes.as_bytes());
    }
}

#[test]
fn refreshing_the_stash_picker_preserves_the_object_or_requires_a_new_choice() {
    let mut ui = BranchUi::new();
    ui.size.y = 960.;
    let root = ui._dir.path().to_owned();
    save(&root, "First");
    save(&root, "Second");
    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    let first = ui.app.tabs[0].repo.stashes().unwrap()[1].id().to_owned();
    ui.click("Pop");
    ui.wait("Second.txt");
    ui.key(Key::ArrowDown, Modifiers::NONE);
    ui.click("First.txt");
    ui.wait("+First");
    save(&root, "Third");
    ui.click("Refresh");
    ui.wait(&first[..10]);
    ui.click("First.txt");
    ui.wait("+First");
    run(&root, &["stash", "drop", "stash@{2}"]);
    let before = ui.app.tabs[0].repo.stash_review().unwrap();
    ui.click("Refresh");
    ui.wait("The stash list changed. Refresh and choose a stash again.");
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| matches!(s.as_str(), "Apply" | "Pop stash" | "Delete stash…"))
    );
    ui.click("Choose another stash");
    ui.wait("Third.txt");
    ui.click("Cancel");
    assert_eq!(before, ui.app.tabs[0].repo.stash_review().unwrap());
}

#[test]
fn pop_picker_previews_the_older_stash_even_when_restore_is_blocked() {
    let mut ui = BranchUi::new();
    ui.size.y = 960.;
    let root = ui._dir.path().to_owned();
    for edit in ["first", "newer"] {
        std::fs::write(root.join("toolbar.toml"), format!("{edit}\n")).unwrap();
        run(&root, &["stash", "push", "-m", "Similar"]);
    }
    std::fs::write(root.join("toolbar.toml"), "local\n").unwrap();
    ui.app.tabs[0] = Session::open(root).unwrap();
    let before = ui.app.tabs[0].repo.stash_review().unwrap();
    ui.click("Pop");
    ui.wait("toolbar.toml");
    ui.key(Key::ArrowDown, Modifiers::NONE);
    ui.click("toolbar.toml");
    ui.wait("Unstaged · Index → Working copy · Modified");
    ui.wait("+first");
    ui.click("Delete stash…");
    ui.wait("+first");
    ui.click("Cancel");
    assert_eq!(before, ui.app.tabs[0].repo.stash_review().unwrap());
}
