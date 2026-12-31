use super::{Channel, DAY, Updates, feed::Platform};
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
            let platform = self
                .feed
                .as_ref()
                .map(|feed| feed.platform)
                .or_else(Platform::current);
            let label = platform
                .map(|p| p.label().to_owned())
                .unwrap_or_else(|| format!("{} {}", std::env::consts::OS, std::env::consts::ARCH));
            let build = match (option_env!("LUXOGIT_VERSION"), option_env!("LUXOGIT_BUILD")) {
                (Some(v), Some(rev)) => format!("LuXoGit {v} · {label} · {}", &rev[..8]),
                _ => format!(
                    "LuXoGit {} · Development build · {label}",
                    env!("CARGO_PKG_VERSION")
                ),
            };
            sheet::step_heading(ui, &build);
            if self.feed.is_none() {
                sheet::note(
                    ui,
                    "This build has no update feed. Get a new build from your distributor.",
                );
                return crate::notices::show(ui);
            }
            if let Some(message) = &self.storage_error {
                ui.colored_label(AMBER, message);
            }
            sheet::panel(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let checking = self.pending.is_some();
                    if ui
                        .add_enabled(
                            !checking && self.transfer.is_none() && self.staged.is_none(),
                            Button::new(if checking {
                                "Checking…"
                            } else {
                                "Check for updates"
                            }),
                        )
                        .clicked()
                    {
                        self.check(ui.ctx(), now, false);
                    }
                    if let Some(checked) = self.prefs.last_success {
                        sheet::note(ui, &format!("Last checked {}", date(checked)));
                    }
                });
                if let Some(message) = &self.error {
                    ui.colored_label(AMBER, message);
                    // Updates use a fixed system curl. Setup checks PATH for
                    // sign-in and cannot diagnose the updater's installation.
                }
                if let Some(release) = self.available().cloned()
                    && let Some((asset, url)) =
                        self.feed.as_ref().and_then(|feed| feed.download(&release))
                {
                    let v = release.version.clone();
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
                    if let Some(transfer) = &self.transfer {
                        use std::sync::atomic::Ordering::Relaxed;
                        let bytes = transfer.progress.received.load(Relaxed);
                        let label = if transfer.progress.cancelled.load(Relaxed) {
                            "Cancelling…".into()
                        } else if bytes == asset.bytes {
                            "Verifying and preparing files…".into()
                        } else {
                            format!(
                                "{:.1} of {:.1} MiB",
                                bytes as f64 / 1048576.,
                                asset.bytes as f64 / 1048576.
                            )
                        };
                        ui.horizontal(|ui| {
                            ui.add(
                                ProgressBar::new(bytes as f32 / asset.bytes as f32)
                                    .desired_width((ui.available_width() - 90.).max(60.))
                                    .text(label),
                            );
                            if ui.button("Cancel").clicked() {
                                transfer.progress.cancel();
                            }
                        });
                    } else if self.staged.is_some() {
                        sheet::note(
                            ui,
                            "Verified. LuXoGit will reopen your saved tabs. Finish drafts and end terminal sessions first.",
                        );
                        ui.horizontal_wrapped(|ui| {
                            if primary(ui, "Install and restart").clicked() {
                                self.restart_requested = true;
                                ui.ctx().request_repaint();
                            }
                            if ui.button("Discard download").clicked() {
                                self.staged = None;
                                self.error = None;
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        if self.runtime.is_some()
                            && self.transfer.is_none()
                            && self.staged.is_none()
                            && self.pending.is_none()
                            && primary(
                                ui,
                                if self.retry {
                                    "Retry download"
                                } else {
                                    "Download update"
                                },
                            )
                            .clicked()
                        {
                            self.download(ui.ctx());
                        }
                        if ui
                            .button("Download in browser")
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
                        if platform == Some(Platform::MacArm64) {
                            "Verify the DMG’s SHA-256, quit LuXoGit and replace LuXoGit.app in Applications. This Preview is not notarized by Apple."
                        } else {
                            "For a manual update, extract into a new folder. Quit LuXoGit before opening the new version."
                        },
                    );
                    ui.horizontal_wrapped(|ui| {
                        if skipped || snoozed {
                            let text = if skipped {
                                "Undo skip"
                            } else {
                                "Resume reminder"
                            };
                            if ui.button(text).clicked() {
                                self.edit_reminder(now, |prefs| {
                                    prefs.skipped = None;
                                    prefs.later = None;
                                });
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
                            close =
                                self.edit_reminder(now, |prefs| prefs.later = Some((v, now + DAY)));
                        } else if ui.button("Skip this version").clicked() {
                            close = self.edit_reminder(now, |prefs| prefs.skipped = Some(v));
                            if close {
                                self.transfer = None;
                                self.staged = None;
                            }
                        }
                    });
                } else if self.error.is_none()
                    && self.pending.is_none()
                    && let (Some(release), Some(platform)) = (&self.release, platform)
                {
                    if release.archive(platform).is_none() {
                        sheet::note(
                            ui,
                            "No Apple silicon download is available for this release.",
                        );
                    } else {
                        ui.colored_label(TEAL, "LuXoGit is up to date on this channel.");
                    }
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
                self.set_automatic(automatic, now);
                ui.ctx().request_repaint();
            }
            sheet::note(
                ui,
                "Checks download release information only. No repository data or account details are sent.",
            );
            crate::notices::show(ui);
        });
        close || sheet::footer(ui, "Done", true, false) == sheet::Reply::Accept
    }
}
