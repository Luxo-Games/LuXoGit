use super::{launcher::Trial, package, transfer};
use crate::{
    App,
    accounts::sheet::{self, Reply},
    exit::State,
    profile::{Profile, Source},
    theme::primary,
};
use eframe::egui::{CentralPanel, Context, ViewportCommand};
use semver::Version;
use std::{
    io::{self, Error},
    time::Duration,
};

// The trial must reproduce the incumbent's profile without changing settings.
fn restart_profile(
    view: &Profile,
    saved: Option<&[u8]>,
    legacy: bool,
) -> io::Result<serde_json::Value> {
    let mut profile = serde_json::to_value(view)?;
    let saved: serde_json::Value = saved
        .map(serde_json::from_slice)
        .transpose()?
        .unwrap_or_default();
    // Alpha.9 and alpha.10 both use profile v2. Only alpha.10 writes this
    // flag, including when false. Keep explicit values in the fingerprint.
    if let Some(workspaces) = profile
        .get_mut("workspaces")
        .and_then(|v| v.as_object_mut())
    {
        for (root, prefs) in workspaces {
            if prefs["explicit_line_actions"] == false
                && saved["workspaces"]
                    .get(root)
                    .is_some_and(|p| p.get("explicit_line_actions").is_none())
            {
                prefs
                    .as_object_mut()
                    .unwrap()
                    .remove("explicit_line_actions");
            }
        }
    }
    if legacy {
        profile.as_object_mut().unwrap().remove("share_stash_lines");
        for field in ["fetch_immediately", "pull_immediately", "push_immediately"] {
            if saved.get(field).is_none() {
                profile[field] = false.into();
            }
        }
    }
    Ok(profile)
}

fn review_session(ctx: &Context, source: &Source) -> Reply {
    let mut reply = Reply::Wait;
    let dismissed = sheet::show(
        ctx,
        "update session",
        "BEFORE YOU UPDATE",
        "Restart with this window’s tabs?",
        |ui| {
            sheet::note(
                ui,
                "LuXoGit couldn’t fully restore the previous session. The update will reopen only the tabs open now.",
            );
            let label = if *source == Source::Missing {
                sheet::note(
                    ui,
                    "The session file is missing. Create it from this window’s tabs?",
                );
                "Create session and restart"
            } else {
                sheet::note(
                    ui,
                    "LuXoGit will save a copy of the previous session as session-backup-*.json before replacing it.",
                );
                "Back up and restart"
            };
            ui.horizontal_wrapped(|ui| {
                if primary(ui, "Keep working").clicked() {
                    reply = Reply::Cancel;
                }
                if ui.button(label).clicked() {
                    reply = Reply::Accept;
                }
            });
        },
    );
    if ctx.input(|i| i.viewport().close_requested()) {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        return Reply::Cancel;
    }
    if dismissed { Reply::Cancel } else { reply }
}

impl App {
    // No account names or checkout paths go in the handoff files. Require
    // the candidate to load the same profile and restore every tab in order.
    pub(crate) fn restart_fingerprint(&self, version: &Version) -> io::Result<String> {
        let tabs: Vec<_> = self.tabs.iter().map(|t| &t.repo.root).collect();
        let recent: Vec<_> = self.closed.iter().rev().take(5).map(|t| t.root()).collect();
        let legacy = self
            .updates
            .runtime
            .as_ref()
            .and_then(|r| r.probe.as_ref())
            .is_some_and(|probe| probe.legacy_profile);
        let state = serde_json::to_value((
            version,
            restart_profile(
                &self.settings.view,
                self.settings.saved_profile_bytes()?,
                legacy,
            )?,
            &self.updates.prefs,
            tabs,
            self.active,
            recent,
        ))?;
        Ok(package::digest(&serde_json::to_vec(&state)?))
    }

    fn install(&mut self, reviewed: Option<&Source>) -> io::Result<()> {
        self.check_restart()?;
        if let Some(error) = &self.updates.storage_error {
            return Err(Error::other(error.clone()));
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
        if reviewed.is_none() && !self.resume.can_restart() {
            // Release the gate while the user decides. Confirmation runs all
            // checks again and the session writer compares the reviewed bytes.
            let source = self.resume.recovery_source().ok_or_else(|| {
                Error::other(
                    "Can’t read the saved session. Check access to session.json and retry.",
                )
            })?;
            self.updates.session_recovery = Some(source);
            self.updates.error = None;
            return Ok(());
        }
        let graph = updates
            .file
            .as_ref()
            .ok_or_else(unavailable)?
            .with_file_name("graph.json");
        self.settings.flush_for_restart(&graph)?;
        let expected = self.restart_fingerprint(&staged.release.version)?;
        let root = runtime.root.clone();
        if let Some(source) = reviewed {
            self.write_session(Some(source))?;
        } else {
            self.save_session()?;
        }
        let staged = self.updates.staged.take().unwrap();
        self.updates.trial = Some(Trial::begin(guard, staged, &root, expected)?);
        self.updates.error = None;
        Ok(())
    }

    fn confirm_restore(&mut self, ctx: &Context) -> io::Result<bool> {
        // Until acknowledged, bypass every ordinary input, save, auto-fetch,
        // credential and update-check path. The original process owns the session.
        self.poll_restore(ctx);
        if self.error.is_some()
            || self.settings.profile_error().is_some()
            || self.updates.storage_error.is_some()
        {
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
        if let Some(source) = &self.updates.session_recovery {
            match review_session(ctx, source) {
                Reply::Wait => return true,
                Reply::Cancel => {
                    self.updates.session_recovery = None;
                    ctx.request_repaint();
                    return true;
                }
                Reply::Accept => self.updates.restart_requested = true,
            }
        }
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
            let reviewed = self.updates.session_recovery.take();
            if let Err(e) = self.install(reviewed.as_ref()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn restart_preserves_old_workspace_schema_and_explicit_choices() {
        let data = br#"{"workspaces":{"older":{"sidebar":false},"newer":{"explicit_line_actions":false},"enabled":{"explicit_line_actions":true}}}"#;
        let mut view = Profile::decode(data).unwrap();
        let mut expected = serde_json::to_value(&view).unwrap();
        expected["workspaces"]["older"]
            .as_object_mut()
            .unwrap()
            .remove("explicit_line_actions");
        assert_eq!(restart_profile(&view, Some(data), false).unwrap(), expected);
        assert_eq!(
            expected["workspaces"]["newer"]["explicit_line_actions"],
            false
        );
        assert_eq!(
            expected["workspaces"]["enabled"]["explicit_line_actions"],
            true
        );
        let legacy = restart_profile(&view, Some(data), true).unwrap();
        assert_eq!(legacy["workspaces"], expected["workspaces"]);
        view.workspaces
            .get_mut(std::path::Path::new("older"))
            .unwrap()
            .explicit_line_actions = true;
        assert_ne!(restart_profile(&view, Some(data), false).unwrap(), expected);
    }

    #[test]
    fn alpha8_trial_uses_old_defaults_only_for_missing_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let graph = dir.path().join("graph.json");
        let legacy =
            |view: &Profile| restart_profile(view, fs::read(&graph).ok().as_deref(), true).unwrap();
        let defaults = legacy(&Profile::default());
        assert!(defaults.get("share_stash_lines").is_none());
        for key in ["fetch_immediately", "pull_immediately", "push_immediately"] {
            assert_eq!(defaults[key], false);
        }
        let data = r#"{"fetch_immediately":true,"push_immediately":false,"zoom":120,"share_stash_lines":true}"#;
        fs::write(&graph, data).unwrap();
        let view = Profile::load(&graph).unwrap();
        let old = legacy(&view);
        assert_eq!(old["zoom"], 120);
        assert_eq!(old["fetch_immediately"], true);
        assert_eq!(old["pull_immediately"], false);
        assert_eq!(old["push_immediately"], false);
        assert!(old.get("share_stash_lines").is_none());
        let current = restart_profile(&view, Some(data.as_bytes()), false).unwrap();
        assert_eq!(current, serde_json::to_value(&view).unwrap());
        assert_eq!(current["pull_immediately"], true);
        assert_eq!(current["share_stash_lines"], true);
        assert_eq!(fs::read_to_string(graph).unwrap(), data);
    }
}
