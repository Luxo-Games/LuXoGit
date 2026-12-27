//! A rebase moves the source. Never give a replacement commit a speculative ID.
use super::{
    Action, Pair, footer, name,
    overview::{self, Projection},
    plural,
};
use crate::{operation::Request, theme::*, workspace::pane};
use eframe::egui::*;
use luxogit_core::{RebaseAction, RebaseKind, RebasePlan, ReplayStep, StepStatus};
use std::path::PathBuf;

pub(super) fn subtitle(pair: &Pair, plan: &RebasePlan) -> String {
    let target = name(&pair.target);
    let unchanged = format!("{target} stays at {}", &pair.target.id()[..8]);
    match plan.kind {
        RebaseKind::Replay => format!(
            "{} commit{} to review   ·   {unchanged}",
            plan.total,
            plural(plan.total)
        ),
        RebaseKind::FastForward => format!("Fast-forward {}   ·   {unchanged}", name(&pair.source)),
        RebaseKind::CompareOnly(reason) => reason.to_owned(),
        RebaseKind::UpToDate => format!("Already up to date   ·   {unchanged}"),
    }
}

pub(super) fn conflicts(plan: &RebasePlan) -> &[PathBuf] {
    plan.steps
        .iter()
        .find_map(|s| {
            if let StepStatus::Conflicts(paths) = &s.status {
                Some(paths.as_slice())
            } else {
                None
            }
        })
        .unwrap_or_default()
}

pub(super) fn checkout_required(pair: &Pair, plan: &RebasePlan) -> bool {
    matches!(plan.kind, RebaseKind::Replay | RebaseKind::FastForward)
        && plan.unavailable.is_none()
        && plan.blockers.len() == 1
        && (plan.blockers[0] == format!("{} is not checked out", name(&pair.source))
            || plan.blockers[0] == "Detached HEAD")
}
fn no_replays(plan: &RebasePlan) -> bool {
    plan.kind == RebaseKind::Replay
        && plan.steps.len() == plan.total
        && plan
            .steps
            .iter()
            .all(|s| s.status == StepStatus::AlreadyApplied)
}
pub(super) fn actions(
    ui: &mut Ui,
    pair: &Pair,
    plan: &RebasePlan,
    action: &mut Action,
    callout: bool,
) {
    let source = name(&pair.source);
    let checkout = checkout_required(pair, plan);
    let can_start = matches!(plan.kind, RebaseKind::Replay | RebaseKind::FastForward)
        && plan.unavailable.is_none()
        && (plan.blockers.is_empty() || checkout);
    let (title, details, label) = match plan.kind {
        RebaseKind::CompareOnly(reason) => ("Compare only", reason.to_owned(), None),
        RebaseKind::UpToDate => (
            "Already up to date",
            "Neither branch would move.".into(),
            None,
        ),
        _ if can_start && checkout => (
            "Checkout only switches branches.",
            if plan.kind == RebaseKind::Replay && !no_replays(plan) {
                "Starting the rebase later will give replayed commits new IDs."
            } else {
                "Review the rebase again after switching."
            }
            .into(),
            Some(format!("Checkout {source}")),
        ),
        RebaseKind::FastForward => (
            "Fast-forward",
            format!(
                "Move {source} to {} without replaying commits.",
                &pair.target.id()[..8]
            ),
            Some(format!("Fast-forward {source}")),
        ),
        RebaseKind::Replay if no_replays(plan) => (
            "No patches to replay",
            format!("Move {source} to the target, which already has all these changes."),
            Some("Start rebase".into()),
        ),
        RebaseKind::Replay => (
            "Replayed commits get new IDs.",
            format!(
                "Rewrite {source} locally. {} stays fixed.",
                name(&pair.target)
            ),
            Some("Start rebase".into()),
        ),
    };
    let mut warnings = if callout {
        Vec::new()
    } else {
        plan.blockers.clone()
    };
    if let Some(reason) = &plan.unavailable {
        warnings.push(format!("Conflict check unavailable. {reason}"));
    }
    if plan.published > 0 {
        warnings.push(format!(
            "{} commit{} on remote-tracking refs. Coordinate before rewriting.",
            plan.published,
            plural(plan.published)
        ));
    }
    let warning = warnings.join(" · ");
    let notice = (!warning.is_empty()).then_some((warning.as_str(), AMBER));
    let label = label.filter(|_| can_start);
    if footer(ui, title, &details, notice, label.as_deref(), action) {
        let step = if checkout {
            RebaseAction::Checkout
        } else {
            RebaseAction::Start
        };
        *action = Action::Request(Request::Rebase(pair.clone(), step));
    }
}

pub(super) fn graph(ui: &mut Ui, pair: &Pair, plan: &RebasePlan) {
    let replay = plan.kind == RebaseKind::Replay;
    let (legend, chart) = ui
        .available_rect_before_wrap()
        .split_top_bottom_at_y(ui.next_widget_position().y + 25.0);
    let mut key = pane(ui, legend, "history legend");
    key.horizontal_centered(|ui| {
        for (label, dashed) in [("Current history", false), ("Proposed replay", true)] {
            if dashed && !replay {
                break;
            }
            let (r, _) = ui.allocate_exact_size(vec2(19.0, 12.0), Sense::hover());
            if dashed {
                ui.painter().extend(Shape::dashed_line(
                    &[r.left_center(), r.right_center()],
                    (2.0, BLUE),
                    4.0,
                    3.0,
                ));
            } else {
                ui.painter().hline(r.x_range(), r.center().y, (2.0, MUTED));
            }
            ui.label(RichText::new(label).size(12.5).color(MUTED));
        }
    });
    let count = plan.total.saturating_sub(
        plan.steps
            .iter()
            .filter(|s| s.status == StepStatus::AlreadyApplied)
            .count(),
    );
    let projection = match plan.kind {
        RebaseKind::Replay => Projection::Replay {
            count,
            complete: plan.steps.len() == plan.total
                && !plan.steps.iter().any(|s| s.status == StepStatus::Unchecked),
        },
        RebaseKind::FastForward => Projection::Forward,
        _ => Projection::Current,
    };
    let earlier = plan
        .steps
        .first()
        .filter(|_| plan.total == 2)
        .map(|s| s.id.as_str());
    overview::history(
        &mut pane(ui, chart, "proposed replay"),
        pair,
        plan.base.as_deref(),
        earlier,
        projection,
    );
}

pub(super) fn show(
    ui: &mut Ui,
    pair: &Pair,
    plan: &RebasePlan,
    action: &mut Action,
    callout: bool,
) -> bool {
    let area = ui.available_rect_before_wrap();
    let (left, right) = area.split_left_right_at_x(
        area.left() + (area.width() * 0.55).min((area.width() - 350.0).max(area.width() * 0.45)),
    );
    ui.painter()
        .vline(left.right(), left.y_range(), (1.0, LINE));
    let mut history = pane(ui, left.shrink2(vec2(6.0, 0.0)), "rebase history");
    history.label(
        RichText::new("Proposed history")
            .font(bold(17.5))
            .color(INK),
    );
    graph(&mut history, pair, plan);
    let mut right = right.shrink2(vec2(20.0, 0.0));
    if callout {
        let (upper, notice) = right.split_top_bottom_at_y(right.bottom() - 74.0);
        let mut info = pane(ui, notice.shrink2(vec2(12., 7.)), "checkout required");
        let p = ui.painter();
        p.rect_filled(notice, 5, AMBER.gamma_multiply(0.06));
        p.vline(notice.left(), notice.y_range(), (2.0, AMBER));
        info.label(
            RichText::new("Checkout required")
                .font(bold(15.0))
                .color(AMBER),
        );
        info.add(Label::new(&plan.blockers[0]).truncate())
            .on_hover_text(&plan.blockers[0]);
        right = upper.shrink2(vec2(0., 3.));
    }
    let mut list = pane(ui, right, "replay list");
    if plan.kind == RebaseKind::Replay {
        return replay_list(&mut list, pair, plan, action);
    }
    let (title, detail) = match plan.kind {
        RebaseKind::FastForward => (
            "No replay needed",
            "Move the source to the target without creating commits.",
        ),
        RebaseKind::CompareOnly(reason) => ("Compare only", reason),
        _ => (
            "No replay needed",
            "The source already contains the target.",
        ),
    };
    list.label(RichText::new(title).font(bold(17.5)).color(INK));
    list.label(detail);
    false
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
        ui.label(RichText::new("Replay in order").font(bold(17.5)).color(INK));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.colored_label(MUTED, "Original ID");
        });
    });
    ui.colored_label(ink, heading);
    ui.separator();
    let (stop, paths) = conflict.unwrap_or((count, &[]));
    let rows = count + paths.len() + usize::from(partial);
    let mut more = false;
    ui.spacing_mut().item_spacing.y = 2.0;
    let height = if ui.available_height() > 220.0 {
        46.0
    } else {
        36.0
    };
    ScrollArea::vertical()
        .id_salt(("replay", pair.source.id(), pair.target.id()))
        .min_scrolled_height(0.0)
        .show_rows(ui, height, rows, |ui, range| {
            for row in range {
                if row > stop && row <= stop + paths.len() {
                    let path = paths[row - stop - 1].to_string_lossy();
                    let (r, hit) =
                        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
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
                    if step_row(ui, step, index, index < plan.published, height).clicked() {
                        *action = Action::Inspect(step.id.clone());
                    }
                } else if ui.button("Show more commits").clicked() {
                    more = true;
                }
            }
        });
    more
}

fn step_row(
    ui: &mut Ui,
    step: &ReplayStep,
    index: usize,
    published: bool,
    height: f32,
) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let p = ui.painter();
    let (state, color) = match &step.status {
        StepStatus::Clean => ("Clean", GREEN),
        StepStatus::Conflicts(_) => ("Conflict", AMBER),
        StepStatus::AlreadyApplied => ("Already applied", MUTED),
        StepStatus::Unchecked => ("Unchecked", MUTED),
    };

    if response.hovered() || response.has_focus() {
        p.rect_filled(r, 5, TOOLBAR);
    } else if color == AMBER {
        p.rect_filled(r, 5, AMBER.gamma_multiply(0.06));
    }
    let y = r.center().y;
    p.text(
        r.left_center() + vec2(13.0, 0.0),
        Align2::CENTER_CENTER,
        index + 1,
        FontId::proportional(14.0),
        MUTED,
    );
    let hash = p.text(
        r.right_center() - vec2(4.0, 0.0),
        Align2::RIGHT_CENTER,
        &step.id[..8],
        FontId::monospace(14.0),
        MUTED,
    );
    let mut end = hash.left() - 12.0;
    if r.width() > 425.0 || color == AMBER {
        end = p
            .text(
                pos2(end, y),
                Align2::RIGHT_CENTER,
                state,
                FontId::proportional(13.0),
                color,
            )
            .left()
            - 12.0;
    } else {
        p.circle_filled(pos2(end, y), 3.0, color);
        end -= 10.0;
    }
    if published && r.width() > 500.0 {
        end = p
            .text(
                pos2(end, y),
                Align2::RIGHT_CENTER,
                "Published",
                FontId::proportional(13.0),
                AMBER,
            )
            .left()
            - 12.0;
    }
    text(
        p,
        r.left() + 32.,
        y,
        end - r.left() - 32.0,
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
            "{}\n{}\n{state}{}\nOpen original commit in history",
            step.id,
            step.subject,
            if published { " · Published" } else { "" }
        ))
}
