use super::*;
use crate::profile::{Curve, Profile};

fn replace_pixels(ui: &mut BranchUi, before: &str, value: &str) {
    ui.click(before);
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text(value.into())]);
}

#[test]
fn layout_preview_anchors_the_selected_commit_and_restores_scroll_on_cancel() {
    let mut ui = BranchUi::new();
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    ui.app.tabs[0] = Session::open(dir.path().into()).unwrap();
    let start = Instant::now();
    while ui.app.tabs[0].changes.counts().is_none() {
        assert!(start.elapsed() < Duration::from_secs(10));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    let tab = &mut ui.app.tabs[0];
    tab.select(&ui.ctx, 70, false);
    tab.top = 60.25;
    let row = tab.row_id(70);
    let center = |ui: &BranchUi| ui.ctx.read_response(row).unwrap().rect.center().y;
    ui.frame(vec![]);
    let before = center(&ui);
    let top = ui.app.tabs[0].top;
    ui.click_icon("Layout");
    ui.click("Dense");
    ui.frame(vec![]);
    assert_eq!(ui.app.settings.view.row, 20.);
    assert!((center(&ui) - before).abs() <= 1.);
    let count = ui.app.tabs[0].visible_rows.floor() as usize;
    ui.wait(&format!("{count} full rows"));
    ui.click("Cancel");
    ui.frame(vec![]);
    assert_eq!(ui.app.settings.view.row, 24.);
    assert!((ui.app.tabs[0].top - top).abs() < 0.05);
    assert!(!ui.app.settings.editing());

    ui.click_icon("Layout");
    replace_pixels(&mut ui, "24", "27");
    ui.click("Apply");
    ui.frame(vec![]);
    assert_eq!(ui.app.settings.view.row, 27.);
    assert!((center(&ui) - before).abs() <= 1.);
    assert_eq!(ui.app.tabs[0].selected, Some(70));
}

#[test]
fn shared_stash_lines_preview_cancel_and_persist() {
    let mut ui = BranchUi::new();
    let label = "Share stash lines by commit";
    assert!(!ui.app.settings.view.share_stash_lines);
    ui.click_icon("Layout");
    ui.click(label);
    assert!(ui.app.settings.view.share_stash_lines);
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.settings.view.share_stash_lines);

    ui.click_icon("Layout");
    ui.click(label);
    ui.click("Apply");
    assert!(!ui.app.settings.editing());
    let path = ui._dir.path().join("graph.json");
    ui.app.settings.view.save(&path).unwrap();
    assert!(Profile::load(&path).unwrap().share_stash_lines);

    ui.click_icon("Layout");
    ui.click(label);
    ui.click("Cancel");
    assert!(ui.app.settings.view.share_stash_lines);
}

#[test]
fn layout_rejects_bad_spacing_and_cancels_outside_the_popup() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760., 480.);
    ui.click_icon("Layout");
    let apply = ui.wait("Apply");
    assert!(apply.y < ui.size.y - 5.);
    ui.click("Comfortable");
    ui.click_at(pos2(4., 4.));
    assert!(!ui.app.settings.editing());
    assert_eq!(ui.app.settings.view.row, 24.);

    ui.size = vec2(1280., 720.);
    ui.click_icon("Layout");
    replace_pixels(&mut ui, "29", "14");
    replace_pixels(&mut ui, "24", "27.5");
    ui.wait("Enter a whole number from 20 to 56.");
    ui.click("Apply");
    assert!(ui.app.settings.editing());
    assert_eq!(ui.app.settings.view.lane, 14.);
    assert_eq!(ui.app.settings.view.row, 24.);
    ui.click("Dense");
    ui.click("Apply");
    assert!(!ui.app.settings.editing());
    assert_eq!(ui.app.settings.view.lane, 14.);
    assert_eq!(ui.app.settings.view.row, 20.);
    ui.click_icon("Layout");
    ui.click("Default · 29 px");
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(ui.app.settings.view.lane, 14.);
}

#[test]
fn compact_column_editor_keeps_actions_visible_and_applies_only_accepted_order() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760., 480.);
    let before = ui.app.settings.view.columns.clone();
    let mut moved = before.clone();
    moved.move_to(0, 1);
    assert_ne!(before, moved);
    for action in ["Cancel", "Apply"] {
        ui.app.settings.open_columns();
        for _ in 0..3 {
            ui.frame(vec![]);
        }
        let window = Rect::from_min_size(Pos2::ZERO, ui.size);
        for label in ["Apply", "Cancel", "Reset columns", "↓"] {
            assert!(window.contains(ui.wait(label)), "{label}");
        }
        ui.click("↓");
        ui.frame(vec![]);
        assert_eq!(ui.app.settings.view.columns, moved);
        ui.click(action);
        assert!(!ui.app.settings.editing());
        assert_eq!(
            &ui.app.settings.view.columns,
            if action == "Cancel" { &before } else { &moved }
        );
    }
}

#[test]
fn graph_format_controls_preview_but_cancel_restores_the_original() {
    let mut ui = BranchUi::new();
    let before = ui.app.settings.view.columns.clone();
    ui.app.settings.open_columns();
    for _ in 0..3 {
        ui.frame(vec![]);
    }
    ui.click("Avatar only");
    assert_eq!(
        ui.app.settings.view.columns.author,
        crate::profile::Author::Avatar
    );
    ui.click("Date and time");
    assert_eq!(
        ui.app.settings.view.columns.dates.mode,
        crate::dates::Mode::Calendar
    );
    for _ in 0..3 {
        ui.frame(vec![]);
    }
    ui.click("Pattern…");
    ui.wait("Custom date and time");
    ui.size = vec2(760., 480.);
    for _ in 0..3 {
        ui.frame(vec![]);
    }
    ui.click("Format help");
    ui.wait("Day or weekday");
    ui.click("Cancel");
    ui.wait("Graph columns");
    ui.click("Cancel");
    assert_eq!(ui.app.settings.view.columns, before);
    assert!(!ui.app.settings.editing());
}

#[test]
fn layout_curve_arrows_preview_enter_or_click_keeps_and_escape_restores() {
    let mut ui = BranchUi::new();
    ui.click_icon("Layout");
    ui.wait("Graph curves");
    ui.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(ui.app.settings.view.curve, Curve::Bezier);
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(ui.app.settings.view.curve, Curve::Rounded);
    ui.click_icon("Layout");
    ui.click("S-shaped Bézier");
    assert_eq!(ui.app.settings.view.curve, Curve::Bezier);
    assert!(!ui.app.settings.editing());
    let path = ui.app.tabs[0].repo.root.join("preferences.json");
    ui.app.settings.view.save(&path).unwrap();
    assert_eq!(Profile::load(&path).unwrap().curve, Curve::Bezier);
    ui.click_icon("Layout");
    ui.wait("Graph curves");
    ui.key(Key::ArrowLeft, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    assert_eq!(ui.app.settings.view.curve, Curve::Rounded);
    assert!(!ui.app.settings.editing());
}
