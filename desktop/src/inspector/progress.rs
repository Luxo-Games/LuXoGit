//! Review marks live only in this worktree's desktop preferences. Opaque keys
//! avoid persisting branch names, paths, or lossy conversions of Git filenames.
use super::*;
use sha2::{Digest, Sha256};

fn key<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    format!("{:x}", hash.finalize())
}

fn file_key(file: &Change) -> String {
    key([
        &[file.status as u8][..],
        file.from
            .as_ref()
            .map_or(&[][..], |p| p.as_os_str().as_encoded_bytes()),
        file.path.as_os_str().as_encoded_bytes(),
    ])
}

pub(super) struct Progress {
    comparison: String,
    // Indices are local to FileView's immutable change list. Persist only
    // path identities, so projection order and Git's rename ordering can vary.
    pub(super) marked: Option<HashSet<usize>>,
    pub only: bool,
}

impl Progress {
    pub fn new(identity: [&str; 6]) -> Self {
        Self {
            comparison: key(identity.map(str::as_bytes)),
            marked: None,
            only: false,
        }
    }

    pub fn reviewed(&self, index: usize) -> bool {
        self.marked
            .as_ref()
            .is_some_and(|marks| marks.contains(&index))
    }

    /// Return true if the list needs to reapply its filters. A checkmark
    /// alone doesn't change the projection or its current scroll position.
    pub fn controls(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Preferences,
        files: &[Change],
        selected: Option<usize>,
    ) -> bool {
        let marks = self.marked.get_or_insert_with(|| {
            let Some(saved) = prefs.reviewed.get(&self.comparison) else {
                return HashSet::new();
            };
            files
                .iter()
                .enumerate()
                .filter_map(|(i, f)| saved.contains(&file_key(f)).then_some(i))
                .collect()
        });
        let was_only = self.only;
        let mut changed = false;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(5., 3.);
            ui.spacing_mut().button_padding = vec2(5., 3.);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("{} of {} reviewed", marks.len(), files.len()))
                        .color(TEAL),
                );
                if ui
                    .add_enabled(!marks.is_empty(), Button::new("Clear marks"))
                    .on_hover_text("Clear all marks for this comparison and range")
                    .clicked()
                {
                    prefs.reviewed.remove(&self.comparison);
                    marks.clear();
                    changed = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                let marked = selected.is_some_and(|i| marks.contains(&i));
                let label = if marked {
                    "Mark unreviewed"
                } else {
                    "Mark reviewed"
                };
                let click = ui.add_enabled(selected.is_some(), Button::new(label));
                if let Some(i) = selected
                    && click
                        .on_hover_text(files[i].path.display().to_string())
                        .clicked()
                {
                    let saved = prefs.reviewed.entry(self.comparison.clone()).or_default();
                    let path = file_key(&files[i]);
                    if marks.remove(&i) {
                        saved.remove(&path);
                        if saved.is_empty() {
                            prefs.reviewed.remove(&self.comparison);
                        }
                    } else {
                        marks.insert(i);
                        saved.insert(path);
                    }
                    changed = true;
                }
                changed |= ui.checkbox(&mut self.only, "Unreviewed only").changed();
            });
        });
        if changed {
            ui.ctx().request_repaint();
        }
        changed && (was_only || self.only)
    }
}
