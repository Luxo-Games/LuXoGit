//! Each tab owns its full-file reader, editable copy, and pending disk I/O.
mod color;
mod pane;
mod recovery;
use crate::accounts::sheet;
use crate::{Job, Session, theme::*};
use eframe::egui::*;
use luxogit_core::{ChangeSide, Repository, WorkingChanges, file::Snapshot};
use std::{path::PathBuf, sync::Arc};

/// Remember the actual split pane after resizing and sidebar layout. The
/// editor is painted above the disabled workspace so tabs stay accessible.
pub fn reserve(ui: &Ui, pane: Rect, session: &Session) {
    let area = ui.max_rect();
    let mut bounds = pane;
    if bounds.width() < 470. {
        bounds.max.x = area.right();
        if bounds.width() < 470. {
            bounds.min.x = area.left();
        }
    }
    if bounds.height() < 260. {
        bounds.max.y = area.bottom();
    }
    ui.ctx()
        .data_mut(|d| d.insert_temp(Id::new(("viewer bounds", &session.repo.root)), bounds));
}

pub struct Viewer {
    repo: Arc<Repository>,
    path: PathBuf,
    source: String,
    document: Option<Snapshot>,
    draft: String,
    warning: Option<String>,
    recovery: recovery::Recovery,
    load: Option<Job<Snapshot>>,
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
            repo: repo.clone(),
            path,
            source,
            document: None,
            draft: String::new(),
            warning: None,
            recovery: Default::default(),
            load: Some(load),
            save: None,
            close_after_save: false,
            confirm: false,
            saved: false,
            focus: false,
            changed: vec![],
        }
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
        Self::new(
            repo,
            path,
            source.into(),
            Job::spawn(ctx, move || copy.change_file(&seen, &file, side)),
        )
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
        self.save.is_some() || self.recovery.busy().is_some()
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
        self.save = Some(Job::spawn(ctx, move || document.save(&repo, &draft)));
    }

    fn poll(&mut self, ctx: &Context, session: &mut Session) -> bool {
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
                    self.warning = Some(format!("Save failed. Your draft is still open. {error}"));
                }
            }
        }
        self.recovery.poll(&mut self.warning);
        false
    }

    fn window(&mut self, ctx: &Context, session: &mut Session) -> bool {
        let id = Id::new(("file-viewer", &self.repo.root));
        let bounds = ctx
            .data(|d| d.get_temp::<Rect>(Id::new(("viewer bounds", &self.repo.root))))
            .unwrap_or_else(|| ctx.content_rect());
        let escape = !self.confirm
            && !self.recovery.reviewing()
            && !Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let close = Area::new(id)
            .order(Order::Middle)
            .movable(false)
            .sense(Sense::hover())
            .constrain(false)
            .fade_in(false)
            .fixed_pos(bounds.min)
            .default_size(bounds.size())
            .show(ctx, |ui| {
                ui.set_clip_rect(bounds);
                ui.set_min_size(bounds.size());
                if self.recovery.reviewing() || self.confirm {
                    ui.disable();
                }
                self.contents(ui, bounds)
            })
            .inner;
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
                "Save edits before closing?",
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
                            self.focus = true;
                        }
                        if ui
                            .button(RichText::new("Discard edits").color(CORAL))
                            .clicked()
                        {
                            discard = true;
                        }
                        if primary(ui, "Save and close").clicked() {
                            self.write(ctx, true);
                        }
                    });
                },
            );
            if dismissed {
                self.confirm = false;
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

pub fn show(ctx: &Context, session: &mut Session) {
    if let Some((id, path)) = session.inspector.as_mut().and_then(|i| i.take_file())
        && session.viewer.is_none()
    {
        let repo = session.repo.clone();
        let source = format!("Commit {} · read-only", &id[..8]);
        let file = path.clone();
        session.viewer = Some(Viewer::new(
            &session.repo,
            path,
            source,
            Job::spawn(ctx, move || repo.commit_file(&id, &file)),
        ));
    }
    let Some(mut view) = session.viewer.take() else {
        return;
    };
    if !view.poll(ctx, session) && !view.window(ctx, session) {
        session.viewer = Some(view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, Instant},
    };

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
        let _ = ctx.run(input, |ctx| show(ctx, tab));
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
        let output = ctx.run(input(Event::Copy), |ctx| show(ctx, &mut tab));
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
        let _ = ctx.run(input(Event::Text("true".into())), |ctx| show(ctx, &mut tab));
        assert_eq!(tab.viewer.as_ref().unwrap().draft, "fn\ntrue\n");
        frame(&ctx, &mut tab, Some((Key::Z, Modifiers::COMMAND)));
        assert_eq!(tab.viewer.as_ref().unwrap().draft, text);
    }

    #[test]
    fn dirty_draft_survives_escape_and_keyboard_save_only_updates_disk() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let path = PathBuf::from("toolbar.txt");
        fs::write(dir.path().join(&path), "Print\n").unwrap();
        let ctx = Context::default();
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
        frame(&ctx, &mut tab, Some((Key::S, Modifiers::COMMAND)));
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
