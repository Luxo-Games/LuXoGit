//! Readable without the pointer, even when the title or footer is clipped.
use super::*;

pub(super) fn unavailable(mode: Mode) -> &'static str {
    if mode == Mode::Rebase {
        "Choose a local branch to replay onto another local branch or its upstream."
    } else {
        "Choose a named source and a local target."
    }
}

pub(super) fn button(ui: &mut Ui, pair: &Pair, mode: Mode, data: &Read<Content>) {
    let hit = ui.button("Details").on_hover_text("Review details   F1");
    if hit.enabled() && ui.input_mut(|i| toggle_shortcut(i, Modifiers::NONE, Key::F1)) {
        hit.request_focus();
        Popup::toggle_id(ui.ctx(), Popup::default_response_id(&hit));
    }
    Popup::from_toggle_button_response(&hit)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(388.)
        .show(|ui| {
            ui.set_width(374.);
            ui.label(RichText::new("Review details").font(bold(17.)));
            ScrollArea::vertical()
                .max_height((ui.ctx().content_rect().height() - 230.).clamp(140., 420.))
                .show(ui, |ui| {
                    let sides = match mode {
                        Mode::Compare => [("From", &pair.target), ("To", &pair.source)],
                        Mode::Rebase => [("Replay", &pair.source), ("Onto", &pair.target)],
                        _ => [("Source", &pair.source), ("Target", &pair.target)],
                    };
                    for (role, side) in sides {
                        row(
                            ui,
                            format!("{role}   {}   ·   {}", name(side), &side.id()[..8]),
                            INK,
                        );
                    }
                    ui.separator();
                    match data {
                        Read::Loading(_) => {
                            ui.label("Checking…");
                        }
                        Read::Ready(Err(error)) => warning(ui, error),
                        Read::Ready(Ok(Content::Standard(review))) => {
                            if let Some(plan) = &review.plan {
                                checks(ui, &plan.forecast, &plan.blockers);
                                if let Some(target) = &plan.target_worktree {
                                    row(
                                        ui,
                                        format!("Target worktree   {}", target.path().display()),
                                        INK,
                                    );
                                }
                                match plan.kind {
                                    luxogit_core::MergeKind::NoSharedBase => {
                                        warning(ui, "No verified shared history")
                                    }
                                    luxogit_core::MergeKind::UpToDate => {
                                        ui.label("Already up to date");
                                    }
                                    _ => {}
                                }
                            } else {
                                ui.label("Read only");
                            }
                        }
                        Read::Ready(Ok(Content::Transplant(_, plan))) => {
                            checks(ui, &plan.forecast, &plan.blockers);
                        }
                        Read::Ready(Ok(Content::Rebase(plan))) => {
                            let count = rebase::conflicts(plan).len();
                            if let luxogit_core::RebaseKind::CompareOnly(reason) = plan.kind {
                                warning(ui, reason);
                            } else if plan.total > 0 {
                                let checked = plan
                                    .steps
                                    .iter()
                                    .filter(|step| {
                                        step.status != luxogit_core::StepStatus::Unchecked
                                    })
                                    .count();
                                ui.label(format!(
                                    "{checked} of {} replay steps checked",
                                    plan.total
                                ));
                            }
                            if count > 0 {
                                warning(
                                    ui,
                                    format!(
                                        "{count} predicted conflict{} at the first stop",
                                        plural(count)
                                    ),
                                );
                            }
                            if let Some(reason) = &plan.unavailable {
                                warning(ui, reason);
                            }
                            for reason in &plan.blockers {
                                warning(ui, reason);
                            }
                        }
                    }
                    for (next, label) in [(Mode::Merge, "Merge"), (Mode::Rebase, "Rebase")] {
                        if !matches!(mode, Mode::CherryPick | Mode::Revert) && !pair.supports(next)
                        {
                            warning(ui, format!("{label} unavailable. {}", unavailable(next)));
                        }
                    }
                });
            if ui.button("Back to review").clicked() {
                ui.close();
                hit.request_focus();
            }
        });
}

fn checks(ui: &mut Ui, forecast: &Forecast, blockers: &[String]) {
    if let Some((note, color)) = overview::forecast(forecast) {
        if color == AMBER {
            warning(ui, note);
        } else {
            row(ui, note, color);
        }
    }
    for reason in blockers {
        warning(ui, reason);
    }
}

fn warning(ui: &mut Ui, reason: impl std::fmt::Display) {
    row(ui, format!("!  {reason}"), AMBER);
}

fn row(ui: &mut Ui, label: String, color: Color32) {
    let hit = ui.add(
        Label::new(RichText::new(label).color(color))
            .wrap()
            .sense(Sense::focusable_noninteractive()),
    );
    if hit.gained_focus() {
        hit.scroll_to_me(None);
    }
}
