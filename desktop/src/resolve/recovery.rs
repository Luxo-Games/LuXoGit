//! Keep the current document intact until a fresh, matching conflict has
//! loaded successfully and the user has reviewed and accepted the replacement.
use super::*;
use std::{
    fs::OpenOptions,
    io::{ErrorKind, Write},
    path::Path,
};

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
    lines: Vec<(char, String)>,
    view: usize,
}

fn export(destination: &Path, draft: &str) -> Result<()> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(destination).map_err(|error| {
        if error.kind() == ErrorKind::AlreadyExists {
            Error::new(
                ErrorKind::AlreadyExists,
                "That file already exists. Choose a new name.",
            )
        } else {
            error
        }
    })?;
    output.write_all(draft.as_bytes())?;
    output.sync_all()
}

// Match complete lines, keeping the terminator so an EOF or CRLF change
// is visible. When alignment exceeds its budget show both full versions.
fn changes(before: &str, after: &str) -> Vec<(char, String)> {
    if before == after {
        return Vec::new();
    }
    let a = before.split_inclusive('\n').collect::<Vec<_>>();
    let b = after.split_inclusive('\n').collect::<Vec<_>>();
    let pairs = alignment(&a, &b).unwrap_or_default();
    let mut rows = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (x, y) in pairs.into_iter().chain([(a.len(), b.len())]) {
        rows.extend(a[i..x].iter().map(|line| ('-', line.to_string())));
        rows.extend(b[j..y].iter().map(|line| ('+', line.to_string())));
        if x < a.len() {
            rows.push((' ', a[x].to_string()));
        }
        (i, j) = (x + 1, y + 1);
    }
    rows
}

impl Preview {
    fn read(repo: &Repository, path: &Path, loaded: &Resolution) -> Result<Self> {
        let input = repo.resolution(path)?;
        if !loaded.same_inputs(&input) {
            return Err(Error::other(
                "The conflict or index entry changed. Export your draft and reopen Changes.",
            ));
        }
        let lines = changes(loaded.disk_text(), input.disk_text());
        let fresh = Document::new(input, bars::Files::read(repo, path))?;
        Ok(Self {
            fresh,
            lines,
            view: 0,
        })
    }

    fn show(&mut self, ui: &mut Ui, doc: &Document) -> bool {
        let size = ui.ctx().content_rect().size();
        ui.set_width((size.x - 64.).clamp(275., 780.));
        ui.heading("Reload from disk?");
        ui.label("Reload replaces the current draft. Undo restores it while this editor stays open. Nothing will be written to disk.");
        if self.fresh.input.disk_text() != self.fresh.input.draft {
            ui.colored_label(AMBER,"The file contains conflict markers. Reload starts with the current side of each conflict.");
        }
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["Disk changes", "Your draft", "After reload"]
                .iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.view, i, *label);
            }
        });
        let height = (size.y - 264.).clamp(68., 348.);
        Frame::new()
            .fill(RAIL)
            .corner_radius(5)
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_height(height);
                ui.set_min_width(ui.available_width());
                if self.view == 0 && self.lines.is_empty() {
                    ui.colored_label(MUTED, "The file on disk matches the last loaded version.");
                    return;
                }
                if self.view == 0 {
                    ui.horizontal(|ui| {
                        ui.colored_label(CORAL, "− Last loaded");
                        ui.colored_label(GREEN, "+ On disk");
                    });
                }
                let draft = match self.view {
                    1 => doc.result(),
                    2 => self.fresh.result(),
                    _ => String::new(),
                };
                let rows = draft.split_inclusive('\n').collect::<Vec<_>>();
                let count = if self.view == 0 {
                    self.lines.len()
                } else {
                    rows.len()
                };
                if count == 0 {
                    ui.colored_label(MUTED, "Empty file");
                    return;
                }
                let space = (height - if self.view == 0 { 30. } else { 0. }).max(32.);
                ScrollArea::both()
                    .id_salt(("versions", self.view))
                    .max_height(space)
                    .min_scrolled_height(0.)
                    .auto_shrink(false)
                    .show_rows(ui, 19., count, |ui, range| {
                        for i in range {
                            let (kind, line) = if self.view == 0 {
                                let (sign, value) = &self.lines[i];
                                (*sign, value.as_str())
                            } else {
                                (' ', rows[i])
                            };
                            let ink = match kind {
                                '-' => CORAL,
                                '+' => GREEN,
                                _ => TEXT,
                            };
                            let ending = if line.ends_with("\r\n") {
                                "CRLF"
                            } else if line.ends_with('\n') {
                                "LF"
                            } else {
                                "No final newline"
                            };
                            let value = line.trim_end_matches(['\r', '\n']);
                            ui.add(
                                Label::new(
                                    RichText::new(format!("{kind} {value}   · {ending}"))
                                        .monospace()
                                        .color(ink),
                                )
                                .extend(),
                            );
                        }
                    });
            });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Keep editing").clicked() {
                ui.close();
            }
            ui.button(RichText::new("Discard draft and reload").color(AMBER))
                .clicked()
        })
        .inner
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
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.notice = None;
                if let Some(destination) = rfd::FileDialog::new()
                    .set_title("Export draft to a new file")
                    .set_file_name(format!("{name}.draft.txt"))
                    .save_file()
                {
                    let text = doc.result();
                    self.exporting = Some(Job::spawn(ctx, move || {
                        export(&destination, &text)?;
                        Ok(destination)
                    }));
                }
            }
            Command::Reload => {
                self.notice = None;
                let loaded = doc.input.clone();
                let repo = repo.clone();
                let file = path.to_owned();
                self.loading = Some(Job::spawn(ctx, move || {
                    Preview::read(&repo, &file, &loaded)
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
        let response =
            Modal::new(ui.id().with("reload")).show(ui.ctx(), |ui| preview.show(ui, doc));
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_creates_a_copy_without_replacing_prior_bytes() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("draft.txt");
        let text = "🐈\r\nshare\r\n";
        export(&file, text).unwrap();
        assert_eq!(
            export(&file, "replace").unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&file).unwrap(), text.as_bytes());
    }
    #[test]
    fn disk_changes_include_line_ending_only_edits() {
        assert_eq!(
            changes("one\ntwo\r\n", "one\ntwo"),
            vec![
                (' ', "one\n".into()),
                ('-', "two\r\n".into()),
                ('+', "two".into())
            ]
        );
        assert!(changes("x", "x").is_empty());
    }
}
