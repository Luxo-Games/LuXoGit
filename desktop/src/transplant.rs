//! Review one patch against its original parent or the shared squash base.
//! Selecting a mainline invalidates both the comparison and forecast.
use super::{
    Action, Content, FileView, Job, Pair, Preferences, Read, Repository, Request, Scope, View, name,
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

pub(super) fn overview(
    ui: &mut Ui,
    pair: &Pair,
    op: Transplant,
    plan: &TransplantPlan,
    action: &mut Action,
) -> Option<Transplant> {
    let mut next = None;
    let squash = op == Transplant::Squash;
    let (annotation, color) = match &plan.forecast {
        Forecast::Clean => ("No conflicts predicted".to_owned(), GREEN),
        Forecast::Conflicts(paths) => (
            format!(
                "{} predicted conflict{}",
                paths.len(),
                if paths.len() == 1 { "" } else { "s" }
            ),
            AMBER,
        ),
        Forecast::NotNeeded => ("Waiting for review".to_owned(), MUTED),
        Forecast::Unavailable(reason) => (format!("Conflict check unavailable. {reason}"), AMBER),
    };
    Frame::new()
        .fill(PANEL)
        .inner_margin(12)
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.colored_label(BLUE, format!("Source   {}", &pair.source.id()[..8]));
                ui.colored_label(
                    TEAL,
                    format!(
                        "Target   {}   {}",
                        name(&pair.target),
                        &pair.target.id()[..8]
                    ),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if plan.blockers.is_empty() {
                        let label = if plan.checkout {
                            format!("Checkout {}", name(&pair.target))
                        } else if squash {
                            "Start squash merge".into()
                        } else {
                            "Cherry-pick".into()
                        };
                        if primary(ui, &label).clicked() {
                            *action = Action::Request(Request::Transplant(
                                pair.clone(),
                                op,
                                plan.checkout,
                            ));
                        }
                    }
                    ui.add(Label::new(RichText::new(&annotation).color(color)).truncate())
                        .on_hover_text(&annotation);
                });
            });
            if let Transplant::CherryPick(parent) = op
                && plan.parents.len() > 1
            {
                ui.horizontal(|ui| {
                    ui.label("Compare against");
                    let label = parent.map_or_else(
                        || "Choose parent…".to_owned(),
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
                                    next = Some(Transplant::CherryPick(Some(i + 1)));
                                }
                            }
                        });
                    ui.add(
                        Label::new("Replay only the changes relative to this parent.").truncate(),
                    );
                });
            }
            let subject = plan.message.lines().next().unwrap_or("(No subject)");
            ui.add(Label::new(RichText::new(subject).strong()).truncate())
                .on_hover_text(&plan.message);
            if !plan.blockers.is_empty() {
                ui.colored_label(AMBER, plan.blockers.join(" · "));
            } else {
                ui.colored_label(MUTED,if plan.checkout {
                "Check out the target first, then review the patch again."
            } else if squash {
                "Stage the combined changes for review. Create a one-parent commit in Changes."
            } else {
                "Apply this patch and commit immediately if clean. Resolve conflicts in Changes."
            });
            }
        });
    next
}

pub(super) fn comparison(
    ui: &mut Ui,
    repo: &Arc<Repository>,
    prefs: &mut Preferences,
    files: &mut Option<(Scope, FileView)>,
    plan: &TransplantPlan,
) {
    let Some(diff) = &plan.diff else {
        return;
    };
    let (_, view) = files.get_or_insert_with(|| {
        let mut files = FileView::new(ui.ctx(), repo.clone(), diff.clone());
        if let Forecast::Conflicts(paths) = &plan.forecast {
            files.mark_conflicts(paths);
        }
        (Scope::Incoming, files)
    });
    view.show(ui, prefs, false, View::Files);
}
