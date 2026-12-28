use super::{launcher::Trial, package, transfer};
use crate::{App, exit::State};
use eframe::egui::{CentralPanel, Context, ViewportCommand};
use semver::Version;
use std::{
    io::{self, Error},
    time::Duration,
};

impl App {
    // No account names or checkout paths go in the handoff files. Require
    // the candidate to load the same profile and restore every tab in order.
    pub(crate) fn restart_fingerprint(&self, version: &Version) -> io::Result<String> {
        let tabs: Vec<_> = self.tabs.iter().map(|t| &t.repo.root).collect();
        let recent: Vec<_> = self.closed.iter().rev().take(5).map(|t| t.root()).collect();
        let state = serde_json::to_value((
            version,
            &self.settings.view,
            &self.updates.prefs,
            tabs,
            self.active,
            recent,
        ))?;
        Ok(package::digest(&serde_json::to_vec(&state)?))
    }

    fn install(&mut self) -> io::Result<()> {
        self.check_restart()?;
        if !self.resume.can_restart() || self.updates.storage_error.is_some() {
            return Err(Error::other(
                "Resolve session or settings errors before restarting.",
            ));
        }
        let updates = &self.updates;
        let unavailable =
            || Error::other("Update unavailable. Check again or download in your browser.");
        let runtime = updates.runtime.as_ref().ok_or_else(unavailable)?;
        let staged = updates.staged.as_ref().ok_or_else(unavailable)?;
        transfer::recheck(
            updates.feed.as_ref().ok_or_else(unavailable)?,
            updates.channel(),
            updates
                .prefs
                .signed_release
                .as_deref()
                .ok_or_else(unavailable)?,
            &staged.release,
        )?;
        let guard = runtime.exclusive()?;
        let graph = updates
            .file
            .as_ref()
            .ok_or_else(unavailable)?
            .with_file_name("graph.json");
        self.settings.flush_for_restart(&graph)?;
        self.save_session()?;
        let expected = self.restart_fingerprint(&staged.release.version)?;
        let root = runtime.root.clone();
        let staged = self.updates.staged.take().unwrap();
        self.updates.trial = Some(Trial::begin(guard, staged, &root, expected)?);
        self.updates.error = None;
        Ok(())
    }

    fn confirm_restore(&mut self, ctx: &Context) -> io::Result<bool> {
        // Until acknowledged, bypass every ordinary input, save, auto-fetch,
        // credential and update-check path. The original process owns the session.
        self.poll_restore(ctx);
        if self.error.is_some() || self.updates.storage_error.is_some() {
            return Err(Error::other("Restore failed."));
        }
        let fingerprint = if self.resume.can_restart() {
            Some(self.restart_fingerprint(&self.updates.feed.as_ref().unwrap().installed)?)
        } else {
            None
        };
        let runtime = self.updates.runtime.as_mut().unwrap();
        let confirmed = runtime.probe.as_mut().unwrap().poll(fingerprint)?;
        if confirmed {
            runtime.probe = None;
        }
        Ok(confirmed)
    }

    pub(crate) fn update_transition(&mut self, ctx: &Context) -> bool {
        if self.exit == State::Approved {
            return false;
        }
        let probe = self
            .updates
            .runtime
            .as_ref()
            .is_some_and(|r| r.probe.is_some());
        if !probe && self.updates.trial.is_none() && !self.updates.restart_requested {
            return false;
        }
        let closing = ctx.input(|i| i.viewport().close_requested());
        let close = |app: &mut Self| {
            app.exit = State::Approved;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        };
        if probe {
            if closing || self.confirm_restore(ctx).is_err() {
                close(self);
            }
        } else if std::mem::take(&mut self.updates.restart_requested) {
            if let Err(e) = self.install() {
                self.updates.error = Some(format!("Couldn’t restart. {e}"));
            }
        } else if let Some(trial) = &mut self.updates.trial {
            match trial.poll() {
                Ok(true) => {
                    self.updates.trial = None;
                    close(self);
                }
                Ok(false) => (),
                Err(e) => {
                    self.updates.trial = None;
                    self.updates.error = Some(format!("Kept the current version. {e}"));
                    self.updates.retry = true;
                }
            }
        }
        if closing && self.exit != State::Approved {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        CentralPanel::default().show(ctx, |ui| {
            ui.centered_and_justified(|ui| {
                ui.heading(if probe {
                    "Restoring your tabs…"
                } else {
                    "Checking the new version and your saved session…"
                })
            });
        });
        ctx.request_repaint_after(Duration::from_millis(100));
        true
    }
}
