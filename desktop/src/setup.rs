//! First launch and on-demand setup share the same checks and choices.
mod system;

use crate::{Job, accounts::sheet, profile, theme::*, updates::Updates};
use eframe::egui::*;
use std::path::PathBuf;

pub(super) fn request(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new("check dependencies"), true));
    ctx.request_repaint();
}

pub(super) fn button(ui: &mut Ui) {
    if ui
        .button("Check dependencies")
        .on_hover_text("Check Git, Difftastic, account sign-in and desktop requirements")
        .clicked()
    {
        request(ui.ctx());
    }
}

pub(super) fn for_error(ui: &mut Ui, message: &str) {
    if luxogit_core::dependency::diagnosed(message) {
        button(ui);
    }
}

enum Completed {
    Shortcut,
    Installer(String),
    #[cfg(any(windows, target_os = "linux"))]
    Difftastic(PathBuf),
}

#[derive(Default)]
pub(super) struct Setup {
    first: bool,
    marker: Option<PathBuf>,
    open: bool,
    checking: Option<Job<system::Report>>,
    report: Option<system::Report>,
    action: Option<Job<Completed>>,
    message: Option<Result<String, String>>,
    added: bool,
}

impl Setup {
    #[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
    pub(crate) fn set_difftastic_result(&mut self, result: std::io::Result<PathBuf>) {
        self.report.as_mut().unwrap().difftastic = result;
    }

    pub fn new(marker: Option<PathBuf>) -> Self {
        let first = cfg!(any(windows, target_os = "linux", target_os = "macos"))
            && marker.as_ref().is_none_or(|f| !f.is_file());
        Self {
            first,
            marker,
            ..Default::default()
        }
    }

    fn check(&mut self, ctx: &Context) {
        self.open = true;
        self.report = None;
        self.message = None;
        self.checking = Some(Job::spawn(ctx, system::check));
    }

    fn poll(&mut self) {
        if let Some(result) = self.checking.as_ref().and_then(Job::poll) {
            self.checking = None;
            match result {
                Ok(report) => self.report = Some(report),
                Err(e) => self.message = Some(Err(format!("Couldn’t check dependencies. {e}"))),
            }
        }
        if let Some(result) = self.action.as_ref().and_then(Job::poll) {
            self.action = None;
            match result {
                Ok(Completed::Shortcut) => self.added = true,
                Ok(Completed::Installer(message)) => self.message = Some(Ok(message)),
                #[cfg(any(windows, target_os = "linux"))]
                Ok(Completed::Difftastic(path)) => {
                    if let Some(report) = &mut self.report {
                        report.difftastic = Ok(path);
                    }
                }
                Err(e) => self.message = Some(Err(e.to_string())),
            }
        }
    }

    fn requirements(&mut self, ui: &mut Ui) {
        if self.checking.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking Git and desktop requirements…");
            });
            return;
        }
        let Some(report) = &self.report else { return };
        sheet::panel(ui, |ui| {
            let status = |ui: &mut Ui, title: &str, ready: bool| {
                ui.horizontal_wrapped(|ui| {
                    sheet::heading(ui, title);
                    if ready {
                        ui.colored_label(TEAL, "Ready");
                    } else {
                        ui.colored_label(AMBER, "Needs attention");
                    }
                });
            };
            status(ui, "Git and desktop", report.core);
            if report.core {
                status(ui, "Account sign-in (optional)", report.accounts);
            } else {
                sheet::note(ui, "Check again after setup to test optional sign-in.");
            }
            if !report.details.is_empty() {
                ui.separator();
                ui.add(Label::new(&report.details).wrap().selectable(true));
            }
            if let Some(proposal) = &report.proposal {
                ui.add(
                    Label::new(RichText::new(proposal).monospace().size(12.))
                        .wrap()
                        .selectable(true),
                );
                sheet::note(
                    ui,
                    "Review and confirm the installation in a separate window.",
                );
                if ui.button("Review installation…").clicked() {
                    let accounts = report.core;
                    self.message = None;
                    self.action = Some(Job::spawn(ui.ctx(), move || {
                        system::install(accounts).map(Completed::Installer)
                    }));
                }
            } else if !report.core || !report.accounts {
                #[cfg(windows)]
                ui.hyperlink_to("Get Git for Windows", "https://git-scm.com/install/windows");
                #[cfg(target_os = "linux")]
                if !report.core {
                    ui.hyperlink_to(
                        "Git installation guide",
                        "https://git-scm.com/install/linux",
                    );
                }
                #[cfg(target_os = "macos")]
                if !report.core {
                    ui.hyperlink_to("Git installation guide", "https://git-scm.com/install/mac");
                } else {
                    ui.hyperlink_to(
                        "Git Credential Manager for macOS",
                        "https://github.com/git-ecosystem/git-credential-manager/blob/main/docs/install.md#macos",
                    );
                }
            }
        });
        sheet::panel(ui, |ui| {
            use luxogit_core::structural::DIFFTASTIC_VERSION;
            sheet::heading(ui, "Difftastic (optional)");
            sheet::note(
                ui,
                &format!(
                    "Version {DIFFTASTIC_VERSION} enables Structural view. Unified diffs work without it."
                ),
            );
            match &report.difftastic {
                Ok(path) => {
                    ui.colored_label(TEAL, "Ready");
                    sheet::path(ui, &path.display().to_string());
                }
                Err(error) => {
                    ui.colored_label(AMBER, error.to_string());
                    #[cfg(any(windows, target_os = "linux"))]
                    if cfg!(target_arch = "x86_64") && error.kind() == std::io::ErrorKind::NotFound
                    {
                        sheet::note(
                            ui,
                            "Download from GitHub, verify SHA-256 and install for this user.",
                        );
                        if ui.button("Install Difftastic").clicked() {
                            self.message = None;
                            self.action = Some(Job::spawn(ui.ctx(), || {
                                system::install_difftastic().map(Completed::Difftastic)
                            }));
                        }
                    }
                    #[cfg(windows)]
                    sheet::note(
                        ui,
                        &format!(
                            "Put difft.exe on PATH or in the managed folder under %LOCALAPPDATA%\\LuXoGit\\tools\\difftastic\\{DIFFTASTIC_VERSION}."
                        ),
                    );
                    #[cfg(target_os = "linux")]
                    sheet::note(
                        ui,
                        "For a manual installation, put the Linux difft executable on PATH and enable execute permission.",
                    );
                    #[cfg(target_os = "macos")]
                    sheet::note(
                        ui,
                        "Install the macOS difft executable in /opt/homebrew/bin or /usr/local/bin and enable execute permission.",
                    );
                    sheet::note(
                        ui,
                        "You can set LUXOGIT_DIFFT to the absolute executable path. Restart after changing environment variables.",
                    );
                    ui.hyperlink_to("Difftastic releases", format!("https://github.com/Wilfred/difftastic/releases/tag/{DIFFTASTIC_VERSION}"));
                }
            }
        });
    }

    fn search(&mut self, ui: &mut Ui, updates: &Updates) {
        sheet::panel(ui, |ui| {
            sheet::heading(
                ui,
                if cfg!(windows) {
                    "Windows Search"
                } else {
                    "Application search"
                },
            );
            if self.added {
                ui.colored_label(TEAL, "Search for LuXoGit to open your saved tabs.");
            } else {
                sheet::note(
                    ui,
                    "Add or update a shortcut for your account. Keep the original folder in place.",
                );
                if ui.button("Add LuXoGit to search").clicked() {
                    match updates.shortcut_target(ui.ctx()) {
                        Ok(Some(exe)) => {
                            self.message = None;
                            self.action = Some(Job::spawn(ui.ctx(), move || {
                                system::shortcut(&exe)?;
                                Ok(Completed::Shortcut)
                            }));
                        }
                        Ok(None) => {}
                        Err(e) => self.message = Some(Err(e.to_string())),
                    }
                }
            }
        });
    }

    // Suspend the previous dialog while troubleshooting, retaining its draft
    // and error. The caller still polls repository work and handles quit.
    pub fn show(&mut self, ctx: &Context, updates: &Updates) -> bool {
        let requested = ctx
            .data_mut(|d| d.remove_temp::<bool>(Id::new("check dependencies")))
            .unwrap_or_default();
        if !self.open && (self.first || requested) {
            self.added = false;
            self.check(ctx);
        }
        if !self.open {
            return false;
        }
        self.poll();
        CentralPanel::default()
            .frame(Frame::NONE.fill(CANVAS))
            .show(ctx, |_| {});
        let mut done = false;
        let modal = sheet::modal(ctx, Id::new("desktop setup")).show(ctx, |ui| {
            let close = sheet::settings_header(
                ui,
                "Tools",
                if self.first {
                    "Set up LuXoGit"
                } else {
                    "Check dependencies"
                },
                if self.first && !cfg!(target_os = "macos") {
                    "Choose what to install or continue without making changes."
                } else {
                    "Check this computer without changing your repositories or accounts."
                },
            );
            sheet::body(ui, "setup options", |ui| {
                ui.add_enabled_ui(self.action.is_none(), |ui| self.requirements(ui));
                if !cfg!(target_os = "macos") {
                    ui.add_enabled_ui(self.action.is_none() && self.checking.is_none(), |ui| {
                        self.search(ui, updates)
                    });
                }
                if self.action.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Waiting for setup…");
                    });
                } else if let Some(message) = &self.message {
                    match message {
                        Ok(text) => {
                            ui.colored_label(TEAL, text);
                        }
                        Err(text) => {
                            ui.colored_label(AMBER, text);
                        }
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        self.checking.is_none() && self.action.is_none(),
                        Button::new("Check again"),
                    )
                    .clicked()
                {
                    self.check(ctx);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    done = primary(ui, if self.first { "Continue" } else { "Done" }).clicked();
                });
            });
            close
        });
        if done || modal.inner || modal.should_close() {
            if self.first
                && let Some(file) = &self.marker
                && profile::save_json(file, &true).is_err()
            {
                self.first = false;
                self.message = Some(Err(
                    "Couldn’t save setup progress. Setup may appear on the next launch.".into(),
                ));
                return true;
            }
            self.first = false;
            self.open = false;
            ctx.request_repaint();
        }
        true
    }
}
