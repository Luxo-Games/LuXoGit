//! Native close requests and in-app quit decisions share a guard on both renderers.
use crate::{App, Session, accounts::sheet, profile::Source, resume::Closed, tabs, theme::*};
use eframe::egui::*;
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
pub(super) mod macos;

#[derive(Default, PartialEq)]
pub(super) enum State {
    #[default]
    Idle,
    CloseTerminal(PathBuf),
    QuitTerminals,
    Review,
    SaveFailed(String, Option<Source>),
    Approved,
}

#[derive(Clone, Copy)]
enum Target {
    Open(usize),
    Closed(usize),
    Paused,
}

struct Draft {
    target: Target,
    title: String,
    path: String,
    detail: String,
    message: Option<String>,
}

impl App {
    // Keep sessions alive until the tab actually closes or the app quits.
    // The following draft review or session save may still be cancelled.
    fn terminal_warning(&mut self, ctx: &Context, closing: Option<&Path>) {
        let quit = closing.is_none();
        let mut review = None;
        let mut cancel = false;
        let mut end = false;
        let closed = sheet::show(
            ctx,
            "terminal close",
            if quit {
                "BEFORE YOU QUIT"
            } else {
                "CLOSE WORKTREE TAB"
            },
            if quit {
                "End terminal sessions?"
            } else {
                "End this terminal session?"
            },
            |ui| {
                sheet::note(
                    ui,
                    "Closing stops running commands and clears unsent input and shell history, including in hidden terminals.",
                );
                for (i, tab) in self.tabs.iter().enumerate() {
                    let root = &tab.repo.root;
                    if closing.is_some_and(|path| path != root) || !self.tools.terminal_active(root)
                    {
                        continue;
                    }
                    ui.push_id(root, |ui| {
                        ui.separator();
                        let title = tabs::worktree_title(
                            root,
                            self.tabs.iter().map(|t| t.repo.root.as_path()),
                        );
                        ui.label(RichText::new(title).strong());
                        sheet::path(ui, &root.display().to_string());
                        if ui.button("Return to terminal").clicked() {
                            review = Some(i);
                        }
                    });
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    cancel = primary(ui, "Cancel").clicked();
                    let action = if quit {
                        "End sessions and quit"
                    } else {
                        "End session and close"
                    };
                    end = ui.button(RichText::new(action).color(CORAL)).clicked();
                });
            },
        );
        if let Some(i) = review {
            self.active = i;
            self.tools.review_terminal(&self.tabs[i].repo.root);
            self.save_tab_change();
        } else if end
            && let Some(root) = closing
            && let Some(i) = self.tabs.iter().position(|t| t.repo.root == root)
        {
            self.remove_tab(i);
            self.save_tab_change();
        }
        if end || cancel || closed || review.is_some() {
            self.exit = if quit && end {
                State::Review
            } else {
                State::Idle
            };
            ctx.request_repaint();
        }
    }

    fn drafts(&self) -> Vec<Draft> {
        let mut rows = vec![];
        let mut collect = |session: &Session, target| {
            let root = &session.repo.root;
            let mut add = |target, detail, message| {
                rows.push(Draft {
                    target,
                    title: tabs::worktree_title(
                        root,
                        self.tabs
                            .iter()
                            .map(|tab| tab.repo.root.as_path())
                            .chain(self.closed.iter().map(Closed::root)),
                    ),
                    path: root.display().to_string(),
                    detail,
                    message,
                });
            };
            if let Some(editor) = &session.changes.editor
                && editor.dirty()
            {
                add(
                    target,
                    format!("Conflict resolution · {}", editor.path().display()),
                    None,
                );
            }
            if let Some(viewer) = &session.viewer
                && viewer.dirty()
            {
                add(
                    target,
                    format!("File edits · {}", viewer.path().display()),
                    None,
                );
            }
            if let Some(message) = session.changes.message_draft() {
                let subject = message.lines().next().unwrap_or_default();
                add(target, format!("Commit message · {subject}"), Some(message));
            }
            if let Some(message) = session.changes.paused_draft() {
                let subject = message.lines().next().unwrap_or_default();
                add(
                    Target::Paused,
                    format!("Paused commit message · {subject}"),
                    Some(message),
                );
            }
            for message in session.changes.set_aside() {
                let subject = message.lines().next().unwrap_or_default();
                add(
                    Target::Paused,
                    format!("Set aside · {subject}"),
                    Some(message),
                );
            }
        };
        for (index, session) in self.tabs.iter().enumerate() {
            collect(session, Target::Open(index));
        }
        for (index, closed) in self.closed.iter().enumerate().rev() {
            if let Closed::Live(session) = closed {
                collect(session, Target::Closed(index));
            }
        }
        rows
    }

    fn review_draft(&mut self, ctx: &Context, row: &Draft) {
        let session = match row.target {
            Target::Open(index) => {
                self.active = index;
                &mut self.tabs[index]
            }
            Target::Closed(index) => match &mut self.closed[index] {
                Closed::Live(session) => session.as_mut(),
                Closed::Saved(_) => return,
            },
            Target::Paused => return,
        };
        if row.message.is_some() {
            session.branches.review = None;
            session.changes.review_message();
        }
        if let Target::Closed(index) = row.target {
            self.reopen(ctx, index);
        }
    }

    fn finish_quit(&mut self, ctx: &Context, explicit: bool) {
        if let Err(error) = self.save_session() {
            self.exit = State::SaveFailed(error.to_string(), self.resume.recovery_source());
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.request_repaint();
        } else if explicit {
            self.exit = State::Approved;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn quit_busy(&self) -> bool {
        self.operation.is_some()
            || self.tools.running()
            || self.clone.transferring()
            || self
                .tabs
                .iter()
                .chain(self.closed.iter().filter_map(|tab| match tab {
                    Closed::Live(tab) => Some(tab.as_ref()),
                    Closed::Saved(_) => None,
                }))
                .any(|session| {
                    session.changes.exporting()
                        || session.changes.editor.as_ref().is_some_and(|e| e.saving())
                        || session.viewer.as_ref().is_some_and(|v| v.saving())
                })
    }

    // Updates never take the ordinary quit sheet's discard paths.
    pub(super) fn check_restart(&self) -> std::io::Result<()> {
        use std::io::Error;
        if self.exit != State::Idle
            || self.quit_busy()
            || self.opening.is_some()
            || self.resume.restoring()
            || self.settings.editing()
            || self.tools.busy()
            || self.clone.busy()
        {
            return Err(Error::other(
                "Finish the current operation or edit before restarting.",
            ));
        }
        if self.tools.has_terminal_session() {
            return Err(Error::other(
                "Use End session in each terminal, including hidden ones, before restarting.",
            ));
        }
        if let Some(row) = self.drafts().first() {
            return Err(Error::other(format!(
                "Resolve unsaved work in {} before restarting. {}",
                row.title, row.detail
            )));
        }
        Ok(())
    }

    /// Intercept the request before workspace shortcuts, modal Esc handlers,
    /// or the welcome screen can consume input intended for the quit sheet.
    pub(super) fn handle_quit(&mut self, ctx: &Context) -> bool {
        let requested = ctx.input(|i| i.viewport().close_requested());
        if self.exit == State::Approved {
            return true;
        }
        if let State::CloseTerminal(root) = &self.exit {
            let root = root.clone();
            if requested {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            self.track_commit_drafts(ctx);
            self.terminal_warning(ctx, Some(&root));
            return true;
        }
        if let State::SaveFailed(error, reviewed) = &self.exit {
            let mut quit = false;
            let mut keep = false;
            let mut replace = false;
            keep |= sheet::show(
                ctx,
                "save session",
                "BEFORE YOU QUIT",
                "Couldn't save the session",
                |ui| {
                    sheet::note(ui, error);
                    if let Some(source) = reviewed {
                        let missing = *source == Source::Missing;
                        if missing {
                            sheet::note(
                                ui,
                                "The session file is missing. Create it from this window's tabs?",
                            );
                        } else {
                            sheet::note(
                                ui,
                                "Replacing the session saves this window's tabs and keeps the previous file beside it as session-backup-*.json.",
                            );
                        }
                        replace = ui
                            .button(if missing {
                                "Create session and quit"
                            } else {
                                "Back up, replace session and quit"
                            })
                            .clicked();
                    }
                    ui.horizontal_wrapped(|ui| {
                        keep |= primary(ui, "Keep working").clicked();
                        quit = ui.button("Quit without saving session").clicked();
                    });
                },
            );
            if replace && let State::SaveFailed(_, Some(source)) = std::mem::take(&mut self.exit) {
                match self.write_session(Some(&source)) {
                    Ok(()) => quit = true,
                    Err(error) => {
                        self.exit = State::SaveFailed(error.to_string(), None);
                        ctx.request_repaint();
                    }
                }
            }
            if quit {
                self.exit = State::Approved;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else {
                if requested {
                    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                }
                if keep {
                    self.exit = State::Idle;
                }
            }
            return true;
        }
        if !requested && self.exit == State::Idle {
            return false;
        }
        if self.quit_busy() {
            // Continue polling the job. A later close must check its result.
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.error = Some(
                "An operation is still running.\nWait for it to finish before quitting LuXoGit."
                    .into(),
            );
            return false;
        }

        self.track_commit_drafts(ctx);
        if self.exit != State::Review && self.tools.has_terminal_session() {
            if requested {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            self.exit = State::QuitTerminals;
            self.terminal_warning(ctx, None);
            return true;
        }
        let drafts = self.drafts();
        if drafts.is_empty() {
            if let Err(error) = self.finish_messages(true) {
                self.exit = State::SaveFailed(
                    format!("Could not update saved commit drafts. {error}"),
                    None,
                );
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                return true;
            }
            self.finish_quit(ctx, self.exit == State::Review);
            return true;
        }
        self.exit = State::Review;
        CentralPanel::default()
            .frame(Frame::NONE.fill(CANVAS))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(8.);
                    ui.image((self.logo.id(), vec2(32., 32.)));
                    ui.label(RichText::new("LuXoGit").font(bold(17.)).color(TEXT));
                });
            });
        let mut keep = false;
        let mut review = None;
        let mut discard = false;
        let mut save = false;
        let can_save = self.resume.drafts.ready() && drafts.iter().all(|row| row.message.is_some());
        let title = match drafts.len() {
            1 => "Review 1 unsaved draft".to_owned(),
            count => format!("Review {count} unsaved drafts"),
        };
        keep |= sheet::show(ctx, "quit", "BEFORE YOU QUIT", &title, |ui| {
            sheet::note(
                ui,
                if can_save {
                    "Keep encrypted commit messages for review when you reopen each worktree, or discard them."
                } else if drafts.iter().all(|row| row.message.is_some()) {
                    "Encrypted recovery is not ready. Keep working or copy your messages before quitting."
                } else {
                    "Review or save your work before quitting. Discard and quit removes the listed drafts."
                },
            );
            ui.add_space(3.);
            for (index, row) in drafts.iter().enumerate() {
                ui.push_id(index, |ui| {
                    if draft_row(ui, row) {
                        review = Some(row);
                    }
                });
            }
            ui.add_space(5.);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                keep |= primary(ui, "Keep working").clicked();
                if can_save {
                    save = ui.button("Keep drafts and quit").clicked();
                }
                discard = ui
                    .button(RichText::new("Discard and quit").color(CORAL))
                    .clicked();
            });
        });
        if discard || save {
            if let Err(error) = self.finish_messages(save) {
                self.exit = State::Idle;
                self.error = Some(format!("Couldn't update commit drafts. {error}"));
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            } else {
                self.finish_quit(ctx, true);
            }
        } else {
            if requested {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            if keep || review.is_some() {
                self.exit = State::Idle;
                if let Some(row) = review {
                    self.review_draft(ctx, row);
                }
                ctx.request_repaint();
            }
        }
        true
    }
}

fn draft_row(ui: &mut Ui, row: &Draft) -> bool {
    let mut review = false;
    Frame::NONE
        .fill(PANEL)
        .inner_margin(10)
        .corner_radius(6)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !matches!(row.target, Target::Paused) {
                        let closed = matches!(row.target, Target::Closed(_));
                        review =
                            sheet::action(ui, if closed { "Reopen" } else { "Review" }).clicked();
                    }
                    if let Some(message) = &row.message
                        && ui
                            .button("Copy")
                            .on_hover_text("Copy commit message")
                            .clicked()
                    {
                        ui.ctx().copy_text(message.clone());
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            Label::new(RichText::new(&row.title).font(bold(14.)).color(INK))
                                .truncate(),
                        )
                        .on_hover_text(&row.path);
                    });
                });
            });
            ui.add(Label::new(RichText::new(&row.detail).color(TEXT)).truncate())
                .on_hover_text(&row.detail);
            ui.add(Label::new(RichText::new(&row.path).size(12.).color(MUTED)).truncate())
                .on_hover_text(&row.path);
        });
    review
}
