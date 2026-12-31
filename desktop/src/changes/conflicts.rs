//! File-level navigation is independent of the editor's in-file F7 counter.
use super::*;

#[derive(Default)]
pub(super) struct Progress {
    pub(super) unresolved: Vec<PathBuf>,
    pub(super) pending: Vec<PathBuf>,
    last: Option<PathBuf>,
    cleared_filter: bool,
}

impl Progress {
    pub(super) fn update(
        &mut self,
        status: &WorkingChanges,
        saved: &[PathBuf],
        pending: Vec<PathBuf>,
    ) {
        self.unresolved.clear();
        self.pending = pending;
        // A competing rename has three Git paths but a single review row.
        for file in status.reviews(saved).filter(|f| f.unstaged.is_some()) {
            if file.unmerged && !saved.contains(&file.path) {
                self.unresolved.push(file.path.clone());
            }
        }
        if self.unresolved.is_empty() && self.pending.is_empty() {
            self.last = None;
            self.cleared_filter = false;
        }
    }

    fn summary(&self) -> String {
        format!(
            "{} unresolved · {} saved awaiting staging",
            self.unresolved.len(),
            self.pending.len()
        )
    }

    fn next(&self, selected: Option<&Path>) -> Option<PathBuf> {
        let paths = if self.unresolved.is_empty() {
            &self.pending
        } else {
            &self.unresolved
        };
        let current = selected.or(self.last.as_deref());
        let start = paths
            .iter()
            .position(|p| Some(p.as_path()) == current)
            .map_or(0, |i| i + 1);
        paths.get(start).or_else(|| paths.first()).cloned()
    }
}

impl Changes {
    fn next_conflict(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        let current = self.selection.as_ref().map(|(p, _)| p.as_path());
        let Some(path) = self.conflicts.next(current) else {
            return;
        };
        self.conflicts.cleared_filter = !self.filter.is_empty();
        if self.conflicts.cleared_filter {
            self.filter.clear();
            self.filter_open = false;
        }
        self.conflicts.last = Some(path.clone());
        let key = (path.clone(), Unstaged);
        self.select(ctx, repo, key.clone());
        self.focus_file = Some(key);
        self.reveal_file = true;
        if reveal_parents(&mut self.folders, &path, Unstaged) {
            self.projection = None;
        }
        if !self.conflicts.unresolved.is_empty() {
            self.editor = Some(resolve::Editor::new(ctx, repo, path));
        } else {
            self.focus_stage = true;
        }
        ctx.request_repaint();
    }
}

pub(super) fn header(ui: &mut Ui, area: Rect, session: &mut Session) -> Rect {
    let changes = &mut session.changes;
    let progress = &changes.conflicts;
    if changes.snapshot.is_none() || (progress.unresolved.is_empty() && progress.pending.is_empty())
    {
        return area;
    }
    let (row, body) = area.split_top_bottom_at_y(area.top() + 32.);
    let mut bar = pane(ui, row.shrink2(vec2(10., 0.)), "conflict progress");
    let pending = progress.unresolved.is_empty();
    let (label, hint) = if pending {
        (
            "Review saved results",
            "Reveal the next saved result to stage it explicitly",
        )
    } else {
        (
            "Next unresolved file",
            "Open the next unresolved file without staging",
        )
    };
    let enabled = session.viewer.is_none() && bar.is_enabled() && !Popup::is_any_open(ui.ctx());
    let next = bar
        .horizontal_centered(|ui| {
            ui.label(
                RichText::new(progress.summary())
                    .size(13.)
                    .color(if pending { TEAL } else { AMBER }),
            );
            let hit = ui
                .add_enabled(enabled, Button::new(label))
                .on_hover_text(format!(
                    "{hint} · {}",
                    key_hint(ui.ctx(), Modifiers::ALT, Key::N)
                ))
                .on_disabled_hover_text("Return to Changes to navigate conflicts");
            if progress.cleared_filter && changes.filter.is_empty() {
                ui.add(
                    Label::new(RichText::new("Path filter cleared").size(12.).color(MUTED))
                        .truncate(),
                );
            }
            hit.clicked()
                || (enabled && ui.input_mut(|i| toggle_shortcut(i, Modifiers::ALT, Key::N)))
        })
        .inner;
    if next {
        changes.next_conflict(ui.ctx(), &session.repo);
    }
    body
}

pub(crate) fn editor_header(ui: &mut Ui, session: &mut Session) {
    let changes = &mut session.changes;
    // Refresh only the counts and file list. The open document and its
    // original inputs remain intact for explicit save or recovery.
    if !changes.reading()
        && !changes.editor.as_ref().is_some_and(|e| e.saving())
        && ui.input_mut(|i| toggle_shortcut(i, Modifiers::NONE, Key::F5))
    {
        changes.refresh(ui.ctx(), &session.repo);
    }
    ui.horizontal(|ui| {
        if changes.reading() {
            ui.label("Refreshing conflict files…");
        } else if let Some(error) = &changes.error {
            ui.add(Label::new(RichText::new(error).color(AMBER)).truncate());
        } else {
            ui.label(
                RichText::new(changes.conflicts.summary())
                    .size(13.)
                    .color(AMBER),
            )
            .on_hover_text("F5 refreshes the file counts without replacing your draft");
            if changes.conflicts.cleared_filter {
                ui.weak("Path filter cleared");
            }
        }
    });
}
