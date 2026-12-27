//! Solid lanes represent existing commits. Dashed lanes show possible changes,
//! with no invented object IDs for commits Git has not yet created.
use super::{Action, Pair, Request, Scope, footer, name, plural};
use crate::theme::*;
use eframe::egui::{epaint::CubicBezierShape, *};
use luxogit_core::{Forecast, MergeKind, MergeStep, Review};

pub(super) fn forecast(check: &Forecast) -> Option<(String, Color32)> {
    match check {
        Forecast::Clean => Some(("No conflicts predicted".into(), GREEN)),
        Forecast::Conflicts(paths) => Some((
            format!("{} predicted conflict{}", paths.len(), plural(paths.len())),
            AMBER,
        )),
        Forecast::Unavailable(reason) => {
            Some((format!("Conflict check unavailable. {reason}"), AMBER))
        }
        Forecast::NotNeeded => None,
    }
}

pub(super) fn actions(ui: &mut Ui, pair: &Pair, data: &Review, scope: Scope, action: &mut Action) {
    let Some(plan) = &data.plan else {
        let title = match (data.bases.len(), data.incoming.count, data.current.count) {
            (0, _, _) => "No verified shared history",
            (2.., _, _) => "Multiple merge bases",
            (_, 0, 0) => "Same commit",
            (_, 0, _) => "Target is ahead",
            (_, _, 0) => "Source is ahead",
            _ => "Branches have diverged",
        };
        let details = match scope {
            Scope::Incoming => "Changes from the common base to the source.",
            Scope::Current => "Changes from the common base to the target.",
            Scope::Commits => "Select a commit to open it in history.",
            _ => "Tip diff shows changes from target to source.",
        };
        footer(ui, title, details, Some(("Read only", TEAL)), None, action);
        return;
    };
    let target = name(&pair.target);
    let source = name(&pair.source);
    let new = &pair.source.id()[..8];
    let old = &pair.target.id()[..8];
    let (heading, mut detail) = match plan.kind {
        MergeKind::UpToDate => (
            "Already up to date",
            "Neither branch would move.".to_owned(),
        ),
        MergeKind::NoSharedBase => (
            "No verified shared history",
            "A merge cannot be previewed for these tips.".into(),
        ),
        MergeKind::TwoParents => (
            "Two-parent merge",
            format!("Git commits immediately if clean. {source} stays at {new}."),
        ),
        MergeKind::FastForward => (
            "Fast-forward",
            format!("{target} moves from {old} to {new}. No new commit."),
        ),
    };
    let mut notice = forecast(&plan.forecast);
    if let Some(worktree) = &plan.target_worktree {
        let detail = format!("Review only  ·  {}", worktree.path().display());
        if footer(
            ui,
            heading,
            &detail,
            notice.as_ref().map(|(s, c)| (s.as_str(), *c)),
            Some(&format!("Review in {target}’s worktree")),
            action,
        ) {
            *action = Action::ReviewInWorktree(worktree.clone());
        }
        return;
    }
    let button = match plan.step {
        Some(MergeStep::Checkout) => {
            detail = format!("Only switch to {target}. Review again before merging.");
            Some(format!("Checkout {target}"))
        }
        Some(MergeStep::FastForward) => Some(format!("Fast-forward {target}")),
        Some(MergeStep::Merge) => {
            if matches!(plan.forecast, Forecast::Conflicts(_)) {
                detail = format!(
                    "Review conflicts in the editor before committing to {target}. {source} stays at {new}."
                );
            }
            Some("Start merge".to_owned())
        }
        None => {
            if !plan.blockers.is_empty() {
                notice = Some((plan.blockers.join(" · "), AMBER));
                detail = "Resolve the blocker, then choose Recheck.".into();
                Some("View local changes".into())
            } else {
                None
            }
        }
    };
    if footer(
        ui,
        heading,
        &detail,
        notice.as_ref().map(|(s, c)| (s.as_str(), *c)),
        button.as_deref(),
        action,
    ) {
        *action = match plan.step {
            Some(step) => Action::Request(Request::Merge(pair.clone(), step)),
            None => Action::LocalChanges,
        };
    }
}

pub(super) fn graph(ui: &mut Ui, pair: &Pair, data: &Review) {
    let base = match data.bases.as_slice() {
        [id] => Some(id.as_str()),
        _ => None,
    };
    let projection = match data.plan.as_ref().map(|plan| &plan.kind) {
        Some(MergeKind::TwoParents) => Projection::Merge,
        Some(MergeKind::FastForward) => Projection::Forward,
        _ => Projection::Current,
    };
    let earlier = (data.incoming.count == 2)
        .then(|| data.incoming.commits.get(1))
        .flatten()
        .map(|(id, _)| id.as_str());
    history(ui, pair, base, earlier, projection);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Projection {
    Current,
    Merge,
    Replay { count: usize, complete: bool },
    Forward,
    CherryPick,
    Revert,
    Squash,
}

fn link(p: &Painter, a: Pos2, b: Pos2, color: Color32, dashed: bool) {
    let mid = (a.x + b.x) * 0.5;
    let path = CubicBezierShape::from_points_stroke(
        [a, pos2(mid, a.y), pos2(mid, b.y), b],
        false,
        Color32::TRANSPARENT,
        (2.5, color),
    );
    if dashed {
        p.extend(Shape::dashed_line(
            &path.flatten(Some(0.25)),
            (2.4, color),
            6.0,
            6.0,
        ));
    } else {
        p.add(path);
    }
}

pub(super) fn history(
    ui: &mut Ui,
    pair: &Pair,
    base: Option<&str>,
    earlier: Option<&str>,
    projection: Projection,
) {
    let area = ui.available_rect_before_wrap();
    let compact = area.width() < 465.0 || area.height() < 208.0;
    let w = area.width();
    let h = area.height();
    let p = ui.painter();
    let label_size = if compact { 12.5 } else { 15.0 };
    let id_size = if compact { 11.5 } else { 14.0 };
    let source = name(&pair.source);
    let target = name(&pair.target);
    let source_id = pair.source.id();
    let target_id = pair.target.id();
    let node = |at: Pos2, ink: Color32, id: &str| {
        p.circle(at, if compact { 5.7 } else { 7.3 }, ink, (1.6, CANVAS));
        p.text(
            at + vec2(0., if compact { 17.0 } else { 25.0 }),
            Align2::CENTER_CENTER,
            &id[..8],
            FontId::monospace(id_size),
            MUTED,
        );
        let zone = Rect::from_center_size(at, vec2(58.0, 26.0));
        let hit = ui
            .interact(zone, ui.id().with(("node", id)), Sense::click())
            .on_hover_text(format!("{id}\nCopy commit ID"));
        if hit.has_focus() || hit.hovered() {
            p.circle_stroke(at, 10.0, (1.5, ink));
        }
        if hit.clicked() {
            ui.ctx().copy_text(id.to_owned());
        }
    };
    let caption = |at: Pos2, value: &str, ink, width: f32| {
        let font = FontId::proportional(label_size);
        let width = p
            .layout_no_wrap(value.to_owned(), font.clone(), ink)
            .size()
            .x
            .min(width.max(0.0));
        let x =
            (at.x - width * 0.5).clamp(area.left(), (area.right() - width - 2.0).max(area.left()));
        text(
            p,
            x,
            at.y - if compact { 20.0 } else { 32.0 },
            width + 2.0,
            value,
            font,
            ink,
        );
    };
    let y = area.center().y;
    let x = area.left();
    let pad = if compact { 34.0 } else { 55.0 };
    let ax = x + pad;
    let bx = area.right() - pad;
    if source_id == target_id && projection != Projection::Revert {
        let c = area.center();
        caption(c, &format!("{source}   ·   {target}"), TEXT, w - 10.0);
        node(c, TEAL, source_id);
        return;
    }
    if base == Some(source_id) || base == Some(target_id) {
        let first_source = base == Some(source_id);
        let (a, b) = (pos2(ax, y), pos2(bx, y));
        link(p, a, b, MUTED, false);
        for (src, title, id, color) in [
            (true, &source, source_id, BLUE),
            (false, &target, target_id, GREEN),
        ] {
            let at = if first_source == src { a } else { b };
            caption(at, title, color, w * 0.43);
            node(at, color, id);
        }
        if projection == Projection::Forward {
            let arrow = a + vec2(0., if compact { 32.0 } else { 45.0 });
            link(p, arrow, pos2(b.x - 6., arrow.y), TEAL, true);
            p.arrow(pos2(b.x - 10., arrow.y), vec2(10., 0.), (2.0, TEAL));
        }
        return;
    }
    let spread = (h * 0.19).clamp(25.0, 54.0);
    let project = projection != Projection::Current;
    let center = if project { x + w * 0.48 } else { bx };
    let a = pos2(ax, y - spread);
    let b = pos2(center, a.y);
    let c = pos2(center, y + spread);
    let end = pos2(bx, a.y);
    if let Some(base) = base {
        link(p, a, b, GREEN, false);
        let ancestor = if w >= 410.0 { earlier } else { None };
        let turn = if ancestor.is_some() {
            pos2((ax + center) * 0.5, c.y)
        } else {
            c
        };
        link(p, a, turn, BLUE, false);
        if let Some(id) = ancestor {
            link(p, turn, c, BLUE, false);
            node(turn, BLUE, id);
        }
        node(a, INK, base);
        caption(a, "Base", MUTED, w * 0.21);
    }
    match projection {
        Projection::Merge | Projection::Squash | Projection::CherryPick | Projection::Revert => {
            link(p, b, end, GREEN, true);
            if projection == Projection::Merge {
                link(p, c, end, BLUE, true);
            }
            p.circle(end, 9.0, CANVAS, (2.0, GREEN));
            p.hline(end.x - 4.0..=end.x + 4.0, end.y, (1.8, GREEN));
            p.vline(end.x, end.y - 4.0..=end.y + 4.0, (1.8, GREEN));
            caption(
                end,
                match projection {
                    Projection::Merge => "Merge commit",
                    Projection::Squash => "Squash commit",
                    Projection::Revert => "Revert commit",
                    _ => "Cherry-pick",
                },
                GREEN,
                w * 0.34,
            );
        }
        Projection::Replay { count: n, complete } if n > 0 => {
            link(p, b, end, BLUE, true);
            let visible = n.min(if compact { 2 } else { 3 });
            for i in 1..=visible {
                let point = b.lerp(end, i as f32 / visible as f32);
                p.circle(point, 6.5, CANVAS, (2.1, BLUE));
                let number = if i == visible && !complete {
                    "…".into()
                } else if i == visible {
                    n.to_string()
                } else if n > visible && i == 2 {
                    "…".into()
                } else {
                    i.to_string()
                };
                p.text(
                    point + vec2(0., if compact { 18.0 } else { 25.0 }),
                    Align2::CENTER_CENTER,
                    number,
                    FontId::monospace(id_size),
                    MUTED,
                );
            }
            caption(end, &format!("New {source}"), BLUE, w * 0.37);
        }
        _ => {}
    }
    node(b, GREEN, target_id);
    caption(b, &target, GREEN, w * 0.34);
    node(c, BLUE, source_id);
    caption(c, &source, BLUE, w * 0.50);
}
