use crate::workspace::{Preferences, Side, View, pane, split};
use crate::{session::Job, theme::*};
use eframe::egui::*;
use luxogit_core::{Change, Commit, Diff, Repository};
use std::{collections::HashSet, io, path::PathBuf, sync::Arc};

pub enum Read<T> {
    Loading(Job<T>),
    Ready(io::Result<T>),
}

impl<T: Send + 'static> Read<T> {
    pub fn show(&mut self, ui: &mut Ui) -> Option<&T> {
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
    commit: Commit,
    parent: usize,
    view: FileView,
}

pub struct FileView {
    repo: Arc<Repository>,
    range: Diff,
    conflicts: HashSet<PathBuf>,
    files: Read<Vec<Change>>,
    patch: Option<Patch>,
    open_file: Option<PathBuf>,
    filter: String,
    status: Option<char>,
    enter: bool,
    last_size: Vec2,
}

impl Inspector {
    #[cfg(feature = "g4")]
    pub fn loaded_for(&self, id: &str) -> bool {
        self.commit.id == id && matches!(self.view.files, Read::Ready(Ok(_)))
    }

    pub fn new(ctx: &Context, repo: Arc<Repository>, commit: &Commit) -> Self {
        Self {
            commit: commit.clone(),
            parent: 0,
            view: FileView::new(ctx, repo, Diff::for_commit(commit, 0).unwrap()),
        }
    }

    pub fn take_file(&mut self) -> Option<(String, PathBuf)> {
        self.view
            .open_file
            .take()
            .map(|path| (self.commit.id.clone(), path))
    }

    pub fn enter(&mut self) {
        self.view.enter = true;
    }

    pub fn can_return(&self, focused: Option<Id>) -> bool {
        let Some(focused) = focused else { return true };
        let comparison = self.view.id();
        if focused == comparison.with("diff") {
            return true;
        }
        match &self.view.files {
            Read::Ready(Ok(files)) => files
                .iter()
                .any(|file| path_id(comparison, file) == focused),
            _ => false,
        }
    }

    fn heading(&mut self, ui: &mut Ui, beside: bool, view: View) -> Option<View> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.colored_label(MUTED, "Commit");
            ui.monospace(&self.commit.id[..8])
                .on_hover_text(&self.commit.id);
            if ui.small_button("Copy ID").clicked() {
                ui.ctx().copy_text(self.commit.id.clone());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("×").on_hover_text("Hide details   Esc").clicked() {
                    action = Some(View::History);
                }
                if view == View::Files
                    && ui
                        .button("History")
                        .on_hover_text("Restore the graph   Esc")
                        .clicked()
                {
                    action = Some(View::Details);
                }
                if !beside {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        subject(ui, &self.commit);
                    });
                }
            });
        });
        if beside {
            subject(ui, &self.commit);
        }
        let previous = self.parent;
        let comparison = |ui: &mut Ui, parent: &mut usize| {
            if self.commit.parents.is_empty() {
                ui.colored_label(MUTED, "Initial files");
            } else {
                ui.label("Parent");
                if self.commit.parents.len() > 2 {
                    ComboBox::from_id_salt("parents")
                        .selected_text(&self.commit.parents[*parent][..8])
                        .show_ui(ui, |ui| parents(ui, &self.commit, parent));
                } else {
                    parents(ui, &self.commit, parent);
                }
            }
        };
        let author = |ui: &mut Ui| {
            ui.add(Label::new(&self.commit.author).truncate())
                .on_hover_text(format!(
                    "Authored by {}  {}\nCommitted by {}  {}",
                    self.commit.author,
                    self.commit.authored,
                    self.commit.committer,
                    self.commit.committed
                ));
        };
        if beside {
            author(ui);
            ui.colored_label(MUTED, &self.commit.committed);
            ui.horizontal(|ui| comparison(ui, &mut self.parent));
        } else {
            ui.horizontal(|ui| {
                comparison(ui, &mut self.parent);
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.colored_label(MUTED, &self.commit.committed);
                    author(ui);
                });
            });
        }
        if previous != self.parent {
            self.view.change(
                ui.ctx(),
                Diff::for_commit(&self.commit, self.parent).unwrap(),
            );
        }
        ui.separator();
        action
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Preferences,
        beside: bool,
        view: View,
    ) -> Option<View> {
        let action = self.heading(ui, beside, view);
        self.view.show(ui, prefs, beside, view).or(action)
    }
}

impl FileView {
    pub fn new(ctx: &Context, repo: Arc<Repository>, range: Diff) -> Self {
        Self {
            files: Self::load(ctx, repo.clone(), range.clone()),
            repo,
            range,
            conflicts: HashSet::new(),
            patch: None,
            open_file: None,
            filter: String::new(),
            status: None,
            enter: false,
            last_size: Vec2::ZERO,
        }
    }

    pub fn mark_conflicts(&mut self, paths: &[PathBuf]) {
        self.conflicts.extend(paths.iter().cloned());
    }

    fn load(ctx: &Context, repo: Arc<Repository>, range: Diff) -> Read<Vec<Change>> {
        Read::Loading(Job::spawn(ctx, move || range.changes(&repo)))
    }

    fn change(&mut self, ctx: &Context, range: Diff) {
        self.files = Self::load(ctx, self.repo.clone(), range.clone());
        self.range = range;
        self.patch = None;
    }

    fn id(&self) -> Id {
        Id::new(("comparison", &self.repo.root, &self.range))
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Preferences,
        beside: bool,
        view: View,
    ) -> Option<View> {
        let mut action = None;
        let id = self.id();
        let Some(files) = self.files.show(ui) else {
            return action;
        };
        if files.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.colored_label(MUTED, "No changed files in this comparison.");
            });
            return action;
        }
        let area = ui.available_rect_before_wrap();
        let (paths, diff) = if beside && self.patch.is_none() {
            (area, None)
        } else if beside {
            let (top, bottom) = split(
                ui,
                "File list height",
                area,
                Side::Top,
                &mut prefs.files_height,
                108.0,
                94.0,
            );
            (top, Some(bottom))
        } else {
            let width = if view == View::Files {
                &mut prefs.expanded_width
            } else {
                &mut prefs.files_width
            };
            let (left, right) = split(ui, "File list width", area, Side::Left, width, 289.0, 305.0);
            (left, Some(right))
        };
        let mut list = pane(ui, paths, "files");
        list.spacing_mut().item_spacing = vec2(5.0, 4.0);
        list.spacing_mut().button_padding = vec2(7.0, 4.0);
        let selected = self.patch.as_ref().map(|p| p.index);
        let old_tree = prefs.tree;
        list.horizontal(|ui| {
            let count = if files.len() == 1 {
                "1 file".to_owned()
            } else {
                format!("{} files", files.len())
            };
            ui.label(RichText::new(count).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if view != View::Files && ui.button("Expand files").clicked() {
                    action = Some(View::Files);
                }
                ui.selectable_value(&mut prefs.tree, false, "List");
                ui.selectable_value(&mut prefs.tree, true, "Tree");
            });
        });
        let filter_changed = list
            .horizontal(|ui| {
                let width = (ui.available_width() - 143.0).max(90.0);
                let input = ui.add(
                    TextEdit::singleline(&mut self.filter)
                        .id(id.with("filter"))
                        .hint_text("Filter paths…")
                        .desired_width(width),
                );
                let mut changed = input.changed();
                if !self.filter.is_empty()
                    && ui
                        .small_button("×")
                        .on_hover_text("Clear path filter")
                        .clicked()
                {
                    self.filter.clear();
                    changed = true;
                }
                let old = self.status;
                ComboBox::from_id_salt("status")
                    .width(96.0)
                    .selected_text(self.status.map_or("All", status_name))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.status, None, "All");
                        for code in ['A', 'M', 'D', 'R'] {
                            ui.selectable_value(&mut self.status, Some(code), status_name(code));
                        }
                    });
                changed || self.status != old
            })
            .inner;
        let reordered = !prefs.tree && prefs.file_order.headings(&mut list);
        let mut shown = matching(files, &self.filter, self.status);
        if !prefs.tree {
            // Reorder only the projection. Selection, patches and focus
            // keep their original comparison indices and path identities.
            shown.sort_by(|&a, &b| {
                prefs.file_order.compare(
                    (&files[a].path, files[a].status),
                    (&files[b].path, files[b].status),
                )
            });
        }
        if std::mem::take(&mut self.enter) {
            let target = if selected.is_some_and(|index| shown.contains(&index)) {
                id.with("diff")
            } else if let Some(first) = shown.first() {
                let file = &files[*first];
                path_id(id, file)
            } else {
                id.with("filter")
            };
            ui.memory_mut(|m| m.request_focus(target));
        }
        if shown.len() < files.len() {
            list.colored_label(MUTED, format!("{} of {} files", shown.len(), files.len()));
        }
        let mut rows = FileRows {
            files,
            conflicts: &self.conflicts,
            selected,
            clicked: None,
            id,
            reveal: reordered
                || filter_changed
                || old_tree != prefs.tree
                || self.last_size != paths.size(),
        };
        self.last_size = paths.size();
        ScrollArea::vertical()
            .id_salt((id, prefs.tree))
            .min_scrolled_height(0.0)
            .auto_shrink(false)
            .show(&mut list, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.0;
                if shown.is_empty() {
                    ui.colored_label(MUTED, "No files match.");
                    if ui.button("Clear filters").clicked() {
                        self.filter.clear();
                        self.status = None;
                        self.last_size = Vec2::ZERO;
                    }
                } else if prefs.tree {
                    rows.folder(ui, &shown, 0);
                } else {
                    for &index in &shown {
                        rows.row(ui, index, false);
                    }
                }
            });
        if let Some((index, _, true)) = rows.clicked {
            self.open_file = Some(files[index].path.clone());
        }
        if let Some((index, file_id, _)) = rows.clicked
            && selected != Some(index)
        {
            let repo = self.repo.clone();
            let range = self.range.clone();
            let file = files[index].clone();
            self.patch = Some(Patch {
                index,
                file_id,
                position: DiffPosition::default(),
                data: Read::Loading(Job::spawn(ui.ctx(), move || {
                    let patch = range.patch(&repo, &file)?;
                    Ok(PatchLines::new(&patch))
                })),
            });
        }
        if let Some(rect) = diff {
            let padding = if beside { Vec2::ZERO } else { vec2(5.0, 0.0) };
            let mut diff = pane(
                ui,
                Rect::from_min_max(rect.min + padding, rect.max),
                "patch",
            );
            match self.patch.as_mut() {
                None => {
                    file_summary(&mut diff, files);
                }
                Some(patch) if !shown.contains(&patch.index) => {
                    diff.label("The selected file is hidden by the filters.");
                    if diff.button("Clear filters").clicked() {
                        self.filter.clear();
                        self.status = None;
                        self.last_size = Vec2::ZERO;
                    }
                }
                Some(patch) => {
                    patch.show(&mut diff, &files[patch.index], id.with("diff"));
                }
            }
        }
        action
    }
}

fn file_summary(ui: &mut Ui, files: &[Change]) {
    let area = ui.available_rect_before_wrap();
    if area.height() < 112.0 {
        ui.colored_label(MUTED, "Select a file to see its diff.");
        return;
    }
    let mut counts = [0; 5];
    for file in files {
        counts[match file.status {
            'A' => 0,
            'M' => 1,
            'D' => 2,
            'R' => 3,
            _ => 4,
        }] += 1;
    }
    let kinds = [
        ("added", GREEN),
        ("modified", AMBER),
        ("deleted", CORAL),
        ("renamed", BLUE),
        ("other", MUTED),
    ];
    let p = ui.painter();
    let center = area.center();
    let width = (area.width() - 24.0).clamp(0.0, 340.0);
    let summary = counts
        .iter()
        .zip(kinds)
        .filter(|(n, _)| **n > 0)
        .map(|(n, (kind, _))| format!("{n} {kind}"))
        .collect::<Vec<_>>()
        .join("   ·   ");
    let title = if files.len() == 1 {
        "1 file changed".into()
    } else {
        format!("{} files changed", files.len())
    };
    p.text(
        center - vec2(0.0, 40.0),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(18.0),
        TEXT,
    );
    let mut left = center.x - width * 0.5;
    for (count, (_, color)) in counts.into_iter().zip(kinds) {
        if count > 0 {
            let w = width * count as f32 / files.len() as f32;
            let rect =
                Rect::from_min_size(pos2(left, center.y - 17.0), vec2((w - 2.0).max(1.0), 5.0));
            p.rect_filled(rect, 2, color);
            left += w;
        }
    }
    ui.put(
        Rect::from_center_size(center + vec2(0.0, 4.0), vec2(area.width(), 20.0)),
        Label::new(RichText::new(&summary).size(14.0))
            .truncate()
            .halign(Align::Center),
    )
    .on_hover_text(summary);
    ui.painter().text(
        center + vec2(0.0, 39.0),
        Align2::CENTER_CENTER,
        "Select a file to see its diff.",
        FontId::proportional(14.0),
        MUTED,
    );
}

fn subject(ui: &mut Ui, commit: &Commit) {
    ui.add(Label::new(RichText::new(&commit.subject).strong().size(16.0)).truncate())
        .on_hover_text(&commit.subject);
}

fn parents(ui: &mut Ui, commit: &Commit, parent: &mut usize) {
    for (i, id) in commit.parents.iter().enumerate() {
        ui.selectable_value(parent, i, RichText::new(&id[..8]).monospace())
            .on_hover_text(format!("Compare with parent {}\n{id}", i + 1));
    }
}

fn path_id(comparison: Id, file: &Change) -> Id {
    comparison.with((&file.path, &file.from))
}

fn status_name(status: char) -> &'static str {
    match status {
        'A' => "Added",
        'D' => "Deleted",
        'M' => "Modified",
        'R' => "Renamed",
        _ => "Changed",
    }
}

fn matching(files: &[Change], filter: &str, status: Option<char>) -> Vec<usize> {
    let query = filter.to_lowercase().replace('\\', "/");
    files
        .iter()
        .enumerate()
        .filter_map(|(i, file)| {
            let matches = status.is_none_or(|s| s == file.status)
                && (query.is_empty()
                    || std::iter::once(&file.path).chain(&file.from).any(|p| {
                        p.to_string_lossy()
                            .to_lowercase()
                            .replace('\\', "/")
                            .contains(&query)
                    }));
            matches.then_some(i)
        })
        .collect()
}

// The immutable comparison owns the raw paths. Both presentations and the
// filtered list refer to its original indices, never visible row numbers.
struct FileRows<'a> {
    files: &'a [Change],
    conflicts: &'a HashSet<PathBuf>,
    selected: Option<usize>,
    clicked: Option<(usize, Id, bool)>,
    id: Id,
    reveal: bool,
}

impl FileRows<'_> {
    fn folder(&mut self, ui: &mut Ui, shown: &[usize], depth: usize) {
        let mut i = 0;
        while i < shown.len() {
            let file = &self.files[shown[i]];
            let mut parts = file.path.iter().skip(depth);
            let name = parts.next();
            if parts.next().is_none() || depth >= 32 {
                self.row(ui, shown[i], depth < 32);
                i += 1;
            } else {
                let start = i;
                i += 1;
                while i < shown.len() && self.files[shown[i]].path.iter().nth(depth) == name {
                    i += 1;
                }
                let folder = &shown[start..i];
                let path = file
                    .path
                    .iter()
                    .take(depth + 1)
                    .collect::<std::path::PathBuf>();
                let reveal = self.reveal
                    && self
                        .selected
                        .is_some_and(|selected| folder.contains(&selected));
                CollapsingHeader::new(name.unwrap().to_string_lossy())
                    .id_salt((self.id, path))
                    .open(reveal.then_some(true))
                    .default_open(true)
                    .show(ui, |ui| self.folder(ui, folder, depth + 1));
            }
        }
    }

    fn row(&mut self, ui: &mut Ui, index: usize, tree: bool) {
        let file = &self.files[index];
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
        let path = if let Some(old) = &file.from {
            format!("{} → {}", old.display(), file.path.display())
        } else {
            file.path.display().to_string()
        };
        let selected = self.selected == Some(index);
        let row_id = path_id(self.id, file);
        let height = 26.0;
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), height));
        let response = ui.interact(rect, row_id, Sense::click());
        let p = ui.painter();
        if selected || response.hovered() {
            p.rect_filled(rect, 3, if selected { SELECTED } else { TOOLBAR });
        }
        if response.has_focus() {
            p.rect_stroke(rect, 3, (1.0, TEAL), StrokeKind::Inside);
        }
        let y = rect.center().y;
        let badge = rect.left_center() + vec2(12.0, 0.0);
        p.rect_filled(
            Rect::from_center_size(badge, Vec2::splat(18.0)),
            4,
            color.gamma_multiply(0.13),
        );
        p.text(
            badge,
            Align2::CENTER_CENTER,
            file.status,
            FontId::monospace(13.0),
            color,
        );
        let label = if file.from.is_some() {
            path.as_str().into()
        } else {
            name.to_string_lossy()
        };
        let conflict = self.conflicts.contains(&file.path)
            || file
                .from
                .as_ref()
                .is_some_and(|p| self.conflicts.contains(p));
        if conflict {
            let tag =
                Rect::from_center_size(rect.right_center() - vec2(38.0, 0.0), vec2(66.0, 20.0));
            p.rect_filled(tag, 4, AMBER.gamma_multiply(0.11));
            p.text(
                tag.center(),
                Align2::CENTER_CENTER,
                "! Conflict",
                FontId::proportional(13.0),
                AMBER,
            );
        }
        let inset = if !tree && rect.width() >= 260.0 {
            text(
                p,
                rect.left() + 25.0,
                y,
                65.0,
                status_name(file.status),
                FontId::proportional(13.0),
                color,
            );
            94.0
        } else {
            28.0
        };
        text(
            p,
            rect.left() + inset,
            y,
            rect.width() - inset - if conflict { 77.0 } else { 3.0 },
            &label,
            FontId::proportional(14.5),
            TEXT,
        );
        let suffix = if conflict {
            " · Predicted merge conflict"
        } else {
            ""
        };
        let detail = format!("{} · {path}{suffix}", status_name(file.status));
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &detail));
        if (self.reveal && selected) || response.gained_focus() {
            response.scroll_to_me(None);
        }
        let copy = || ui.ctx().copy_text(file.path.to_string_lossy().into_owned());
        if response.has_focus() && ui.input(|i| i.events.contains(&Event::Copy)) {
            copy();
        }
        response.context_menu(|ui| {
            ui.label(&detail);
            if ui.button("Copy path").clicked() {
                copy();
                ui.close();
            }
        });
        if response.clicked() {
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                ui.memory_mut(|m| m.request_focus(self.id.with("diff")));
            } else {
                response.request_focus();
            }
            let open = crate::theme::file_double_click(&response)
                || ui.input(|i| i.key_pressed(Key::Enter));
            self.clicked = Some((index, row_id, open));
        }
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(detail);
    }
}

// Preferred pixel offsets belong to this patch. A larger viewport may
// temporarily clamp one axis. Keep the preferred position until the reader
// actually scrolls away from the clamped edge.
#[derive(Default)]
struct DiffPosition(Vec2);

impl DiffPosition {
    fn visible(&self, limit: Vec2) -> Vec2 {
        self.0.min(limit)
    }

    fn record(&mut self, actual: Vec2, limit: Vec2) {
        for axis in 0..2 {
            if actual[axis] < limit[axis] || self.0[axis] <= limit[axis] {
                self.0[axis] = actual[axis];
            }
        }
    }
}

struct PatchLines {
    rows: Vec<(String, Color32)>,
    columns: usize,
    added: usize,
    removed: usize,
}

impl PatchLines {
    fn new(patch: &str) -> Self {
        let mut in_hunk = false;
        let mut added = 0;
        let mut removed = 0;
        let mut columns = 0;
        let mut rows = Vec::new();
        for line in patch.lines() {
            // A type change can produce two sets of --- and +++ headers.
            // Inside a hunk those same prefixes are real file content.
            let color = if line.starts_with("diff --git ") {
                in_hunk = false;
                MUTED
            } else if line.starts_with("@@") {
                in_hunk = true;
                BLUE
            } else if !in_hunk {
                MUTED
            } else if line.starts_with('+') {
                added += 1;
                GREEN
            } else if line.starts_with('-') {
                removed += 1;
                CORAL
            } else {
                TEXT
            };
            let width = line.chars().map(|ch| if ch == '\t' { 4 } else { 1 }).sum();
            columns = columns.max(width);
            rows.push((line.to_owned(), color));
        }
        Self {
            rows,
            columns,
            added,
            removed,
        }
    }
}

struct Patch {
    index: usize,
    file_id: Id,
    data: Read<PatchLines>,
    position: DiffPosition,
}

impl Patch {
    fn show(&mut self, ui: &mut Ui, change: &Change, id: Id) {
        let path = change.path.to_string_lossy();
        let (header, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        ui.painter().rect_filled(header, 5, TOOLBAR);
        let lines = self.data.show(ui);
        let p = ui.painter();
        let mut right = header.right() - 10.0;
        if let Some(lines) = lines {
            for (prefix, n, color) in [("-", lines.removed, CORAL), ("+", lines.added, GREEN)] {
                if n > 0 {
                    let r = p.text(
                        pos2(right, header.center().y),
                        Align2::RIGHT_CENTER,
                        format!("{prefix}{n}"),
                        FontId::monospace(13.0),
                        color,
                    );
                    right = r.left() - 12.0;
                }
            }
        }
        text(
            p,
            header.left() + 10.0,
            header.center().y,
            right - header.left() - 10.0,
            &path,
            FontId::proportional(14.5),
            TEXT,
        );
        response.on_hover_text(path.as_ref());
        let Some(lines) = lines else { return };
        const HEIGHT: f32 = 18.0;
        let font = FontId::monospace(13.0);
        let width = ui.fonts_mut(|f| f.glyph_width(&font, 'M')) * lines.columns as f32 + 18.0;
        let content = vec2(width, HEIGHT * lines.rows.len() as f32);
        let area = ui.available_rect_before_wrap();
        let limit = (content - area.size()).max(Vec2::ZERO);
        let focus = ui.interact(area, id, Sense::focusable_noninteractive());
        if ui.rect_contains_pointer(area) && ui.input(|i| i.pointer.primary_clicked()) {
            focus.request_focus();
        }
        let mut offset = self.position.visible(limit);
        if focus.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            ui.input_mut(|input| {
                for (key, step) in [
                    (Key::ArrowUp, -HEIGHT),
                    (Key::ArrowDown, HEIGHT),
                    (Key::PageUp, -(area.height() / HEIGHT).floor() * HEIGHT),
                    (Key::PageDown, (area.height() / HEIGHT).floor() * HEIGHT),
                    (Key::Home, -limit.y),
                    (Key::End, limit.y),
                ] {
                    if input.consume_key(Modifiers::NONE, key) {
                        offset.y = (offset.y + step).clamp(0.0, limit.y);
                    }
                }
            });
        }
        // Unwrapped rows keep a fixed line height in every placement. Set
        // the extent for the entire patch even when its longest line is offscreen.
        let output = ScrollArea::both()
            .id_salt((id, self.file_id))
            .auto_shrink(false)
            .min_scrolled_height(0.0)
            .scroll_offset(offset)
            .show_viewport(ui, |ui, viewport| {
                ui.set_min_size(content);
                let top = ui.min_rect().min;
                let start = (viewport.top() / HEIGHT).floor() as usize;
                let end = ((viewport.bottom() / HEIGHT).ceil() as usize).min(lines.rows.len());
                for (index, (line, color)) in lines.rows.iter().enumerate().take(end).skip(start) {
                    let color = *color;
                    let pos = top + vec2(10.0, index as f32 * HEIGHT);
                    let p = ui.painter();
                    if matches!(color, GREEN | CORAL | BLUE) {
                        let r = Rect::from_min_size(
                            pos2(area.left(), pos.y),
                            vec2(area.width(), HEIGHT),
                        );
                        p.rect_filled(r, 0, color.gamma_multiply(0.10));
                        p.vline(
                            r.left() + 1.0,
                            r.y_range(),
                            (2.0, color.gamma_multiply(0.72)),
                        );
                    }
                    p.text(pos, Align2::LEFT_TOP, line, font.clone(), color);
                }
            });
        self.position.record(
            output.state.offset,
            (output.content_size - output.inner_rect.size()).max(Vec2::ZERO),
        );
        if focus.has_focus() {
            ui.painter()
                .rect_stroke(output.inner_rect, 2, (1.0, TEAL), StrokeKind::Inside);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_totals_exclude_headers_across_file_sections() {
        let patch = PatchLines::new(
            "diff --git a/a b/a\n--- a/a\n+++ /dev/null\n@@ -1 +0,0 @@\n---old\ndiff --git a/a b/a\n--- /dev/null\n+++ b/a\n@@ -0,0 +1,2 @@\n+++new\n+more",
        );
        assert_eq!((patch.added, patch.removed), (2, 1));
        assert_eq!(patch.rows[4].1, CORAL);
        assert_eq!(patch.rows[7].1, MUTED);
        assert_eq!(patch.rows[9].1, GREEN);
    }

    #[test]
    fn temporary_clamping_restores_each_axis_until_the_reader_scrolls() {
        let mut position = DiffPosition::default();
        let narrow = vec2(150.0, 1000.0);
        let wide = vec2(0.0, 500.0);
        assert_eq!(position.visible(narrow), Vec2::ZERO);
        position.record(vec2(75.0, 900.0), narrow);
        assert_eq!(position.visible(wide), vec2(0.0, 500.0));
        position.record(position.visible(wide), wide);
        assert_eq!(position.visible(narrow), vec2(75.0, 900.0));
        position.record(vec2(0.0, 430.0), wide);
        assert_eq!(position.visible(narrow), vec2(75.0, 430.0));
    }

    use crate::{
        session::Session,
        settings::Settings,
        workspace::{self, Dock},
    };
    use std::time::{Duration, Instant};

    fn frame(ctx: &Context, tab: &mut Session, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 660.0))),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                workspace::show(ui, tab, &mut Settings::default());
            });
        })
    }

    fn wait_for_read(ctx: &Context, tab: &mut Session) {
        let start = Instant::now();
        loop {
            frame(ctx, tab, vec![]);
            let details = &tab.inspector.as_ref().unwrap().view;
            if matches!(details.files, Read::Ready(_))
                && !matches!(
                    details.patch,
                    Some(Patch {
                        data: Read::Loading(_),
                        ..
                    })
                )
            {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn list_headers_reorder_with_mouse_and_keyboard_without_changing_the_patch() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let ctx = Context::default();
        let mut tab = Session::open(dir.path().into()).unwrap();
        tab.workspace.prefs.tree = false;
        tab.select(&ctx, 255, true);
        tab.top = 250.0;
        wait_for_read(&ctx, &mut tab);
        let view = &tab.inspector.as_ref().unwrap().view;
        let Read::Ready(Ok(files)) = &view.files else {
            panic!()
        };
        let ids = [path_id(view.id(), &files[0]), path_id(view.id(), &files[1])];
        let row = |i: usize| ctx.read_response(ids[i]).unwrap().rect.center();
        let click = |tab: &mut Session, pos: Pos2| {
            for pressed in [true, false] {
                frame(
                    &ctx,
                    tab,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click(&mut tab, row(1));
        wait_for_read(&ctx, &mut tab);
        assert!(row(0).y < row(1).y);
        let header = |output: &FullOutput, name: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == name => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap()
        };
        let output = frame(&ctx, &mut tab, vec![]);
        click(&mut tab, header(&output, "Path ↑"));
        let output = frame(&ctx, &mut tab, vec![]);
        header(&output, "Path ↓");
        assert!(row(0).y > row(1).y);
        frame(
            &ctx,
            &mut tab,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        let output = frame(&ctx, &mut tab, vec![]);
        assert!(row(0).y < row(1).y);
        click(&mut tab, header(&output, "Status"));
        let output = frame(&ctx, &mut tab, vec![]);
        header(&output, "Status ↑");
        assert_eq!(
            tab.inspector
                .as_ref()
                .unwrap()
                .view
                .patch
                .as_ref()
                .unwrap()
                .file_id,
            ids[1]
        );
    }

    #[test]
    fn double_click_and_enter_open_the_selected_commit_file() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let ctx = Context::default();
        let mut tab = Session::open(dir.path().into()).unwrap();
        let merge = tab.entries[255].commit.clone();
        tab.select(&ctx, 255, true);
        tab.top = 250.0;
        wait_for_read(&ctx, &mut tab);
        let view = &tab.inspector.as_ref().unwrap().view;
        let Read::Ready(Ok(files)) = &view.files else {
            panic!()
        };
        let row = path_id(view.id(), &files[1]);
        let expected = (merge.id, files[1].path.clone());
        let pos = ctx.read_response(row).unwrap().rect.center();
        for click in 0..2 {
            for pressed in [true, false] {
                frame(
                    &ctx,
                    &mut tab,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
            let request = tab.inspector.as_mut().unwrap().take_file();
            assert_eq!(request, (click == 1).then(|| expected.clone()));
        }
        tab.workspace.prefs.tree = false;
        frame(&ctx, &mut tab, vec![]);
        ctx.memory_mut(|m| m.request_focus(row));
        frame(
            &ctx,
            &mut tab,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(tab.inspector.as_mut().unwrap().take_file(), Some(expected));
    }

    // Exercise the real renderer and Git reader, including a non-default
    // merge parent, two files, a filter and an offset deep in the patch.
    #[test]
    fn docking_keeps_comparison_filter_focus_and_first_rendered_line() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let ctx = Context::default();
        let mut tab = Session::open(dir.path().into()).unwrap();
        let head = tab.repo.head.clone();
        let merge = tab.entries[255].commit.clone();
        tab.select(&ctx, 255, true);
        tab.top = 250.0;
        let details = tab.inspector.as_mut().unwrap();
        details.parent = 1;
        let details = &mut details.view;
        details.change(&ctx, Diff::for_commit(&merge, 1).unwrap());
        details.filter = "toolbar".into();
        details.status = Some('A');
        let id = details.id();
        wait_for_read(&ctx, &mut tab);
        let Read::Ready(Ok(files)) = &tab.inspector.as_ref().unwrap().view.files else {
            panic!()
        };
        assert_eq!(files.len(), 2);
        let file = &files[1];
        assert_eq!(file.path, std::path::Path::new("config/toolbar.toml"));
        let file_id = path_id(id, file);
        let pos = ctx.read_response(file_id).unwrap().rect.center();
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut tab,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        wait_for_read(&ctx, &mut tab);
        let diff = id.with("diff");
        let patch = tab.inspector.as_mut().unwrap().view.patch.as_mut().unwrap();
        let Read::Ready(Ok(lines)) = &patch.data else {
            panic!()
        };
        let row = lines
            .rows
            .iter()
            .position(|(line, _)| line == "+toolbar entry 075")
            .unwrap();
        let offset = vec2(0.0, row as f32 * 18.0);
        patch.position = DiffPosition(offset);
        ctx.memory_mut(|m| m.request_focus(diff));
        frame(&ctx, &mut tab, vec![]);
        for (dock, tree, view) in [
            (Dock::Below, true, View::Details),
            (Dock::Beside, false, View::Details),
            (Dock::Below, false, View::Details),
            (Dock::Below, false, View::Files),
            (Dock::Beside, true, View::Details),
        ] {
            ctx.memory_mut(|m| m.surrender_focus(diff));
            tab.dock(&ctx, dock);
            tab.workspace.view = view;
            tab.workspace.prefs.tree = tree;
            let output = frame(&ctx, &mut tab, vec![]);
            let first = output.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with("+toolbar entry ") => {
                    Some(t.galley.text())
                }
                _ => None,
            });
            assert_eq!(first, Some("+toolbar entry 075"));
            assert_eq!(ctx.memory(|m| m.focused()), Some(diff));
            assert_eq!(tab.selected, Some(255));
            let details = tab.inspector.as_ref().unwrap();
            assert_eq!(details.commit.id, merge.id);
            assert_eq!(details.parent, 1);
            let details = &details.view;
            assert_eq!(details.filter, "toolbar");
            assert_eq!(details.status, Some('A'));
            let patch = details.patch.as_ref().unwrap();
            assert_eq!(patch.file_id, file_id);
            assert_eq!(patch.position.0, offset);
            assert_eq!(tab.repo.head, head);
        }
        tab.hide_details();
        assert!(!tab.showing_details());
        tab.select(&ctx, 255, true);
        assert_eq!(
            tab.inspector
                .as_ref()
                .unwrap()
                .view
                .patch
                .as_ref()
                .unwrap()
                .position
                .0,
            offset
        );
        tab.select(&ctx, 254, true);
        assert!(tab.inspector.as_ref().unwrap().view.patch.is_none());
    }
}
