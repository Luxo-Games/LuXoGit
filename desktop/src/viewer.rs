//! Each tab owns its full-file reader, editable copy, and pending disk I/O.
mod color;
use crate::{Job, Session, theme::*};
use eframe::egui::*;
use luxogit_core::{ChangeSide, Repository, WorkingChanges, file::Snapshot};
use std::{path::PathBuf, sync::Arc};

pub struct Viewer {
    repo: Arc<Repository>,
    path: PathBuf,
    source: String,
    document: Option<Snapshot>,
    draft: String,
    warning: Option<String>,
    load: Option<Job<Snapshot>>,
    save: Option<Job<Snapshot>>,
    close_after_save: bool,
    confirm: bool,
    saved: bool,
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
            load: Some(load),
            save: None,
            close_after_save: false,
            confirm: false,
            saved: false,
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

    pub fn dirty(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|d| d.editable() && (!d.exists() || d.text() != self.draft))
    }

    pub fn saving(&self) -> bool {
        self.save.is_some()
    }

    fn write(&mut self, ctx: &Context, close: bool) {
        let Some(document) = self.document.clone() else {
            return;
        };
        if !self.dirty() || self.saving() {
            return;
        }
        let repo = self.repo.clone();
        let draft = self.draft.clone();
        self.close_after_save = close;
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
                    session.changes.refresh(ctx, &session.repo);
                    if self.close_after_save {
                        return true;
                    }
                }
                Err(error) => self.warning = Some(error.to_string()),
            }
        }
        false
    }

    fn contents(&mut self, ui: &mut Ui) {
        if let Some(warning) = &self.warning {
            ui.colored_label(AMBER, warning);
        }
        if self.load.is_some() {
            ui.spinner();
            return;
        }
        let Some(doc) = self.document.as_ref() else {
            return;
        };
        let editable = doc.editable();
        let dirty = self.dirty();
        let saving = self.saving();
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            if editable {
                let branch = self
                    .repo
                    .branch
                    .as_deref()
                    .map(|b| b.trim_start_matches("refs/heads/"))
                    .unwrap_or("detached HEAD");
                ui.colored_label(TEAL, format!("Working copy · {branch}"));
                if saving {
                    ui.spinner();
                    ui.label("Saving…");
                } else {
                    if dirty {
                        ui.colored_label(AMBER, "Unsaved edits");
                    } else if self.saved {
                        ui.colored_label(GREEN, "Saved to disk");
                    }
                    save = ui
                        .add_enabled(dirty, Button::new("Save"))
                        .on_hover_text("Save working copy · Ctrl+S")
                        .clicked()
                        || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
                }
            } else {
                ui.colored_label(BLUE, &self.source);
                let label = if doc.exists() {
                    "Edit working copy"
                } else {
                    "Create working copy"
                };
                if ui.button(label).clicked() {
                    let source = doc.clone();
                    let repo = self.repo.clone();
                    self.load = Some(Job::spawn(ui.ctx(), move || source.edit(&repo)));
                }
            }
        });
        ui.separator();
        let id = Id::new(("file-text", &self.repo.root, &self.path, editable));
        let height = (ui.available_height() - 34.0).max(85.0);
        let width = ui.available_width();
        let cursor = ScrollArea::both()
            .id_salt(id)
            .auto_shrink(false)
            .max_height(height)
            .show(ui, |ui| {
                let font = FontId::monospace(14.0);
                let line_height = ui.fonts_mut(|f| f.row_height(&font));
                let left = ui.cursor().min;
                let source: Vec<_> = doc.text().split('\n').collect();
                let digits = (source.len() + 1).to_string().len().max(3);
                let gutter = digits as f32 * 9.0 + 14.0;
                let first = ((ui.clip_rect().top() - left.y) / line_height).max(0.0) as usize;
                let end = first + (height / line_height).ceil() as usize + 3;
                let cursor = ui
                    .horizontal_top(|ui| {
                        ui.add_space(gutter);
                        let mut fixed;
                        let mut layout = |ui: &Ui, value: &dyn TextBuffer, _: f32| {
                            ui.painter()
                                .layout_job(color::layout(value.as_str(), &font))
                        };
                        let input = if editable && !saving {
                            TextEdit::multiline(&mut self.draft)
                        } else {
                            fixed = if editable {
                                self.draft.as_str()
                            } else {
                                doc.text()
                            };
                            TextEdit::multiline(&mut fixed)
                        };
                        let output = input
                            .id(id)
                            .code_editor()
                            .frame(false)
                            .margin(0.0)
                            .layouter(&mut layout)
                            .desired_rows(1)
                            .desired_width((width - gutter - 16.0).max(80.0))
                            .show(ui);
                        let primary = output
                            .cursor_range
                            .or_else(|| output.state.cursor.range(&output.galley))
                            .map(|r| r.primary)
                            .unwrap_or_default();
                        output.galley.layout_from_cursor(primary)
                    })
                    .inner;
                for (i, line) in self.draft.split('\n').enumerate().take(end).skip(first) {
                    let pos = left + vec2(gutter - 10.0, i as f32 * line_height);
                    let changed = editable && source.get(i).copied() != Some(line);
                    if i == cursor.row {
                        ui.painter().rect_filled(
                            Rect::from_min_size(
                                pos2(left.x, pos.y),
                                vec2(gutter - 2.0, line_height),
                            ),
                            2.0,
                            SELECTED,
                        );
                    }
                    let ink = if changed {
                        GREEN
                    } else if i == cursor.row {
                        TEXT
                    } else {
                        MUTED
                    };
                    ui.painter().text(
                        pos,
                        Align2::RIGHT_TOP,
                        (i + 1).to_string(),
                        font.clone(),
                        ink,
                    );
                    if changed {
                        ui.painter()
                            .vline(pos.x + 5.0, pos.y..=pos.y + line_height, (2.0, GREEN));
                    }
                }
                cursor
            })
            .inner;
        ui.separator();
        let kind = match self
            .path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "rs" => "Rust",
            "css" => "CSS",
            "toml" => "TOML",
            "md" => "Markdown",
            _ => "Text",
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Ln {}, Col {}", cursor.row + 1, cursor.column + 1))
                    .monospace()
                    .color(MUTED),
            );
            ui.colored_label(MUTED, format!("UTF-8 · {kind}"));
        });
        if save {
            self.write(ui.ctx(), false);
        }
    }

    fn window(&mut self, ctx: &Context) -> bool {
        let mut open = true;
        let escape =
            !self.confirm && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let size = ctx.content_rect().size();
        let id = Id::new(("file-viewer", &self.repo.root));
        Window::new(self.path.display().to_string())
            .id(id)
            .collapsible(false)
            .open(&mut open)
            .default_pos(ctx.content_rect().min + vec2(45.0, 100.0))
            .default_size(vec2(
                (size.x - 330.0).clamp(360.0, 920.0),
                (size.y - 200.0).max(190.0),
            ))
            .show(ctx, |ui| self.contents(ui));
        if self.confirm {
            let mut close = false;
            let reply = Modal::new(id.with("unsaved")).show(ctx, |ui| {
                ui.heading("Save edits before closing?");
                ui.label(self.path.display().to_string());
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Keep editing").clicked() {
                        self.confirm = false;
                    }
                    if ui.button("Discard edits").clicked() {
                        close = true;
                    }
                    if ui.button("Save and close").clicked() {
                        self.write(ctx, true);
                    }
                });
            });
            if reply.should_close() {
                self.confirm = false;
            }
            return close;
        }
        if (!open || escape) && !self.saving() {
            if !self.dirty() {
                return true;
            }
            self.confirm = true;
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
    if !view.poll(ctx, session) && !view.window(ctx) {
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
