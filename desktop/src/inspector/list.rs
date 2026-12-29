//! The visible rows are a projection of immutable Git paths. Build it on
//! filter, sort or folder changes, and paint only the viewport on scroll.
use super::*;
use crate::file_tree::Folder;
use crate::workspace::{Column, FileOrder, FolderState};
use std::collections::HashMap;

type Counts = HashMap<PathBuf, Option<[usize; 2]>>;

#[derive(Default)]
pub(super) struct ListState {
    counts: Option<io::Result<Counts>>,
    reading: Option<Job<Counts>>,
    searching: bool,
    folders: FolderState<PathBuf>,
    key: Option<(String, Option<char>, bool, FileOrder)>,
    rows: Vec<Row>,
    visible: usize,
    size: Vec2,
}

pub(super) struct List<'a> {
    pub id: Id,
    pub files: &'a [Change],
    pub conflicts: &'a HashSet<PathBuf>,
    pub selected: Option<usize>,
    pub progress: Option<&'a progress::Progress>,
    pub tree: &'a mut bool,
    pub collapse_folders: bool,
    pub order: &'a mut FileOrder,
    pub filter: &'a mut String,
    pub status: &'a mut Option<char>,
    pub expand: bool,
    pub enter: bool,
    pub can_open: bool,
}

#[derive(Default)]
pub(super) struct Selection {
    pub clicked: Option<usize>,
    pub open: bool,
    pub hidden: bool,
    pub expand: bool,
    pub clear_filter: bool,
}

enum Row {
    Folder {
        path: PathBuf,
        name: String,
        depth: usize,
        count: usize,
        open: bool,
    },
    File {
        index: usize,
        depth: usize,
    },
}

pub(super) fn path_id(comparison: Id, file: &Change) -> Id {
    comparison.with((&file.path, &file.from))
}

fn status_name(status: char) -> &'static str {
    match status {
        'A' => "Added",
        'D' => "Deleted",
        'M' => "Modified",
        'R' => "Renamed",
        'C' => "Copied",
        'T' => "Type changed",
        'U' => "Conflict",
        _ => "Changed",
    }
}
fn color(status: char) -> Color32 {
    match status {
        'A' => GREEN,
        'D' => CORAL,
        'M' | 'U' => AMBER,
        _ => BLUE,
    }
}

impl List<'_> {
    fn conflict(&self, file: &Change) -> bool {
        self.conflicts.contains(&file.path)
            || file
                .from
                .as_ref()
                .is_some_and(|p| self.conflicts.contains(p))
    }

    fn matches(&self, index: usize, file: &Change, needle: &str) -> bool {
        !self.progress.is_some_and(|p| p.only && p.reviewed(index))
            && self
                .status
                .is_none_or(|s| s == file.status || (s == 'U' && self.conflict(file)))
            && (needle.is_empty()
                || std::iter::once(&file.path).chain(&file.from).any(|p| {
                    p.to_string_lossy()
                        .to_lowercase()
                        .replace('\\', "/")
                        .contains(needle)
                }))
    }

    pub(super) fn first_match(&self) -> usize {
        let needle = self.filter.to_lowercase().replace('\\', "/");
        self.files
            .iter()
            .enumerate()
            .position(|(i, f)| self.matches(i, f, &needle))
            .unwrap_or(0)
    }

    fn count(&self, visible: usize) -> String {
        let n = self.files.len();
        if n != visible {
            format!("{visible} of {n} files")
        } else if n == 1 {
            "1 file changed".into()
        } else {
            format!("{n} files changed")
        }
    }
}

impl ListState {
    pub(super) fn pause(&mut self) {
        self.reading = None;
    }

    pub(super) fn invalidate(&mut self) {
        self.key = None;
    }

    fn project(&mut self, list: &List<'_>) {
        let needle = list.filter.to_lowercase().replace('\\', "/");
        let files = list.files;
        let mut shown = files
            .iter()
            .enumerate()
            .filter_map(|(i, f)| list.matches(i, f, &needle).then_some(i))
            .collect::<Vec<_>>();
        self.visible = shown.len();
        self.rows.clear();
        if *list.tree {
            // Path components keep a directory contiguous even when there
            // is also a deleted file at the same prefix.
            shown.sort_by(|&a, &b| files[a].path.cmp(&files[b].path));
            // Reveal the selection when returning from List in the expanded layout.
            // An automatic preview or a filter must leave folder choices alone.
            let filtered = !needle.is_empty()
                || list.status.is_some()
                || list.progress.is_some_and(|p| p.only);
            if matches!(self.key, Some((_, _, false, _)))
                && !filtered
                && !list.collapse_folders
                && let Some(i) = list.selected
            {
                for parent in files[i].path.ancestors().skip(1) {
                    self.folders.set_collapsed(parent.to_owned(), false);
                }
            }
            self.folder(files, &shown, 0, 0, filtered);
        } else {
            let counts = self.counts.as_ref().and_then(|r| r.as_ref().ok());
            let order = &*list.order;
            shown.sort_by(|&a, &b| {
                let (a, b) = (&files[a], &files[b]);
                if matches!(order.column, Column::Added | Column::Removed) {
                    let ix = usize::from(order.column == Column::Removed);
                    let count = |f: &Change| counts?.get(&f.path)?.as_ref().map(|n| n[ix]);
                    let cmp = count(a).cmp(&count(b));
                    (if order.descending { cmp.reverse() } else { cmp })
                        .then_with(|| a.path.as_os_str().cmp(b.path.as_os_str()))
                } else {
                    order.compare((&a.path, a.status), (&b.path, b.status))
                }
            });
            self.rows
                .extend(shown.into_iter().map(|index| Row::File { index, depth: 0 }));
        }
    }

    fn folder(
        &mut self,
        files: &[Change],
        indices: &[usize],
        depth: usize,
        level: usize,
        filtered: bool,
    ) {
        let mut i = 0;
        while i < indices.len() {
            let index = indices[i];
            let paths = indices[i..].iter().map(|&j| files[j].path.as_path());
            let Some(folder) = Folder::first(paths, depth, level) else {
                self.rows.push(Row::File { index, depth });
                i += 1;
                continue;
            };
            let start = i;
            i += folder.count;
            let open = filtered || !self.folders.is_collapsed(&folder.path);
            self.rows.push(Row::Folder {
                path: folder.path,
                name: folder.name,
                depth,
                count: folder.count,
                open,
            });
            if open {
                self.folder(files, &indices[start..i], depth + 1, folder.level, filtered);
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        list: &mut List<'_>,
        repo: &Arc<Repository>,
        range: &Diff,
        counts: &Latest,
    ) -> Selection {
        let mut result = Selection::default();
        if let Some(result) = self.reading.as_ref().and_then(Job::poll) {
            self.reading = None;
            self.counts = Some(result);
            if matches!(list.order.column, Column::Added | Column::Removed) {
                self.key = None;
            }
        }
        let compact = ui.available_height() < 190.0;
        let width = ui.available_width();
        // A conflict label needs room beside the path in branch previews.
        let stats = width
            >= if list.conflicts.is_empty() {
                340.0
            } else {
                420.0
            };
        let key = (list.filter.clone(), *list.status, *list.tree, *list.order);
        let mut reset =
            self.folders.set_default(list.collapse_folders) || self.key.as_ref() != Some(&key);
        if reset {
            self.project(list);
            self.key = Some(key);
        }
        ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
        ui.spacing_mut().button_padding = vec2(5.0, 4.0);
        ui.add_space(if compact { 3.0 } else { 10.0 });
        let prev_tree = *list.tree;
        let mut focus_search = false;
        let search_open = self.searching || !list.filter.is_empty();
        let count = list.count(self.visible);
        ui.allocate_ui_with_layout(
            vec2(width, 30.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                if list.expand {
                    result.expand = icons::button(ui, "Expand", "Expand files", false).clicked();
                }
                for (tree, name) in [(false, "List"), (true, "Tree")] {
                    let active = *list.tree == tree;
                    let hit = icons::button(ui, name, name, active);
                    hit.widget_info(|| {
                        WidgetInfo::selected(WidgetType::SelectableLabel, true, active, name)
                    });
                    if hit.clicked() {
                        hit.request_focus();
                        *list.tree = tree;
                    }
                    if hit.has_focus() {
                        if !hit.hovered() && ui.input(|i| !i.pointer.any_down()) {
                            hit.show_tooltip_text(name);
                        }
                        ui.memory_mut(|m| {
                            m.set_focus_lock_filter(
                                hit.id,
                                EventFilter {
                                    horizontal_arrows: true,
                                    ..Default::default()
                                },
                            )
                        });
                        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
                            *list.tree = true;
                        }
                        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
                            *list.tree = false;
                        }
                    }
                }
                let filter = icons::button(ui, "Filter", "Filter by status", list.status.is_some());
                Popup::menu(&filter).show(|ui| {
                    ui.set_min_width(134.0);
                    if ui
                        .selectable_value(list.status, None, "All statuses")
                        .clicked()
                    {
                        ui.close();
                    }
                    for code in ['A', 'M', 'D', 'R', 'C', 'T', 'U'] {
                        if list
                            .files
                            .iter()
                            .any(|f| f.status == code || (code == 'U' && list.conflict(f)))
                            && ui
                                .selectable_value(list.status, Some(code), status_name(code))
                                .clicked()
                        {
                            ui.close();
                        }
                    }
                });
                if icons::button(ui, "Find", "Filter paths", search_open).clicked() {
                    self.searching = !search_open;
                    focus_search = self.searching;
                    if !self.searching {
                        list.filter.clear();
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let title = if ui.available_width() < 86.0 {
                        if self.visible != list.files.len() {
                            format!("{}/{} files", self.visible, list.files.len())
                        } else if self.visible == 1 {
                            "1 file".to_owned()
                        } else {
                            format!("{} files", self.visible)
                        }
                    } else {
                        count.clone()
                    };
                    let label = ui.add(
                        Label::new(RichText::new(title).font(bold(14.0)).color(INK)).truncate(),
                    );
                    label.on_hover_text(&count);
                });
            },
        );
        ui.add_space(if compact { 2.0 } else { 6.0 });
        if self.searching || !list.filter.is_empty() || list.status.is_some() {
            ui.horizontal(|ui| {
                if let Some(s) = *list.status
                    && ui.small_button(format!("{} ×", status_name(s))).clicked()
                {
                    *list.status = None;
                }
                if self.searching || !list.filter.is_empty() {
                    let edit = ui.add(
                        TextEdit::singleline(list.filter)
                            .id(list.id.with("filter"))
                            .hint_text("Filter paths…")
                            .desired_width((ui.available_width() - 34.0).max(46.0)),
                    );
                    if focus_search {
                        edit.request_focus();
                    }
                    if icons::button(ui, "Close", "Clear path filter", false).clicked() {
                        list.filter.clear();
                        self.searching = false;
                    }
                }
            });
            ui.add_space(4.0);
        }
        if !*list.tree {
            if (stats || matches!(list.order.column, Column::Added | Column::Removed))
                && self.counts.is_none()
                && self.reading.is_none()
            {
                let repo = repo.clone();
                let range = range.clone();
                self.reading = Some(counts.submit(ui.ctx(), move |cancel| {
                    range.line_counts_cancellable(&repo, cancel)
                }));
            }
            headings(ui, list.order, stats);
        }
        let key = (list.filter.clone(), *list.status, *list.tree, *list.order);
        if self.key.as_ref() != Some(&key) {
            self.project(list);
            self.key = Some(key);
            reset = true;
            ui.ctx().request_repaint();
        }
        if prev_tree != *list.tree {
            ui.ctx().request_repaint();
        }
        if let Some(index) = list.selected {
            result.hidden = !list.matches(
                index,
                &list.files[index],
                &list.filter.to_lowercase().replace('\\', "/"),
            );
        }
        if self.rows.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(MUTED, "No files match.");
                if ui.small_button("Clear filters").clicked() {
                    list.filter.clear();
                    *list.status = None;
                    self.searching = false;
                    result.clear_filter = true;
                }
            });
            return result;
        }
        let row_height = if compact {
            28.0
        } else if list.expand {
            36.0
        } else {
            40.0
        };
        let row_id = |i: usize| path_id(list.id, &list.files[i]);
        let mut chosen = list.selected;
        if list.enter {
            let focus = if chosen.is_some() && !result.hidden {
                list.id.with("diff")
            } else if let Some(index) = self.rows.iter().find_map(|r| {
                if let Row::File { index, .. } = r {
                    Some(*index)
                } else {
                    None
                }
            }) {
                row_id(index)
            } else {
                list.id.with("filter")
            };
            ui.memory_mut(|m| m.request_focus(focus));
        }
        let focused = ui.memory(|m| m.focused());
        let arrows = ui.input(|i| i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp));
        if arrows
            && let Some(id) = focused
            && let Some(current) = self
                .rows
                .iter()
                .position(|r| matches!(r,Row::File{index,..} if row_id(*index)==id))
        {
            let down = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));
            if down || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
                let next = if down {
                    self.rows[current + 1..]
                        .iter()
                        .find(|r| matches!(r, Row::File { .. }))
                } else {
                    self.rows[..current]
                        .iter()
                        .rev()
                        .find(|r| matches!(r, Row::File { .. }))
                };
                if let Some(Row::File { index, .. }) = next {
                    chosen = Some(*index);
                    result.clicked = chosen;
                    ui.memory_mut(|m| m.request_focus(row_id(*index)));
                    reset = true;
                }
            }
        }
        let size = ui.available_size();
        let mut scroll = ScrollArea::vertical()
            .id_salt((list.id, *list.tree))
            .min_scrolled_height(0.0)
            .auto_shrink(false);
        if (reset || self.size != size)
            && let Some(i) = self
                .rows
                .iter()
                .position(|r| matches!(r,Row::File{index,..} if Some(*index)==chosen))
        {
            scroll = scroll
                .vertical_scroll_offset(((i as f32 + 0.5) * row_height - size.y * 0.5).max(0.0));
        }
        self.size = size;
        let mut toggle = None;
        let filtered = !list.filter.is_empty()
            || list.status.is_some()
            || list.progress.is_some_and(|p| p.only);
        scroll.show_rows(ui, row_height, self.rows.len(), |ui, range| {
            ui.set_min_width(ui.available_width());
            for row in &self.rows[range] {
                let (_, r) = ui.allocate_space(vec2(ui.available_width(), row_height));
                match row {
                    Row::Folder {
                        path,
                        name,
                        count,
                        depth,
                        open,
                    } => {
                        let hit = ui.interact(r, list.id.with(path), Sense::click());
                        let p = ui.painter();
                        if hit.hovered() || hit.has_focus() {
                            p.rect_filled(r, 5, TOOLBAR);
                        }
                        let x = r.left() + (*depth as f32 * 18.0).min((r.width() - 130.0).max(0.0));
                        let y = r.center().y;
                        icons::paint(
                            ui,
                            if *open { "Down" } else { "Chevron" },
                            pos2(x + 11.0, y),
                            11.0,
                            MUTED,
                        );
                        icons::paint(ui, "Folder", pos2(x + 31.0, y), 16.0, MUTED);
                        text(
                            p,
                            x + 45.0,
                            y,
                            r.right() - x - 78.0,
                            name,
                            FontId::proportional(14.0),
                            MUTED,
                        );
                        if *count > 1 {
                            p.text(
                                r.right_center() - vec2(9.0, 0.0),
                                Align2::RIGHT_CENTER,
                                count,
                                FontId::proportional(12.0),
                                MUTED,
                            );
                        }
                        hit.widget_info(|| {
                            WidgetInfo::labeled(WidgetType::Button, true, path.to_string_lossy())
                        });
                        if hit.clicked() && !filtered {
                            toggle = Some((path.clone(), *open));
                        }
                        hit.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(path.to_string_lossy());
                    }
                    Row::File { index, depth } => {
                        self.file(ui, list, &mut result, (*index, *depth), r, stats);
                    }
                }
            }
        });
        if let Some((path, was_open)) = toggle {
            self.folders.set_collapsed(path, was_open);
            self.project(list);
            ui.ctx().request_repaint();
        }
        result
    }
    fn file(
        &self,
        ui: &mut Ui,
        list: &List<'_>,
        selection: &mut Selection,
        (index, depth): (usize, usize),
        r: Rect,
        stats: bool,
    ) {
        let file = &list.files[index];
        let id = path_id(list.id, file);
        let hit = ui.interact(r, id, Sense::click());
        let selected = list.selected == Some(index);
        let name = file.path.file_name().unwrap_or_default().to_string_lossy();
        let path = if let Some(old) = &file.from {
            format!("{} → {}", old.display(), file.path.display())
        } else {
            file.path.display().to_string()
        };
        let conflict = list.conflict(file);
        let counts = self
            .counts
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|t| t.get(&file.path))
            .copied();
        let p = ui.painter();
        if selected || hit.hovered() {
            p.rect_filled(
                r,
                5,
                if selected {
                    Color32::from_rgb(40, 52, 64)
                } else {
                    TOOLBAR
                },
            );
        }
        if hit.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            if ui
                .ctx()
                .input(|i| i.modifiers.is_none() && !i.pointer.any_down())
            {
                p.rect_stroke(r, 5, (1.0, TEAL), StrokeKind::Inside);
            }
        }
        let y = r.center().y;
        let mut left = r.left();
        let mut right = r.right() - 8.0;
        if *list.tree {
            let reserve = if file.from.is_some() { 212. } else { 130. };
            left += (depth.min(6) as f32 * 18.0).min((r.width() - reserve).max(0.0));
            icons::paint(ui, "Changes", pos2(left + 16.0, y), 16.0, MUTED);
            left += 32.0;
            let badge = p.text(
                pos2(right, y),
                Align2::RIGHT_CENTER,
                file.status,
                bold(13.5),
                color(file.status),
            );
            right = badge.left() - 6.0;
        } else {
            p.text(
                pos2(left + 12.0, y),
                Align2::CENTER_CENTER,
                file.status,
                bold(13.0),
                color(file.status),
            );
            let inset = status_width(r.width());
            if inset > 36.0 {
                text(
                    p,
                    left + 26.0,
                    y,
                    inset - 28.0,
                    status_name(file.status),
                    FontId::proportional(12.5),
                    TEXT,
                );
            }
            left += inset;
            if stats {
                for (i, prefix, ink) in [(0, "+", GREEN), (1, "−", CORAL)] {
                    let at = pos2(right - (1 - i) as f32 * STAT_WIDTH, y);
                    let (value, ink) = match counts.flatten() {
                        Some(n) if n[i] > 0 => (format!("{prefix}{}", n[i]), ink),
                        Some(_) => ("0".to_owned(), MUTED),
                        None if self.reading.is_some() => ("…".to_owned(), MUTED),
                        None if counts.is_none() => ("!".to_owned(), AMBER),
                        None => ("—".to_owned(), MUTED),
                    };
                    p.text(
                        at,
                        Align2::RIGHT_CENTER,
                        value,
                        FontId::monospace(13.0),
                        ink,
                    );
                }
                right -= 2.0 * STAT_WIDTH;
            }
        }
        if conflict {
            let tag = Rect::from_center_size(pos2(right - 34.0, y), vec2(68.0, 21.0));
            p.rect_filled(tag, 4, AMBER.gamma_multiply(0.11));
            p.text(
                tag.center(),
                Align2::CENTER_CENTER,
                "! Conflict",
                FontId::proportional(12.5),
                AMBER,
            );
            right = tag.left() - 5.0;
        }
        let reviewed = list.progress.is_some_and(|p| p.reviewed(index));
        if reviewed {
            checkmark(p, pos2(right - 10., y));
            right -= 22.;
        }
        let ink = if selected { INK } else { TEXT };
        let space = (right - left).max(0.0);
        if *list.tree && file.from.is_none() {
            text(p, left, y, space, &name, FontId::proportional(14.0), ink);
        } else {
            let (prefix, filename) = path.split_at(path.len() - name.len());
            let mut job = text::LayoutJob::default();
            let style = |font_id, color| TextFormat {
                font_id,
                color,
                ..Default::default()
            };
            if !prefix.is_empty() {
                job.append(prefix, 0.0, style(FontId::proportional(13.0), MUTED));
            }
            job.append(filename, 0.0, style(bold(13.5), ink));
            job.wrap = text::TextWrapping::truncate_at_width(space);
            let galley = p.layout_job(job);
            if !galley.elided {
                p.galley(pos2(left, y - galley.size().y * 0.5), galley, ink);
            } else {
                // A long prefix must not hide the destination. For a rename,
                // reserve both ends of the row instead of clipping the arrow.
                if let Some(from) = &file.from {
                    let old = from.file_name().unwrap_or_default().to_string_lossy();
                    let font = FontId::proportional(13.);
                    let width = p
                        .layout_no_wrap(old.to_string(), font.clone(), MUTED)
                        .size()
                        .x
                        .min(((space - 22.) * 0.46).max(0.));
                    text(p, left, y, width, &old, font, MUTED);
                    p.text(
                        pos2(left + width + 11., y),
                        Align2::CENTER_CENTER,
                        "→",
                        FontId::proportional(13.),
                        TEAL,
                    );
                    left += width + 22.;
                } else {
                    // Preserve the tail of the containing path next to its filename.
                    let w = p.layout_no_wrap(name.to_string(), bold(13.5), ink).size().x;
                    let prefix_width = (space - w - 3.).max(0.);
                    if prefix_width > 18. {
                        let suffix = file
                            .path
                            .parent()
                            .and_then(|p| p.file_name())
                            .map(|s| s.to_string_lossy())
                            .unwrap_or_default();
                        text(
                            p,
                            left,
                            y,
                            prefix_width,
                            &format!("…/{suffix}/"),
                            FontId::proportional(13.),
                            MUTED,
                        );
                        left += prefix_width + 3.;
                    }
                }
                text(p, left, y, right - left, filename, bold(13.5), ink);
            }
        }
        let mut detail = format!(
            "{} · {path}{}",
            status_name(file.status),
            if conflict {
                " · Predicted merge conflict"
            } else {
                ""
            }
        );
        if reviewed {
            detail.push_str(" · Reviewed");
        }
        match counts {
            Some(Some([added, removed])) => {
                detail.push_str(&format!("\n+{added} added · −{removed} removed"))
            }
            Some(None) => detail.push_str("\nBinary file"),
            None if self.reading.is_some() => detail.push_str("\nReading line counts…"),
            None if self.counts.is_some() => detail.push_str("\nLine counts unavailable."),
            None => {}
        }
        hit.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, &detail)
        });
        if hit.gained_focus() {
            hit.scroll_to_me(None);
        }
        let copy = || ui.ctx().copy_text(file.path.to_string_lossy().into_owned());
        if hit.has_focus() && ui.input(|i| i.events.contains(&Event::Copy)) {
            copy();
        }
        hit.context_menu(|ui| {
            ui.set_max_width(360.0);
            ui.label(&detail);
            if list.can_open && ui.button("Open large viewer").clicked() {
                selection.clicked = Some(index);
                selection.open = true;
                ui.close();
            }
            if ui.button("Copy path").clicked() {
                copy();
                ui.close();
            }
            if let Some(from) = &file.from
                && ui.button("Copy previous path").clicked()
            {
                ui.ctx().copy_text(from.to_string_lossy().into_owned());
                ui.close();
            }
        });
        if hit.clicked() {
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            if enter {
                ui.memory_mut(|m| m.request_focus(list.id.with("diff")));
            } else {
                hit.request_focus();
            }
            selection.clicked = Some(index);
            selection.open = list.can_open && (enter || crate::theme::file_double_click(&hit));
        }
        if hit.has_focus() && !hit.hovered() && ui.input(|i| !i.pointer.any_down()) {
            hit.show_tooltip_text(&detail);
        }
        hit.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(detail);
    }
}

const STAT_WIDTH: f32 = 64.0;
fn status_width(width: f32) -> f32 {
    if width < 220.0 { 28.0 } else { 87.0 }
}

fn headings(ui: &mut Ui, order: &mut FileOrder, counts: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
    let status = status_width(r.width());
    let path_width = r.width() - status - if counts { 2.0 * STAT_WIDTH } else { 0.0 };
    ui.painter().hline(r.x_range(), r.bottom(), (1.0, LINE));
    for (column, label, x, w) in [
        (Column::Status, "Status", 0.0, status),
        (Column::Path, "Path", status, path_width),
        (Column::Added, "Added", status + path_width, STAT_WIDTH),
        (
            Column::Removed,
            "Removed",
            status + path_width + STAT_WIDTH,
            STAT_WIDTH,
        ),
    ] {
        if !counts && matches!(column, Column::Added | Column::Removed) {
            continue;
        }
        let active = order.column == column;
        let desc = active && !order.descending;
        let header = if active {
            format!("{label} {}", if order.descending { "↓" } else { "↑" })
        } else {
            label.into()
        };
        let rect = Rect::from_min_size(r.min + vec2(x, 0.0), vec2(w, r.height()));
        let hit = ui.interact(rect, ui.id().with(label), Sense::click());
        if hit.hovered() || hit.has_focus() {
            ui.painter().rect_filled(rect, 3, TOOLBAR);
        }
        let ink = if active { TEAL } else { MUTED };
        if matches!(column, Column::Added | Column::Removed) {
            ui.painter().text(
                rect.right_center() - vec2(8.0, 0.0),
                Align2::RIGHT_CENTER,
                &header,
                FontId::proportional(12.0),
                ink,
            );
        } else {
            text(
                ui.painter(),
                rect.left() + 2.0,
                rect.center().y,
                rect.width() - 4.0,
                &header,
                FontId::proportional(12.0),
                ink,
            );
        }
        let action = format!(
            "Sort by {label}, {}",
            if desc { "descending" } else { "ascending" }
        );
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &action));
        if hit.clicked() {
            hit.request_focus();
            order.column = column;
            order.descending = desc;
        }
        hit.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(action);
    }
}
