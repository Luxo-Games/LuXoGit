use super::*;

mod navigation;

#[test]
fn line_totals_exclude_headers_across_file_sections() {
    let patch = PatchLines::new(
        "diff --git a/a b/a\n--- a/a\n+++ /dev/null\n@@ -1 +0,0 @@\n---old\ndiff --git a/a b/a\n--- /dev/null\n+++ b/a\n@@ -0,0 +1,2 @@\n+++new\n+more",
    );
    assert_eq!((patch.added, patch.removed), (2, 1));
    assert_eq!(patch.rows[0].1, CORAL);
    assert_eq!(patch.rows[1].1, BLUE);
    assert_eq!(patch.rows[2].1, GREEN);
    assert_eq!(patch.rows[3].1, GREEN);
    assert_eq!(patch.numbers[0], [Some(1), None]);
    assert_eq!(patch.numbers[3], [None, Some(2)]);
}

#[test]
fn blank_context_advances_both_gutters_and_viewer_marks() {
    for blank in [" ", ""] {
        let patch = PatchLines::new(&format!(
            "@@ -1,4 +1,4 @@\n first\n{blank}\n-old\n+new\n last\n"
        ));
        assert_eq!(patch.numbers[1], [Some(2), Some(2)]);
        assert_eq!(patch.numbers[2], [Some(3), None]);
        assert_eq!(patch.numbers[3], [None, Some(3)]);
        assert_eq!(patch.marks.removed_before, [2]);
        assert_eq!(patch.marks.added, [2]);
    }
}

#[test]
fn context_numbers_follow_each_side_and_restart_with_each_hunk() {
    let patch = PatchLines::new("@@ -1,2 +1,3 @@\n a\n+b\n c\n@@ -12,2 +13 @@\n-d\n e");
    assert_eq!(
        patch.numbers,
        [
            [Some(1), Some(1)],
            [None, Some(2)],
            [Some(2), Some(3)],
            [None, None],
            [Some(12), None],
            [Some(13), Some(13)]
        ]
    );
}

#[test]
fn temporary_clamping_restores_each_axis_until_the_reader_scrolls() {
    let mut position = DiffPosition::default();
    let narrow = vec2(150.0, 1000.0);
    let wide = vec2(0.0, 500.0);
    assert_eq!(position.visible(narrow), Vec2::ZERO);
    position.record(vec2(75.0, 900.0), narrow);
    assert_eq!(position.visible(wide), vec2(0.0, 500.0));
    position.record(position.visible(wide), wide);
    assert_eq!(position.visible(narrow), vec2(75.0, 900.0));
    position.record(vec2(0.0, 430.0), wide);
    assert_eq!(position.visible(narrow), vec2(75.0, 430.0));
}

use crate::{
    session::Session,
    settings::Settings,
    workspace::{self, Dock},
};
use std::time::{Duration, Instant};

fn frame(ctx: &Context, tab: &mut Session, events: Vec<Event>) -> FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 660.0))),
        events,
        ..Default::default()
    };
    ctx.run(input, |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            workspace::show(ui, tab, &mut Settings::default());
        });
    })
}

fn wait_for_read(ctx: &Context, tab: &mut Session) {
    let start = Instant::now();
    loop {
        frame(ctx, tab, vec![]);
        let details = &tab.inspector.as_ref().unwrap().view;
        if matches!(details.files, Read::Ready(_))
            && !matches!(
                details.patch,
                Some(Patch {
                    data: Read::Loading(_),
                    ..
                })
            )
        {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn click_mode(ctx: &Context, tab: &mut Session, label: &str) {
    let output = frame(ctx, tab, vec![]);
    let pos = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                let pos = t.pos + t.galley.rect.center().to_vec2();
                assert!(s.clip_rect.contains(pos));
                Some(pos)
            }
            _ => None,
        })
        .unwrap();
    for pressed in [true, false] {
        frame(
            ctx,
            tab,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
}

fn shows(output: &FullOutput, value: &str) -> bool {
    output
        .shapes
        .iter()
        .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == value))
}

#[test]
fn structural_toggle_keeps_the_git_patch_for_a_new_file() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let mut tab = Session::open(dir.path().into()).unwrap();
    tab.select(&ctx, 255, true);
    tab.workspace.view = View::Files;
    wait_for_read(&ctx, &mut tab);
    assert!(!tab.workspace.prefs.structural);
    click_mode(&ctx, &mut tab, "Structural");
    assert!(tab.workspace.prefs.structural);
    let output = frame(&ctx, &mut tab, vec![]);
    assert!(shows(&output, "Unified · This change needs the Git patch."));
    assert!(shows(&output, "+abc"));
    click_mode(&ctx, &mut tab, "Unified");
    assert!(!tab.workspace.prefs.structural);
    assert!(shows(&frame(&ctx, &mut tab, vec![]), "+abc"));
}

#[test]
#[ignore = "requires Difftastic 0.72.0"]
fn structural_rename_uses_committed_blobs_and_caches_highlights_across_layouts() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = crate::tests::git(dir.path()).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q", "-b", "main"]);
    let file = dir.path().join("new.rs");
    std::fs::write(
        dir.path().join("old.rs"),
        "fn main() {\n    draw(1);\n    finish();\n}\n",
    )
    .unwrap();
    git(&["add", "old.rs"]);
    git(&["commit", "-qm", "Base"]);
    git(&["mv", "old.rs", "new.rs"]);
    std::fs::write(&file, "fn main() {\n    draw(2);\n    finish();\n}\n").unwrap();
    git(&["commit", "-qam", "Edit and rename"]);
    std::fs::write(&file, "uncommitted").unwrap();
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let mut tab = Session::open(dir.path().into()).unwrap();
    tab.select(&ctx, 0, true);
    tab.workspace.view = View::Files;
    tab.workspace.prefs.sidebar = false;
    wait_for_read(&ctx, &mut tab);
    click_mode(&ctx, &mut tab, "Structural");
    let start = Instant::now();
    let output = loop {
        let output = frame(&ctx, &mut tab, vec![]);
        if shows(&output, "Rust") {
            break output;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(shows(&output, "− Before · old.rs"));
    let positions = |output: &FullOutput| {
        [("    draw(1);", CORAL), ("    draw(2);", GREEN)].map(|(line, color)| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == line => {
                        let ranges: Vec<_> = t
                            .galley
                            .job
                            .sections
                            .iter()
                            .filter(|s| s.format.color == color)
                            .map(|s| s.byte_range.clone())
                            .collect();
                        assert_eq!(ranges.len(), 1);
                        assert_eq!(ranges[0], 9..10);
                        Some(t.pos)
                    }
                    _ => None,
                })
                .unwrap()
        })
    };
    let [a, b] = positions(&output);
    assert!(a.x < b.x && a.y == b.y);
    click_mode(&ctx, &mut tab, "Unified");
    assert!(shows(&frame(&ctx, &mut tab, vec![]), "+    draw(2);"));
    click_mode(&ctx, &mut tab, "Structural");
    tab.workspace.view = View::Details;
    let [a, b] = positions(&frame(&ctx, &mut tab, vec![]));
    assert!(a.x == b.x && a.y < b.y);
    assert_eq!(std::fs::read_to_string(file).unwrap(), "uncommitted");
}

#[test]
fn beside_wraps_only_long_titles_and_keeps_metadata_separate() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let mut tab = Session::open(dir.path().into()).unwrap();
    tab.select(&ctx, 255, true);
    wait_for_read(&ctx, &mut tab);
    let details = tab.inspector.as_mut().unwrap();
    let author = "A long author name ".repeat(12);
    details.commit.author = author.clone();
    for width in [260.0, 410.0] {
        for (subject, rows) in [
            ("Share".to_owned(), 1),
            (
                "Anchor working changes at HEAD, refine file inspection and improve previews"
                    .to_owned(),
                2,
            ),
        ] {
            details.commit.subject = subject.clone();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width + 64., 680.))),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(width);
                    details.show(ui, &mut Preferences::default(), true, View::Details, None);
                });
            });
            let shape = |value: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == value => Some(t),
                        _ => None,
                    })
                    .unwrap()
            };
            let title = shape(&subject);
            let name = shape(&author);
            let timestamp = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text().ends_with(" UTC") => Some(t),
                    _ => None,
                })
                .unwrap();
            assert_eq!(title.galley.rows.len(), rows);
            assert!(title.pos.y + title.galley.size().y <= name.pos.y);
            assert!(name.pos.x + name.galley.size().x < timestamp.pos.x);
            assert!(timestamp.pos.y + timestamp.galley.size().y < shape("Parent 1").pos.y);
        }
    }
}

#[test]
fn list_headers_reorder_with_mouse_and_keyboard_without_changing_the_patch() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let mut tab = Session::open(dir.path().into()).unwrap();
    tab.workspace.prefs.tree = false;
    tab.select(&ctx, 255, true);
    tab.top = 250.0;
    wait_for_read(&ctx, &mut tab);
    let view = &tab.inspector.as_ref().unwrap().view;
    let Read::Ready(Ok(files)) = &view.files else {
        panic!()
    };
    let ids = [path_id(view.id(), &files[0]), path_id(view.id(), &files[1])];
    let row = |i: usize| ctx.read_response(ids[i]).unwrap().rect.center();
    let click = |tab: &mut Session, pos: Pos2| {
        for pressed in [true, false] {
            frame(
                &ctx,
                tab,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    };
    click(&mut tab, row(1));
    wait_for_read(&ctx, &mut tab);
    assert!(row(0).y < row(1).y);
    let header = |output: &FullOutput, name: &str| {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == name => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap()
    };
    let output = frame(&ctx, &mut tab, vec![]);
    click(&mut tab, header(&output, "Path ↑"));
    let output = frame(&ctx, &mut tab, vec![]);
    header(&output, "Path ↓");
    assert!(row(0).y > row(1).y);
    frame(
        &ctx,
        &mut tab,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    let output = frame(&ctx, &mut tab, vec![]);
    assert!(row(0).y < row(1).y);
    click(&mut tab, header(&output, "Status"));
    let output = frame(&ctx, &mut tab, vec![]);
    header(&output, "Status ↑");
    assert_eq!(
        tab.inspector
            .as_ref()
            .unwrap()
            .view
            .patch
            .as_ref()
            .unwrap()
            .file_id,
        ids[1]
    );
}

#[test]
fn double_click_and_enter_open_the_selected_commit_file() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let mut tab = Session::open(dir.path().into()).unwrap();
    let merge = tab.entries[255].commit.clone();
    tab.select(&ctx, 255, true);
    tab.top = 250.0;
    wait_for_read(&ctx, &mut tab);
    let view = &tab.inspector.as_ref().unwrap().view;
    let Read::Ready(Ok(files)) = &view.files else {
        panic!()
    };
    let row = path_id(view.id(), &files[1]);
    let expected = (merge.id, files[1].path.clone());
    let pos = ctx.read_response(row).unwrap().rect.center();
    for click in 0..2 {
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut tab,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        let request = tab.inspector.as_mut().unwrap().take_file();
        assert_eq!(request, (click == 1).then(|| expected.clone()));
    }
    tab.workspace.prefs.tree = false;
    frame(&ctx, &mut tab, vec![]);
    ctx.memory_mut(|m| m.request_focus(row));
    frame(
        &ctx,
        &mut tab,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert_eq!(tab.inspector.as_mut().unwrap().take_file(), Some(expected));
}

// Exercise the real renderer and Git reader, including a non-default
// merge parent, two files, a filter and an offset deep in the patch.
#[test]
fn docking_keeps_comparison_filter_focus_and_first_rendered_line() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let mut tab = Session::open(dir.path().into()).unwrap();
    let head = tab.repo.head.clone();
    let merge = tab.entries[255].commit.clone();
    tab.select(&ctx, 255, true);
    tab.top = 250.0;
    let details = tab.inspector.as_mut().unwrap();
    details.parent = 1;
    let details = &mut details.view;
    details.change(&ctx, Diff::for_commit(&merge, 1).unwrap());
    details.filter = "toolbar".into();
    details.status = Some('A');
    let id = details.id();
    wait_for_read(&ctx, &mut tab);
    let Read::Ready(Ok(files)) = &tab.inspector.as_ref().unwrap().view.files else {
        panic!()
    };
    assert_eq!(files.len(), 2);
    let file = &files[1];
    assert_eq!(file.path, std::path::Path::new("config/toolbar.toml"));
    let file_id = path_id(id, file);
    let pos = ctx.read_response(file_id).unwrap().rect.center();
    for pressed in [true, false] {
        frame(
            &ctx,
            &mut tab,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    wait_for_read(&ctx, &mut tab);
    let diff = id.with("diff");
    let patch = tab.inspector.as_mut().unwrap().view.patch.as_mut().unwrap();
    let Read::Ready(Ok(lines)) = &patch.data else {
        panic!()
    };
    let row = lines
        .rows
        .iter()
        .position(|(line, _)| line == "+toolbar entry 075")
        .unwrap();
    let offset = vec2(0.0, row as f32 * HEIGHT);
    patch.position = DiffPosition(offset);
    ctx.memory_mut(|m| m.request_focus(diff));
    frame(&ctx, &mut tab, vec![]);
    for (dock, tree, view) in [
        (Dock::Below, true, View::Details),
        (Dock::Beside, false, View::Details),
        (Dock::Below, false, View::Details),
        (Dock::Below, false, View::Files),
        (Dock::Beside, true, View::Details),
    ] {
        ctx.memory_mut(|m| m.surrender_focus(diff));
        tab.dock(&ctx, dock);
        tab.workspace.view = view;
        tab.workspace.prefs.tree = tree;
        let output = frame(&ctx, &mut tab, vec![]);
        let first = output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().starts_with("+toolbar entry ") => {
                Some(t.galley.text())
            }
            _ => None,
        });
        assert_eq!(first, Some("+toolbar entry 075"));
        assert_eq!(ctx.memory(|m| m.focused()), Some(diff));
        assert_eq!(tab.selected, Some(255));
        let details = tab.inspector.as_ref().unwrap();
        assert_eq!(details.commit.id, merge.id);
        assert_eq!(details.parent, 1);
        let details = &details.view;
        assert_eq!(details.filter, "toolbar");
        assert_eq!(details.status, Some('A'));
        let patch = details.patch.as_ref().unwrap();
        assert_eq!(patch.file_id, file_id);
        assert_eq!(patch.position.0, offset);
        assert_eq!(tab.repo.head, head);
    }
    tab.hide_details();
    assert!(!tab.showing_details());
    tab.select(&ctx, 255, true);
    assert_eq!(
        tab.inspector
            .as_ref()
            .unwrap()
            .view
            .patch
            .as_ref()
            .unwrap()
            .position
            .0,
        offset
    );
    tab.select(&ctx, 254, true);
    assert!(tab.inspector.as_ref().unwrap().view.patch.is_none());
}

#[test]
fn saved_location_reopens_the_merge_parent_file_and_patch_offset() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let mut tab = Session::open(dir.path().into()).unwrap();
    tab.select(&ctx, 255, true);
    tab.workspace.view = View::Files;
    let details = tab.inspector.as_mut().unwrap();
    details.parent = 1;
    details
        .view
        .change(&ctx, Diff::for_commit(&details.commit, 1).unwrap());
    details.view.filter = "toolbar".into();
    details.view.status = Some('A');
    wait_for_read(&ctx, &mut tab);
    let view = &mut tab.inspector.as_mut().unwrap().view;
    let patch = view.patch.as_mut().unwrap();
    let offset = vec2(0., 75. * HEIGHT);
    patch.position = DiffPosition(offset);
    let file = patch.file_id;
    // Both paths will match. The remembered file should win over the first.
    view.filter = "config".into();
    let json = serde_json::to_string(&tab.location().unwrap()).unwrap();
    drop(tab);
    let mut restored = Session::open(dir.path().into()).unwrap();
    restored.resume(&ctx, serde_json::from_str(&json).unwrap(), false);
    wait_for_read(&ctx, &mut restored);
    let details = restored.inspector.unwrap();
    assert_eq!(details.parent, 1);
    assert_eq!(details.view.filter, "config");
    assert_eq!(details.view.status, Some('A'));
    let patch = details.view.patch.unwrap();
    assert_eq!(patch.file_id, file);
    assert_eq!(patch.position.0, offset);
}

#[test]
fn collapsed_tree_keeps_the_first_patch_and_temporarily_opens_filtered_folders() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let mut tab = Session::open(dir.path().into()).unwrap();
    tab.workspace.prefs.collapse_folders = true;
    tab.select(&ctx, 255, true);
    tab.workspace.view = View::Files;
    wait_for_read(&ctx, &mut tab);
    let view = &tab.inspector.as_ref().unwrap().view;
    let selected = view.patch.as_ref().unwrap().file_id;
    let output = frame(&ctx, &mut tab, vec![]);
    assert!(shows(&output, "config"));
    assert!(!shows(&output, "toolbar.toml"));
    assert!(ctx.read_response(selected).is_none());

    tab.inspector.as_mut().unwrap().view.filter = "toolbar".into();
    assert!(shows(&frame(&ctx, &mut tab, vec![]), "toolbar.toml"));
    tab.inspector.as_mut().unwrap().view.filter.clear();
    assert!(!shows(&frame(&ctx, &mut tab, vec![]), "toolbar.toml"));
    tab.workspace.prefs.tree = false;
    assert!(shows(&frame(&ctx, &mut tab, vec![]), "config/toolbar.toml"));
    tab.workspace.prefs.tree = true;
    assert!(!shows(&frame(&ctx, &mut tab, vec![]), "toolbar.toml"));
    click_mode(&ctx, &mut tab, "config");
    assert!(shows(&frame(&ctx, &mut tab, vec![]), "toolbar.toml"));
    tab.workspace.prefs.collapse_folders = false;
    assert!(shows(&frame(&ctx, &mut tab, vec![]), "toolbar.toml"));
    click_mode(&ctx, &mut tab, "config");
    assert!(!shows(&frame(&ctx, &mut tab, vec![]), "toolbar.toml"));
    tab.inspector.as_mut().unwrap().view.status = Some('A');
    assert!(shows(&frame(&ctx, &mut tab, vec![]), "toolbar.toml"));
    tab.inspector.as_mut().unwrap().view.status = None;
    assert!(!shows(&frame(&ctx, &mut tab, vec![]), "toolbar.toml"));
    tab.workspace.prefs.collapse_folders = true;
    assert!(!shows(&frame(&ctx, &mut tab, vec![]), "toolbar.toml"));
    assert_eq!(tab.inspector.unwrap().view.patch.unwrap().file_id, selected);
}

#[test]
fn expanded_list_counts_sort_restore_and_copy_selected_paths() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let mut tab = Session::open(dir.path().into()).unwrap();
    tab.select(&ctx, 255, true);
    tab.workspace.view = View::Files;
    tab.workspace.prefs.tree = false;
    tab.workspace.prefs.file_order.column = workspace::Column::Added;
    tab.workspace.prefs.file_order.descending = true;
    wait_for_read(&ctx, &mut tab);
    let start = Instant::now();
    loop {
        let output = frame(&ctx, &mut tab, vec![]);
        if output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="+180"))
        {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(5));
    }
    let view = &tab.inspector.as_ref().unwrap().view;
    let Read::Ready(Ok(files)) = &view.files else {
        panic!()
    };
    let selected = path_id(view.id(), &files[0]);
    let other = path_id(view.id(), &files[1]);
    // egui updates hit testing on the pass after an asynchronous reorder.
    frame(&ctx, &mut tab, vec![]);
    assert!(
        ctx.read_response(other).unwrap().rect.top()
            < ctx.read_response(selected).unwrap().rect.top()
    );
    ctx.memory_mut(|m| m.request_focus(selected));
    let frame_copy = frame(&ctx, &mut tab, vec![Event::Copy]);
    assert!(
        frame_copy.platform_output.commands.iter().any(
            |event| matches!(event,OutputCommand::CopyText(path) if path=="config/other.toml")
        )
    );
    tab.inspector.as_mut().unwrap().view.filter = "TOOLBAR".into();
    let hidden = frame(&ctx, &mut tab, vec![]);
    assert!(
        hidden
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="Clear filters"))
    );
    tab.inspector.as_mut().unwrap().view.filter.clear();
    tab.workspace.prefs.tree = true;
    frame(&ctx, &mut tab, vec![]);
    frame(&ctx, &mut tab, vec![]);
    let patch = tab.inspector.as_ref().unwrap().view.patch.as_ref().unwrap();
    assert_eq!(patch.file_id, selected);
    assert!(ctx.read_response(selected).is_some());
}
