//! Shared draft export and read-only version comparison. Neither action
//! writes to an existing path. Each editor owns its own reload checks.
use crate::{Job, accounts::sheet, resolve::alignment, theme::*};
use eframe::egui::*;
use std::{
    fs::OpenOptions,
    io::{Error, ErrorKind, Result, Write},
    path::{Path, PathBuf},
};

pub(crate) fn begin_export(ctx: &Context, path: &Path, draft: String) -> Option<Job<PathBuf>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let destination = rfd::FileDialog::new()
        .set_title("Export draft to a new file")
        .set_file_name(format!("{name}.draft.txt"))
        .save_file()?;
    Some(Job::spawn(ctx, move || {
        export(&destination, &draft)?;
        Ok(destination)
    }))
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

pub(crate) struct Versions {
    lines: Vec<(char, String)>,
    view: usize,
    reveal_change: bool,
    draft: String,
    proposed: String,
    note: Option<&'static str>,
}

impl Versions {
    pub(crate) fn new(
        before: &str,
        after: &str,
        draft: String,
        proposed: String,
        note: Option<&'static str>,
    ) -> Self {
        Self {
            lines: changes(before, after),
            view: 0,
            reveal_change: true,
            draft,
            proposed,
            note,
        }
    }
    pub(crate) fn show(&mut self, ui: &mut Ui) -> bool {
        let size = ui.ctx().content_rect().size();
        ui.set_width((size.x - 64.).clamp(275., 780.));
        let style = ui.style_mut();
        style.spacing.item_spacing = vec2(8., 7.);
        style.spacing.button_padding = vec2(10., 6.);
        style.visuals.widgets.inactive.corner_radius = 5.into();
        ui.label(
            RichText::new("Reload from disk?")
                .font(bold(18.))
                .color(INK),
        );
        ui.label(RichText::new("Review the changes before replacing your draft. You can undo the reload while this editor stays open.").size(13.).color(TEXT));
        if let Some(note) = self.note {
            ui.label(RichText::new(note).size(13.).color(AMBER));
        }
        self.compare(
            ui,
            ["Disk changes", "Your draft", "After reload"],
            ["− Last loaded", "+ On disk"],
        );
        ui.add_space(2.);
        ui.horizontal_wrapped(|ui| {
            if primary(ui, "Keep editing").clicked() {
                ui.close();
            }
            ui.button(
                RichText::new("Discard draft and reload")
                    .size(13.)
                    .color(CORAL),
            )
            .clicked()
        })
        .inner
    }

    pub(crate) fn compare(&mut self, ui: &mut Ui, tabs: [&str; 3], labels: [&str; 2]) {
        let size = ui.ctx().content_rect().size();
        if let Some(view) = sheet::sections(ui, self.view, &tabs) {
            self.view = view;
        }
        let height = (size.y - ui.min_rect().height() - 142.).clamp(52., 348.);
        Frame::new()
            .fill(RAIL)
            .corner_radius(5)
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_height(height);
                ui.set_width(ui.available_width());
                if self.view == 0 && self.lines.is_empty() {
                    ui.colored_label(MUTED, "The two versions are identical.");
                    return;
                }
                if self.view == 0 {
                    ui.horizontal(|ui| {
                        ui.colored_label(CORAL, labels[0]);
                        ui.colored_label(GREEN, labels[1]);
                    });
                }
                let draft = match self.view {
                    1 => self.draft.as_str(),
                    2 => self.proposed.as_str(),
                    _ => "",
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
                let mut scroll = ScrollArea::both().id_salt(("versions", self.view));
                let row_height = ui.text_style_height(&TextStyle::Monospace);
                if self.view == 0 && self.reveal_change {
                    self.reveal_change = false;
                    let first = self
                        .lines
                        .iter()
                        .position(|(sign, _)| *sign != ' ')
                        .unwrap_or(0);
                    scroll = scroll.vertical_scroll_offset(
                        first.saturating_sub(2) as f32 * (row_height + ui.spacing().item_spacing.y),
                    );
                }
                scroll
                    .max_height(space)
                    .min_scrolled_height(0.)
                    .auto_shrink(false)
                    .show_rows(ui, row_height, count, |ui, range| {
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
