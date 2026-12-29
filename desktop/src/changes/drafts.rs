//! Recovery is local to one worktree. Only text and its original context
//! cross a restart. In particular, never restore a push or operation intent.
use super::*;
use crate::{App, accounts::sheet, resume::Closed};
use std::{
    fs,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::Protection;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::Protection;
#[cfg(not(any(windows, target_os = "linux")))]
enum Protection {}
#[cfg(not(any(windows, target_os = "linux")))]
impl Protection {
    fn open(_: &Path, _: bool) -> io::Result<Self> {
        Err(io::Error::other(
            "This platform has no draft protection provider.",
        ))
    }

    fn seal(&self, _: &[u8], _: &[u8]) -> io::Result<Vec<u8>> {
        match *self {}
    }

    fn unseal(&self, _: &[u8], _: &[u8]) -> io::Result<Vec<u8>> {
        match *self {}
    }
}
mod storage;
use storage::DraftFile;
pub(crate) use storage::DraftStore;

const QUIET: Duration = Duration::from_millis(350);

#[derive(Default)]
pub(super) struct Recovery {
    file: Option<DraftFile>,
    checked: bool,
    stored: Vec<CommitMessage>,
    pending: Vec<CommitMessage>,
    due: Option<Instant>,
    reviewing: bool,
    error: Option<String>,
}

fn context(repo: &Repository) -> String {
    let branch = repo
        .branch
        .as_deref()
        .map_or("Detached HEAD", |s| s.trim_start_matches("refs/heads/"));
    let head = repo.head.as_deref().map_or("unborn", |id| &id[..8]);
    format!("{branch} · {head}")
}

impl Recovery {
    pub(super) fn edited(&mut self, ctx: &Context) {
        self.due = Some(Instant::now() + QUIET);
        ctx.request_repaint_after(QUIET);
    }

    pub(super) fn flush_soon(&mut self) {
        self.due = Some(Instant::now());
    }

    fn attach(&mut self, file: DraftFile) -> io::Result<()> {
        self.stored = file.read()?;
        self.pending.clone_from(&self.stored);
        self.file = Some(file);
        Ok(())
    }

    fn discard_live(&mut self) -> io::Result<()> {
        if let Some(file) = &self.file
            && self.pending != self.stored
            && file.read()? == self.stored
        {
            self.save(&[])?;
        }
        Ok(())
    }

    // Serialize the compare and replace across windows. Never overwrite a
    // newer message saved by another instance using the same profile.
    fn save(&mut self, active: &[&CommitMessage]) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Err(io::Error::other(
                "Encrypted storage is unavailable. Retry or copy your draft before closing.",
            ));
        };
        let mut next = self.pending.clone();
        for message in active {
            if message.draft().is_some() {
                let mut copy = (*message).clone();
                copy.edited = false;
                copy.refocus = false;
                next.push(copy);
            }
        }
        self.due = None;
        if next == self.stored {
            if !next.is_empty() && file.read()? != self.stored {
                return Err(io::Error::other(
                    "Saved drafts changed in another window. Copy your text before closing.",
                ));
            }
            return Ok(());
        }
        let _lock = file.lock()?;
        if file.read()? != self.stored {
            return Err(io::Error::other(
                "Another window changed the saved messages. Copy your text before closing.",
            ));
        }
        if next.is_empty() {
            fs::remove_file(&file.path)?;
        } else {
            file.write(&next)?;
        }
        self.stored = next;
        Ok(())
    }
}

impl Changes {
    pub(crate) fn reviewing_draft(&self) -> bool {
        self.recovery.reviewing
    }

    fn record_context(&mut self, repo: &Repository) -> bool {
        let mut active = false;
        for message in [&mut self.message, &mut self.paused_message] {
            if message.edited && message.summary.is_empty() && message.description.is_empty() {
                message.context.clear();
            } else if message.edited {
                active = true;
                if message.context.is_empty() {
                    message.context = context(repo);
                }
            }
        }
        active
    }

    fn track_draft(&mut self, ctx: &Context, repo: &Repository, dir: &Path, key: &Arc<Protection>) {
        let recovery = &mut self.recovery;
        if recovery.error.is_some() {
            return;
        }
        if recovery.file.is_none()
            && let Err(error) = recovery.attach(DraftFile::new(dir, &repo.root, key.clone()))
        {
            recovery.error = Some(error.to_string());
            return;
        }
        if let Some(due) = recovery.due {
            if let Some(delay) = due.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(delay);
            } else if let Err(error) = recovery.save(&[&self.message, &self.paused_message]) {
                recovery.error = Some(error.to_string());
            }
        }
    }

    pub(crate) fn recover_message(&mut self, ctx: &Context, repo: &Repository, enabled: bool) {
        let recovery = &mut self.recovery;
        if let Some(error) = &recovery.error {
            let mut retry = false;
            TopBottomPanel::top("draft error").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(AMBER, format!("Commit draft recovery failed. {error}"));
                    retry = ui.button("Retry").clicked();
                });
            });
            if retry {
                recovery.error = None;
                recovery.flush_soon();
                ctx.request_repaint();
            }
            return;
        }
        let Some(saved) = recovery.pending.first() else {
            return;
        };
        TopBottomPanel::top("saved commit message").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        enabled && self.snapshot.is_some(),
                        Button::new("Review saved draft"),
                    )
                    .clicked()
                {
                    recovery.reviewing = true;
                }
                ui.add(
                    Label::new(format!("From {}   ·   {}", saved.context, saved.summary))
                        .truncate(),
                );
            });
        });
        if !enabled || !recovery.reviewing {
            return;
        }
        let mut restore = false;
        let mut discard = false;
        let replacing = !self.message.summary.is_empty() || !self.message.description.is_empty();
        let close = sheet::show(
            ctx,
            "recover commit",
            "LOCAL RECOVERY",
            "Saved commit message",
            |ui| {
                sheet::path(ui, &repo.root.display().to_string());
                ui.label(format!(
                    "Saved on {}\nCurrent checkout · {}",
                    saved.context,
                    context(repo)
                ));
                ui.separator();
                ui.label(&saved.summary);
                ui.label(&saved.description);
                ui.separator();
                if replacing {
                    ui.colored_label(
                        AMBER,
                        "Restoring replaces the text currently in the commit fields.",
                    );
                }
                sheet::note(ui, "Only the summary and description will change.");
                ui.horizontal_wrapped(|ui| {
                    restore = sheet::action(
                        ui,
                        if replacing {
                            "Replace current text"
                        } else {
                            "Restore draft"
                        },
                    )
                    .clicked();
                    discard = ui.button("Discard saved draft").clicked();
                });
            },
        );
        if close || restore || discard {
            recovery.reviewing = false;
        }
        if restore || discard {
            let saved = recovery.pending.remove(0);
            let candidate = CommitMessage {
                edited: true,
                refocus: true,
                ..saved.clone()
            };
            let next = if restore { &candidate } else { &self.message };
            if let Err(error) = recovery.save(&[next, &self.paused_message]) {
                recovery.pending.insert(0, saved);
                recovery.error = Some(error.to_string());
            } else if restore {
                self.message = candidate;
                self.open = true;
            }
            ctx.request_repaint();
        }
    }
}

impl App {
    fn draft_sessions(&mut self) -> impl Iterator<Item = &mut Session> {
        self.tabs
            .iter_mut()
            .chain(self.closed.iter_mut().filter_map(|tab| match tab {
                Closed::Live(tab) => Some(tab.as_mut()),
                Closed::Saved(_) => None,
            }))
    }

    pub(crate) fn track_commit_drafts(&mut self, ctx: &Context) {
        let Some(dir) = self.resume.draft_dir() else {
            return;
        };
        let mut needed = false;
        let mut opened = false;
        for tab in self.draft_sessions() {
            needed |= tab.changes.record_context(&tab.repo);
            opened |= !std::mem::replace(&mut tab.changes.recovery.checked, true);
        }
        if let Some(key) = self.resume.drafts.poll(ctx, &dir, needed, opened) {
            for tab in self.draft_sessions() {
                tab.changes.track_draft(ctx, &tab.repo, &dir, &key);
            }
        }
    }

    pub(crate) fn finish_messages(&mut self, keep: bool) -> io::Result<()> {
        if self.resume.draft_dir().is_none() {
            return Ok(());
        }
        for tab in self.draft_sessions() {
            let changes = &mut tab.changes;
            if changes.message.draft().is_none()
                && changes.paused_message.draft().is_none()
                && (changes.recovery.file.is_none()
                    || (changes.recovery.due.is_none() && changes.recovery.error.is_none()))
            {
                continue;
            }
            if keep {
                changes
                    .recovery
                    .save(&[&changes.message, &changes.paused_message])?;
            } else {
                changes.recovery.discard_live()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_window_cannot_replace_or_discard_another_windows_newer_message() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = Recovery::default();
        let mut second = Recovery::default();
        let message = |text: &str| CommitMessage {
            summary: text.into(),
            edited: true,
            ..Default::default()
        };
        let key = Arc::new(Protection::open(dir.path(), false).unwrap());
        let file = || DraftFile::new(dir.path(), Path::new("one"), key.clone());
        first.attach(file()).unwrap();
        first.save(&[&message("Original")]).unwrap();
        second.attach(file()).unwrap();
        second.pending.clear();
        second.save(&[&message("Newer")]).unwrap();
        assert!(first.save(&[&message("Stale")]).is_err());
        first.discard_live().unwrap();
        let stored = file().read().unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].summary, "Newer");
    }
}
