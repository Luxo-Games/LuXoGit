//! Both views use the same source and target colors as the drag gesture.
use super::{Pair, Scope, name};
use crate::theme::*;
use eframe::egui::{epaint::CubicBezierShape, *};
use luxogit_core::{Forecast, MergeKind, MergePlan, MergeStep, Review, Revision};

pub(super) fn show(ui: &mut Ui, pair: &Pair, data: &Review, scope: Scope) -> Option<MergeStep> {
    let width = ui.available_width();
    let height = if ui.available_height() < 380.0 {
        98.0
    } else {
        114.0
    };
    let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let p = ui.painter();
    p.rect(area, 9, PANEL, (1.0, LINE), StrokeKind::Inside);
    let mut graph = area.shrink2(vec2(12.0, 6.0));
    graph.set_width((width * 0.19).clamp(142.0, 232.0));
    diagram(p, graph, pair, data);

    let split = area.left() + width * 0.56;
    p.vline(split, area.top() + 14.0..=area.bottom() - 14.0, (1.0, LINE));
    for (i, label, rev, count, color) in [
        (0, "Source", &pair.source, data.incoming.count, BLUE),
        (1, "Target", &pair.target, data.current.count, TEAL),
    ] {
        let y = area.center().y + (i as f32 - 0.5) * (height * 0.44);
        let x = graph.right() + 12.0;
        let tag = Rect::from_min_size(pos2(x, y - 11.0), vec2(56.0, 22.0));
        p.rect_filled(tag, 5, color.gamma_multiply(0.12));
        p.text(
            tag.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(13.0),
            color,
        );
        let left = tag.right() + 12.0;
        let name = name(rev);
        let room = split - left - 12.0;
        let qualifier = if i == 0 { "incoming" } else { "unique" };
        let mut info = format!("{}   ·   {count} {qualifier}", &rev.id()[..8]);
        if room >= 226.0 {
            info.push_str(if count == 1 { " commit" } else { " commits" });
        }
        text(
            p,
            left,
            y - 10.0,
            room,
            &name,
            FontId::proportional(16.0),
            Color32::WHITE,
        );
        text(
            p,
            left,
            y + 10.0,
            room,
            &info,
            FontId::proportional(13.0),
            MUTED,
        );
        let full = match rev {
            Revision::Named(r) => format!("{}\n{}", r.name, r.tip),
            Revision::Commit(id) => id.clone(),
        };
        let row = Rect::from_min_max(pos2(x, y - 20.0), pos2(split, y + 20.0));
        ui.interact(row, ui.id().with(label), Sense::hover())
            .on_hover_text(format!("{full}\n{info}"));
    }

    let right = Rect::from_min_max(pos2(split + 18.0, area.top()), area.max - vec2(14.0, 0.0));
    let mut details = ui.new_child(UiBuilder::new().max_rect(right));
    if let Some(plan) = &data.plan
        && matches!(plan.kind, MergeKind::FastForward | MergeKind::TwoParents)
    {
        return forward(&mut details, pair, plan, height);
    }
    let warning = data.plan.as_ref().is_some_and(|p| !p.blockers.is_empty());
    let content_height = if warning { 89.0 } else { 72.0 };
    details.add_space((height - content_height) * 0.5);
    details.spacing_mut().item_spacing.y = if warning { 2.0 } else { 4.0 };
    outcome(&mut details, pair, data, scope);
    None
}

fn forward(ui: &mut Ui, pair: &Pair, plan: &MergePlan, height: f32) -> Option<MergeStep> {
    let old = &pair.target.id()[..8];
    let new = &pair.source.id()[..8];
    let target = name(&pair.target);
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.add_space((height - 86.0) * 0.5);
    let diverged = plan.kind == MergeKind::TwoParents;
    if diverged {
        let (Revision::Named(a), Revision::Named(b)) = (&pair.source, &pair.target) else {
            return None;
        };
        line(ui, &luxogit_core::merge_message(a, b), 17.0, Color32::WHITE);
        let (forecast, color) = match &plan.forecast {
            Forecast::Clean => ("No conflicts predicted · commits immediately".into(), GREEN),
            Forecast::Conflicts(paths) => (
                format!(
                    "{} predicted conflict{}",
                    paths.len(),
                    if paths.len() == 1 { "" } else { "s" }
                ),
                AMBER,
            ),
            Forecast::Unavailable(reason) => {
                (format!("Conflict check unavailable. {reason}"), AMBER)
            }
            Forecast::NotNeeded => ("No forecast".into(), AMBER),
        };
        ui.horizontal(|ui| {
            line(ui, "Two-parent merge", 14.0, TEXT);
            line(ui, &forecast, 14.0, color);
        });
    } else {
        line(ui, "Fast-forward", 17.0, Color32::WHITE);
        line(
            ui,
            &format!("{old} → {new}   ·   No new commit"),
            14.0,
            TEXT,
        );
    }
    let Some(step) = plan.step else {
        line(ui, &plan.blockers.join("  ·  "), 14.0, AMBER);
        line(ui, "Resolve the blocker, then choose Recheck.", 13.0, MUTED);
        return None;
    };
    let (label, detail) = match step {
        MergeStep::Checkout => (
            format!("Checkout {target}"),
            "Review again before merging".into(),
        ),
        MergeStep::Merge => (
            "Start merge".to_owned(),
            format!("{} stays at {new}", name(&pair.source)),
        ),
        MergeStep::FastForward => (
            format!("Fast-forward {target}"),
            format!("{} stays at {new}", name(&pair.source)),
        ),
    };
    let available = ui.available_width();
    ui.horizontal(|ui| {
        let response = ui
            .add(
                Button::new(RichText::new(&label).strong().color(CANVAS))
                    .fill(TEAL)
                    .corner_radius(5)
                    .min_size(vec2(0.0, 32.0))
                    .truncate(),
            )
            .on_hover_text(if diverged {
                format!("{label}\n{detail}\nCreates a two-parent commit immediately if clean.")
            } else {
                format!("{label}\n{target}   {old} → {new}\n{detail}")
            });
        if ui.available_width() > 84.0 && available > 335.0 {
            line(ui, &detail, 13.0, MUTED);
        }
        response.clicked().then_some(step)
    })
    .inner
}

fn line(ui: &mut Ui, value: &str, size: f32, color: Color32) {
    ui.add(Label::new(RichText::new(value).color(color).size(size)).truncate())
        .on_hover_text(value);
}

fn outcome(ui: &mut Ui, pair: &Pair, data: &Review, scope: Scope) {
    let Some(plan) = &data.plan else {
        let (title, description) = match (data.bases.len(), data.incoming.count, data.current.count)
        {
            (0, _, _) => (
                "No verified shared history",
                "Per-branch file lists need a shared ancestor.",
            ),
            (2.., _, _) => (
                "Multiple merge bases",
                "The tips share more than one best ancestor.",
            ),
            (_, 0, 0) => ("Same commit", "Both references point to the same snapshot."),
            (_, 0, _) => (
                "Target is ahead",
                "All source commits are already on the target.",
            ),
            (_, _, 0) => ("Source is ahead", "The source contains all target commits."),
            _ => (
                "Branches have diverged",
                "Each side has commits the other does not.",
            ),
        };
        line(ui, title, 17.0, Color32::WHITE);
        line(ui, description, 14.0, TEXT);
        let explanation = match scope {
            Scope::Incoming => "Changes from the common base to the source.",
            Scope::Current => "Changes from the common base to the target.",
            Scope::Commits => "Select a commit to open it in history.",
            _ => "Tip diff shows changes from target to source.",
        };
        line(ui, explanation, 14.0, MUTED);
        return;
    };
    let (title, detail) = match plan.kind {
        MergeKind::UpToDate => ("Already up to date", "Neither branch would move.".into()),
        MergeKind::FastForward => unreachable!("rendered by forward"),
        MergeKind::TwoParents => {
            let mut detail = format!("Would add a commit to {}.", name(&pair.target));
            if ui.available_width() > 385.0 {
                detail.push_str(&format!(
                    " {} stays at {}.",
                    name(&pair.source),
                    &pair.source.id()[..8]
                ));
            }
            ("Two-parent merge", detail)
        }
        MergeKind::NoSharedBase => (
            "No verified shared history",
            "A merge cannot be previewed for these tips.".into(),
        ),
    };
    line(ui, title, 17.0, Color32::WHITE);
    line(ui, &detail, 14.0, TEXT);
    let (color, forecast) = match &plan.forecast {
        Forecast::Clean => (GREEN, "No conflicts predicted".into()),
        Forecast::Conflicts(paths) => (
            AMBER,
            format!(
                "{} predicted conflict{}",
                paths.len(),
                if paths.len() == 1 { "" } else { "s" }
            ),
        ),
        Forecast::Unavailable(reason) => (AMBER, format!("Conflict check unavailable. {reason}")),
        Forecast::NotNeeded => (MUTED, "Read-only preview".into()),
    };
    Frame::new()
        .inner_margin(Margin::symmetric(8, 2))
        .corner_radius(5)
        .fill(color.gamma_multiply(0.1))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                let p = ui.painter();
                if color == GREEN {
                    checkmark(p, r.center());
                } else {
                    p.circle_stroke(r.center(), 6.0, (1.3, color));
                    p.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        if color == AMBER { "!" } else { "i" },
                        FontId::monospace(11.0),
                        color,
                    );
                }
                line(ui, &forecast, 13.5, color);
            });
        });
    if !plan.blockers.is_empty() {
        line(ui, &plan.blockers.join("  ·  "), 13.5, AMBER);
    }
}

/// Solid edges show ancestry. Dashed edges show the proposed change.
fn diagram(p: &Painter, area: Rect, pair: &Pair, data: &Review) {
    let dot = |at, color: Color32| {
        p.circle_filled(at, 10.0, color.gamma_multiply(0.11));
        p.circle(at, 5.0, color, (1.5, PANEL));
    };
    let label = |pos, value: &str, color| {
        p.text(
            pos,
            Align2::CENTER_CENTER,
            value,
            FontId::proportional(12.5),
            color,
        );
    };
    let base = area.left_center() + vec2(30.0, 0.0);
    let end = area.right_center()
        - vec2(
            if data
                .plan
                .as_ref()
                .is_some_and(|p| p.kind == MergeKind::FastForward)
            {
                30.0
            } else {
                19.0
            },
            0.0,
        );
    let merge = data
        .plan
        .as_ref()
        .is_some_and(|p| p.kind == MergeKind::TwoParents);
    let tips_x = if merge { (base.x + end.x) * 0.5 } else { end.x };
    let offset = area.height() * 0.25;
    let source = pos2(tips_x, base.y - offset);
    let target = pos2(tips_x, base.y + offset);
    let curve = |a: Pos2, b: Pos2, color, dashed| {
        let mid = (a.x + b.x) * 0.5;
        let path = CubicBezierShape::from_points_stroke(
            [a, pos2(mid, a.y), pos2(mid, b.y), b],
            false,
            Color32::TRANSPARENT,
            (2.0, color),
        );
        if dashed {
            p.extend(Shape::dashed_line(
                &path.flatten(Some(0.2)),
                (1.8, color),
                4.0,
                3.5,
            ));
        } else {
            p.add(path);
        }
    };
    if let [id] = data.bases.as_slice() {
        let same = pair.source.id() == pair.target.id();
        if same {
            dot(area.center(), TEAL);
            label(area.center() - vec2(0.0, 19.0), "Same tip", TEXT);
            label(area.center() + vec2(0.0, 19.0), &id[..8], MUTED);
            return;
        }
        let forward = data.current.count == 0;
        let behind = data.incoming.count == 0;
        if forward || behind {
            let (a, b) = if forward { (TEAL, BLUE) } else { (BLUE, TEAL) };
            if forward && data.plan.is_some() {
                let tip = end - vec2(12.0, 0.0);
                p.extend(Shape::dashed_line(
                    &[base + vec2(11.0, 0.0), tip],
                    (1.8, TEAL),
                    4.0,
                    3.5,
                ));
                p.add(Shape::line(
                    vec![tip - vec2(5.0, 4.0), tip, tip - vec2(5.0, -4.0)],
                    (1.8, TEAL),
                ));
                label(end + vec2(0.0, 19.0), &pair.source.id()[..8], MUTED);
            } else {
                p.line_segment([base, end], (2.0, MUTED));
            }
            dot(base, a);
            dot(end, b);
            label(
                base - vec2(0.0, 19.0),
                if forward { "Target" } else { "Source" },
                a,
            );
            label(
                end - vec2(0.0, 19.0),
                if forward { "Source" } else { "Target" },
                b,
            );
        } else {
            curve(base, source, BLUE, false);
            curve(base, target, TEAL, false);
            dot(base, MUTED);
            label(base - vec2(0.0, 19.0), "Base", MUTED);
        }
        label(base + vec2(0.0, 19.0), &id[..8], MUTED);
        if forward || behind {
            return;
        }
    }
    if data.bases.len() > 1 {
        label(base, "Multiple", MUTED);
        label(base + vec2(0.0, 16.0), "bases", MUTED);
    } else if data.bases.is_empty() {
        label(base, "No base", MUTED);
    }
    if merge {
        let color = match data.plan.as_ref().map(|plan| &plan.forecast) {
            Some(Forecast::Conflicts(_) | Forecast::Unavailable(_)) => AMBER,
            _ => GREEN,
        };
        curve(source, end, color, true);
        curve(target, end, color, true);
        p.circle(end, 6.0, PANEL, (2.0, color));
        p.circle_filled(end, 2.0, color);
        label(end - vec2(0.0, 19.0), "Merge", color);
    }
    dot(source, BLUE);
    dot(target, TEAL);
}
