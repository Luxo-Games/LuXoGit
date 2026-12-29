//! Follow-up navigation belongs to the originating worktree. Only an explicit
//! return to a named branch goes through the serialized checkout path.
use crate::{
    Session,
    branches::{Mode, Pair},
    operation::Request,
    review::ReviewView,
    theme::*,
};
use eframe::egui::*;
use luxogit_core::{Checkout, Ref, Revision};

pub enum After {
    Compare { before: String, after: String },
    Return(Ref),
}

impl After {
    pub fn compare(before: &str, after: &str) -> Self {
        Self::Compare {
            before: before.into(),
            after: after.into(),
        }
    }
}

fn bar(ctx: &Context, id: &str, enabled: bool, body: impl FnOnce(&mut Ui)) {
    TopBottomPanel::top(Id::new(id))
        .frame(
            Frame::NONE
                .fill(PANEL)
                .inner_margin(Margin::symmetric(14, 6)),
        )
        .show(ctx, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(30.);
                    ui.spacing_mut().button_padding = vec2(9., 5.);
                    body(ui);
                });
            });
        });
}

pub fn notices(
    ctx: &Context,
    tab: &mut Session,
    enabled: bool,
    tools: &mut crate::tools::Workbench,
    accounts: &crate::accounts::Accounts,
) {
    if let Some(id) = tab.missing.clone() {
        let short = &id[..8];
        bar(ctx, "missing selection", enabled, |ui| {
            ui.label(RichText::new(format!("{short} is no longer in this history.")).color(AMBER))
                .on_hover_text(&id);
            if ui.button("Copy ID").clicked() {
                ctx.copy_text(id.clone());
            }
            if ui.button("Find commit").clicked() {
                tab.find.find_id(id.clone());
            }
            if let Some(head) = &tab.repo.head
                && ui.button("Go to HEAD").clicked()
            {
                tab.missing = None;
                tab.seek(ctx, head.clone(), true);
            }
            if ui.button("Dismiss").clicked() {
                tab.missing = None;
            }
        });
        return;
    }
    if tab.branches.review.is_some() || !enabled {
        return;
    }
    let returning = matches!(tab.branches.after, Some(After::Return(_)));
    if tab.branches.receipt.is_none() && !returning {
        return;
    }
    let mut dismiss = false;
    let mut inspect = None;
    bar(ctx, "operation result", enabled, |ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
        checkmark(ui.painter(), r.center());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            dismiss = ui.button("Dismiss").clicked();
            if let Some((access, branch)) = &tab.branches.published
                && crate::tools::access(tab, accounts, &access.name)
                    .as_ref()
                    .ok()
                    == Some(access)
                && ui
                    .button(RichText::new("Create or view request…").color(TEAL))
                    .clicked()
            {
                tools.published(ctx, tab, access, branch);
            }
            let mut title = tab.branches.receipt.clone().unwrap_or_default();
            match &tab.branches.after {
                Some(After::Return(previous)) => {
                    let branch = tab
                        .repo
                        .branch
                        .as_deref()
                        .unwrap_or("HEAD")
                        .trim_start_matches("refs/heads/");
                    title = format!("Checked out {branch}");
                    let label = format!("Return to {}", previous.short());
                    if ui
                        .add_sized(
                            vec2(ui.available_width().min(280.), 29.),
                            Button::new(RichText::new(&label).color(TEAL)).truncate(),
                        )
                        .on_hover_text(&label)
                        .clicked()
                    {
                        tab.branches.request =
                            Some(Request::Checkout(Checkout::Branch(previous.clone())));
                        dismiss = true;
                    }
                }
                Some(After::Compare { before, after }) => {
                    let direction = format!("{} → {}", &before[..8], &after[..8]);
                    if ui
                        .button(RichText::new("Compare changes").color(TEAL))
                        .on_hover_text(&direction)
                        .clicked()
                    {
                        let pair = Pair {
                            target: Revision::Commit(before.clone()),
                            source: Revision::Commit(after.clone()),
                        };
                        tab.branches.review =
                            Some(ReviewView::new(ctx, &tab.repo, pair, Mode::Compare));
                    }
                    if ui.button("Inspect commit").on_hover_text(after).clicked() {
                        inspect = Some(after.clone());
                    }
                    if !title.contains(&direction) {
                        ui.label(RichText::new(direction).monospace().size(12.).color(MUTED));
                    }
                }
                None => {}
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(&title).color(GREEN)).truncate())
                    .on_hover_text(&title);
            });
        });
    });
    if dismiss {
        tab.branches.published = None;
        tab.branches.receipt = None;
        tab.branches.after = None;
    }
    if let Some(id) = inspect {
        tab.follow(ctx, id);
    }
}
