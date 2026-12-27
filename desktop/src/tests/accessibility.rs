//! Real graph controls and Git-backed previews at the compact window limit.
use super::*;

#[test]
fn compact_accessibility_dialog_previews_cancels_and_applies() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760., 480.);
    ui.click_icon("Layout");
    ui.click("Accessibility…");
    ui.wait("Interface zoom");
    ui.click("High contrast");
    ui.click("150%");
    ui.wait("Using 100% to fit this window. Enlarge it to use 150%.");
    assert!(ui.app.settings.view.high_contrast);
    assert_eq!(ui.app.settings.view.zoom, 150);
    assert_eq!(ui.ctx.zoom_factor(), 1.);
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.settings.view.high_contrast);
    assert_eq!(ui.app.settings.view.zoom, 100);
    ui.click_icon("Layout");
    ui.click("Accessibility…");
    let contrast = |pressed, repeat| Event::Key {
        key: Key::H,
        physical_key: None,
        pressed,
        repeat,
        modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
    };
    ui.frame(vec![contrast(true, false)]);
    ui.frame(vec![contrast(true, true)]);
    ui.frame(vec![contrast(false, false)]);
    ui.key(Key::Equals, Modifiers::COMMAND);
    ui.click("Apply");
    assert!(ui.app.settings.view.high_contrast);
    assert_eq!(ui.app.settings.view.zoom, 110);
    assert!(!ui.app.settings.editing());
    ui.size = vec2(1280., 720.);
    ui.frame(vec![]);
    ui.frame(vec![]);
    assert_eq!(ui.ctx.zoom_factor(), 1.1);
    ui.key(Key::Num0, Modifiers::COMMAND);
    assert_eq!(ui.ctx.zoom_factor(), 1.);
}

#[test]
fn enlarged_dense_graph_and_keyboard_review_keep_the_named_sides_and_warning() {
    let mut ui = BranchUi::new();
    ui.app.settings.view.row = 20.;
    ui.app.settings.view.always_preview_merges = true;
    ui.key(Key::H, Modifiers::COMMAND | Modifiers::SHIFT);
    ui.key(Key::Equals, Modifiers::COMMAND);
    ui.key(Key::Equals, Modifiers::COMMAND);
    assert!(ui.app.settings.view.high_contrast);
    assert_eq!(ui.ctx.zoom_factor(), 1.25);
    // RawInput takes logical points. 950 × 600 at 125% zoom.
    ui.size = vec2(760., 480.);
    ui.frame(vec![]);
    ui.frame(vec![]);
    let share = ui.pill("feature/share");
    let main = ui.pill("main");
    assert!((share.y - main.y).abs() >= 19.);
    ui.drag(share, main);
    ui.wait("Merge feature/share into main…");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.frame(vec![]);
    let tab = &ui.app.tabs[0];
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Share")
        .unwrap();
    let id = tab.row_id(row).with("refs/heads/feature/share");
    ui.ctx.memory_mut(|m| m.request_focus(id));
    ui.key(Key::F10, Modifiers::SHIFT);
    ui.wait("Merge feature/share into main…");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("Start merge");
    ui.wait("1 predicted conflict");
    ui.wait("!");
    ui.key(Key::F1, Modifiers::NONE);
    ui.wait("Review details");
    ui.wait("!  1 predicted conflict");
    for label in ["Source   feature/share", "Target   main"] {
        let (_, pos) = ui
            .labels
            .iter()
            .find(|(t, _)| t.starts_with(label))
            .unwrap();
        assert!(pos.x < ui.size.x && pos.y < ui.size.y, "{label} at {pos:?}");
    }
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.tabs[0].branches.review.is_some());
    assert!(!Popup::is_any_open(&ui.ctx));
    std::fs::write(ui._dir.path().join("toolbar.toml"), "local change\n").unwrap();
    ui.click("Recheck");
    ui.wait("View local changes");
    ui.key(Key::F1, Modifiers::NONE);
    ui.wait("!  Unstaged changes");
    assert!(ui.app.operation.is_none());
    assert_eq!(ui.app.settings.view.row, 20.);
}

#[test]
fn keyboard_focus_has_a_visible_outline_and_checked_out_mark_survives_contrast() {
    let ctx = Context::default();
    setup(&ctx);
    let mut settings = Settings::default();
    settings.view.high_contrast = true;
    let input = RawInput {
        events: vec![Event::Key {
            key: Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut target = Rect::NOTHING;
    let output = ctx.run(input, |ctx| {
        settings.apply_accessibility(ctx);
        CentralPanel::default().show(ctx, |ui| {
            let hit = ui.button("Branch actions");
            hit.request_focus();
            target = hit.rect;
            checkmark(ui.painter(), pos2(170., 80.));
            ui.colored_label(MUTED, "Secondary label");
        });
    });
    let painted = |predicate: fn(&Shape) -> bool| output.shapes.iter().any(|s| predicate(&s.shape));
    assert!(output.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r) if r.rect == target && r.stroke.width >= 2. && r.stroke.color == Color32::WHITE)));
    assert!(painted(
        |s| matches!(s, Shape::Path(p) if p.points.len() == 3 && p.points[1].y > p.points[0].y && p.points[1].y > p.points[2].y)
    ));
    assert!(painted(
        |s| matches!(s, Shape::Text(t) if t.galley.text() == "Secondary label" && t.override_text_color.is_some_and(|ink| ink.r() > MUTED.r()))
    ));
}
