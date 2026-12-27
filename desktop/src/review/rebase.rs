//! A rebase moves the source. Keep its original IDs visible and never
//! assign a speculative ID to a replacement commit.
use super::{Action, Pair, name};
use crate::{operation::Request, theme::*};
use eframe::egui::{epaint::CubicBezierShape, *};
use luxogit_core::{RebaseAction, RebaseKind, RebasePlan, ReplayStep, StepStatus};

pub(super) fn show(ui: &mut Ui, pair: &Pair, plan: &RebasePlan, action: &mut Action) -> bool {
    let replay = plan.kind == RebaseKind::Replay;
    let compact = ui.available_height() < 400.0;
    let (area, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), if compact { 118.0 } else { 142.0 }),
        Sense::hover(),
    );
    let p = ui.painter();
    p.rect(area, 9, PANEL, (1.0, LINE), StrokeKind::Inside);
    let mid = area.center();
    p.vline(mid.x, area.top() + 12.0..=area.bottom() - 12.0, (1.0, LINE));
    let mut left = area.shrink2(vec2(16.0, 10.0));
    left.max.x = mid.x - 20.0;
    let right = left.translate(vec2(area.width() * 0.5 + 4.0, 0.0));
    history(ui, left, pair, plan, false);
    let all_applied = replay
        && plan.steps.len() == plan.total
        && plan
            .steps
            .iter()
            .all(|s| s.status == StepStatus::AlreadyApplied);
    if replay && !all_applied {
        let p = ui.painter();
        p.circle(mid, 13.0, TOOLBAR, (1.0, LINE));
        p.arrow(mid - vec2(7.0, 0.0), vec2(14.0, 0.0), (1.6, BLUE));
        history(ui, right, pair, plan, true);
    } else {
        let (heading, detail) = match plan.kind {
            RebaseKind::FastForward => (
                "Fast-forward",
                format!(
                    "The source would move to {} without replaying commits.",
                    &pair.target.id()[..8]
                ),
            ),
            RebaseKind::UpToDate => (
                "Already up to date",
                "The source already contains the target. Neither branch would move.".into(),
            ),
            RebaseKind::CompareOnly(reason) => (
                "Compare only",
                format!("{reason}. Use Compare to inspect the two tips."),
            ),
            RebaseKind::Replay => (
                "No patches to replay",
                format!(
                    "The target already has every patch. The source would move to {}.",
                    &pair.target.id()[..8]
                ),
            ),
        };
        let mut detail_ui = ui.new_child(UiBuilder::new().max_rect(right));
        detail_ui.colored_label(MUTED, "Proposed outcome");
        detail_ui.label(RichText::new(heading).strong().size(17.0));
        detail_ui
            .add(Label::new(&detail).wrap())
            .on_hover_text(detail);
    }

    let mut warnings = plan.blockers.clone();
    if plan.published > 0 {
        warnings.push(format!(
            "{} {} on remote-tracking refs. Coordinate before rewriting.",
            plan.published,
            if plan.published == 1 {
                "commit"
            } else {
                "commits"
            }
        ));
    }
    if let Some(reason) = &plan.unavailable {
        warnings.push(format!("Conflict check unavailable. {reason}"));
    }
    let checkout = plan.blockers.len() == 1
        && (plan.blockers[0] == format!("{} is not checked out", name(&pair.source))
            || plan.blockers[0] == "Detached HEAD");
    if (replay || plan.kind == RebaseKind::FastForward)
        && plan.unavailable.is_none()
        && (plan.blockers.is_empty() || checkout)
    {
        let (step, label, detail) = if checkout {
            (
                RebaseAction::Checkout,
                format!("Checkout {}", name(&pair.source)),
                "Review again before starting the rebase.",
            )
        } else if replay {
            (
                RebaseAction::Start,
                "Start rebase".to_owned(),
                "Rewrite the source branch locally. The target stays fixed.",
            )
        } else {
            (
                RebaseAction::Start,
                format!("Fast-forward {}", name(&pair.source)),
                "Move the source to the target without creating commits.",
            )
        };
        ui.horizontal(|ui| {
            if primary(ui, &label).on_hover_text(detail).clicked() {
                *action = Action::Request(Request::Rebase(pair.clone(), step));
            }
            ui.add(Label::new(RichText::new(detail).color(MUTED)).truncate())
                .on_hover_text(detail);
        });
    }
    if !warnings.is_empty() {
        let value = warnings.join("   ·   ");
        let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 5, AMBER.gamma_multiply(0.08));
        let c = rect.left_center() + vec2(16.0, 0.0);
        p.circle_stroke(c, 7.0, (1.4, AMBER));
        p.text(
            c,
            Align2::CENTER_CENTER,
            "!",
            FontId::monospace(12.0),
            AMBER,
        );
        text(
            p,
            c.x + 16.0,
            c.y,
            rect.width() - 44.0,
            &value,
            FontId::proportional(13.5),
            AMBER,
        );
        hit.on_hover_text(warnings.join("\n"));
    }
    if !replay {
        return false;
    }
    replay_list(ui, pair, plan, action)
}

fn history(ui: &mut Ui, area: Rect, pair: &Pair, plan: &RebasePlan, after: bool) {
    let p = ui.painter();
    let y = area.top() + 10.0;
    let heading = if after {
        "Proposed replay"
    } else {
        "Current history"
    };
    p.text(
        pos2(area.left(), y),
        Align2::LEFT_CENTER,
        heading,
        FontId::proportional(15.0),
        TEXT,
    );
    if after {
        p.text(
            pos2(area.right(), y),
            Align2::RIGHT_CENTER,
            "After replay",
            FontId::proportional(13.0),
            MUTED,
        );
    } else if let Some(base) = &plan.base {
        p.text(
            pos2(area.right(), y),
            Align2::RIGHT_CENTER,
            format!("Base  {}", &base[..8]),
            FontId::proportional(13.0),
            MUTED,
        );
    }
    let top = area.top() + area.height() * 0.43;
    let bottom = area.bottom() - area.height() * 0.18;
    let end = area.left() + (area.width() * 0.43).min(274.0);
    let start = pos2(area.left() + 9.0, bottom);
    let a = pos2(end, top);
    let b = pos2(end, bottom);
    let dot = |at, color| {
        p.circle(at, 5.0, color, (1.5, PANEL));
    };
    if plan.kind == RebaseKind::Replay {
        let fork = if after { start.lerp(b, 0.38) } else { start };
        let turn = fork.lerp(b, 0.63);
        let rise = pos2(turn.x, top);
        let bend = (fork.x + turn.x) * 0.5;
        let curve = CubicBezierShape::from_points_stroke(
            [fork, pos2(bend, bottom), pos2(bend, top), rise],
            false,
            Color32::TRANSPARENT,
            (2.0, BLUE),
        );
        let target = if after { fork } else { b };
        p.line_segment([start, target], (2.0, TEAL));
        if after {
            let mut path = curve.flatten(Some(0.2));
            path.push(a);
            p.extend(Shape::dashed_line(&path, (2.0, BLUE), 5.0, 3.0));
        } else {
            p.add(curve);
            p.line_segment([rise, a], (2.0, BLUE));
        }
        dot(start, MUTED);
        dot(target, TEAL);
        // This sketch represents the lane. The list below gives the exact
        // number of candidates, including patches Git may omit.
        if plan.total > 1 {
            p.circle(rise, 3.8, if after { PANEL } else { BLUE }, (1.5, BLUE));
        }
        p.circle(a, 5.0, if after { PANEL } else { BLUE }, (1.8, BLUE));
    } else {
        let left = pos2(area.left() + 22.0, (top + bottom) * 0.5);
        let right = pos2(end - 12.0, left.y);
        if pair.source.id() == pair.target.id() {
            dot(left.lerp(right, 0.5), TEAL);
        } else if matches!(plan.kind, RebaseKind::CompareOnly(_)) {
            dot(a, BLUE);
            dot(b, TEAL);
        } else {
            let forward = plan.kind == RebaseKind::FastForward;
            p.line_segment([left, right], (2.0, MUTED));
            dot(left, if forward { BLUE } else { TEAL });
            dot(right, if forward { TEAL } else { BLUE });
        }
    }
    for (rev, at, color, role) in [
        (
            &pair.source,
            a,
            BLUE,
            if after { "Replayed tip" } else { "Source" },
        ),
        (
            &pair.target,
            b,
            TEAL,
            if after { "Unchanged" } else { "Target" },
        ),
    ] {
        let x = end + 17.0;
        let w = area.right() - x;
        let label = name(rev);
        let detail = if after && color == BLUE {
            "Would move · New IDs".to_owned()
        } else {
            format!("{role}   ·   {}", &rev.id()[..8])
        };
        text(
            p,
            x,
            at.y - 8.5,
            w,
            &label,
            FontId::proportional(15.5),
            color,
        );
        text(
            p,
            x,
            at.y + 9.0,
            w,
            &detail,
            FontId::proportional(12.5),
            MUTED,
        );
        let rect = Rect::from_min_size(pos2(x, at.y - 18.0), vec2(w, 36.0));
        ui.interact(rect, ui.id().with((heading, role)), Sense::hover())
            .on_hover_text(if after && color == BLUE {
                format!(
                    "{label} would move onto {}. Replacement IDs are unknown.",
                    name(&pair.target)
                )
            } else {
                format!("{label}\n{}", rev.id())
            });
    }
}

fn replay_list(ui: &mut Ui, pair: &Pair, plan: &RebasePlan, action: &mut Action) -> bool {
    let conflict = plan.steps.iter().enumerate().find_map(|(i, step)| {
        if let StepStatus::Conflicts(paths) = &step.status {
            Some((i, paths.as_slice()))
        } else {
            None
        }
    });
    let count = plan.steps.len();
    let partial = count < plan.total;
    let (heading, ink) = if let Some((i, _)) = conflict {
        (format!("Predicted conflict at step {}", i + 1), AMBER)
    } else if plan.unavailable.is_some() {
        ("Conflict check unavailable".into(), AMBER)
    } else if partial {
        (
            format!("Checked {count} of {} candidates", plan.total),
            MUTED,
        )
    } else if plan
        .steps
        .iter()
        .all(|s| s.status == StepStatus::AlreadyApplied)
    {
        ("All patches already applied".into(), MUTED)
    } else {
        ("No conflicts predicted".into(), GREEN)
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Replay order").size(17.0).strong());
        ui.colored_label(
            MUTED,
            format!(
                "{} {}   ·   Oldest first",
                plan.total,
                if plan.total == 1 { "commit" } else { "commits" }
            ),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.colored_label(ink, heading);
        });
    });
    ui.separator();
    let (stop, paths) = conflict.unwrap_or((count, &[]));
    let rows = count + paths.len() + usize::from(partial);
    let mut more = false;
    ui.spacing_mut().item_spacing.y = 2.0;
    ScrollArea::vertical()
        .id_salt(("replay", pair.source.id(), pair.target.id()))
        .min_scrolled_height(0.0)
        .show_rows(ui, 36.0, rows, |ui, range| {
            for row in range {
                if row > stop && row <= stop + paths.len() {
                    let path = paths[row - stop - 1].to_string_lossy();
                    let (r, hit) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
                    let p = ui.painter();
                    let c = r.left_center() + vec2(20.0, 0.0);
                    p.vline(c.x, r.top() - 3.0..=c.y, (1.5, LINE));
                    p.hline(c.x..=c.x + 12.0, c.y, (1.5, LINE));
                    text(
                        p,
                        c.x + 24.0,
                        c.y,
                        r.width() - 60.0,
                        &path,
                        FontId::monospace(13.5),
                        AMBER,
                    );
                    hit.on_hover_text(path.as_ref());
                    continue;
                }
                let index = if row > stop { row - paths.len() } else { row };
                if let Some(step) = plan.steps.get(index) {
                    if step_row(ui, step, index, index < plan.published).clicked() {
                        *action = Action::Inspect(step.id.clone());
                    }
                } else if ui.button("Show more commits").clicked() {
                    more = true;
                }
            }
        });
    more
}

fn step_row(ui: &mut Ui, step: &ReplayStep, index: usize, published: bool) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    let p = ui.painter();
    let (state, color) = match &step.status {
        StepStatus::Clean => ("Clean", GREEN),
        StepStatus::Conflicts(_) => ("Conflict", AMBER),
        StepStatus::AlreadyApplied => ("Already applied", MUTED),
        StepStatus::Unchecked => ("Unchecked", MUTED),
    };
    let (x, y) = (r.left(), r.center().y);
    if response.hovered() || response.has_focus() {
        p.rect_filled(r, 5, TOOLBAR);
    } else if color == AMBER {
        p.rect_filled(r, 5, AMBER.gamma_multiply(0.07));
    }
    let center = pos2(x + 20.0, y);
    p.circle_filled(center, 12.0, BLUE.gamma_multiply(0.13));
    p.text(
        center,
        Align2::CENTER_CENTER,
        index + 1,
        FontId::proportional(13.0),
        BLUE,
    );
    p.text(
        pos2(x + 44.0, y),
        Align2::LEFT_CENTER,
        &step.id[..8],
        FontId::monospace(13.5),
        MUTED,
    );
    let tag = Rect::from_center_size(r.right_center() - vec2(68.0, 0.0), vec2(116.0, 23.0));
    p.rect_filled(tag, 5, color.gamma_multiply(0.09));
    p.text(
        tag.center(),
        Align2::CENTER_CENTER,
        state,
        FontId::proportional(13.5),
        color,
    );
    let mut end = tag.left() - 12.0;
    if published {
        let marker = p.text(
            pos2(end, y),
            Align2::RIGHT_CENTER,
            "Published",
            FontId::proportional(13.5),
            AMBER,
        );
        end = marker.left() - 14.0;
    }
    text(
        p,
        x + 130.0,
        y,
        end - x - 130.0,
        &step.subject,
        FontId::proportional(15.0),
        TEXT,
    );
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            true,
            format!("Step {}  {}  {state}", index + 1, step.subject),
        )
    });
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{}\n{}\nOpen original commit in history",
            step.id, step.subject
        ))
}
