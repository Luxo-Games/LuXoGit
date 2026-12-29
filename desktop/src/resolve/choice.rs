//! Whole-file choices remain read-only until an explicit Save. A missing
//! version requires a separate deletion confirmation naming the path.
use super::*;
use crate::workspace::pane;
use std::path::Path;

mod images;

pub(super) struct Chooser {
    input: Arc<FileConflict>,
    selected: Option<ConflictChoice>,
    deleting: bool,
    previews: [Option<String>; 2],
    images: Option<images::Comparison>,
    on_disk: [bool; 2],
    export: Option<Job<PathBuf>>,
    notice: Option<(Color32, String)>,
}

impl Chooser {
    pub(super) fn new(input: FileConflict) -> Self {
        let choices = [ConflictChoice::Current, ConflictChoice::Incoming];
        let previews = choices.map(|side| {
            input.version(side).map(|(_, bytes)| {
                if bytes.is_empty() {
                    return "Empty file".to_owned();
                }
                if !bytes.contains(&0)
                    && let Ok(text) = std::str::from_utf8(bytes)
                {
                    text.lines()
                        .take(3)
                        .map(|line| line.chars().take(100).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    "Binary or non-UTF-8".to_owned()
                }
            })
        });
        let on_disk = choices.map(|side| input.matches_disk(side));
        Self {
            input: Arc::new(input),
            previews,
            images: None,
            on_disk,
            export: None,
            notice: None,
            selected: None,
            deleting: false,
        }
    }

    pub(super) fn exporting(&self) -> bool {
        self.export.is_some()
    }

    pub(super) fn poll(&mut self) {
        if let Some(result) = self.export.as_ref().and_then(Job::poll) {
            self.export = None;
            self.notice = Some(match result {
                Ok(path) => (TEAL, format!("Exported to {}", path.display())),
                Err(error) => (AMBER, format!("Export failed. {error}")),
            });
        }
    }

    fn card(&self, ui: &mut Ui, side: ConflictChoice, export: &mut Option<ConflictChoice>) -> bool {
        let version = self.input.version(side);
        let index = usize::from(side == ConflictChoice::Incoming);
        let (caption, name, label, accent) = match side {
            ConflictChoice::Current => (
                "Current",
                &self.input.current_name,
                "Use current",
                bars::CURRENT,
            ),
            ConflictChoice::Incoming => (
                "Incoming",
                &self.input.incoming_name,
                "Use incoming",
                bars::INCOMING,
            ),
        };
        let accent = if version.is_none() { CORAL } else { accent };
        let selected = self.selected == Some(side);
        ui.push_id(caption, |ui| {
            Frame::new()
                .inner_margin(12)
                .corner_radius(7)
                .stroke((1., if selected { accent } else { LINE }))
                .fill(if selected { SELECTED } else { PANEL })
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(caption).font(bold(14.)).color(accent));
                        if selected {
                            ui.colored_label(accent, "✓ Selected");
                        } else if self.on_disk[index] {
                            ui.colored_label(MUTED, "Working copy");
                        }
                    });
                    ui.add(Label::new(RichText::new(name).color(INK)).truncate())
                        .on_hover_text(name);
                    ui.separator();
                    match version {
                        Some((id, data)) => {
                            ui.label(
                                RichText::new(format!("{} bytes   ·   {}", data.len(), &id[..10]))
                                    .monospace()
                                    .size(12.)
                                    .color(MUTED),
                            )
                            .on_hover_text(id);
                            if self.images.is_none()
                                && let Some(preview) = &self.previews[index]
                            {
                                ui.add(
                                    Label::new(RichText::new(preview).monospace().size(12.))
                                        .truncate(),
                                );
                            }
                        }
                        None => {
                            if self.images.is_some() {
                                ui.colored_label(CORAL, "Removes the working file");
                            } else {
                                ui.label(RichText::new("Deleted on this side").color(CORAL));
                                ui.colored_label(MUTED, "Removes the working file");
                            }
                        }
                    }
                    if let Some(images) = &self.images {
                        images.side(ui, index, caption);
                    }
                    ui.add_space(5.);
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 31.), Sense::hover());
                    let mut choose = rect;
                    if version.is_some() {
                        let mut copy = rect;
                        copy.min.x = rect.right() - 112.;
                        choose.max.x = copy.left() - 6.;
                        if bars::control(ui, copy, "Export version…", true, false)
                            .on_hover_text(
                                "Export the original bytes to a new file outside this checkout",
                            )
                            .clicked()
                        {
                            *export = Some(side);
                        }
                    }
                    bars::control(ui, choose, label, true, selected).clicked()
                })
                .inner
        })
        .inner
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        repo: &Arc<Repository>,
        path: &Path,
        escape: bool,
        warning: Option<&str>,
        save: &mut Option<Job<()>>,
    ) -> Action {
        let area = ui.available_rect_before_wrap();
        let (body, footer) = area.split_top_bottom_at_y(area.bottom() - 50.);
        if self.images.is_none() && crate::inspector::images::supported(path) {
            self.images = Some(images::Comparison::start(ui.ctx(), self.input.clone()));
        }
        let mut panel = pane(ui, body.shrink2(vec2(16., 8.)), "whole-file conflict");
        let mut actions = pane(ui, footer, "whole-file actions");
        if self.deleting {
            panel.disable();
            actions.disable();
        }
        let mut export = None;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut panel, |ui| {
                ui.spacing_mut().item_spacing.y = 5.;
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Choose a version").font(bold(18.)).color(INK));
                    ui.colored_label(AMBER, format!("{} in progress", self.input.operation));
                    if ui.button("Copy path").clicked() {
                        ui.ctx()
                            .copy_text(repo.root.join(path).to_string_lossy().into_owned());
                    }
                });
                ui.monospace(path.to_string_lossy().as_ref());
                let kind = if self.input.base().is_none() {
                    "Both sides added this file. There is no common version."
                } else if [ConflictChoice::Current, ConflictChoice::Incoming]
                    .into_iter()
                    .any(|side| self.input.version(side).is_none())
                {
                    "One side modified the file and the other deleted it."
                } else {
                    "Choose one complete file. Neither version will be converted to text."
                };
                if let Some(images) = &mut self.images {
                    images.controls(ui, body.height());
                } else {
                    ui.label(RichText::new(kind).color(MUTED).size(13.));
                }
                if let Some(error) = warning {
                    ui.colored_label(AMBER, error);
                }
                if let Some((color, message)) = &self.notice {
                    ui.add(Label::new(RichText::new(message).color(*color).size(12.)).truncate())
                        .on_hover_text(message);
                }
                ui.add_space(4.);
                let sides = [ConflictChoice::Current, ConflictChoice::Incoming];
                if ui.available_width() >= 500. {
                    ui.columns(2, |cols| {
                        for (col, side) in cols.iter_mut().zip(sides) {
                            if self.card(col, side, &mut export) {
                                self.selected = Some(side);
                            }
                        }
                    });
                } else {
                    for side in sides {
                        if self.card(ui, side, &mut export) {
                            self.selected = Some(side);
                        }
                    }
                }
            });
        if let Some(side) = export
            && let Some(destination) = destination(ui.ctx(), path, side)
        {
            let input = self.input.clone();
            let root = repo.root.clone();
            self.export = Some(Job::spawn(ui.ctx(), move || {
                let (_, bytes) = input
                    .version(side)
                    .ok_or_else(|| Error::other("This version was deleted."))?;
                export_version(&root, &destination, bytes)?;
                Ok(destination)
            }));
            return Action::Stay;
        }
        let deletion = self
            .selected
            .is_some_and(|side| self.input.version(side).is_none());
        let p = actions.painter();
        p.rect_filled(footer, 0, TOOLBAR);
        p.hline(footer.x_range(), footer.top() + 0.5, (1., LINE));
        let back = Rect::from_center_size(footer.left_center() + vec2(75., 0.), vec2(126., 32.));
        let submit = Rect::from_center_size(footer.right_center() - vec2(68., 0.), vec2(112., 32.));
        if bars::control(&actions, back, "Back to Changes", true, false).clicked()
            || (escape && !self.deleting)
        {
            return Action::Close;
        }
        let note = if deletion {
            "Confirm removal, then stage separately."
        } else {
            "Save first, then stage in Changes."
        };
        text(
            p,
            back.right() + 12.,
            footer.center().y,
            submit.left() - back.right() - 24.,
            note,
            FontId::proportional(12.),
            if deletion { CORAL } else { MUTED },
        );
        let mut submit = bars::control(
            &actions,
            submit,
            if deletion {
                "Save deletion…"
            } else {
                "Save result"
            },
            self.selected.is_some(),
            false,
        )
        .on_hover_text(note)
        .clicked();
        if submit && deletion {
            submit = false;
            self.deleting = true;
        }
        if self.deleting {
            let confirm = Modal::new(ui.id().with("confirm file deletion")).show(ui.ctx(), |ui| {
                ui.set_width(344.);
                ui.label(RichText::new("Delete this working file?").font(bold(17.)));
                ui.monospace(path.to_string_lossy().as_ref());
                ui.label("The index stays unchanged. You can reopen this choice before staging.");
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        ui.close();
                    }
                    ui.button(RichText::new("Delete file").color(CORAL))
                        .clicked()
                })
                .inner
            });
            submit = confirm.inner;
            if submit || escape || confirm.should_close() {
                self.deleting = false;
            }
        }
        if submit && let Some(side) = self.selected {
            let input = self.input.clone();
            let repo = repo.clone();
            *save = Some(Job::spawn(ui.ctx(), move || {
                repo.save_file_conflict(&input, side)
            }));
            ui.ctx().request_repaint();
        }
        Action::Stay
    }
}

fn destination(_ctx: &Context, _path: &Path, _side: ConflictChoice) -> Option<PathBuf> {
    #[cfg(test)]
    {
        _ctx.data(|d| d.get_temp(Id::new("test export conflict")))
    }
    #[cfg(not(test))]
    {
        let version = if _side == ConflictChoice::Incoming {
            "incoming"
        } else {
            "current"
        };
        let name = _path.file_name().unwrap_or_default().to_string_lossy();
        rfd::FileDialog::new()
            .set_title("Export version outside this checkout")
            .set_file_name(format!("{name}.{version}.copy"))
            .save_file()
    }
}

fn export_version(root: &Path, destination: &Path, bytes: &[u8]) -> Result<()> {
    use std::{
        fs::OpenOptions,
        io::{ErrorKind, Write},
    };
    let parent = destination
        .parent()
        .ok_or_else(|| Error::other("Choose a destination folder."))?
        .canonicalize()?;
    let name = destination
        .file_name()
        .filter(|s| !s.eq_ignore_ascii_case(".git") && !s.to_string_lossy().contains(':'))
        .ok_or_else(|| Error::other("Choose a new file name."))?;
    if parent.starts_with(root.canonicalize()?)
        || parent.iter().any(|name| name.eq_ignore_ascii_case(".git"))
    {
        return Err(Error::other("Choose a new file outside this checkout."));
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(parent.join(name)).map_err(|error| {
        if error.kind() == ErrorKind::AlreadyExists {
            Error::new(
                ErrorKind::AlreadyExists,
                "That file already exists. Choose a new name.",
            )
        } else {
            error
        }
    })?;
    output.write_all(bytes)?;
    output.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_export_preserves_original_bytes_and_refuses_existing_or_worktree_paths() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let bytes = b"\x00\xff\r\n";
        let target = outside.path().join("version.copy");
        export_version(root.path(), &target, bytes).unwrap();
        let error = export_version(root.path(), &target, b"overwrite").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&target).unwrap(), bytes);
        let inside = root.path().join("version.copy");
        assert!(export_version(root.path(), &inside, bytes).is_err());
        assert!(!inside.exists());
    }
}
