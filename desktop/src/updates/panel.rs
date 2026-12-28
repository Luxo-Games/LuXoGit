use super::{Channel, DAY, Updates, feed::PLATFORM};
use crate::{accounts::sheet, theme::*};
use chrono::{DateTime, Local, Utc};
use eframe::egui::*;

fn date(seconds: i64) -> String {
    DateTime::from_timestamp(seconds, 0)
        .map(|t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

impl Updates {
    pub(crate) fn panel(&mut self, ui: &mut Ui) -> bool {
        let now = Utc::now().timestamp();
        let mut close = false;
        sheet::body(ui, "application updates", |ui| {
            let build = match (option_env!("LUXOGIT_VERSION"), option_env!("LUXOGIT_BUILD")) {
                (Some(v), Some(rev)) => format!("LuXoGit {v} · {PLATFORM} · {}", &rev[..8]),
                _ => format!(
                    "LuXoGit {} · Development build · {PLATFORM}",
                    env!("CARGO_PKG_VERSION")
                ),
            };
            sheet::step_heading(ui, &build);
            if self.feed.is_none() {
                sheet::note(
                    ui,
                    "This build has no update feed. Get a new portable build from your distributor.",
                );
                return;
            }
            if let Some(message) = &self.storage_error {
                ui.colored_label(AMBER, message);
            }
            sheet::panel(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let checking = self.pending.is_some();
                    if ui
                        .add_enabled(
                            !checking,
                            Button::new(if checking {
                                "Checking…"
                            } else {
                                "Check for updates"
                            }),
                        )
                        .clicked()
                    {
                        self.check(ui.ctx(), now);
                    }
                    if let Some(checked) = self.prefs.last_success {
                        sheet::note(ui, &format!("Last checked {}", date(checked)));
                    }
                });
                if let Some(message) = &self.error {
                    ui.colored_label(AMBER, message);
                }
                if let Some(release) = self.available() {
                    let v = release.version.clone();
                    let (asset, name) = release.archive(cfg!(windows));
                    let url = format!("{}{name}", self.feed.as_ref().unwrap().base);
                    let skipped = self.prefs.skipped.as_ref() == Some(&v);
                    let snoozed = !skipped && !self.reminder(now);
                    ui.separator();
                    sheet::step_heading(ui, &format!("LuXoGit {v} is available"));
                    sheet::note(
                        ui,
                        &format!(
                            "{} · {:.1} MiB · {}",
                            date(release.published),
                            asset.bytes as f64 / 1048576.,
                            self.channel().name()
                        ),
                    );
                    ui.add(Label::new(&release.notes).wrap().selectable(true));
                    ui.horizontal_wrapped(|ui| {
                        if primary(ui, "Download in browser")
                            .on_hover_text(&url)
                            .clicked()
                        {
                            ui.ctx().open_url(OpenUrl::new_tab(url.clone()));
                        }
                        if ui
                            .button("Copy SHA-256")
                            .on_hover_text(&asset.sha256)
                            .clicked()
                        {
                            ui.ctx().copy_text(asset.sha256.clone());
                        }
                    });
                    sheet::note(
                        ui,
                        "Extract the archive into a new folder. Quit LuXoGit before opening the new version.",
                    );
                    ui.horizontal_wrapped(|ui| {
                        if skipped || snoozed {
                            let text = if skipped {
                                "Undo skip"
                            } else {
                                "Resume reminder"
                            };
                            if ui.button(text).clicked() {
                                self.prefs.skipped = None;
                                self.prefs.later = None;
                                self.save();
                            }
                            sheet::note(
                                ui,
                                if skipped {
                                    "Skipped this version."
                                } else {
                                    "Reminder paused for a day."
                                },
                            );
                        } else if ui
                            .button("Later")
                            .on_hover_text("Remind me in 24 hours")
                            .clicked()
                        {
                            self.prefs.later = Some((v.clone(), now + DAY));
                            self.save();
                            close = true;
                        } else if ui.button("Skip this version").clicked() {
                            self.prefs.skipped = Some(v);
                            self.save();
                            close = true;
                        }
                    });
                } else if self.error.is_none() && self.release.is_some() && self.pending.is_none() {
                    ui.colored_label(TEAL, "LuXoGit is up to date on this channel.");
                }
            });
            sheet::heading(ui, "Release channel");
            let channels = [Channel::Stable, Channel::Preview];
            if let Some(i) = sheet::sections(
                ui,
                usize::from(self.channel() == Channel::Preview),
                &["Stable", "Preview"],
            ) && self.channel() != channels[i]
            {
                self.select(channels[i]);
                ui.ctx().request_repaint();
            }
            let mut automatic = !self.prefs.disabled;
            if sheet::toggle(ui, "Check automatically every day", &mut automatic).changed() {
                self.prefs.disabled = !automatic;
                self.save();
                ui.ctx().request_repaint();
            }
            sheet::note(
                ui,
                "Checks download release information only. No repository data or account details are sent.",
            );
        });
        close || sheet::footer(ui, "Done", true, false) == sheet::Reply::Accept
    }
}
