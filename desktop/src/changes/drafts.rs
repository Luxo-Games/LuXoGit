//! Recovery is local to one worktree. Only text and its original context
//! cross a restart. In particular, never restore a push or operation intent.
use super::*;
use crate::{App, accounts::sheet, resume::Closed};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write as _,
    time::{Duration, Instant},
};

const QUIET: Duration = Duration::from_millis(350);

#[derive(Default)]
pub(super) struct Recovery {
    file: Option<PathBuf>,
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

fn read(path: &Path) -> io::Result<Vec<CommitMessage>> {
    match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        bytes => Ok(serde_json::from_slice(&bytes?)?),
    }
}

impl Recovery {
    pub(super) fn edited(&mut self, ctx: &Context) {
        self.due = Some(Instant::now() + QUIET);
        ctx.request_repaint_after(QUIET);
    }

    pub(super) fn flush_soon(&mut self) {
        self.due = Some(Instant::now());
    }

    fn attach(&mut self, dir: &Path, root: &Path) -> io::Result<()> {
        let key = Sha256::digest(root.as_os_str().as_encoded_bytes());
        let path = dir.join(format!("{key:x}.json"));
        self.stored = read(&path)?;
        self.pending.clone_from(&self.stored);
        self.file = Some(path);
        Ok(())
    }

    fn discard_live(&mut self) -> io::Result<()> {
        if let Some(path) = &self.file
            && self.pending != self.stored
            && read(path)? == self.stored
        {
            self.save(&[])?;
        }
        Ok(())
    }

    // Serialize the compare and replace across windows. Never overwrite a
    // newer message saved by another instance using the same profile.
    fn save(&mut self, active: &[&CommitMessage]) -> io::Result<()> {
        let Some(path) = self.file.as_deref() else {
            return Err(io::Error::other("Local recovery storage is unavailable."));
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
            if !next.is_empty() && read(path)? != self.stored {
                return Err(io::Error::other(
                    "Saved drafts changed in another window. Copy your text before closing.",
                ));
            }
            return Ok(());
        }
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("write.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock)?;
        if read(path)? != self.stored {
            return Err(io::Error::other(
                "Another window changed the saved messages. Copy your text before closing.",
            ));
        }
        if next.is_empty() {
            fs::remove_file(path)?;
        } else {
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            tmp.write_all(&serde_json::to_vec(&next)?)?;
            tmp.as_file().sync_all()?;
            tmp.persist(path)?;
        }
        self.stored = next;
        Ok(())
    }
}

impl Changes {
    pub(crate) fn reviewing_draft(&self) -> bool {
        self.recovery.reviewing
    }

    fn track_draft(&mut self, ctx: &Context, repo: &Repository, dir: &Path) {
        let recovery = &mut self.recovery;
        if recovery.error.is_some() {
            return;
        }
        if recovery.file.is_none()
            && let Err(error) = recovery.attach(dir, &repo.root)
        {
            recovery.error = Some(error.to_string());
            return;
        }
        for message in [&mut self.message, &mut self.paused_message] {
            if message.edited && message.summary.is_empty() && message.description.is_empty() {
                message.context.clear();
            } else if message.edited && message.context.is_empty() {
                message.context = context(repo);
            }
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
        for tab in self.draft_sessions() {
            tab.changes.track_draft(ctx, &tab.repo, &dir);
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
                && changes.recovery.due.is_none()
                && changes.recovery.error.is_none()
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
        first.attach(dir.path(), Path::new("one")).unwrap();
        first.save(&[&message("Original")]).unwrap();
        second.attach(dir.path(), Path::new("one")).unwrap();
        second.pending.clear();
        second.save(&[&message("Newer")]).unwrap();
        assert!(first.save(&[&message("Stale")]).is_err());
        first.discard_live().unwrap();
        let stored = read(first.file.as_ref().unwrap()).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].summary, "Newer");
    }
}
