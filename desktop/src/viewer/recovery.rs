//! Recovery for editable working copies. A reload is read-only until the user
//! accepts the preview. Saving later still rechecks the exact displayed file.
use super::*;
use crate::{
    draft::{Versions, begin_export},
    workspace::pane,
};
use std::{
    io::{Error, Result},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Recovery {
    exporting: Option<Job<PathBuf>>,
    loading: Option<Job<Preview>>,
    preview: Option<Preview>,
    notice: Option<(String, Instant)>,
}

pub(super) enum Command {
    Copy,
    Export,
    Reload,
}

struct Preview {
    fresh: Snapshot,
    versions: Versions,
}

fn for_disk(text: &str, crlf: bool) -> String {
    if crlf {
        text.replace('\n', "\r\n")
    } else {
        text.to_owned()
    }
}

impl Preview {
    fn read(repo: &Repository, loaded: Snapshot, draft: String) -> Result<Self> {
        // Snapshot::edit checks the original checkout, path, size, encoding,
        // file type and unresolved index entries before returning any bytes.
        let fresh = loaded.edit(repo)?;
        if !fresh.exists() {
            return Err(Error::other(
                "There is no working file to reload. Your draft is still open.",
            ));
        }
        let old = if loaded.exists() {
            for_disk(loaded.text(), loaded.crlf())
        } else {
            String::new()
        };
        let new = for_disk(fresh.text(), fresh.crlf());
        let note = if !loaded.exists() {
            Some("The file was absent when you started editing. It now exists on disk.")
        } else if loaded.crlf() != fresh.crlf() {
            Some("Reload adopts the line endings on disk. Undo restores the previous text.")
        } else {
            None
        };
        let versions = Versions::new(&old, &new, draft, new.clone(), note);
        Ok(Self { fresh, versions })
    }
}

impl Recovery {
    pub(super) fn busy(&self) -> Option<&'static str> {
        if self.exporting.is_some() {
            Some("Exporting draft…")
        } else if self.loading.is_some() {
            Some("Reading disk…")
        } else {
            None
        }
    }

    pub(super) fn reviewing(&self) -> bool {
        self.preview.is_some()
    }

    pub(super) fn notice(&self, ctx: &Context) -> Option<&str> {
        let (message, time) = self.notice.as_ref()?;
        let left = Duration::from_secs(5).checked_sub(time.elapsed())?;
        ctx.request_repaint_after(left);
        Some(message)
    }

    pub(super) fn clear_notice(&mut self) {
        self.notice = None;
    }

    pub(super) fn poll(&mut self, warning: &mut Option<String>) {
        if let Some(result) = self.exporting.as_ref().and_then(Job::poll) {
            self.exporting = None;
            match result {
                Ok(path) => {
                    self.notice = Some((
                        format!("Exported draft to {}", path.display()),
                        Instant::now(),
                    ))
                }
                Err(error) => {
                    *warning = Some(format!("Export failed. Your draft is still open. {error}"))
                }
            }
        }
        if let Some(result) = self.loading.as_ref().and_then(Job::poll) {
            self.loading = None;
            match result {
                Ok(preview) => self.preview = Some(preview),
                Err(error) => {
                    *warning = Some(format!("Reload failed. Your draft is unchanged. {error}"))
                }
            }
        }
    }
}

impl Viewer {
    pub(super) fn recover(&mut self, ctx: &Context, command: Command) {
        let Some(doc) = self.document.as_ref().filter(|d| d.editable()) else {
            return;
        };
        if self.confirm || self.saving() || self.recovery.reviewing() {
            return;
        }
        self.recovery.clear_notice();
        let draft = for_disk(&self.draft, doc.crlf());
        match command {
            Command::Copy => {
                ctx.copy_text(draft);
                self.recovery.notice = Some(("Draft copied".into(), Instant::now()));
            }
            Command::Export => self.recovery.exporting = begin_export(ctx, &self.path, draft),
            Command::Reload => {
                let repo = self.repo.clone();
                let loaded = doc.clone();
                self.recovery.loading =
                    Some(Job::spawn(ctx, move || Preview::read(&repo, loaded, draft)));
            }
        }
        ctx.request_repaint();
    }

    pub(super) fn recovery_actions(&mut self, ui: &mut Ui, area: Rect) {
        let mut row = pane(ui, area.shrink2(vec2(9., 0.)), "draft actions");
        row.add_enabled_ui(!self.saving() && !self.confirm, |ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.spacing_mut().button_padding = vec2(7., 4.);
            ui.horizontal_centered(|ui| {
                for (title, action, tip) in [
                    ("Copy draft", Command::Copy, "Copy all unsaved text"),
                    (
                        "Export draft",
                        Command::Export,
                        "Save a copy under a new name",
                    ),
                    (
                        "Reload from disk",
                        Command::Reload,
                        "Compare disk changes before replacing this draft",
                    ),
                ] {
                    let button = Button::new(
                        RichText::new(title)
                            .size(if area.width() < 365. { 11. } else { 12. })
                            .color(INK),
                    )
                    .fill(PANEL)
                    .stroke((1., Color32::from_rgb(73, 82, 96)))
                    .wrap_mode(TextWrapMode::Extend);
                    if ui.add(button).on_hover_text(tip).clicked() {
                        self.recover(ui.ctx(), action);
                    }
                }
            });
        });
    }

    pub(super) fn review_reload(&mut self, ctx: &Context, id: Id) -> bool {
        let Some(preview) = &mut self.recovery.preview else {
            return false;
        };
        let response =
            sheet::modal(ctx, id.with("reload file")).show(ctx, |ui| preview.versions.show(ui));
        if response.inner {
            let preview = self.recovery.preview.take().unwrap();
            self.replace_from_disk(ctx, preview.fresh);
            return true;
        }
        if response.should_close() {
            self.recovery.preview = None;
            self.focus = true;
        }
        false
    }

    fn replace_from_disk(&mut self, ctx: &Context, fresh: Snapshot) {
        let id = Id::new(("file-text", &self.repo.root, &self.path, true));
        let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
        let start = text::CCursorRange::one(text::CCursor::new(0));
        let mut undo = state.undoer();
        undo.add_undo(&(
            state.cursor.char_range().unwrap_or(start),
            std::mem::take(&mut self.draft),
        ));
        state.set_undoer(undo);
        state.cursor.set_char_range(Some(start));
        state.store(ctx, id);
        self.draft = fresh.text().into();
        self.disk = None;
        self.document = Some(fresh);
        self.warning = None;
        self.close_after_save = false;
        self.focus = true;
        self.saved = false;
        self.changed.clear();
        self.recovery.notice = Some((
            "Reloaded from disk · Undo restores your text".into(),
            Instant::now(),
        ));
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn settle(ctx: &Context, viewer: &mut Viewer, tab: &mut Session) {
        let start = Instant::now();
        while viewer.load.is_some() || viewer.saving() {
            assert!(
                !viewer.poll(ctx, tab),
                "A failed save and close must leave the editor open"
            );
            assert!(start.elapsed() < Duration::from_secs(12));
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    #[test]
    fn external_edit_preserves_draft_through_copy_preview_and_reload() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let file = PathBuf::from("toolbar.txt");
        let path = dir.path().join(&file);
        fs::write(&path, "Print\r\n").unwrap();
        let ctx = Context::default();
        setup(&ctx);
        let mut tab = Session::open(dir.path().into()).unwrap();
        let changes = tab.repo.working_changes().unwrap();
        let mut view = Viewer::changes(
            &ctx,
            &tab.repo,
            Arc::new(changes),
            file.clone(),
            ChangeSide::Unstaged,
        );
        view.mode = Mode::FullFile;
        settle(&ctx, &mut view, &mut tab);
        view.draft.push_str("Share\n");
        fs::write(&path, "Disk version\r\n").unwrap();
        view.write(&ctx, true);
        settle(&ctx, &mut view, &mut tab);
        assert!(view.warning.as_ref().unwrap().starts_with("Save failed."));
        assert!(view.dirty());
        assert_eq!(view.draft, "Print\nShare\n");
        let output = ctx.run(RawInput::default(), |ctx| view.recover(ctx, Command::Copy));
        assert!(
            output
                .platform_output
                .commands
                .iter()
                .any(|c| matches!(c,OutputCommand::CopyText(t) if t=="Print\r\nShare\r\n"))
        );
        for width in [420., 760.] {
            let bounds = Rect::from_min_size(Pos2::ZERO, vec2(width, 320.));
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        view.contents(ui, ui.max_rect(), &mut tab);
                    });
                },
            );
            for title in ["Copy draft", "Export draft", "Reload from disk"] {
                let text = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == title => Some(t),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {title} at {width}"));
                assert!(bounds.contains_rect(text.galley.rect.translate(text.pos.to_vec2())));
            }
        }
        view.recover(&ctx, Command::Reload);
        settle(&ctx, &mut view, &mut tab);
        assert!(view.recovery.reviewing());
        assert_eq!(view.draft, "Print\nShare\n");
        let accepted = view.recovery.preview.take().unwrap();
        view.replace_from_disk(&ctx, accepted.fresh);
        assert_eq!(view.draft, "Disk version\n");
        assert!(!view.dirty());
        let id = Id::new(("file-text", &tab.repo.root, &file, true));
        let state = TextEdit::load_state(&ctx, id).unwrap();
        let mut history = state.undoer();
        let previous = history
            .undo(&(state.cursor.char_range().unwrap(), view.draft.clone()))
            .unwrap();
        assert_eq!(previous.1, "Print\nShare\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), "Disk version\r\n");

        view.draft.push_str("New edits\n");
        fs::write(&path, b"\0binary").unwrap();
        view.recover(&ctx, Command::Reload);
        settle(&ctx, &mut view, &mut tab);
        assert!(view.warning.as_ref().unwrap().starts_with("Reload failed."));
        assert_eq!(view.draft, "Disk version\nNew edits\n");
        assert_eq!(fs::read(&path).unwrap(), b"\0binary");
    }
}
