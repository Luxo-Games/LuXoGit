//! Each tab owns its full-file reader, editable copy, and pending disk I/O.
mod color;
mod marks;
pub(crate) use marks::Marks;
mod pane;
mod recovery;
mod restore;
use crate::accounts::sheet;
use crate::{Job, Session, theme::*};
use eframe::egui::*;
use luxogit_core::{ChangeSide, Repository, WorkingChanges, file::Snapshot};
use std::{path::PathBuf, sync::Arc};

pub enum NextFile {
    History(usize),
    Changes(PathBuf, ChangeSide),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Diff,
    FullFile,
}

pub struct Viewer {
    repo: Arc<Repository>,
    path: PathBuf,
    source: String,
    side: Option<ChangeSide>,
    mode: Mode,
    next: Option<NextFile>,
    document: Option<Snapshot>,
    draft: String,
    warning: Option<String>,
    recovery: recovery::Recovery,
    restore: restore::Restore,
    load: Option<Job<Snapshot>>,
    disk: Option<Job<Snapshot>>,
    save: Option<Job<Snapshot>>,
    close_after_save: bool,
    confirm: bool,
    saved: bool,
    focus: bool,
    changed: Vec<bool>,
}

impl Viewer {
    fn new(repo: &Arc<Repository>, path: PathBuf, source: String, load: Job<Snapshot>) -> Self {
        Self {
            load: Some(load),
            ..Self::empty(repo, path, source)
        }
    }

    fn empty(repo: &Arc<Repository>, path: PathBuf, source: String) -> Self {
        Self {
            repo: repo.clone(),
            path,
            source,
            side: None,
            mode: Mode::Diff,
            next: None,
            document: None,
            draft: String::new(),
            warning: None,
            recovery: Default::default(),
            restore: Default::default(),
            load: None,
            disk: None,
            save: None,
            close_after_save: false,
            confirm: false,
            saved: false,
            focus: false,
            changed: vec![],
        }
    }

    pub(super) fn suspend(&mut self) {
        if self.dirty() || self.saving() {
            return;
        }
        // Keep the selected viewer mode. On reopen, follow_selection
        // asks the new session for the file once its list has loaded.
        *self = Self {
            side: self.side,
            mode: self.mode,
            ..Self::empty(
                &self.repo,
                std::mem::take(&mut self.path),
                std::mem::take(&mut self.source),
            )
        };
    }

    pub fn changes(
        ctx: &Context,
        repo: &Arc<Repository>,
        seen: Arc<WorkingChanges>,
        path: PathBuf,
        side: ChangeSide,
    ) -> Self {
        let copy = repo.clone();
        let file = path.clone();
        let source = if side == ChangeSide::Staged {
            "Staged · read-only"
        } else {
            "Working copy"
        };
        let mut view = Self::new(
            repo,
            path,
            source.into(),
            Job::spawn(ctx, move || copy.change_file(&seen, &file, side)),
        );
        view.side = Some(side);
        view
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn dirty(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|d| d.editable() && (!d.exists() || d.text() != self.draft))
    }

    pub fn saving(&self) -> bool {
        self.save.is_some() || self.recovery.busy().is_some() || self.restore.writing()
    }

    pub(super) fn loading_or_saving(&self) -> bool {
        self.load.is_some() || self.saving()
    }

    pub fn busy(&self) -> bool {
        self.dirty()
            || self.saving()
            || self.confirm
            || self.recovery.reviewing()
            || self.restore.open()
    }

    pub(super) fn check_disk(&mut self, ctx: &Context) {
        if let Some(doc) = self.document.as_ref().filter(|doc| doc.editable()) {
            let loaded = doc.clone();
            let repo = self.repo.clone();
            self.disk = Some(Job::spawn(ctx, move || loaded.edit(&repo)));
        }
    }

    pub(super) fn check_staged(&mut self, ctx: &Context, status: &Arc<WorkingChanges>) {
        if self.side == Some(ChangeSide::Staged)
            && self.document.as_ref().is_some_and(|doc| !doc.editable())
        {
            let repo = self.repo.clone();
            let path = self.path.clone();
            let seen = status.clone();
            self.disk = Some(Job::spawn(ctx, move || {
                repo.change_file(&seen, &path, ChangeSide::Staged)
            }));
        }
    }

    pub fn defer_switch(&mut self, next: NextFile) -> bool {
        if !self.busy() {
            return false;
        }
        if self.dirty() && !self.saving() && !self.recovery.reviewing() {
            self.next = Some(next);
            self.confirm = true;
        }
        true
    }

    fn write(&mut self, ctx: &Context, close: bool) {
        let Some(document) = self.document.clone() else {
            return;
        };
        if !self.dirty() || self.saving() || self.recovery.reviewing() {
            return;
        }
        let repo = self.repo.clone();
        let draft = self.draft.clone();
        self.close_after_save = close;
        self.recovery.clear_notice();
        self.warning = None;
        self.confirm = false;
        self.disk = None;
        self.save = Some(Job::spawn(ctx, move || document.save(&repo, &draft)));
    }

    fn poll(&mut self, ctx: &Context, session: &mut Session) -> bool {
        if let Some(result) = self.disk.as_ref().and_then(Job::poll) {
            self.disk = None;
            // Check for edits at delivery, including keys typed during the read.
            if let Some(loaded) = &self.document {
                match result {
                    Ok(fresh) if loaded.text() == fresh.text()
                        && loaded.crlf() == fresh.crlf()
                        && loaded.working_path() == fresh.working_path() => {}
                    Ok(fresh) if !self.busy() => {
                        self.draft = fresh.text().into();
                        self.document = Some(fresh);
                        self.saved = false;
                        self.warning = None;
                        self.changed.clear();
                    }
                    Ok(_) => self.warning = Some("File changed on disk. Your draft is still open. Review disk changes before saving.".into()),
                    Err(error) => self.warning = Some(format!("Could not verify this file. {error}")),
                }
            }
        }
        if let Some(result) = self.load.as_ref().and_then(Job::poll) {
            self.load = None;
            match result {
                Ok(doc) => {
                    self.draft = doc.text().into();
                    self.focus = true;
                    let id = Id::new(("file-text", &self.repo.root, &self.path, doc.editable()));
                    let mut state = text_edit::TextEditState::default();
                    state
                        .cursor
                        .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(0))));
                    state.store(ctx, id);
                    self.document = Some(doc);
                    self.warning = None;
                }
                Err(error) => self.warning = Some(error.to_string()),
            }
        }
        if let Some(result) = self.save.as_ref().and_then(Job::poll) {
            self.save = None;
            match result {
                Ok(doc) => {
                    self.document = Some(doc);
                    self.saved = true;
                    self.changed.clear();
                    session.changes.refresh(ctx, &session.repo);
                    if self.close_after_save {
                        return true;
                    }
                }
                Err(error) => {
                    self.close_after_save = false;
                    self.next = None;
                    self.warning = Some(format!("Save failed. Your draft is still open. {error}"));
                }
            }
        }
        self.recovery.poll(&mut self.warning);
        if self.restore.poll() {
            session.changes.refresh(ctx, &session.repo);
        }
        false
    }

    fn window(&mut self, ui: &mut Ui, session: &mut Session) -> bool {
        let context = ui.ctx().clone();
        let ctx = &context;
        let id = Id::new(("file-viewer", &self.repo.root));
        let escape = ui.is_enabled()
            && !self.confirm
            && !self.recovery.reviewing()
            && !self.restore.open()
            && !Popup::is_any_open(ctx)
            && ctx.memory(|m| m.top_modal_layer().is_none())
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if self.recovery.reviewing() || self.confirm || self.restore.open() {
            ui.disable();
        }
        let close = self.contents(ui, ui.max_rect(), session);
        if self.restore.open() {
            self.restore.show(ctx, id, &session.repo, &self.path);
            return false;
        }
        if self.recovery.reviewing() {
            if self.review_reload(ctx, id) {
                session.changes.refresh(ctx, &session.repo);
            }
            return false;
        }
        if self.confirm {
            let mut discard = false;
            let dismissed = sheet::show(
                ctx,
                "unsaved viewer",
                "Working copy",
                if self.next.is_some() {
                    "Save edits before switching files?"
                } else {
                    "Save edits before closing?"
                },
                |ui| {
                    sheet::path(ui, &self.path.display().to_string());
                    sheet::note(
                        ui,
                        "Saving updates the working file. Staged changes stay as they are.",
                    );
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(Button::new("Keep editing").frame(false)).clicked() {
                            self.confirm = false;
                            self.next = None;
                            self.focus = true;
                        }
                        if ui
                            .button(RichText::new("Discard edits").color(CORAL))
                            .clicked()
                        {
                            discard = true;
                        }
                        if primary(
                            ui,
                            if self.next.is_some() {
                                "Save and switch"
                            } else {
                                "Save and close"
                            },
                        )
                        .clicked()
                        {
                            self.write(ctx, true);
                        }
                    });
                },
            );
            if dismissed {
                self.confirm = false;
                self.next = None;
                self.focus = true;
            }
            return discard;
        }
        if (close || escape) && !self.saving() {
            if !self.dirty() {
                return true;
            }
            self.confirm = true;
            ctx.request_repaint();
        }
        false
    }
}

/// Apply file-list actions after drawing the workspace. A pending read is
/// owned by its file, so an older job can never replace a newer selection.
pub fn follow_selection(ctx: &Context, session: &mut Session) {
    let active = session.viewer.as_ref();
    if active.is_some_and(Viewer::busy) {
        return;
    }
    // A resumed commit can be on a later page. Keep its empty viewer
    // until the new inspector can load the bookmarked file.
    if session.seeking()
        && active.is_some_and(|v| v.side.is_none() && v.document.is_none() && v.load.is_none())
    {
        return;
    }
    let mode = active.map(|v| v.mode).unwrap_or_default();
    let changes = active.filter(|v| v.side.is_some());
    if session.changes.editor.is_some() || session.branches.review.is_some() {
        session.viewer = None;
    } else if session.changes.open {
        if let Some((seen, (path, side), mode)) =
            session.changes.viewer_target(changes.map(|v| v.mode))
        {
            if active.is_none_or(|v| {
                v.path != path || v.side != Some(side) || !Arc::ptr_eq(&v.repo, &session.repo)
            }) {
                let mut next = Viewer::changes(ctx, &session.repo, seen, path, side);
                next.mode = mode;
                session.viewer = Some(next);
                ctx.request_repaint();
            }
        } else if changes.is_none() || !session.changes.refreshing_file() {
            session.viewer = None;
        }
    } else if !session.showing_details() || changes.is_some() {
        session.viewer = None;
    } else if let Some((id, path)) = session.inspector.as_mut().and_then(|i| i.take_file()) {
        let repo = session.repo.clone();
        let source = format!("Commit {} · read-only", &id[..8]);
        let file = path.clone();
        let revision = id.clone();
        let mut next = Viewer::new(
            &session.repo,
            path,
            source,
            Job::spawn(ctx, move || repo.commit_file(&id, &file)),
        );
        next.mode = mode;
        next.restore.revision = Some(revision);
        session.viewer = Some(next);
        ctx.request_repaint();
    } else if session.inspector.as_ref().is_some_and(|i| !i.has_file()) {
        session.viewer = None;
    }
}

pub fn show(ui: &mut Ui, session: &mut Session) {
    let Some(mut view) = session.viewer.take() else {
        return;
    };
    if !view.poll(ui.ctx(), session) && !view.window(ui, session) {
        session.viewer = Some(view);
        return;
    }
    let ctx = ui.ctx();
    match view.next {
        Some(NextFile::Changes(path, side)) => {
            session
                .changes
                .open_file(ctx, &session.repo, (path, side), view.mode)
        }
        Some(NextFile::History(index)) => {
            if let Some(inspector) = &mut session.inspector {
                inspector.open_index(ctx, index);
                follow_selection(ctx, session);
                if let Some(next) = &mut session.viewer {
                    next.mode = view.mode;
                }
            }
        }
        None => {}
    }
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn display(ctx: &Context, tab: &mut Session) {
        CentralPanel::default().show(ctx, |ui| show(ui, tab));
    }

    fn frame(ctx: &Context, tab: &mut Session, key: Option<(Key, Modifiers)>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1160.0, 720.0))),
            events: key
                .into_iter()
                .map(|(key, modifiers)| Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat: false,
                    physical_key: None,
                })
                .collect(),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| display(ctx, tab));
    }

    fn wait(ctx: &Context, tab: &mut Session) {
        let started = Instant::now();
        loop {
            frame(ctx, tab, None);
            let viewer = tab.viewer.as_ref().unwrap();
            assert!(viewer.warning.is_none(), "{:?}", viewer.warning);
            if viewer.load.is_none() && !viewer.saving() {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn unicode_selection_tracks_the_caret_and_survives_copy_and_undo() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let path = PathBuf::from("editor.rs");
        let text = "fn\n雪é\n";
        fs::write(dir.path().join(&path), text).unwrap();
        let ctx = Context::default();
        ctx.set_os(os::OperatingSystem::Mac);
        crate::theme::setup(&ctx);
        let mut tab = Session::open(dir.path().into()).unwrap();
        let changes = tab.repo.working_changes().unwrap();
        tab.viewer = Some(Viewer::changes(
            &ctx,
            &tab.repo,
            Arc::new(changes),
            path.clone(),
            ChangeSide::Unstaged,
        ));
        tab.viewer.as_mut().unwrap().mode = Mode::FullFile;
        wait(&ctx, &mut tab);
        let id = Id::new(("file-text", &tab.repo.root, &path, true));
        let mut state = TextEdit::load_state(&ctx, id).unwrap();
        state.cursor.set_char_range(Some(text::CCursorRange::two(
            text::CCursor::new(3),
            text::CCursor::new(5),
        )));
        state.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        let input = |event| RawInput {
            events: vec![event],
            ..Default::default()
        };
        let output = ctx.run(input(Event::Copy), |ctx| display(ctx, &mut tab));
        assert!(
            output
                .platform_output
                .commands
                .iter()
                .any(|cmd| matches!(cmd,OutputCommand::CopyText(s) if s=="雪é"))
        );
        assert!(output.shapes.iter().any(
            |item| matches!(&item.shape, Shape::Text(line) if line.galley.text()=="Ln 2, Col 3")
        ));
        let _ = ctx.run(input(Event::Paste("true".into())), |ctx| {
            display(ctx, &mut tab)
        });
        assert_eq!(tab.viewer.as_ref().unwrap().draft, "fn\ntrue\n");
        frame(
            &ctx,
            &mut tab,
            Some((Key::Z, Modifiers::MAC_CMD | Modifiers::COMMAND)),
        );
        assert_eq!(tab.viewer.as_ref().unwrap().draft, text);
    }

    #[test]
    fn closing_releases_clean_text_and_reopens_the_file_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let path = PathBuf::from("notes.txt");
        fs::write(dir.path().join(&path), "Before\n".repeat(8192)).unwrap();
        let ctx = Context::default();
        crate::theme::setup(&ctx);
        let mut tab = Session::open(dir.path().into()).unwrap();
        let update = |tab: &mut Session| {
            let status = crate::changes::Changes::read(&tab.repo, None).unwrap();
            tab.changes.update(&ctx, &tab.repo, status);
            follow_selection(&ctx, tab);
            wait(&ctx, tab);
        };
        tab.changes.open = true;
        tab.changes.open_file(
            &ctx,
            &tab.repo,
            (path.clone(), ChangeSide::Unstaged),
            Mode::FullFile,
        );
        update(&mut tab);
        assert_eq!(tab.viewer.as_ref().unwrap().draft.len(), 7 * 8192);
        tab.suspend();
        if let Some(view) = &tab.viewer {
            assert!(view.document.is_none() && view.load.is_none());
            assert_eq!(view.draft.capacity(), 0);
        }

        fs::write(dir.path().join(&path), "After\n").unwrap();
        let mut fresh = Session::open(dir.path().into()).unwrap();
        fresh.restore(&ctx, &mut tab);
        update(&mut fresh);
        let view = fresh.viewer.as_mut().unwrap();
        assert!(view.mode == Mode::FullFile);
        assert_eq!(view.draft, "After\n");
        view.draft.push_str("Unsaved\n");
        fresh.suspend();
        assert_eq!(fresh.viewer.as_ref().unwrap().draft, "After\nUnsaved\n");
    }

    #[test]
    fn dirty_draft_survives_escape_and_keyboard_save_only_updates_disk() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let path = PathBuf::from("toolbar.txt");
        fs::write(dir.path().join(&path), "Print\n").unwrap();
        let ctx = Context::default();
        ctx.set_os(os::OperatingSystem::Mac);
        crate::theme::setup(&ctx);
        let mut tab = Session::open(dir.path().into()).unwrap();
        let changes = tab.repo.working_changes().unwrap();
        tab.viewer = Some(Viewer::changes(
            &ctx,
            &tab.repo,
            Arc::new(changes),
            path.clone(),
            ChangeSide::Unstaged,
        ));
        tab.viewer.as_mut().unwrap().mode = Mode::FullFile;
        wait(&ctx, &mut tab);
        let viewer = tab.viewer.as_mut().unwrap();
        viewer.draft.push_str("Share\n");
        assert!(viewer.dirty());
        frame(&ctx, &mut tab, Some((Key::Escape, Modifiers::NONE)));
        frame(&ctx, &mut tab, None);
        let viewer = tab.viewer.as_mut().unwrap();
        assert!(viewer.confirm);
        assert_eq!(viewer.draft, "Print\nShare\n");
        viewer.confirm = false;
        frame(&ctx, &mut tab, None);
        frame(
            &ctx,
            &mut tab,
            Some((Key::S, Modifiers::MAC_CMD | Modifiers::COMMAND)),
        );
        wait(&ctx, &mut tab);
        assert!(!tab.viewer.as_ref().unwrap().dirty());
        assert_eq!(
            fs::read_to_string(dir.path().join(&path)).unwrap(),
            "Print\nShare\n"
        );
        assert!(
            tab.repo
                .working_changes()
                .unwrap()
                .files
                .iter()
                .any(|f| f.path == path && f.staged.is_none())
        );
    }
}
