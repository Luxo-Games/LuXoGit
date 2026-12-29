use crate::{
    profile::{Curve, Profile},
    session::Session,
    theme::*,
};
use eframe::egui::{epaint::CubicBezierShape, *};
use luxogit_core::graph::Row;
use std::ops::Range;

pub const STASH: Color32 = Color32::from_rgb(192, 160, 255);

fn stash_dots(edge: Shape, height: f32) -> Vec<Shape> {
    // Fit a whole number of steps to each row so the spacing stays even
    // when the first visible segment starts halfway down a long connection.
    let step = height / (height / 5.).round().max(1.);
    let dots = |points: &[Pos2]| Shape::dotted_line(points, STASH, step, 1.25);
    match edge {
        Shape::LineSegment { points, .. } => dots(&points),
        Shape::Path(path) => dots(&path.points),
        Shape::CubicBezier(curve) => dots(&curve.flatten(Some(0.1))),
        _ => unreachable!("unexpected graph edge"),
    }
}

pub fn color(lane: usize) -> Color32 {
    const COLORS: [Color32; 6] = [GREEN, BLUE, LIME, CORAL, AMBER, TEAL];
    COLORS[lane % COLORS.len()]
}

pub fn bend(curve: Curve, from: Pos2, to: Pos2, gap: f32, color: Color32, outer: bool) -> Shape {
    let stroke = Stroke::new(2.0_f32, color);
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    if dx == 0.0 {
        return Shape::line_segment([from, to], stroke);
    }
    let mid = (from.y + to.y) * 0.5;
    let dir = dx.signum();
    let radius = 5.0_f32.min(dy.abs() * 0.2).min(gap * 0.25);
    if curve == Curve::Bezier {
        let control = if outer {
            pos2(to.x - dx * 0.55, to.y)
        } else {
            pos2(to.x, mid)
        };
        return Shape::CubicBezier(CubicBezierShape::from_points_stroke(
            [from, pos2(from.x, mid), control, to],
            false,
            Color32::TRANSPARENT,
            stroke,
        ));
    }
    let cross = if outer { to.y } else { mid };
    let mut points = vec![from];
    for step in 0..=6 {
        let a = std::f32::consts::FRAC_PI_2 * step as f32 / 6.0;
        points.push(pos2(
            from.x + dir * radius * (1.0 - a.cos()),
            cross - radius * (1.0 - a.sin()),
        ));
    }
    if !outer {
        for step in 0..=6 {
            let a = std::f32::consts::FRAC_PI_2 * step as f32 / 6.0;
            points.push(pos2(
                to.x - dir * radius * (1.0 - a.sin()),
                mid + radius * (1.0 - a.cos()),
            ));
        }
    }
    points.push(to);
    Shape::line(points, stroke)
}

/// Each pending lane spans the gap between two adjacent row centers. At
/// either end it can leave or enter a node in a different lane.
fn edges(
    row: &Row,
    next: Option<&Row>,
    visible: Range<usize>,
    hidden: impl IntoIterator<Item = Range<usize>>,
    mut visit: impl FnMut(usize, usize, usize, bool),
) {
    // At a join even two offscreen endpoints can straddle the viewport.
    // Always resolve these and the outgoing parents before clipping.
    let joining = next.filter(|r| !r.joins.is_empty());
    let mut emit = |start: usize, lane: usize| {
        let target = joining.filter(|r| r.joins.binary_search(&lane).is_ok());
        let end = target.map_or(lane, |r| r.lane);
        if start.max(end) >= visible.start && start.min(end) < visible.end {
            let outer = target.is_some_and(|r| r.joins.first() != Some(&lane));
            visit(start, end, lane, outer);
        }
    };
    // Skip whole shared intervals before iterating incoming lanes. This
    // also applies at a join, where the base can absorb a large stack.
    let mut through = |range| {
        for lane in row.incoming.within(range) {
            if lane != row.lane && row.joins.binary_search(&lane).is_err() {
                emit(lane, lane);
            }
        }
    };
    let mut remaining = if joining.is_some() {
        0..usize::MAX
    } else {
        visible.clone()
    };
    for skip in hidden {
        if skip.start >= remaining.end {
            break;
        }
        if skip.start > remaining.start {
            through(remaining.start..skip.start);
        }
        remaining.start = remaining.start.max(skip.end);
    }
    if !remaining.is_empty() {
        through(remaining);
    }
    for &lane in &row.parents {
        emit(row.lane, lane);
    }
}

pub fn draw(
    p: &Painter,
    session: &Session,
    range: Range<usize>,
    origin: Pos2,
    view: &Profile,
    height: f32,
) {
    let first = range.start;
    let rows = session
        .graph_rows()
        .with_shared_lines(view.share_stash_lines);
    let clip = p.clip_rect().expand(9.0);
    let visible = ((clip.left() - origin.x) / view.lane).floor() as usize
        ..((clip.right() - origin.x) / view.lane).ceil() as usize + 1;
    let pos = |i: usize, lane: usize| {
        origin
            + vec2(
                view.lane * rows.lane(i, lane) as f32,
                height * (i as f32 - first as f32),
            )
    };
    // Lane zero is reserved for HEAD. Clip before dashing so even an
    // unloaded or distant checkout costs only the visible rows to paint.
    if rows.changes && session.repo.head.is_some() && visible.contains(&0) {
        let head = session
            .head_row
            .map(|i| rows.visual(i))
            .unwrap_or(range.end);
        let start = pos(0, 0).y + 7.;
        let end = pos(head, 0).y.min(clip.bottom());
        let y = start + ((clip.top() - start) / 8.).floor().max(0.) * 8.;
        if y < end {
            let ink = if session.changes.paused() {
                CORAL
            } else {
                AMBER
            };
            p.extend(Shape::dashed_line(
                &[pos2(origin.x, y), pos2(origin.x, end)],
                (1.6, ink),
                4.,
                4.,
            ));
        }
    }
    // Include the gap at the top even when the previous row was virtualized.
    for i in range.start.saturating_sub(1)..range.end {
        let Some(entry) = rows.entry(i) else { continue };
        let row = &entry.row;
        let next = rows.entry(i + 1).map(|entry| &entry.row);
        let source_lanes = rows.source_lanes(i, visible.clone());
        edges(
            row,
            next,
            source_lanes,
            rows.hidden_runs(i),
            |from, to, lane, outer| {
                if rows.hidden_edge(i, lane) {
                    return;
                }
                let edge = bend(
                    view.curve,
                    pos(i, from),
                    pos(i + 1, to),
                    view.lane,
                    color(lane),
                    outer,
                );
                if rows.stash_edge(i, lane) {
                    p.extend(stash_dots(edge, height));
                } else {
                    p.add(edge);
                }
            },
        );
    }
    for i in range {
        let Some(entry) = rows.entry(i) else { continue };
        let row = &entry.row;
        if !visible.contains(&rows.lane(i, row.lane)) {
            continue;
        }
        let center = pos(i, row.lane);
        if rows.stash(i).is_some() {
            p.circle_filled(center, 7.5, CANVAS);
            crate::icons::draw(p, "Stash", center, 16., STASH);
            continue;
        }
        let head = session.repo.head.as_ref() == Some(&entry.commit.id);
        let ink = if head { GREEN } else { color(row.lane) };
        let selected = session.selected == Some(rows.commit(i)) && !session.changes.open;
        p.circle_filled(
            center,
            if selected || head { 7. } else { 6. },
            if selected { SELECTED } else { CANVAS },
        );
        if head || selected {
            p.circle_stroke(center, 7.1, (1.5, ink));
        }
        if row.parents.len() > 1 {
            p.circle_stroke(center, 4.1, (2.0, ink));
        } else {
            p.circle_filled(center, 3.8, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxogit_core::graph::Layout as LaneLayout;

    #[test]
    fn stash_connections_use_round_purple_dots_for_both_bend_styles() {
        for curve in [Curve::Rounded, Curve::Bezier] {
            for height in [20., 24., 37., 56.] {
                for dx in [0., -14., 56.] {
                    let edge = bend(curve, Pos2::ZERO, pos2(dx, height), 14., BLUE, false);
                    let dots = stash_dots(edge, height);
                    assert!(dots.len() >= 4);
                    assert!(dots.iter().all(
                        |dot| matches!(dot, Shape::Circle(c) if c.fill == STASH && c.radius == 1.25)
                    ));
                }
            }
        }
    }

    #[test]
    fn both_styles_connect_the_same_centers_at_every_spacing() {
        for height in [20.0, 24.0, 56.0] {
            for gap in [14.0, 29.0, 56.0] {
                let from = Pos2::ZERO;
                let to = pos2(gap, height);
                let Shape::CubicBezier(s) = bend(Curve::Bezier, from, to, gap, BLUE, false) else {
                    panic!()
                };
                assert_eq!(
                    s.points,
                    [from, pos2(0.0, height / 2.0), pos2(gap, height / 2.0), to]
                );
                let Shape::Path(r) = bend(Curve::Rounded, from, to, gap, BLUE, false) else {
                    panic!()
                };
                assert_eq!(r.points.first(), Some(&from));
                assert_eq!(r.points.last(), Some(&to));
                assert!((r.points[7].y - r.points[8].y).abs() < 0.01);
                assert!(r.points[7].x < r.points[8].x);
                let far = pos2(gap * 3.0, height);
                let Shape::Path(multi) = bend(Curve::Rounded, from, far, gap, BLUE, true) else {
                    panic!()
                };
                assert_eq!(multi.points[7].x, r.points[7].x);
                assert_eq!(multi.points[7].y, far.y);
                assert_eq!(multi.points.last(), Some(&far));
            }
        }
    }

    #[test]
    fn fork_and_shared_target_are_routed_on_separate_edges() {
        let mut layout = LaneLayout::default();
        let m = layout.push("merge", &["base".into(), "right".into(), "outer".into()]);
        let r = layout.push("right", &["base".into()]);
        let o = layout.push("outer", &["base".into()]);
        let b = layout.push("base", &[]);
        let mut segments = vec![];
        edges(&m, Some(&r), 0..3, [], |start, end, _, outer| {
            segments.push((start, end, outer))
        });
        assert_eq!(segments, [(0, 0, false), (0, 1, false), (0, 2, false)]);
        segments.clear();
        edges(&o, Some(&b), 0..3, [], |start, end, _, outer| {
            segments.push((start, end, outer))
        });
        assert_eq!(segments, [(0, 0, false), (1, 0, false), (2, 0, true)]);
    }

    #[test]
    fn shared_intervals_skip_incoming_lanes_even_at_the_base_join() {
        let mut layout = LaneLayout::with_head(Some("base".into()));
        for _ in 0..2048 {
            layout.push("stash", &["base".into()]);
        }
        let above = layout.push("unrelated", &[]);
        let base = layout.push("base", &[]);
        let mut drawn = vec![];
        edges(
            &above,
            Some(&base),
            0..2049,
            std::iter::once(2..2049),
            |from, to, _, _| {
                drawn.push((from, to));
            },
        );
        assert_eq!(drawn, [(1, 0)]);
    }

    #[test]
    fn horizontal_clipping_keeps_crossing_edges_and_skips_hidden_verticals() {
        let mut layout = LaneLayout::default();
        let branches = (0..256).map(|i| i.to_string()).collect::<Vec<_>>();
        let merge = layout.push("merge", &branches);
        let mut row = layout.push("0", &["base".into()]);
        let mut drawn = vec![];
        edges(&merge, Some(&row), 100..103, [], |from, to, _, _| {
            drawn.push((from, to))
        });
        assert_eq!(drawn, (100..256).map(|i| (0, i)).collect::<Vec<_>>());
        drawn.clear();
        for id in &branches[1..] {
            let next = layout.push(id, &["base".into()]);
            edges(&row, Some(&next), 100..103, [], |from, to, _, _| {
                drawn.push((from, to))
            });
            // The current branch draws its parent after the through lanes.
            drawn.sort_unstable();
            assert_eq!(drawn, [(100, 100), (101, 101), (102, 102)]);
            drawn.clear();
            row = next;
        }
        let base = layout.push("base", &[]);
        edges(&row, Some(&base), 100..103, [], |from, to, _, _| {
            drawn.push((from, to))
        });
        drawn.sort_unstable();
        assert_eq!(drawn, (100..256).map(|i| (i, 0)).collect::<Vec<_>>());
    }
}
