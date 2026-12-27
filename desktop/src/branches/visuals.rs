//! Decorations for branch gestures. All coordinates come from the actual
//! hit rectangles, including after scrolling or changing the graph density.
use super::{Choice, Mode, name};
use crate::theme::*;
use eframe::egui::{epaint::CubicBezierShape, *};
use luxogit_core::Revision;

const SURFACE: Color32 = Color32::from_rgb(35, 41, 52);
const BORDER: Color32 = Color32::from_rgb(64, 75, 91);
const SHADOW: Shadow = Shadow {
    offset: [0, 5],
    blur: 20,
    spread: 2,
    color: Color32::from_black_alpha(112),
};

pub(super) fn menu_frame() -> Frame {
    Frame::new()
        .fill(SURFACE)
        .stroke((1.0, BORDER))
        .corner_radius(10)
        .shadow(SHADOW)
        .inner_margin(10)
}

pub(super) fn highlight(p: &Painter, rect: Rect, color: Color32, target: bool) {
    if target {
        p.rect_stroke(
            rect.expand(1.0),
            6,
            (3.0, color.gamma_multiply(0.15)),
            StrokeKind::Middle,
        );
    }
    p.rect_filled(
        rect,
        5,
        color.gamma_multiply(if target { 0.17 } else { 0.10 }),
    );
    p.rect_stroke(
        rect,
        5,
        (if target { 1.8 } else { 1.0 }, color),
        StrokeKind::Inside,
    );
}

/// Prefer space past the graph node. Fall back above or below the label
/// to keep the release point visible in a narrow window.
pub(super) fn place(screen: Rect, anchor: Rect, size: Vec2) -> Pos2 {
    let bounds = screen.shrink(9.0);
    let last = (bounds.max - size).max(bounds.min);
    let gap = if anchor.is_positive() { 58.0 } else { 18.0 };
    let mut corner = pos2(anchor.right() + gap, anchor.center().y - 28.0);
    if anchor.right() + 16.0 > last.x {
        if anchor.left() - size.x - 16.0 >= bounds.left() {
            corner.x = anchor.left() - size.x - 24.0;
        } else {
            corner.x = anchor.center().x - size.x * 0.5;
            corner.y = if anchor.bottom() + 14.0 <= last.y {
                anchor.bottom() + 14.0
            } else {
                anchor.top() - size.y - 14.0
            };
        }
    }
    corner.clamp(bounds.min, last).round()
}

/// Route around stacked labels, or across the gap between panes. The dashed
/// guide is transient and deliberately distinct from solid history lanes.
fn guide(p: &Painter, from: Rect, to: Rect) {
    let gap = to.left() - from.right();
    let (a, b, dir_in, dir_out) = if gap > 48.0 {
        (from.right_center(), to.left_center(), 1.0, -1.0)
    } else if from.left() - to.right() > 48.0 {
        (from.left_center(), to.right_center(), -1.0, 1.0)
    } else if from.left().min(to.left()) > p.clip_rect().left() + 44.0 {
        (from.left_center(), to.left_center(), -1.0, -1.0)
    } else {
        (from.right_center(), to.right_center(), 1.0, 1.0)
    };
    let start = a + vec2(dir_in * 4.0, 0.0);
    let end = b + vec2(dir_out * 4.0, 0.0);
    let bend = (start.distance(end) * 0.45).clamp(28.0, 120.0);
    let clip = p.clip_rect().shrink(4.0);
    let curve = CubicBezierShape::from_points_stroke(
        [
            start,
            clip.clamp(start + vec2(dir_in * bend, 0.0)),
            clip.clamp(end + vec2(dir_out * bend, 0.0)),
            end,
        ],
        false,
        Color32::TRANSPARENT,
        Stroke::NONE,
    );
    let points = curve.flatten(Some(0.25));
    p.add(Shape::line(
        points.clone(),
        (4.0, CANVAS.gamma_multiply(0.8)),
    ));
    p.extend(Shape::dashed_line(&points, (1.6, BLUE), 4.0, 3.0));
    p.circle(start, 3.6, BLUE, (1.3, CANVAS));
    p.add(Shape::line(
        vec![
            end + vec2(dir_out * 4.0, -4.0),
            end,
            end + vec2(dir_out * 4.0, 4.0),
        ],
        (2.0, TEAL),
    ));
}

pub(crate) fn branch_icon(p: &Painter, center: Pos2, color: Color32, merge: bool) {
    let tip = center + vec2(6.0, -6.0);
    let top = center + vec2(-5.0, -7.0);
    let bottom = center + vec2(-5.0, 7.0);
    let stroke = Stroke::new(1.7_f32, color);
    p.line_segment([top, bottom], stroke);
    let joint = if merge {
        bottom
    } else {
        center + vec2(-5.0, 2.0)
    };
    let turn = if merge {
        joint - vec2(0.0, 7.0)
    } else {
        joint + vec2(7.0, 0.0)
    };
    p.add(CubicBezierShape::from_points_stroke(
        [tip, tip + vec2(0.0, 8.0), turn, joint],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    for pt in [top, bottom, tip] {
        p.circle(pt, 2.4, SURFACE, stroke);
    }
}

pub(crate) fn arrows(p: &Painter, center: Pos2, compare: bool, color: Color32) {
    if compare {
        p.arrow(center + vec2(-8.0, -3.5), vec2(16.0, 0.0), (1.6, color));
        p.arrow(center + vec2(8.0, 3.5), vec2(-16.0, 0.0), (1.6, color));
    } else {
        p.arrow(center - vec2(8.0, 0.0), vec2(16.0, 0.0), (1.6, color));
    }
}

pub(super) fn drag_badge(
    ctx: &Context,
    pointer: Pos2,
    source: &str,
    style: super::Pill,
    from: Option<Rect>,
    target: Option<&(Revision, Rect)>,
) {
    // Both layers are paint-only. The graph and sidebar still own every hit.
    let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("branch drag")));
    if let (Some(from), Some((Revision::Named(_), to))) = (from, target) {
        guide(&p, from, *to);
    }
    let hint = match target {
        None => "Drop on a branch or commit",
        Some((rev, _)) if rev.local() => "Release for branch actions",
        Some(_) => "Release to compare",
    };
    let bounds = ctx.content_rect().shrink(7.0);
    let pointer = bounds.clamp(pointer);
    let width = style
        .width(&p, source)
        .ceil()
        .min(300.0)
        .min(bounds.width());
    let tip = target.map(|(rev, _)| name(rev));
    let font = FontId::proportional(13.0);
    let measure = |s: &str| {
        p.layout_no_wrap(s.to_owned(), font.clone(), TEXT)
            .size()
            .x
            .ceil()
    };
    let hint_width = measure(hint) + 20.0;
    let tip_width = tip.as_deref().map_or(0.0, |s| measure(s).min(144.0) + 43.0);
    let caption_width = hint_width + tip_width;
    // Keep the label closest to the cursor, even when the caption has to
    // flip above it. Moving within a single target still moves the ghost.
    let above = pointer.y - 72.0 >= bounds.top()
        && (pointer.y + 72.0 > bounds.bottom() || from.is_some_and(|r| r.center().y > pointer.y));
    let dy = if above { -1.0 } else { 1.0 };
    let left = |w: f32| {
        if pointer.x + 10.0 + width > bounds.right() {
            (pointer.x - 10.0 - w).max(bounds.left())
        } else {
            (pointer.x + 10.0).min(bounds.right() - w)
        }
    };
    let y = pointer.y + dy * 27.0;
    let ghost = Rect::from_min_size(pos2(left(width), y - 11.0).round(), vec2(width, 22.0));
    p.add(SHADOW.as_shape(ghost, 5));
    p.rect_filled(ghost, 4, CANVAS.gamma_multiply(0.80));
    style.paint(&p, ghost, source);
    p.rect_stroke(
        ghost,
        4,
        (1.0, style.color.gamma_multiply(0.8)),
        StrokeKind::Inside,
    );

    let caption = Rect::from_min_size(
        pos2(left(caption_width), y + dy * 29.0 - 13.0).round(),
        vec2(caption_width, 26.0),
    );
    p.add(SHADOW.as_shape(caption, 6));
    p.rect(caption, 6, SURFACE, (1.0, BORDER), StrokeKind::Inside);
    let start = caption.left_center();
    if let (Some(label), Some((rev, _))) = (tip, target) {
        arrows(&p, start + vec2(16.0, 0.0), !rev.local(), TEAL);
        text(
            &p,
            start.x + 32.0,
            start.y,
            tip_width - 42.0,
            &label,
            font.clone(),
            TEAL,
        );
        p.vline(
            start.x + tip_width,
            start.y - 6.0..=start.y + 6.0,
            (1.0, BORDER),
        );
    }
    p.text(
        start + vec2(tip_width + 10.0, 0.0),
        Align2::LEFT_CENTER,
        hint,
        font,
        TEXT,
    );
}

pub(super) fn action(ui: &mut Ui, title: &str, choice: Choice, enabled: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 45.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, title));
    let p = ui.painter();
    let color = match choice {
        _ if !enabled => MUTED,
        Choice::Checkout => GREEN,
        Choice::Preview(Mode::Merge) => TEAL,
        _ => BLUE,
    };
    if enabled && (response.hovered() || response.has_focus()) {
        p.rect_filled(rect, 6, color.gamma_multiply(0.105));
        if response.has_focus() {
            p.rect_stroke(
                rect,
                6,
                (1.0, color.gamma_multiply(0.68)),
                StrokeKind::Inside,
            );
        }
    }
    let icon = rect.left_center() + vec2(22.0, 0.0);
    let caption = match choice {
        Choice::Checkout => {
            checkmark(p, icon);
            "Switch this worktree to the selected source branch"
        }
        Choice::Preview(Mode::Compare) => {
            arrows(p, icon, true, color);
            "Inspect commits and file differences"
        }
        Choice::Preview(Mode::Merge) => {
            branch_icon(p, icon, color, true);
            if enabled {
                "Preview the history and check for conflicts"
            } else {
                "Select a local target to preview a merge"
            }
        }
        Choice::Preview(Mode::Squash) => {
            branch_icon(p, icon, color, true);
            if enabled {
                "Review the combined changes as a single commit"
            } else {
                "Choose two local branches to squash"
            }
        }
        Choice::Preview(Mode::CherryPick) => {
            arrows(p, icon, false, color);
            if enabled {
                "Preview one commit on this branch"
            } else {
                "Choose a local branch to receive the commit"
            }
        }
        Choice::Preview(Mode::Rebase) => {
            branch_icon(p, icon, color, false);
            if enabled {
                "Replay the source on the target · Preview only"
            } else {
                "Choose two local branches to preview a rebase"
            }
        }
    };
    for (s, y, font, ink) in [
        (title, -9.0, 15.0, if enabled { TEXT } else { MUTED }),
        (caption, 10.0, 13.0, MUTED),
    ] {
        text(
            p,
            rect.left() + 43.0,
            rect.center().y + y,
            rect.width() - 76.0,
            s,
            FontId::proportional(font),
            ink,
        );
    }
    if enabled {
        let c = rect.right_center() - vec2(16.0, 0.0);
        p.add(Shape::line(
            vec![c - vec2(3.0, 4.0), c + vec2(1.0, 0.0), c + vec2(-3.0, 4.0)],
            (1.6, color),
        ));
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if p.layout_no_wrap(title.to_owned(), FontId::proportional(15.0), TEXT)
            .size()
            .x
            > rect.width() - 76.0
        {
            response.on_hover_text(title)
        } else {
            response
        }
    } else {
        response
    }
}
