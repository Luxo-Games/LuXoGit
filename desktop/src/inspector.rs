use crate::{session::Job, theme::*};
use eframe::egui::*;
use luxogit_core::{Change, Commit, Repository};
use std::{io, sync::Arc};

enum Read<T> {
    Loading(Job<T>),
    Ready(io::Result<T>),
}

impl<T: Send + 'static> Read<T> {
    fn show(&mut self, ui: &mut Ui) -> Option<&T> {
        if let Self::Loading(job) = self
            && let Some(result) = job.poll()
        {
            *self = Self::Ready(result);
        }
        match self {
            Self::Ready(Ok(data)) => Some(data),
            Self::Ready(Err(e)) => {
                ui.colored_label(AMBER, e.to_string());
                None
            }
            Self::Loading(_) => {
                ui.spinner();
                None
            }
        }
    }
}

pub struct Inspector {
    repo: Arc<Repository>,
    commit: Commit,
    parent: usize,
    files: Read<Vec<Change>>,
    patch: Option<(usize, Read<Vec<String>>)>,
    tree: bool,
}

impl Inspector {
    pub fn new(ctx: &Context, repo: Arc<Repository>, commit: &Commit) -> Self {
        let files = Self::load_files(ctx, repo.clone(), commit.clone(), 0);
        Self {
            repo,
            commit: commit.clone(),
            parent: 0,
            files,
            patch: None,
            tree: true,
        }
    }

    fn load_files(
        ctx: &Context,
        repo: Arc<Repository>,
        commit: Commit,
        parent: usize,
    ) -> Read<Vec<Change>> {
        Read::Loading(Job::spawn(ctx, move || repo.changes(&commit, parent)))
    }

    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Commit").color(MUTED));
            ui.monospace(&self.commit.id[..8])
                .on_hover_text(&self.commit.id);
            if ui.small_button("Copy ID").clicked() {
                ui.ctx().copy_text(self.commit.id.clone());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = ui.button("×").on_hover_text("Close details  Esc").clicked();
            });
        });
        ui.add(Label::new(RichText::new(&self.commit.subject).strong().size(16.0)).truncate())
            .on_hover_text(&self.commit.subject);
        ui.add(Label::new(&self.commit.author).truncate())
            .on_hover_text(format!(
                "Authored by {}  {}\nCommitted by {}  {}",
                self.commit.author,
                self.commit.authored,
                self.commit.committer,
                self.commit.committed
            ));
        ui.colored_label(MUTED, &self.commit.committed);
        if self.commit.parents.is_empty() {
            ui.colored_label(MUTED, "Root commit");
        } else {
            let previous = self.parent;
            ui.horizontal_wrapped(|ui| {
                ui.label("Parent");
                for (i, id) in self.commit.parents.iter().enumerate() {
                    ui.selectable_value(&mut self.parent, i, RichText::new(&id[..8]).monospace())
                        .on_hover_text(format!("Compare with parent {}\n{id}", i + 1));
                }
            });
            if previous != self.parent {
                self.files = Self::load_files(
                    ui.ctx(),
                    self.repo.clone(),
                    self.commit.clone(),
                    self.parent,
                );
                self.patch = None;
            }
        }
        ui.separator();
        let Some(files) = self.files.show(ui) else {
            return close;
        };
        if files.is_empty() {
            ui.colored_label(MUTED, "No changed files in this comparison.");
            return close;
        }
        ui.horizontal(|ui| {
            ui.label(format!("{} changed", files.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.selectable_value(&mut self.tree, false, "List");
                ui.selectable_value(&mut self.tree, true, "Tree");
            });
        });

        let selected = self.patch.as_ref().map(|p| p.0);
        let mut clicked = None;
        let max_height = ui.available_height() * if self.patch.is_some() { 0.35 } else { 1.0 };
        ScrollArea::vertical()
            .id_salt(("files", &self.commit.id, self.parent, self.tree))
            .max_height(max_height)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.0;
                if self.tree {
                    folder(ui, files, 0, 0, selected, &mut clicked);
                } else {
                    for (i, file) in files.iter().enumerate() {
                        if file_row(ui, file, selected == Some(i), false) {
                            clicked = Some(i);
                        }
                    }
                }
            });
        if let Some(index) = clicked {
            let repo = self.repo.clone();
            let commit = self.commit.clone();
            let file = files[index].clone();
            let parent = self.parent;
            self.patch = Some((
                index,
                Read::Loading(Job::spawn(ui.ctx(), move || {
                    let patch = repo.patch(&commit, parent, &file)?;
                    Ok(patch.lines().map(str::to_owned).collect())
                })),
            ));
        }
        if let Some((index, read)) = &mut self.patch {
            ui.separator();
            let path = files[*index].path.to_string_lossy();
            ui.add(Label::new(RichText::new(path.as_ref()).color(TEAL)).truncate())
                .on_hover_text(path.as_ref());
            if let Some(lines) = read.show(ui) {
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::both()
                    .id_salt(("patch", &self.commit.id, self.parent, *index))
                    .auto_shrink(false)
                    .show_rows(ui, 18.0, lines.len(), |ui, range| {
                        for line in &lines[range] {
                            let color = match line.as_bytes().first() {
                                Some(b'+') => GREEN,
                                Some(b'-') => CORAL,
                                Some(b'@') => BLUE,
                                _ => TEXT,
                            };
                            let galley = ui.painter().layout_no_wrap(
                                line.clone(),
                                FontId::monospace(13.0),
                                color,
                            );
                            let (rect, _) = ui.allocate_exact_size(
                                vec2(galley.size().x.max(1.0), 18.0),
                                Sense::hover(),
                            );
                            ui.painter().galley(rect.min, galley, color);
                        }
                    });
            }
        }
        close
    }
}

// Git's tree traversal lists a directory's entries together. Reuse indices
// into the same collection in both modes so switching views retains the patch.
fn folder(
    ui: &mut Ui,
    files: &[Change],
    base: usize,
    depth: usize,
    selected: Option<usize>,
    clicked: &mut Option<usize>,
) {
    let mut i = 0;
    while i < files.len() {
        let file = &files[i];
        let mut parts = file.path.iter().skip(depth);
        let name = parts.next();
        if parts.next().is_none() || depth >= 32 {
            if file_row(ui, file, selected == Some(base + i), depth < 32) {
                *clicked = Some(base + i);
            }
            i += 1;
        } else {
            let start = i;
            i += 1;
            while i < files.len() && files[i].path.iter().nth(depth) == name {
                i += 1;
            }
            CollapsingHeader::new(name.unwrap().to_string_lossy())
                .id_salt((base + start, depth))
                .default_open(true)
                .show(ui, |ui| {
                    folder(
                        ui,
                        &files[start..i],
                        base + start,
                        depth + 1,
                        selected,
                        clicked,
                    );
                });
        }
    }
}

fn file_row(ui: &mut Ui, file: &Change, selected: bool, tree: bool) -> bool {
    let name = if tree {
        file.path.file_name().unwrap_or_default()
    } else {
        file.path.as_os_str()
    };
    let color = match file.status {
        'A' => GREEN,
        'D' => CORAL,
        'M' => AMBER,
        _ => BLUE,
    };
    let tooltip = if let Some(old) = &file.from {
        format!("{} → {}", old.display(), file.path.display())
    } else {
        file.path.display().to_string()
    };
    ui.horizontal(|ui| {
        ui.colored_label(color, file.status.to_string());
        ui.add(Button::selectable(selected, name.to_string_lossy()).truncate())
            .on_hover_text(tooltip)
            .clicked()
    })
    .inner
}
