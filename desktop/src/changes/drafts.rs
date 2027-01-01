//! Recovery is local to one worktree. Only text and its original context
//! cross a restart. In particular, never restore a push or operation intent.
use super::*;
use crate::{App, accounts::sheet, resume::Closed};
use std::{
    fs,
    time::{Duration, Instant},
};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod keyring;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use keyring::Protection;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(test, target_os = "macos"))]
mod macos;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::Protection;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
enum Protection {}
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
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
    // Messages set aside in this session keep their edited flag until quit.
    // Older, already saved drafts survive "Discard and quit".
    pending: Vec<CommitMessage>,
    selected: usize,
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

    pub(super) fn set_aside(&mut self, message: &mut CommitMessage) {
        let draft = std::mem::take(message);
        if draft.is_draft() {
            self.reviewing = false;
            self.selected = 0;
            self.pending.insert(0, draft);
            self.flush_soon();
        }
    }

    fn attach(&mut self, file: DraftFile) -> io::Result<()> {
        self.stored = file.read()?;
        // A checkout can happen while the keyring is still opening.
        self.pending.extend_from_slice(&self.stored);
        self.file = Some(file);
        Ok(())
    }

    fn discard_live(&mut self) -> io::Result<()> {
        if let Some(file) = &self.file
            && self.pending != self.stored
            && file.read()? == self.stored
        {
            let before = self.pending.clone();
            self.pending.retain(|message| !message.edited);
            if let Err(error) = self.save(&[]) {
                self.pending = before;
                return Err(error);
            }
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
        next.extend(
            active
                .iter()
                .copied()
                .filter(|m| m.draft().is_some())
                .cloned(),
        );
        for copy in &mut next {
            copy.edited = false;
            copy.refocus = false;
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
    // Only the most recently paused message is restored automatically. Older
    // drafts need an explicit review before they can enter the composer again.
    pub(super) fn pause_message(&mut self) {
        if self.parents.is_empty() && self.source.is_none() {
            self.recovery.set_aside(&mut self.paused_message);
            self.paused_message = std::mem::take(&mut self.message);
        } else {
            // A different operation replaced this one. Keep any edits to its
            // generated message without displacing the ordinary draft.
            self.recovery.set_aside(&mut self.message);
        }
        self.recovery.flush_soon();
    }

    pub(super) fn change_checkout(&mut self, after: &Repository) {
        let recovery = &mut self.recovery;
        recovery.reviewing = false;
        recovery.set_aside(&mut self.paused_message);
        recovery.set_aside(&mut self.message);
        self.parents.clear();
        self.source = None;
        // Prefer a draft for the returning branch, even if its tip advanced.
        // This is just an ordering hint. Restoring always requires a choice.
        let current = context(after);
        recovery.selected = recovery
            .pending
            .iter()
            .position(|m| {
                m.context == current
                    || (after.branch.is_some()
                        && m.context.rsplit_once(" · ").map(|v| v.0)
                            == current.rsplit_once(" · ").map(|v| v.0))
            })
            .unwrap_or(0);
    }

    pub(crate) fn set_aside(&self) -> impl Iterator<Item = String> + '_ {
        self.recovery
            .pending
            .iter()
            .filter_map(CommitMessage::draft)
    }

    pub(crate) fn has_commit_draft(&self) -> bool {
        self.message.is_draft()
            || self.paused_message.is_draft()
            || !self.recovery.pending.is_empty()
    }

    // A cleared message can still need to remove its saved copy.
    pub(crate) fn pending_draft_write(&self) -> bool {
        self.recovery.file.is_some()
            && (self.recovery.due.is_some() || self.recovery.error.is_some())
    }

    pub(crate) fn reviewing_draft(&self) -> bool {
        self.recovery.reviewing
    }

    pub(super) fn record_context(&mut self, repo: &Repository) -> bool {
        let mut active = self.recovery.pending.iter().any(|m| m.edited);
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

    pub(crate) fn recover_message(
        &mut self,
        ctx: &Context,
        repo: &Repository,
        sync: &mut crate::sync::SyncView,
        enabled: bool,
    ) {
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
        let Some(saved) = recovery.pending.get(recovery.selected) else {
            return;
        };
        let current = context(repo);
        let mut next = false;
        TopBottomPanel::top("saved commit message").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        enabled,
                        Button::new(if saved.edited {
                            "Review draft"
                        } else {
                            "Review saved draft"
                        }),
                    )
                    .clicked()
                {
                    recovery.reviewing = true;
                }
                if recovery.pending.len() > 1 {
                    next = ui
                        .button(format!(
                            "Next draft  {}/{}",
                            recovery.selected + 1,
                            recovery.pending.len()
                        ))
                        .clicked();
                }
                let label = format!("From {}   →   {current}", saved.context);
                ui.add(Label::new(&label).truncate()).on_hover_text(label);
            });
        });
        if next {
            recovery.selected = (recovery.selected + 1) % recovery.pending.len();
            ctx.request_repaint();
            return;
        }
        if !enabled || !recovery.reviewing {
            return;
        }
        let mut restore = false;
        let mut discard = false;
        let mut keep = false;
        let ordinary = self.snapshot.is_some()
            && self.parents.is_empty()
            && self.source.is_none()
            && self.replay.is_none();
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
                    saved.context, current
                ));
                ui.separator();
                ui.label(&saved.summary);
                ui.label(&saved.description);
                ui.separator();
                // Keep the action IDs stable even if the checkout finishes
                // loading between pointer press and release.
                ui.scope(|ui| {
                    if self.snapshot.is_none() {
                        sheet::note(
                            ui,
                            self.error
                                .as_deref()
                                .unwrap_or("Checking the current checkout…"),
                        );
                    } else if !ordinary {
                        sheet::note(ui, "Finish the current operation before restoring a draft.");
                    } else {
                        if replacing {
                            ui.colored_label(
                                AMBER,
                                "Restoring replaces the text currently in the commit fields.",
                            );
                        }
                        sheet::note(
                            ui,
                            "Restoring fills the message and resets the action to local commit. Nothing is submitted.",
                        );
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    // Reserve Restore's slot so Keep and Discard cannot
                    // inherit another button's click or change places.
                    ui.scope(|ui| {
                        if !ordinary {
                            ui.set_invisible();
                        }
                        let button = sheet::action(
                            ui,
                            if replacing {
                                "Replace current text"
                            } else if saved.edited {
                                "Use here"
                            } else {
                                "Restore draft"
                            },
                        );
                        restore = ordinary && button.clicked();
                    });
                    keep = ui.button("Keep aside").clicked();
                    discard = ui
                        .button(if saved.edited {
                            "Discard draft"
                        } else {
                            "Discard saved draft"
                        })
                        .clicked();
                });
            },
        );
        if close || restore || discard || keep {
            recovery.reviewing = false;
        }
        if restore || discard {
            let saved = recovery.pending.remove(recovery.selected);
            let candidate = CommitMessage {
                edited: true,
                refocus: true,
                context: current,
                ..saved.clone()
            };
            let next = if restore { &candidate } else { &self.message };
            if recovery.file.is_some()
                && let Err(error) = recovery.save(&[next, &self.paused_message])
            {
                recovery.pending.insert(recovery.selected, saved);
                recovery.error = Some(error.to_string());
            } else {
                recovery.selected = 0;
                if restore {
                    self.message = candidate;
                    self.open = true;
                    sync.reset_commit();
                }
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
                && !changes.recovery.pending.iter().any(|m| m.edited)
                && !changes.pending_draft_write()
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
    fn keep_aside_cannot_turn_into_restore_or_discard_during_a_checkout_read() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let repo = Arc::new(Repository::open(dir.path()).unwrap());
        let snapshot = Arc::new(repo.working_changes().unwrap());
        for (ready, editing) in [(false, false), (true, false), (false, true), (true, true)] {
            let ctx = Context::default();
            crate::setup(&ctx);
            let mut sync = crate::sync::SyncView::new(&repo);
            let mut changes = Changes::default();
            if editing {
                changes.message.summary = "In progress".into();
                changes.message.edited = true;
            }
            let before = changes.message_draft();
            changes.recovery.pending.push(CommitMessage {
                summary: "Saved draft".into(),
                context: context(&repo),
                ..Default::default()
            });
            changes.recovery.reviewing = true;
            let mut frame = |loaded: bool, events| {
                changes.snapshot = loaded.then(|| snapshot.clone());
                ctx.run(
                    RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        changes.recover_message(ctx, &repo, &mut sync, true);
                    },
                )
            };
            for _ in 0..3 {
                frame(ready, vec![]);
            }
            let pos = frame(ready, vec![])
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == "Keep aside" => {
                        Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                    }
                    _ => None,
                })
                .unwrap();
            let pointer = |pressed| {
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]
            };
            frame(ready, pointer(true));
            frame(!ready, pointer(false));
            assert_eq!(
                changes.message_draft(),
                before,
                "Keep aside restored the draft"
            );
            assert_eq!(
                changes.recovery.pending.len(),
                1,
                "Keep aside discarded the draft"
            );
            assert!(!changes.reviewing_draft());
        }
    }

    #[test]
    fn only_a_confirmed_commit_of_the_same_review_can_clear_the_live_text() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let repo = Repository::open(dir.path()).unwrap();
        let snapshot = Arc::new(repo.working_changes().unwrap());
        let submitted = CommitMessage {
            summary: "Same summary".into(),
            description: "Submitted".into(),
            context: context(&repo),
            edited: true,
            ..Default::default()
        };
        let mut changes = Changes {
            snapshot: Some(snapshot.clone()),
            message: submitted.clone(),
            paused_message: CommitMessage {
                context: "other · 12345678".into(),
                ..submitted.clone()
            },
            ..Default::default()
        };
        let write = |created: Option<String>, snapshot| Write::Commit {
            snapshot,
            summary: submitted.summary.clone(),
            description: submitted.description.clone(),
            context: submitted.context.clone(),
            route: None,
            created,
            receipt: None,
        };
        let unconfirmed = write(None, snapshot.clone());
        assert!(unconfirmed.reconcile_commit(&mut changes).is_none());
        let mut uncertain_merge = Changes {
            snapshot: Some(snapshot.clone()),
            parents: vec!["first".into(), "second".into()],
            message: submitted.clone(),
            paused_message: changes.paused_message.clone(),
            ..Default::default()
        };
        unconfirmed.reconcile_commit(&mut uncertain_merge);
        uncertain_merge.sync_message(&snapshot);
        assert_eq!(uncertain_merge.message.context, "other · 12345678");
        assert!(uncertain_merge.recovery.pending == [submitted.clone()]);
        let earlier = write(repo.head.clone(), Arc::new((*snapshot).clone()));
        earlier.reconcile_commit(&mut changes);
        assert!(changes.message == submitted && changes.paused_message.is_draft());
        let confirmed = write(repo.head.clone(), snapshot);
        changes.message.description.push_str("\nNewer line");
        confirmed.reconcile_commit(&mut changes);
        assert_eq!(changes.message.description, "Submitted\nNewer line");
        changes.message = changes.paused_message.clone();
        confirmed.reconcile_commit(&mut changes);
        assert!(changes.message == changes.paused_message && changes.paused_message.is_draft());
        changes.message = submitted;
        confirmed.reconcile_commit(&mut changes);
        assert_eq!(changes.message.context, "other · 12345678");
        assert!(changes.paused_draft().is_none());
    }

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
