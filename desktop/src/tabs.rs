//! Use canonical worktree paths for focus, drag and activation. Positions are
//! measured before any drag displacement so nearby tabs cannot swap twice.
use crate::{App, Job, Opening, icons, resume, theme::*};
use eframe::egui::*;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const HEIGHT: f32 = 36.0;
const GAP: f32 = 2.0;

#[derive(Clone)]
struct DragTab {
    path: PathBuf,
    offset: f32,
}

fn moved_index(active: usize, from: usize, to: usize) -> usize {
    if active == from {
        to
    } else if from < active && active <= to {
        active - 1
    } else if to <= active && active < from {
        active + 1
    } else {
        active
    }
}

#[derive(Default)]
struct Status {
    paused: bool,
    message: bool,
    editing: bool,
    changed: bool,
}

impl Status {
    fn for_tab(tab: &crate::Session) -> Self {
        Self {
            paused: tab.changes.paused(),
            message: tab.changes.has_commit_draft(),
            editing: tab.viewer.as_ref().is_some_and(|v| v.dirty())
                || tab.changes.editor.as_ref().is_some_and(|e| e.dirty()),
            changed: tab.changes.counts().is_some_and(|(n, _)| n > 0),
        }
    }

    fn label(&self, title: &str) -> String {
        let mut label = title.to_owned();
        for (show, state) in [
            (self.paused, "Operation in progress"),
            (self.message, "Commit draft"),
            (self.editing, "Unsaved edits"),
            (self.changed, "Working changes"),
        ] {
            if show {
                label.push_str(" · ");
                label.push_str(state);
            }
        }
        label
    }

    fn width(&self) -> f32 {
        15. * [self.paused, self.message || self.editing, self.changed]
            .into_iter()
            .filter(|v| *v)
            .count() as f32
    }

    fn paint(&self, p: &Painter, mut at: Pos2) {
        if self.paused {
            let points = [vec2(0., -5.), vec2(5., 0.), vec2(0., 5.), vec2(-5., 0.)];
            p.add(Shape::convex_polygon(
                points.map(|v| at + v).to_vec(),
                CORAL,
                Stroke::NONE,
            ));
            at.x += 15.;
        }
        if self.message || self.editing {
            // A pencil and a dot remain distinct without color.
            let pencil = [
                vec2(-5., 5.),
                vec2(-4., 1.),
                vec2(2., -5.),
                vec2(5., -2.),
                vec2(-1., 4.),
            ];
            p.add(Shape::convex_polygon(
                pencil.map(|v| at + v).to_vec(),
                AMBER,
                Stroke::NONE,
            ));
            p.line_segment([at + vec2(0., -3.), at + vec2(3., 0.)], (1., PANEL));
            at.x += 15.;
        }
        if self.changed {
            p.circle_filled(at, 2.7, AMBER);
        }
    }
}

struct Tab<'a> {
    id: Id,
    title: &'a str,
    status: Status,
    rect: Rect,
    active: bool,
    compact: bool,
}

impl Tab<'_> {
    fn body(&self) -> Rect {
        let trailing =
            if self.compact { 24.0 } else { 29.0 } + if self.active { 23.0 } else { 0.0 };
        self.rect.with_max_x(self.rect.right() - trailing)
    }

    fn paint(&self, ui: &Ui, dx: f32, hovered: bool, focused: bool, moving: bool) {
        let rect = self.rect.translate(vec2(dx, 0.0));
        if !ui.is_rect_visible(rect) {
            return;
        }
        let p = ui.painter();
        if self.active || hovered || focused || moving {
            p.rect_filled(
                rect,
                0,
                if moving {
                    Color32::from_rgb(38, 52, 67)
                } else if self.active {
                    TOOLBAR
                } else {
                    PANEL
                },
            );
        }
        if self.active || moving {
            p.rect_filled(rect.with_max_y(rect.top() + 2.0), 0, TEAL);
        } else {
            p.vline(rect.right() - 0.5, rect.y_range(), (1.0, LINE));
        }
        if focused {
            p.rect_stroke(
                self.body().translate(vec2(dx, 0.0)).shrink(3.0),
                4,
                (1.0, BLUE),
                StrokeKind::Inside,
            );
        }
        let color = if self.active || moving { INK } else { MUTED };
        if !self.compact {
            icons::paint(
                ui,
                "Repository",
                rect.left_center() + vec2(20.0, 0.0),
                16.0,
                if self.active { TEAL } else { color },
            );
        }
        let start = rect.left() + if self.compact { 7.0 } else { 36.0 };
        let room = self.body().right() + dx - start - self.status.width() - 5.;
        let font = bold(if self.compact { 12.0 } else { 13.0 });
        text(
            p,
            start,
            rect.center().y,
            room,
            self.title,
            font.clone(),
            color,
        );
        if self.status.width() > 0. {
            let width = p
                .layout_no_wrap(self.title.to_owned(), font, color)
                .size()
                .x
                .min(room);
            let at = pos2(start + width + 10.0, rect.center().y + 1.0);
            self.status.paint(p, at);
        }
    }

    fn control(&self, ui: &Ui, dx: f32, menu: bool) -> Response {
        let (icon, label, size) = if menu {
            ("Down", "Repository menu".into(), 11.0)
        } else {
            ("Close", format!("Close {}", self.title), 12.0)
        };
        let right = self.rect.right() - if self.compact { 13.0 } else { 17.0 };
        let center = pos2(
            right + dx - if menu { 23.0 } else { 0.0 },
            self.rect.center().y,
        );
        let rect = Rect::from_center_size(center, vec2(21.0, 24.0));
        let hit = ui.interact(rect, self.id.with(icon), Sense::click());
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, hit.enabled(), &label));
        let hot = hit.hovered() || hit.has_focus();
        if hot {
            ui.painter().rect_filled(rect, 4, LINE);
        }
        icons::paint(ui, icon, center, size, if hot { INK } else { MUTED });
        hit.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(label)
    }
}

fn drop_slot(tabs: &[Tab<'_>], from: usize, x: f32) -> usize {
    tabs.iter()
        .enumerate()
        .filter(|(i, tab)| {
            *i != from && x > tab.body().center().x + if *i < from { 12.0 } else { -12.0 }
        })
        .count()
}

fn item(ui: &mut Ui, icon: &str, label: &str) -> bool {
    let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, hit.enabled(), label));
    if hit.hovered() || hit.has_focus() {
        ui.painter()
            .rect_filled(rect, 4, Color32::from_rgb(49, 68, 88));
    }
    icons::paint(ui, icon, rect.left_center() + vec2(19.0, 0.0), 17.0, MUTED);
    text(
        ui.painter(),
        rect.left() + 38.0,
        rect.center().y,
        rect.width() - 44.0,
        label,
        FontId::proportional(13.0),
        INK,
    );
    if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        ui.close();
        return true;
    }
    false
}

fn menu(hit: &Response) -> Popup<'_> {
    Popup::menu(hit).frame(
        Frame::popup(&hit.ctx.style())
            .fill(MENU)
            .inner_margin(5)
            .corner_radius(8),
    )
}

/// Show only the shortest parent suffix that distinguishes identical names.
pub(super) fn worktree_title<'a>(root: &Path, peers: impl Iterator<Item = &'a Path>) -> String {
    let name = root
        .file_name()
        .unwrap_or(root.as_os_str())
        .to_string_lossy();
    let Some(parent) = root.parent() else {
        return name.into_owned();
    };
    let depth = peers
        .filter(|p| *p != root && p.file_name() == root.file_name())
        .filter_map(Path::parent)
        .map(|other| {
            parent
                .components()
                .rev()
                .zip(other.components().rev())
                .take_while(|(a, b)| a == b)
                .count()
                + 1
        })
        .max()
        .unwrap_or(0);
    if depth == 0 {
        return name.into_owned();
    }
    let mut parts = parent
        .components()
        .rev()
        .take(depth)
        .map(|p| p.as_os_str().to_string_lossy())
        .collect::<Vec<_>>();
    parts.reverse();
    format!("{name} · {}", parts.join("/"))
}

type Titles = Arc<[(PathBuf, String)]>;

fn tab_titles<'a>(cache: &mut Titles, roots: impl Iterator<Item = &'a Path> + Clone) -> Titles {
    // Include off-screen tabs. A refresh can replace a Session without
    // changing its root, while restoring or reordering can change any slot.
    if roots
        .clone()
        .map(Path::as_os_str)
        .eq(cache.iter().map(|(root, _)| root.as_os_str()))
    {
        return cache.clone();
    }

    let mut titles: Vec<_> = roots.map(|path| (path.to_owned(), String::new())).collect();
    let mut order: Vec<_> = (0..titles.len()).collect();
    // Canonical worktree roots are unique. In reverse-component order,
    // all roots sharing a suffix are contiguous, so one of the immediate
    // neighbors must share the longest suffix. Keep the output in tab order.
    order.sort_unstable_by(|&a, &b| {
        titles[a]
            .0
            .components()
            .rev()
            .cmp(titles[b].0.components().rev())
    });
    for (i, &slot) in order.iter().enumerate() {
        let neighbors = &order[i.saturating_sub(1)..(i + 2).min(order.len())];
        titles[slot].1 = worktree_title(
            &titles[slot].0,
            neighbors.iter().map(|&j| titles[j].0.as_path()),
        );
    }
    *cache = titles.into();
    cache.clone()
}

pub(super) fn recent_height(count: usize) -> f32 {
    if count == 0 {
        0.
    } else {
        30. + count as f32 * 41.
    }
}

impl App {
    pub(super) fn tab_shortcuts(&mut self, ctx: &Context) {
        if self.operation.is_some()
            || self.tools.busy()
            || self.opening.is_some()
            || self.accounts.open
            || self.clone.busy()
            || self.settings.editing()
            || Popup::is_any_open(ctx)
            || ctx.memory(|m| m.top_modal_layer().is_some())
            || ctx.dragged_id().is_some()
            || self.tabs.get(self.active).is_some_and(|s| {
                s.branches.busy()
                    || s.branches.review.is_some()
                    || s.sync.busy()
                    || s.stash.busy()
                    || s.find.busy()
                    || s.viewer.as_ref().is_some_and(|v| v.saving())
                    || s.changes.exporting()
                    || s.changes.editor.as_ref().is_some_and(|e| e.saving())
            })
        {
            return;
        }
        let count = self.tabs.len();
        let pressed = |key, shift| {
            ctx.input_mut(|input| {
                if input.modifiers.alt {
                    return false;
                }
                let extra = if shift {
                    Modifiers::SHIFT
                } else {
                    Modifiers::NONE
                };
                input.consume_key(Modifiers::CTRL | extra, key)
                    || input.consume_key(Modifiers::COMMAND | extra, key)
            })
        };
        if !self.closed.is_empty() && pressed(Key::T, true) {
            self.reopen(ctx, self.closed.len() - 1);
        } else if count > 1 {
            let next = if pressed(Key::Tab, true) {
                (self.active + count - 1) % count
            } else if pressed(Key::Tab, false) {
                (self.active + 1) % count
            } else {
                return;
            };
            self.active = next;
            self.error = None;
            self.save_tab_change();
            ctx.memory_mut(|m| {
                // egui also queues ordinary Tab navigation before the frame.
                m.move_focus(FocusDirection::None);
                m.request_focus(Id::new("worktree tab").with(&self.tabs[next].repo.root));
            });
        }
    }

    pub(super) fn reopen(&mut self, ctx: &Context, index: usize) {
        if self.opening.is_some() || self.operation.is_some() {
            return;
        }
        let path = self.closed[index].root().to_owned();
        // Keep the suspended session until the fresh read succeeds. A cancelled
        // or failed open must not lose the saved draft.
        self.error = None;
        self.opening = Some(Opening {
            job: Job::spawn(ctx, move || resume::open_saved(path)),
            mode: crate::OpenMode::Focus,
            initial: None,
        });
    }

    /// The + popup and the empty workspace share the same newest-first list.
    pub(super) fn recent_tabs(&mut self, ui: &Ui, rect: Rect, count: usize) -> bool {
        let p = ui.painter();
        let at = rect.left_top() + vec2(8., 14.);
        p.text(at, Align2::LEFT_CENTER, "Recently closed", bold(12.), MUTED);
        let shortcut = ui.ctx().format_shortcut(&KeyboardShortcut::new(
            Modifiers::COMMAND | Modifiers::SHIFT,
            Key::T,
        ));
        p.text(
            pos2(rect.right() - 8., at.y),
            Align2::RIGHT_CENTER,
            &shortcut,
            FontId::proportional(12.),
            MUTED,
        );
        for (row, (index, session)) in self.closed.iter().enumerate().rev().take(count).enumerate()
        {
            let root = session.root();
            let title = worktree_title(
                root,
                self.tabs.iter().map(|tab| tab.repo.root.as_path()).chain(
                    self.closed
                        .iter()
                        .rev()
                        .take(count)
                        .map(resume::Closed::root),
                ),
            );
            let r = Rect::from_min_size(
                rect.left_top() + vec2(0., 30. + row as f32 * 41.),
                vec2(rect.width(), 40.),
            );
            let retained = session.has_commit_draft();
            let description = if retained { " · Commit draft" } else { "" };
            let hit = ui.interact(r, ui.id().with(("reopen", root)), Sense::click());
            hit.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    hit.enabled(),
                    format!("Reopen {title}{description}, {}", root.display()),
                )
            });
            let hot = hit.hovered() || hit.has_focus();
            if hot {
                p.rect_filled(r, 5, SELECTED);
            }
            if hit.has_focus() {
                p.rect_stroke(r, 5, (1., BLUE), StrokeKind::Inside);
            }
            icons::paint(
                ui,
                "Repository",
                r.left_center() + vec2(18., 0.),
                17.,
                if hot { TEAL } else { MUTED },
            );
            let x = r.left() + 36.;
            let reserve = if retained {
                let marker = p.text(
                    pos2(r.right() - 10., r.center().y - 8.),
                    Align2::RIGHT_CENTER,
                    "Commit draft",
                    bold(12.),
                    AMBER,
                );
                marker.width() + 8.
            } else {
                0.
            };
            text(
                p,
                x,
                r.center().y - 8.,
                r.width() - 46. - reserve,
                &title,
                bold(13.),
                INK,
            );
            text(
                p,
                x,
                r.center().y + 8.,
                r.width() - 46.,
                &root.display().to_string(),
                FontId::proportional(12.),
                MUTED,
            );
            let mut hint = format!("Reopen {}{description}", root.display());
            if row == 0 {
                hint.push_str(&format!(" · {shortcut}"));
            }
            if hit
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(hint)
                .clicked()
            {
                self.reopen(ui.ctx(), index);
                return true;
            }
        }
        false
    }

    pub(super) fn worktree_offer(&mut self, ctx: &Context) {
        let Some(target) = self
            .tabs
            .get(self.active)
            .and_then(|s| s.branches.worktree.as_ref())
        else {
            return;
        };
        let open = self.tabs.iter().any(|tab| tab.repo.root == target.path());
        let action = if open {
            "Switch to tab"
        } else {
            "Open in new tab"
        };
        let mut accept = false;
        let mut dismiss = false;
        TopBottomPanel::top("worktree in use")
            .frame(
                Frame::NONE
                    .fill(TOOLBAR)
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(32.0, 36.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 15.0, SELECTED);
                    icons::paint(ui, "Branch", rect.center(), 18.0, BLUE);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        dismiss = ui
                            .add(Button::new(RichText::new("Dismiss").color(MUTED)).frame(false))
                            .clicked();
                        accept = ui
                            .add_enabled_ui(
                                self.opening.is_none() && self.operation.is_none(),
                                |ui| primary(ui, action),
                            )
                            .inner
                            .clicked();
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let title = format!(
                                "{} is already checked out in another worktree",
                                target.branch()
                            );
                            ui.add(
                                Label::new(RichText::new(&title).font(bold(13.0)).color(INK))
                                    .truncate(),
                            )
                            .on_hover_text(title);
                            let path = target.path().display().to_string();
                            ui.add(
                                Label::new(
                                    RichText::new(&path).monospace().size(12.0).color(MUTED),
                                )
                                .truncate(),
                            )
                            .on_hover_text(path);
                        });
                    });
                });
            });
        if accept || dismiss {
            let target = self.tabs[self.active].branches.worktree.take().unwrap();
            if accept {
                self.error = None;
                self.opening = Some(crate::Opening::worktree(
                    ctx,
                    target,
                    crate::OpenMode::Focus,
                ));
            }
        }
    }

    pub(super) fn tab_bar(&mut self, ui: &mut Ui) {
        let mut close = None;
        let mut switch = None;
        let mut reorder = None;
        let count = self.tabs.len();
        let pointer = ui.ctx().pointer_interact_pos();
        let last = ui.id().with("last active worktree");
        let strip = Id::new("worktree tab");
        let drag_id = strip.with("drag");
        let current = &self.tabs[self.active].repo.root;
        let (reveal, titles) = ui.data_mut(|d| {
            let changed = d
                .get_temp::<(PathBuf, usize)>(last)
                .is_none_or(|(root, index)| root != *current || index != self.active);
            if changed {
                d.insert_temp(last, (current.clone(), self.active));
            }
            let titles = tab_titles(
                d.get_temp_mut_or_default::<Titles>(strip.with("titles")),
                self.tabs.iter().map(|tab| tab.repo.root.as_path()),
            );
            (changed, titles)
        });
        let mut repository = false;
        let mut settings = false;
        let mut find = false;
        let whole = ui
            .horizontal(|ui| {
                ui.set_height(HEIGHT + 1.0);
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(6.0);
                ui.image((self.logo.id(), vec2(34.0, 34.0)));
                ui.add_space(7.0);
                let compact = ui.available_width() < 500.0;
                let reserve = if self.updates.notify() { 186.0 } else { 42.0 };
                ScrollArea::horizontal()
                    .id_salt("tabs")
                    .max_width((ui.available_width() - reserve).max(0.0))
                    .min_scrolled_height(HEIGHT)
                    .max_height(HEIGHT)
                    .show(ui, |ui| {
                        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.x = GAP;
                            let clip = ui.clip_rect();
                            let tabs: Vec<_> = self
                                .tabs
                                .iter()
                                .enumerate()
                                .map(|(i, tab)| {
                                    let path = &tab.repo.root;
                                    let title = titles[i].1.as_str();
                                    let active = i == self.active;
                                    let status = Status::for_tab(tab);
                                    let length = ui
                                        .painter()
                                        .layout_no_wrap(
                                            title.to_owned(),
                                            bold(if compact { 12.0 } else { 13.0 }),
                                            INK,
                                        )
                                        .size()
                                        .x;
                                    let total = length
                                        + if active { 23.0 } else { 0.0 }
                                        + status.width();
                                    let width = if compact {
                                        (total + 38.0).clamp(92.0, 150.0)
                                    } else {
                                        (total + 73.0).clamp(128.0, 215.0)
                                    };
                                    let (_, rect) = ui.allocate_space(vec2(width.ceil(), HEIGHT));
                                    Tab {
                                        id: strip.with(path),
                                        title,
                                        status,
                                        rect,
                                        active,
                                        compact,
                                    }
                                })
                                .collect();
                            let drag = ui.data(|d| d.get_temp::<DragTab>(drag_id));
                            let from = drag.as_ref().and_then(|d| {
                                self.tabs.iter().position(|tab| tab.repo.root == d.path)
                            });
                            let tab_area = clip.intersect(tabs[0].rect.union(tabs[count - 1].rect));
                            let valid = pointer.filter(|p| tab_area.contains(*p));
                            if drag.is_some() && from.is_none() {
                                ui.data_mut(|d| d.remove::<DragTab>(drag_id));
                            }
                            let slot = from.zip(valid).map(|(from, p)| drop_slot(&tabs, from, p.x));
                            if let Some(p) = valid
                                && from.is_some()
                            {
                                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                                let delta = if p.x < clip.left() + 24.0 {
                                    6.0
                                } else if p.x > clip.right() - 24.0 {
                                    -6.0
                                } else {
                                    0.0
                                };
                                if delta != 0.0 {
                                    ui.scroll_with_delta(vec2(delta, 0.0));
                                    ui.ctx().request_repaint();
                                }
                            }
                            // Draw the moving tab last. The stable hit rectangles below
                            // remain independent of animated neighbor positions.
                            let origin = tabs[0].rect.left();
                            for i in (0..count).filter(|i| Some(*i) != from).chain(from) {
                                let tab = &tabs[i];
                                let path = &self.tabs[i].repo.root;
                                let hit = ui.interact(tab.body(), tab.id, Sense::click_and_drag());
                                hit.widget_info(|| {
                                    WidgetInfo::labeled(
                                        WidgetType::Button,
                                        hit.enabled(),
                                        tab.status.label(tab.title),
                                    )
                                });
                                if tab.active && reveal {
                                    ui.scroll_to_rect(tab.rect, None);
                                }
                                if hit.has_focus() {
                                    ui.memory_mut(|m| {
                                        m.set_focus_lock_filter(
                                            tab.id,
                                            EventFilter {
                                                horizontal_arrows: true,
                                                ..Default::default()
                                            },
                                        )
                                    });
                                    if ui.input_mut(|k| k.consume_key(Modifiers::NONE, Key::Delete))
                                    {
                                        close = Some(i);
                                    }
                                    for (key, next) in [
                                        (Key::ArrowLeft, (i + count - 1) % count),
                                        (Key::ArrowRight, (i + 1) % count),
                                    ] {
                                        if ui.input_mut(|k| k.consume_key(Modifiers::SHIFT, key)) {
                                            if i.abs_diff(next) == 1
                                                && ((next > i) == (key == Key::ArrowRight))
                                            {
                                                reorder = Some((i, next));
                                            }
                                        } else if ui
                                            .input_mut(|k| k.consume_key(Modifiers::NONE, key))
                                        {
                                            switch = Some(next);
                                        }
                                    }
                                    if ui.input_mut(|k| k.consume_key(Modifiers::NONE, Key::Home)) {
                                        switch = Some(0);
                                    }
                                    if ui.input_mut(|k| k.consume_key(Modifiers::NONE, Key::End)) {
                                        switch = Some(count - 1);
                                    }
                                }
                                if hit.drag_started_by(PointerButton::Primary) {
                                    let offset = ui
                                        .input(|k| k.pointer.press_origin())
                                        .map_or(tab.body().width() / 2.0, |p| {
                                            p.x - tab.rect.left()
                                        });
                                    ui.data_mut(|d| {
                                        d.insert_temp(
                                            drag_id,
                                            DragTab {
                                                path: path.clone(),
                                                offset,
                                            },
                                        )
                                    });
                                    ui.ctx().request_repaint();
                                }
                                let moving = Some(i) == from && slot.is_some();
                                let mut dx = 0.0;
                                if let Some(from) = from
                                    && let Some(to) = slot
                                {
                                    let gap = tabs[from].rect.width() + GAP;
                                    if i < from && i >= to {
                                        dx = gap;
                                    }
                                    if i > from && i <= to {
                                        dx = -gap;
                                    }
                                }
                                let natural = tab.rect.left() - origin;
                                let animation = tab.id.with("x");
                                let dx = if moving {
                                    let x = valid.unwrap().x - drag.as_ref().unwrap().offset;
                                    // On release settle from the pointer, not the old slot.
                                    ui.ctx().animate_value_with_time(animation, x - origin, 0.0);
                                    x - tab.rect.left()
                                } else {
                                    ui.ctx()
                                        .animate_value_with_time(animation, natural + dx, 0.11)
                                        - natural
                                };
                                tab.paint(ui, dx, hit.hovered(), hit.has_focus(), moving);
                                let status = tab.status.label(&path.display().to_string());
                                let hit =
                                    hit.on_hover_cursor(CursorIcon::Grab).on_hover_text(format!(
                                        "{status}\nCtrl+Tab / Ctrl+Shift+Tab to switch\nDrag to reorder · Shift+← / →"
                                    ));
                                if hit.clicked() {
                                    switch = Some(i);
                                }
                                let x = tab.control(ui, dx, false);
                                if x.clicked() || x.middle_clicked() || hit.middle_clicked() {
                                    close = Some(i);
                                }
                                if tab.active {
                                    let arrow = tab.control(ui, dx, true);
                                    if arrow.middle_clicked() {
                                        close = Some(i);
                                    }
                                    menu(&arrow).width(264.0).show(|ui| {
                                        ui.set_min_width(248.0);
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.add(
                                            Label::new(
                                                RichText::new(path.display().to_string())
                                                    .color(MUTED)
                                                    .size(12.0),
                                            )
                                            .wrap(),
                                        );
                                        ui.separator();
                                        repository = item(ui, "Tools", "Repository account…");
                                        find = item(ui, "Find", "Find a commit…");
                                        settings = item(ui, "Layout", "Settings…");
                                        if item(ui, "Copy", "Copy repository path") {
                                            ui.ctx().copy_text(path.display().to_string());
                                        }
                                    });
                                }
                            }
                            if let Some(from) = from {
                                let released = ui.input(|k| k.pointer.primary_released());
                                let cancelled = ui.input(|k| {
                                    !k.focused
                                        || k.key_pressed(Key::Escape)
                                        || (!released && !k.pointer.primary_down())
                                });
                                if released || cancelled {
                                    if released
                                        && !cancelled
                                        && let Some(to) = slot
                                        && from != to
                                    {
                                        reorder = Some((from, to));
                                    }
                                    ui.data_mut(|d| d.remove::<DragTab>(drag_id));
                                    ui.ctx().request_repaint();
                                }
                            }
                        });
                    });
                ui.add_space(3.0);
                let (_, rect) = ui.allocate_space(vec2(31.0, 30.0));
                let plus = ui.interact(rect, strip.with("add"), Sense::click());
                #[cfg(test)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(crate::icons::test_id("Plus"), rect.center()));
                plus.widget_info(|| {
                    WidgetInfo::labeled(
                        WidgetType::Button,
                        plus.enabled(),
                        "Open, clone or reopen a repository",
                    )
                });
                if plus.hovered() || plus.has_focus() {
                    ui.painter().rect_filled(rect, 4, LINE);
                }
                icons::paint(
                    ui,
                    "Plus",
                    rect.center(),
                    16.0,
                    if plus.hovered() { INK } else { TEXT },
                );
                let plus = plus
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Open, clone or reopen a repository");
                let recent=self.closed.len().min(resume::RECENT);
                let width=if recent>0 {320.}else{224.};
                menu(&plus).width(width).show(|ui| {
                    ui.set_min_width(width-10.);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if item(ui, "Folder", "Open repository…") {
                        self.pick(ui.ctx());
                    }
                    if item(ui, "Fetch", "Clone repository…") {
                        self.start_clone();
                    }
                    if item(ui, "Plus", "Create repository…") {
                        self.tools.create();
                    }
                    ui.separator();
                    if recent>0 {
                        let (_,rect)=ui.allocate_space(vec2(ui.available_width(),recent_height(recent)));
                        if self.recent_tabs(ui,rect,recent) {ui.close();}
                        ui.separator();
                    }
                    if item(ui, "Tools", "Check dependencies") {
                        crate::setup::request(ui.ctx());
                    }
                    if item(ui, "Tools", "Settings…") {
                        settings = true;
                    }
                });
                if self.updates.notify() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(9.0);
                        self.update_button(ui);
                    });
                }
            })
            .response
            .rect;
        ui.painter()
            .hline(whole.x_range(), whole.bottom() - 0.5, (1.0, LINE));
        if find {
            self.tabs[self.active].find.open();
        }
        if repository || settings {
            self.manage_accounts(repository);
        }
        if reorder.is_some() || switch.is_some() {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
        }
        let previous = self.active;
        if let Some(i) = close {
            if self.tabs[i].changes.exporting() {
                return;
            }
            if self.tabs[i]
                .viewer
                .as_ref()
                .is_some_and(|v| v.dirty() || v.saving())
            {
                self.active = i;
                self.error = Some(
                    "Save or discard the edits in the file viewer before closing the tab.".into(),
                );
                return;
            }
            if self.tabs[i]
                .changes
                .editor
                .as_ref()
                .is_some_and(|e| e.dirty() || e.saving())
            {
                self.active = i;
                self.error =
                    Some("Save or discard your conflict edits before closing the tab.".into());
                return;
            }
            let root = &self.tabs[i].repo.root;
            if self.tools.terminal_active(root) {
                self.exit = crate::exit::State::CloseTerminal(root.clone());
                ui.ctx().request_repaint();
                return;
            }
            self.remove_tab(i);
        } else if let Some((from, to)) = reorder {
            let moved = self.tabs.remove(from);
            self.tabs.insert(to, moved);
            self.active = moved_index(self.active, from, to);
            ui.data_mut(|d| d.remove::<(PathBuf, usize)>(last));
        } else if let Some(i) = switch {
            self.active = i;
            self.error = None;
            ui.memory_mut(|m| m.request_focus(strip.with(&self.tabs[i].repo.root)));
        }
        if close.is_some() || reorder.is_some() || self.active != previous {
            self.save_tab_change();
        }
    }

    pub(super) fn remove_tab(&mut self, i: usize) {
        let mut closed = self.tabs.remove(i);
        // Drop its receiver now so an explicit Reopen need not wait for F5.
        if let Some(Opening {
            mode: crate::OpenMode::Refresh { original, .. },
            ..
        }) = &self.opening
            && std::sync::Arc::ptr_eq(&closed.repo, original)
        {
            self.opening = None;
        }
        self.tools.closed(&closed.repo.root);
        closed.suspend();
        self.closed.push(resume::Closed::Live(Box::new(closed)));
        let mut newer = self.closed.len();
        self.closed.retain(|tab| {
            newer -= 1;
            newer < resume::RECENT || tab.must_keep()
        });
        if self.active > i || self.active == self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.error = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_titles_follow_the_shortest_suffix_after_reorder_close_and_restore() {
        let mut cache = Titles::default();
        let mut roots = vec![
            Path::new("one/src/common/app"),
            Path::new("two/src/common/app"),
            Path::new("three/lib/common/app"),
            Path::new("four/lib/tool"),
            Path::new("five/other/app"),
        ];
        let mut check = |roots: &[&Path]| {
            let titles = tab_titles(&mut cache, roots.iter().copied());
            assert_eq!(titles.len(), roots.len());
            for ((path, title), &root) in titles.iter().zip(roots) {
                assert_eq!(path, root);
                assert_eq!(*title, worktree_title(root, roots.iter().copied()));
            }
            titles
        };
        let first = check(&roots);
        assert_eq!(first[0].1, "app · one/src/common");
        assert_eq!(first[2].1, "app · lib/common");
        assert_eq!(first[3].1, "tool");
        assert_eq!(first[4].1, "app · other");
        assert!(Arc::ptr_eq(&first, &check(&roots)));
        roots.swap(0, 3);
        assert_eq!(check(&roots)[3].1, first[0].1);
        let removed = roots.remove(1);
        assert_eq!(check(&roots)[2].1, "app · src/common");
        roots.push(removed);
        assert_eq!(check(&roots)[2].1, first[0].1);
        roots[4] = Path::new("fresh/tool");
        assert_eq!(check(&roots)[0].1, "tool · lib");
        assert_eq!(check(&[]).len(), 0);
    }

    #[test]
    fn paused_operation_stays_visible_alongside_drafts_and_working_changes() {
        let status = Status {
            paused: true,
            message: true,
            editing: true,
            changed: true,
        };
        assert_eq!(status.width(), 45.);
        assert_eq!(
            status.label("project"),
            "project · Operation in progress · Commit draft · Unsaved edits · Working changes"
        );
    }

    #[test]
    fn reorder_keeps_the_same_worktree_active() {
        for active in 0..5 {
            for from in 0..5 {
                for to in 0..5 {
                    let mut tabs = vec![0, 1, 2, 3, 4];
                    let moved = tabs.remove(from);
                    tabs.insert(to, moved);
                    assert_eq!(tabs[moved_index(active, from, to)], active);
                }
            }
        }
    }
}
