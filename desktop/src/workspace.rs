use crate::{history, session::Session, settings::Settings, theme::*};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    hash::Hash,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dock {
    Below,
    #[default]
    #[serde(other)]
    Beside,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Column {
    Status,
    Added,
    Removed,
    #[default]
    #[serde(other)]
    Path,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileOrder {
    pub(crate) column: Column,
    pub(crate) descending: bool,
}

impl FileOrder {
    pub fn compare(
        &self,
        a: (&std::path::Path, char),
        b: (&std::path::Path, char),
    ) -> std::cmp::Ordering {
        let paths = a.0.as_os_str().cmp(b.0.as_os_str());
        let order = match self.column {
            Column::Path | Column::Added | Column::Removed => paths,
            Column::Status => a.1.cmp(&b.1),
        };
        // Status groups keep full path order in either direction.
        (if self.descending {
            order.reverse()
        } else {
            order
        })
        .then(paths)
    }

    pub fn headings(&mut self, ui: &mut Ui) -> bool {
        let previous = *self;
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = vec2(5.0, 2.0);
            for (column, title) in [(Column::Status, "Status"), (Column::Path, "Path")] {
                let active = self.column == column;
                let label = if active {
                    let arrow = if self.descending { "↓" } else { "↑" };
                    RichText::new(format!("{title} {arrow}")).color(TEAL)
                } else {
                    RichText::new(title).color(MUTED)
                };
                let width = if column == Column::Status {
                    86.0
                } else {
                    ui.available_width()
                };
                let hit = ui.add_sized([width, 21.0], Button::new(label).frame(false));
                let direction = if active && !self.descending {
                    "descending"
                } else {
                    "ascending"
                };
                let action = format!("Sort by {title}, {direction}");
                hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &action));
                let hit = hit.on_hover_text(action);
                if hit.clicked() {
                    hit.request_focus();
                    self.descending = active && !self.descending;
                    self.column = column;
                }
            }
        });
        *self != previous
    }
}

/// Each file tree remembers only the folders toggled away from its worktree default.
pub(crate) struct FolderState<K> {
    default_collapsed: bool,
    toggled: HashSet<K>,
}

impl<K> Default for FolderState<K> {
    fn default() -> Self {
        Self {
            default_collapsed: false,
            toggled: HashSet::new(),
        }
    }
}

impl<K: Eq + Hash> FolderState<K> {
    pub fn set_default(&mut self, collapsed: bool) -> bool {
        if self.default_collapsed == collapsed {
            return false;
        }
        self.default_collapsed = collapsed;
        self.toggled.clear();
        true
    }

    pub fn is_collapsed(&self, key: &K) -> bool {
        self.default_collapsed != self.toggled.contains(key)
    }

    pub fn set_collapsed(&mut self, key: K, collapsed: bool) {
        if collapsed == self.default_collapsed {
            self.toggled.remove(&key);
        } else {
            self.toggled.insert(key);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub dock: Dock,
    pub sidebar: bool,
    sidebar_width: f32,
    beside_width: f32,
    below_height: f32,
    pub files_height: f32,
    pub files_width: f32,
    pub expanded_width: f32,
    pub tree: bool,
    pub collapse_folders: bool,
    pub file_order: FileOrder,
    pub structural: bool,
    pub explicit_line_actions: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) reviewed: BTreeMap<String, BTreeSet<String>>,
}

impl Preferences {
    pub fn reset_sizes(&mut self) {
        *self = Self {
            dock: self.dock,
            sidebar: self.sidebar,
            tree: self.tree,
            collapse_folders: self.collapse_folders,
            file_order: self.file_order,
            structural: self.structural,
            explicit_line_actions: self.explicit_line_actions,
            reviewed: std::mem::take(&mut self.reviewed),
            ..Self::default()
        };
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            dock: Dock::Beside,
            sidebar: true,
            sidebar_width: 0.0,
            beside_width: 0.0,
            below_height: 310.0,
            files_height: 192.0,
            files_width: 330.0,
            expanded_width: 440.0,
            tree: true,
            collapse_folders: false,
            file_order: FileOrder::default(),
            structural: false,
            explicit_line_actions: false,
            reviewed: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    #[default]
    History,
    Details,
    Files,
}

#[derive(Default)]
pub struct Workspace {
    pub prefs: Preferences,
    pub view: View,
    /// Sidebar sections toggled away from their initial expansion state.
    pub toggled: std::collections::BTreeSet<String>,
    pub focus_graph: bool,
    pub open_settings: bool,
    // Preserve the last focused workspace control while Layout owns focus.
    focused: Option<Id>,
    pub restore_focus: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    Hidden,
    Beside,
    Below,
    Full,
}

impl Workspace {
    fn placement(&self, size: Vec2) -> Placement {
        match self.view {
            View::History => return Placement::Hidden,
            View::Files => return Placement::Full,
            View::Details => {}
        }
        let beside = size.x > 940.0 && size.y >= 470.0;
        let below = size.x >= 650.0 && size.y >= 390.0;
        match self.prefs.dock {
            Dock::Beside if beside => Placement::Beside,
            _ if below => Placement::Below,
            _ if beside => Placement::Beside,
            // A temporary drawer uses the full workspace on small screens.
            _ => Placement::Full,
        }
    }

    fn finish_focus(&mut self, ctx: &Context, editing: bool) {
        // The layout menu click would surrender focus again if we requested
        // it before egui registered the target in its new rectangle.
        if std::mem::take(&mut self.restore_focus) {
            if let Some(id) = self.focused {
                ctx.memory_mut(|m| m.request_focus(id));
                ctx.request_repaint();
            }
        } else if !Popup::is_any_open(ctx) && !editing && !ctx.input(|i| i.pointer.any_down()) {
            self.focused = ctx.memory(|m| m.focused());
        }
    }
}

pub fn menu(ui: &mut Ui, session: &mut Session) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        ui.label(RichText::new("Inspector").font(bold(12.)).color(MUTED));
        for (dock, title) in [(Dock::Beside, "Beside"), (Dock::Below, "Below")] {
            let active = session.workspace.prefs.dock == dock;
            if ui.selectable_label(active, title).clicked() {
                session.dock(ui.ctx(), dock);
                ui.close();
            }
        }
        if ui
            .add_enabled(
                session.showing_details(),
                Button::new("Hide details").frame(false),
            )
            .on_hover_text("Return to history   Esc")
            .clicked()
        {
            session.hide_details();
            ui.close();
        }
    });
    crate::accounts::sheet::toggle(
        ui,
        "Repository sidebar",
        &mut session.workspace.prefs.sidebar,
    );
    crate::accounts::sheet::toggle(
        ui,
        "Collapse folders by default",
        &mut session.workspace.prefs.collapse_folders,
    )
    .on_hover_text("Applies to Tree view in Working Changes, commit details and comparisons for this worktree.");
    crate::accounts::sheet::toggle(
        ui,
        "Use buttons for line staging",
        &mut session.workspace.prefs.explicit_line_actions,
    )
    .on_hover_text("In Working Changes, click or drag text to select it. Only the adjacent button stages or unstages a line. Turn off to click anywhere on a changed row.");
}

pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// Reserve space for both panes. A smaller window only clamps the rendered
/// divider, never the saved size. Only a deliberate resize updates it.
pub fn split(
    ui: &mut Ui,
    name: &str,
    rect: Rect,
    side: Side,
    size: &mut f32,
    min: f32,
    keep: f32,
) -> (Rect, Rect) {
    let horizontal = matches!(side, Side::Left | Side::Right);
    let far = matches!(side, Side::Right | Side::Bottom);
    let axis = usize::from(!horizontal);
    let sign = if far { -1.0 } else { 1.0 };
    let origin = if far { rect.max[axis] } else { rect.min[axis] };
    const HALF: f32 = 0.5;
    let preferred = |width: f32| {
        if width > 0.0 {
            width
        } else {
            match side {
                Side::Left => (rect.width() * 0.14).round().clamp(154., 208.),
                Side::Right => (ui.ctx().content_rect().width() * 0.24)
                    .round()
                    .clamp(266., 400.),
                _ => min,
            }
        }
    };
    let max = (rect.size()[axis] - keep - HALF * 2.0).max(0.0);
    let range = |value: f32| value.clamp(min.min(max), max);
    let line = origin + sign * (range(preferred(*size)) + HALF);
    let mut grip = rect;
    grip.min[axis] = line - 4.;
    grip.max[axis] = line + 4.;
    let id = ui.id().with(name);
    let hit = ui
        .interact(grip, id, Sense::click_and_drag())
        .on_hover_cursor(if horizontal {
            CursorIcon::ResizeHorizontal
        } else {
            CursorIcon::ResizeVertical
        });
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Slider, true, name));
    if hit.dragged()
        && let Some(pointer) = hit.interact_pointer_pos()
    {
        *size = range((pointer[axis] - origin) * sign - HALF).round();
    }
    if hit.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    horizontal_arrows: horizontal,
                    vertical_arrows: !horizontal,
                    ..Default::default()
                },
            )
        });
        let (dec, inc) = if horizontal {
            (Key::ArrowLeft, Key::ArrowRight)
        } else {
            (Key::ArrowUp, Key::ArrowDown)
        };
        let delta = ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, inc) as i32 - i.consume_key(Modifiers::NONE, dec) as i32
        });
        if delta != 0 {
            *size = range(range(preferred(*size)) + sign * delta as f32 * 8.0);
        }
    }
    let line = origin + sign * (range(preferred(*size)) + HALF);
    let mut first = rect;
    let mut second = rect;
    first.max[axis] = line - HALF;
    second.min[axis] = line + HALF;
    let ink = if hit.hovered() || hit.dragged() || hit.has_focus() {
        TEAL
    } else {
        LINE
    };
    if horizontal {
        ui.painter().vline(line, rect.y_range(), (1.0, ink));
    } else {
        ui.painter().hline(rect.x_range(), line, (1.0, ink));
    }
    (first, second)
}

pub fn pane(ui: &mut Ui, rect: Rect, name: &str) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
    child.shrink_clip_rect(rect);
    child
}

pub fn show(
    ui: &mut Ui,
    session: &mut Session,
    settings: &mut Settings,
) -> Option<luxogit_core::WorktreeInUse> {
    if session.changes.editor.is_some() {
        crate::changes::editor_header(ui, session);
    }
    if let Some(editor) = &mut session.changes.editor {
        match editor.show(ui) {
            crate::resolve::Action::Stay => {}
            crate::resolve::Action::Close => session.changes.editor = None,
            crate::resolve::Action::Saved(path) => {
                session.changes.editor = None;
                session.changes.saved(ui.ctx(), &session.repo, path);
            }
        }
        return None;
    }
    if let Some(review) = &mut session.branches.review {
        let action = review.show(ui, &session.repo, &mut session.workspace.prefs);
        match action {
            crate::review::Action::LocalChanges => {
                session.branches.review = None;
                session.changes.open = true;
                session.changes.refresh(ui.ctx(), &session.repo);
            }
            crate::review::Action::Close => {
                session.branches.review = None;
                session.workspace.restore_focus = true;
            }
            crate::review::Action::Inspect(id) => {
                session.branches.review = None;
                session.follow(ui.ctx(), id);
            }
            crate::review::Action::ReviewInWorktree(target) => return Some(target),
            crate::review::Action::Request(request) => session.branches.request = Some(request),
            crate::review::Action::Stay => {}
        }
        return None;
    }
    let mut area = ui.available_rect_before_wrap();
    let mut body = ui.new_child(
        UiBuilder::new()
            .id(("workspace", &session.repo.root))
            .max_rect(area),
    );
    let ui = &mut body;
    let placement = if session.changes.open {
        Placement::Beside
    } else if session.viewer.is_some() && session.showing_details() {
        // Keep a separate file list even when the inspector normally fills
        // the window. Closing the file restores the user's layout.
        if area.width() >= 620.
            && (area.height() < 470.
                || session.workspace.prefs.dock == Dock::Beside
                || session.workspace.view == View::Files)
        {
            Placement::Beside
        } else {
            Placement::Below
        }
    } else {
        session.workspace.placement(area.size())
    };
    let prefs = &mut session.workspace.prefs;
    if prefs.sidebar && placement != Placement::Full {
        let keep = match placement {
            Placement::Beside => 860.0,
            Placement::Below => 700.0,
            _ => 630.0,
        };
        if area.width() >= keep + 165.0 {
            let (left, rest) = split(
                ui,
                "Repository width",
                area,
                Side::Left,
                &mut prefs.sidebar_width,
                155.0,
                keep,
            );
            area = rest;
            ui.painter().rect_filled(left, 0, RAIL);
            let mut sidebar = pane(ui, left.shrink(9.0), "sidebar");
            if session.viewer.as_ref().is_some_and(|v| v.busy()) {
                sidebar.disable();
            }
            history::sidebar(&mut sidebar, session);
        } else {
            let rail = area.split_left_right_at_x(area.left() + 38.0).0;
            area.min.x = rail.right();
            ui.painter().rect_filled(rail, 0, RAIL);
            let mut strip = pane(ui, rail.shrink(4.0), "rail");
            if session.viewer.as_ref().is_some_and(|v| v.busy()) {
                strip.disable();
            }
            let toggle = crate::icons::button(&mut strip, "List", "Repository sidebar", false);
            Popup::menu(&toggle).show(|ui| {
                ui.set_width(235.0);
                ui.set_max_height(420.0);
                history::sidebar(ui, session);
            });
        }
    }

    let prefs = &mut session.workspace.prefs;
    if session.changes.open {
        crate::changes::show(ui, area, session, settings);
        return None;
    }
    let (graph, inspector) = match placement {
        Placement::Hidden => (Some(area), None),
        Placement::Full => (None, Some(area)),
        Placement::Beside => {
            let (a, b) = split(
                ui,
                "Inspector width",
                area,
                Side::Right,
                &mut prefs.beside_width,
                260.0,
                if session.viewer.is_some() { 310. } else { 410. },
            );
            (Some(a), Some(b))
        }
        Placement::Below => {
            let (a, b) = split(
                ui,
                "Inspector height",
                area,
                Side::Bottom,
                &mut prefs.below_height,
                215.0,
                155.0,
            );
            (Some(a), Some(b))
        }
    };
    if let Some(rect) = inspector
        && let Some(details) = &mut session.inspector
    {
        ui.painter().rect_filled(rect, 0, PANEL);
        let mut panel = pane(ui, rect, "inspector");
        let view = session.workspace.view;
        let action = details.show(
            &mut panel,
            &mut session.workspace.prefs,
            placement == Placement::Beside,
            view,
            session.viewer.as_mut(),
        );
        let jump = details.take_actions(ui.ctx(), &mut session.branches);
        if let Some(next) = action {
            if next == View::History {
                session.hide_details();
            } else {
                session.workspace.view = next;
                session.workspace.restore_focus = true;
            }
            ui.ctx().request_repaint();
        }
        if let Some(id) = jump {
            session.follow(ui.ctx(), id);
        }
    }
    if let Some(rect) = graph {
        if session.viewer.is_some() {
            crate::viewer::show(&mut pane(ui, rect, "file viewer"), session);
        } else {
            history::graph(&mut pane(ui, rect, "graph"), session, settings);
        }
    }
    session.workspace.finish_focus(ui.ctx(), settings.editing());
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Profile;

    #[test]
    fn legacy_preferences_start_in_path_order_and_status_ties_use_full_paths() {
        use std::path::Path;
        let old: Preferences = serde_json::from_str(r#"{"tree":false}"#).unwrap();
        assert!(!old.collapse_folders);
        assert_eq!(old.file_order, FileOrder::default());
        assert!(!old.structural);
        assert!(!old.explicit_line_actions);
        let mut files = [
            (Path::new("web/config"), 'A'),
            (Path::new("lib/config"), 'A'),
            (Path::new("shared/config"), 'M'),
        ];
        files.sort_by(|a, b| old.file_order.compare(*a, *b));
        assert_eq!(files[0].0, Path::new("lib/config"));
        assert_eq!(files[1].0, Path::new("shared/config"));
        let order = FileOrder {
            column: Column::Status,
            descending: true,
        };
        files.sort_by(|a, b| order.compare(*a, *b));
        assert_eq!(files[0].1, 'M');
        assert_eq!(files[1].0, Path::new("lib/config"));
        assert_eq!(files[2].0, Path::new("web/config"));
    }

    #[test]
    fn small_windows_use_a_temporary_layout() {
        let workspace = Workspace {
            view: View::Details,
            ..Default::default()
        };
        assert_eq!(workspace.placement(vec2(1280.0, 660.0)), Placement::Beside);
        assert_eq!(workspace.placement(vec2(941.0, 580.0)), Placement::Beside);
        assert_eq!(workspace.placement(vec2(940.0, 580.0)), Placement::Below);
        assert_eq!(workspace.placement(vec2(760.0, 580.0)), Placement::Below);
        assert_eq!(workspace.placement(vec2(760.0, 360.0)), Placement::Full);
        assert_eq!(workspace.placement(vec2(1280.0, 660.0)), Placement::Beside);
        assert_eq!(workspace.prefs, Preferences::default());
    }

    #[test]
    fn independent_worktree_splits_round_trip_without_changing_graph_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("graph.json");
        let mut profile = Profile::default();
        profile.columns.move_to(1, 0);
        let work = dir.path().join("work");
        let review = dir.path().join("review");
        let preferred = Preferences {
            dock: Dock::Below,
            beside_width: 489.0,
            below_height: 413.0,
            files_height: 155.0,
            files_width: 371.0,
            expanded_width: 487.0,
            sidebar_width: 240.0,
            sidebar: false,
            tree: false,
            collapse_folders: true,
            structural: true,
            explicit_line_actions: true,
            reviewed: BTreeMap::new(),
            file_order: FileOrder {
                column: Column::Status,
                descending: true,
            },
        };
        profile.workspaces.insert(work, preferred);
        profile.workspaces.insert(review, Preferences::default());
        profile.save(&file).unwrap();
        assert_eq!(Profile::load(&file).unwrap(), profile);
    }
}
