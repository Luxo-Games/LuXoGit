//! Keep the current document intact until a fresh, matching conflict has
//! loaded successfully and the user has reviewed and accepted the replacement.
use super::*;
use crate::draft::{Versions, begin_export};
use std::path::Path;

#[derive(Default, Clone, Copy)]
pub(super) enum Command {
    #[default]
    None,
    Back,
    Save,
    Copy,
    Export,
    Reload,
}

#[derive(Default)]
pub(super) struct Recovery {
    exporting: Option<Job<PathBuf>>,
    loading: Option<Job<Preview>>,
    preview: Option<Preview>,
    pub(super) notice: Option<(String, std::time::Instant)>,
}

struct Preview {
    fresh: Document,
    versions: Versions,
}

impl Preview {
    fn read(repo: &Repository, path: &Path, loaded: &Resolution, draft: String) -> Result<Self> {
        let input = repo.resolution(path)?;
        if !loaded.same_inputs(&input) {
            return Err(Error::other(
                "The conflict or index entry changed. Export your draft and reopen Changes.",
            ));
        }

        let fresh = Document::new(input, bars::Files::read(repo, path))?;
        let disk = fresh.input.disk_text();
        let note=(disk!=fresh.input.draft).then_some("The file contains conflict markers. Reload starts with the current side of each conflict.");
        let versions = Versions::new(loaded.disk_text(), disk, draft, fresh.result(), note);
        Ok(Self { fresh, versions })
    }

    fn apply(mut self, old: &mut Document) {
        self.fresh.undo = std::mem::take(&mut old.undo);
        self.fresh.result_height = old.result_height;
        self.fresh.remember(old.draft.clone());
        *old = self.fresh;
    }
}

impl Recovery {
    pub(super) fn notice(&self, ctx: &Context) -> Option<&str> {
        let (message, time) = self.notice.as_ref()?;
        let left = std::time::Duration::from_secs(5).checked_sub(time.elapsed())?;
        ctx.request_repaint_after(left);
        Some(message)
    }

    pub(super) fn reviewing(&self) -> bool {
        self.preview.is_some()
    }

    pub(super) fn busy(&self) -> Option<&'static str> {
        if self.loading.is_some() {
            Some("Checking the file on disk…")
        } else if self.exporting.is_some() {
            Some("Exporting draft…")
        } else {
            None
        }
    }

    pub(super) fn request(
        &mut self,
        ctx: &Context,
        command: Command,
        doc: &Document,
        repo: &Arc<Repository>,
        path: &Path,
    ) {
        match command {
            Command::Copy => {
                ctx.copy_text(doc.result());
                self.notice = Some(("Draft copied".into(), std::time::Instant::now()));
            }
            Command::Export => {
                self.notice = None;
                self.exporting = begin_export(ctx, path, doc.result());
            }
            Command::Reload => {
                self.notice = None;
                let loaded = doc.input.clone();
                let draft = doc.result();
                let repo = repo.clone();
                let file = path.to_owned();
                self.loading = Some(Job::spawn(ctx, move || {
                    Preview::read(&repo, &file, &loaded, draft)
                }));
            }
            _ => return,
        }
        ctx.request_repaint();
    }

    pub(super) fn poll(&mut self, warning: &mut Option<String>) {
        if let Some(result) = self.exporting.as_ref().and_then(Job::poll) {
            self.exporting = None;
            match result {
                Ok(path) => {
                    self.notice = Some((
                        format!("Exported draft to {}", path.display()),
                        std::time::Instant::now(),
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

    pub(super) fn confirm(
        &mut self,
        ui: &Ui,
        doc: &mut Document,
        warning: &mut Option<String>,
    ) -> bool {
        let Some(preview) = &mut self.preview else {
            return false;
        };
        let response = crate::accounts::sheet::modal(ui.ctx(), ui.id().with("reload"))
            .show(ui.ctx(), |ui| preview.versions.show(ui));
        if response.inner {
            self.preview.take().unwrap().apply(doc);
            *warning = None;
            self.notice = Some((
                "Reloaded from disk · Undo restores your draft".into(),
                std::time::Instant::now(),
            ));
        } else if response.should_close() {
            self.preview = None;
        }
        true
    }
}
