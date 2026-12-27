//! Review one patch against its original parent or the shared squash base.
//! Selecting a mainline invalidates both the comparison and forecast.
use super::{
    Action, Content, FileView, Job, Pair, Preferences, Read, Repository, Request, Scope, footer,
    name, overview,
};
use crate::theme::*;
use eframe::egui::*;
use luxogit_core::{Forecast, Transplant, TransplantPlan};
use std::sync::Arc;

pub(super) fn load(
    ctx: &Context,
    repo: &Arc<Repository>,
    pair: &Pair,
    op: Transplant,
) -> Read<Content> {
    let pair = pair.clone();
    let repo = repo.clone();
    Read::Loading(Job::spawn(ctx, move || {
        let plan = repo.transplant_preview(&pair.source, &pair.target, op)?;
        Ok(Content::Transplant(op, Box::new(plan)))
    }))
}

pub(super) fn show(
    ui: &mut Ui,
    bar: &mut Ui,
    pair: &Pair,
    op: Transplant,
    plan: &TransplantPlan,
    action: &mut Action,
) -> Option<Transplant> {
    let squash = op == Transplant::Squash;
    let revert = matches!(op, Transplant::Revert(_));
    let mut next = None;
    ui.horizontal_centered(|ui| {
        if let Transplant::CherryPick(parent) | Transplant::Revert(parent) = op
            && plan.parents.len() > 1
        {
            ui.label(if revert {
                "Keep changes from"
            } else {
                "Compare against"
            });
            let label = parent.map_or_else(
                || "Choose parent…".into(),
                |index| format!("Parent {index}   {}", &plan.parents[index - 1][..8]),
            );
            ComboBox::from_id_salt("mainline")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (i, id) in plan.parents.iter().enumerate() {
                        if ui
                            .selectable_label(
                                parent == Some(i + 1),
                                format!("Parent {}   {}", i + 1, &id[..8]),
                            )
                            .on_hover_text(id)
                            .clicked()
                        {
                            next = Some(if revert {
                                Transplant::Revert(Some(i + 1))
                            } else {
                                Transplant::CherryPick(Some(i + 1))
                            });
                        }
                    }
                });
            ui.add(
                Label::new(if revert {
                    "Reverse the merge relative to this parent."
                } else {
                    "Replay changes relative to this parent."
                })
                .truncate(),
            );
        } else {
            ui.colored_label(BLUE, format!("Source   {}", &pair.source.id()[..8]))
                .on_hover_text(pair.source.id());
            ui.colored_label(MUTED, "→");
            ui.add(
                Label::new(
                    RichText::new(format!(
                        "Target   {}   {}",
                        name(&pair.target),
                        &pair.target.id()[..8]
                    ))
                    .color(GREEN),
                )
                .truncate(),
            )
            .on_hover_text(pair.target.id());
        }
    });
    let target = name(&pair.target);
    let (label, title, detail) = if plan.checkout {
        (
            format!("Checkout {target}"),
            "Checkout only switches branches.",
            "Review the patch again after switching.",
        )
    } else if revert {
        (
            "Revert commit".into(),
            "Record the inverse patch in a new commit.",
            "A conflict pauses the revert. Resolve or abort in Changes.",
        )
    } else if squash {
        (
            "Start squash merge".into(),
            "Stage the combined changes.",
            "Review and create a one-parent commit in Changes.",
        )
    } else {
        (
            "Cherry-pick".into(),
            "Apply this patch to the target.",
            "Git commits immediately if clean. Resolve conflicts in Changes.",
        )
    };
    let notice = if plan.blockers.is_empty() {
        overview::forecast(&plan.forecast)
    } else {
        Some((plan.blockers.join(" · "), AMBER))
    };
    let label = plan.blockers.is_empty().then_some(label.as_str());
    if footer(
        bar,
        title,
        detail,
        notice.as_ref().map(|(s, c)| (s.as_str(), *c)),
        label,
        action,
    ) {
        *action = Action::Request(Request::Transplant(pair.clone(), op, plan.checkout));
    }
    next
}

pub(super) fn comparison(
    ui: &mut Ui,
    repo: &Arc<Repository>,
    prefs: &mut Preferences,
    files: &mut Option<(Scope, FileView)>,
    plan: &TransplantPlan,
    pair: &Pair,
    op: Transplant,
) {
    let Some(diff) = &plan.diff else {
        if op == Transplant::Squash {
            ui.heading("Squash merge unavailable");
            ui.label(plan.blockers.join("\n"));
        } else {
            ui.heading("Choose a mainline parent");
            ui.label("Select a parent to review the patch before applying it.");
        }
        return;
    };
    let view = super::view(files, ui, repo, Scope::Incoming, || {
        let conflicts = if let Forecast::Conflicts(paths) = &plan.forecast {
            paths.as_slice()
        } else {
            &[]
        };
        (diff.clone(), conflicts)
    });
    let projection = if op == Transplant::Squash {
        overview::Projection::Squash
    } else if matches!(op, Transplant::Revert(_)) {
        overview::Projection::Revert
    } else {
        overview::Projection::CherryPick
    };
    view.preview(ui, prefs, "Proposed history", |ui| {
        overview::history(ui, pair, None, None, projection)
    });
}
