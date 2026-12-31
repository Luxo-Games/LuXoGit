use super::*;
use crate::{file_tree::Folder, icons};
use rows::{Group, Item, Projection, Row};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Picked {
    side: Option<ChangeSide>,
    paths: BTreeSet<PathBuf>,
    anchor: Option<PathBuf>,
}

impl Picked {
    pub(super) fn multiple(&self) -> bool {
        self.paths.len() > 1
    }

    fn contains(&self, path: &Path, side: ChangeSide) -> bool {
        self.side == Some(side) && self.paths.contains(path)
    }

    fn request(&self, status: &Arc<WorkingChanges>, side: ChangeSide) -> Request {
        Request::Changes(Box::new(Write::Files(
            status.clone(),
            side,
            self.paths.iter().cloned().collect(),
        )))
    }

    pub(super) fn only(&mut self, path: &Path, side: ChangeSide) {
        self.side = Some(side);
        self.paths.clear();
        self.paths.insert(path.to_owned());
        self.anchor = Some(path.to_owned());
    }

    fn toggle(&mut self, path: &Path, side: ChangeSide) {
        if self.side != Some(side) {
            self.only(path, side);
            return;
        }
        if !self.paths.remove(path) {
            self.paths.insert(path.to_owned());
        }
        self.anchor = Some(path.to_owned());
    }

    // Include offscreen rows in either direction, skipping folded or filtered files.
    fn range(&mut self, rows: &[Row], files: &[WorkingFile], end: usize, side: ChangeSide) {
        let Some(start) = rows.iter().position(|row| {
            self.side == Some(side)
                && row
                    .file(files)
                    .is_some_and(|f| Some(&f.path) == self.anchor.as_ref())
        }) else {
            self.only(rows[end].path(files), side);
            return;
        };
        self.paths = rows[start.min(end)..=start.max(end)]
            .iter()
            .filter_map(|row| row.file(files).map(|file| file.path.clone()))
            .collect();
    }
}

fn file_menu(
    hit: &Response,
    session: &mut Session,
    status: &Arc<WorkingChanges>,
    path: &Path,
    side: ChangeSide,
) {
    let picked = &mut session.changes.picked;
    if hit.secondary_clicked() && !picked.contains(path, side) {
        picked.only(path, side);
    }
    hit.context_menu(|ui| {
        if !picked.contains(path, side) {
            return;
        }
        let count = picked.paths.len();
        if count > 1 {
            ui.weak(format!("{count} files selected"));
        }
        let move_label = format!("{} selected ({count})", verb(side));
        let enabled = !session.changes.paused && !session.viewer.as_ref().is_some_and(|v| v.busy());
        if ui
            .add_enabled(enabled, Button::new(move_label))
            .on_hover_text("Space")
            .clicked()
        {
            session.branches.request = Some(picked.request(status, side));
            ui.close();
        }
        if count == 1
            && let Some(file) = status.file_status(path)
        {
            ui.separator();
            if let Some(review) = ui
                .add_enabled_ui(enabled, |ui| {
                    edit::path_actions(ui, &session.repo, status, file)
                })
                .inner
            {
                session.branches.edit = Some(review);
                ui.close();
            }
        }
        if side == Staged {
            return;
        }
        let mut files = status
            .files
            .iter()
            .filter(|f| picked.paths.contains(&f.path));
        let untracked = files.clone().filter(|f| f.unstaged == Some('?')).count();
        let label = if untracked == 0 {
            "Discard changes…"
        } else if untracked < count {
            "Discard changes and delete untracked files…"
        } else if count == 1 {
            "Delete untracked file…"
        } else {
            "Delete untracked files…"
        };
        let blocked = if session.viewer.as_ref().is_some_and(|viewer| viewer.busy()) {
            Some("Save or discard the open edits first")
        } else if session.changes.paused {
            Some("Finish the current operation first")
        } else if !files.all(WorkingFile::can_discard) {
            Some("Choose only regular unstaged files")
        } else {
            None
        };
        if ui
            .add_enabled(blocked.is_none(), Button::new(label))
            .on_disabled_hover_text(blocked.unwrap_or_default())
            .clicked()
        {
            session.branches.edit = Some(EditReview::discard_files(
                ui.ctx(),
                &session.repo,
                status.clone(),
                picked.paths.iter().cloned().collect(),
            ));
            ui.close();
        }
    });
}

fn heading_width(ui: &Ui, value: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(value.into(), font, TEXT)
        .size()
        .x
}

pub(super) fn outlined(ui: &mut Ui, rect: Rect, label: &str, ink: Color32) -> Response {
    // Keep each action a single line inside the file row, including at the
    // minimum pane width. Button padding from the global style is larger.
    let hit = ui
        .interact(rect, ui.id().with(label), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    if hit.gained_focus() {
        hit.scroll_to_me(None);
    }
    let hot = hit.hovered() || hit.has_focus();
    let edge = if hot {
        ink
    } else if ink == TEAL {
        Color32::from_rgb(56, 102, 95)
    } else {
        Color32::from_rgb(60, 73, 89)
    };
    let p = ui.painter();
    if hot {
        p.rect_filled(rect, 5, ink.gamma_multiply(0.12));
    }
    p.rect_stroke(rect, 5, (1.0, edge), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, label, bold(12.0), ink);
    hit
}

fn title(ui: &mut Ui, session: &mut Session, status: Option<&WorkingChanges>, reviewing: bool) {
    if session.viewer.as_ref().is_some_and(|v| v.busy()) {
        ui.disable();
    }
    let r = ui.max_rect();
    let p = ui.painter().clone();
    p.rect_filled(
        r,
        0,
        if reviewing {
            Color32::from_rgb(26, 30, 38)
        } else {
            PANEL
        },
    );
    p.hline(r.x_range(), r.bottom() - 0.5, (1.0, LINE));
    let active = status.filter(|s| !s.merge_parents.is_empty() || s.transplant.is_some());
    let mut left = r.left() + 12.0;
    let mut right = r.right() - 12.0;
    let stacked = active.is_some() && !reviewing && r.width() < 580.;
    let center = if stacked { r.top() + 14. } else { r.center().y };
    let mut detail_right = right;
    if reviewing {
        if ui
            .put(
                Rect::from_center_size(pos2(left + 33.0, center), vec2(67.0, 29.0)),
                Button::new(RichText::new("← Graph").color(TEAL).size(13.0)).frame(false),
            )
            .on_hover_text("Back to graph · Esc")
            .clicked()
        {
            session.changes.clear_file();
        }
        left += 78.0;
    }
    let close = Rect::from_center_size(pos2(right - 12.0, center), vec2(26., 28.));
    if icons::button(
        &mut pane(ui, close, "close"),
        "Close",
        "Close commit panel",
        false,
    )
    .clicked()
    {
        session.changes.open = false;
    }
    right -= 30.;
    if status.is_some() && !session.changes.paused {
        let rect = Rect::from_center_size(pos2(right - 39., center), vec2(78., 28.));
        edit::actions(ui, session, rect);
        right -= 86.;
    }
    let mut heading = match status {
        Some(s) if !s.operations.is_empty() => s.operations.join(" · "),
        _ => "Changes".to_owned(),
    };
    let mut detail = None;
    if let Some(s) = active {
        let action = match s.transplant {
            Some(luxogit_core::Transplant::Squash) => "squash merge",
            Some(luxogit_core::Transplant::CherryPick(_)) => "cherry-pick",
            Some(luxogit_core::Transplant::Revert(_)) => "revert",
            None => "merge",
        };
        let label = format!("Abort {action}…");
        let width = heading_width(ui, &label, bold(12.0)) + 20.;
        let abort = if stacked {
            Rect::from_center_size(
                pos2(detail_right - width / 2., r.bottom() - 13.),
                vec2(width, 22.),
            )
        } else {
            Rect::from_center_size(pos2(right - width / 2., center), vec2(width, 30.))
        };
        if outlined(ui, abort, &label, CORAL).clicked() {
            session.changes.review_abort();
        }
        detail_right = abort.left() - 8.;
        if !stacked {
            right = detail_right;
        }
        heading = s
            .merge_message
            .lines()
            .next()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(match s.transplant {
                Some(luxogit_core::Transplant::Squash) => "Squash merge",
                Some(luxogit_core::Transplant::CherryPick(_)) => "Cherry-pick",
                Some(luxogit_core::Transplant::Revert(_)) => "Revert",
                None => "Merge",
            })
            .to_owned();
        detail = Some(if let Some(source) = &s.transplant_source {
            format!("Source · {}", &source[..8])
        } else {
            format!(
                "Parents · {}",
                s.merge_parents
                    .iter()
                    .map(|id| &id[..if stacked { 7 } else { 8 }])
                    .collect::<Vec<_>>()
                    .join(" + ")
            )
        });
        if session.changes.confirm_abort {
            abort::show(ui, session, action);
        }
    }
    let multi = detail.is_some() && !stacked && right - left < 480.;
    let y = if multi { center - 9. } else { center };
    icons::paint(ui, "Branch", pos2(left + 10., y), 20., TEAL);
    left += 27.;
    let caption = Rect::from_min_max(pos2(left, r.top()), pos2(right.max(left), r.bottom()));
    let detail_space = detail
        .as_ref()
        .map_or(0., |s| heading_width(ui, s, FontId::monospace(12.)) + 12.);
    let width = if multi || stacked {
        right - left
    } else {
        right - left - detail_space
    };
    text(&p, left, y, width, &heading, bold(14.), INK);
    if let Some(detail) = detail {
        let x = if stacked {
            r.left() + 12.
        } else if multi {
            left
        } else {
            left + heading_width(ui, &heading, bold(14.)).min(width) + 12.
        };
        text(
            &p,
            x,
            if stacked {
                r.bottom() - 13.
            } else if multi {
                center + 10.
            } else {
                center
            },
            detail_right - x,
            &detail,
            FontId::monospace(if stacked && r.width() < 320. {
                11.
            } else {
                12.
            }),
            MUTED,
        );
        ui.interact(caption, ui.id().with("operation"), Sense::hover())
            .on_hover_text(format!("{heading}\n{detail}"));
    }
}

pub(super) fn header(ui: &mut Ui, session: &mut Session, area: Rect, reviewing: bool) -> Rect {
    let status = session.changes.snapshot.clone();
    let active = status
        .as_ref()
        .is_some_and(|s| !s.merge_parents.is_empty() || s.transplant.is_some());
    let height = if area.height() < 315. && !active {
        38.
    } else {
        50.
    };
    let (top, body) = area.split_top_bottom_at_y(area.top() + height);
    title(
        &mut pane(ui, top, "changes heading"),
        session,
        status.as_deref(),
        reviewing,
    );
    body
}

fn file_button(ui: &Ui, row: Rect, action: &str) -> Rect {
    let width = heading_width(ui, action, bold(12.)) + 18.;
    Rect::from_min_max(
        pos2(row.right() - width - 4., row.top() + 2.),
        row.right_bottom() - vec2(4., 2.),
    )
}

fn path_line(
    ui: &mut Ui,
    session: &mut Session,
    status: &Arc<WorkingChanges>,
    side: ChangeSide,
    rows: &[Row],
    index: usize,
) -> bool {
    let file = rows[index].file(&status.files).unwrap();
    let depth = rows[index].depth;
    let path = &file.path;
    let key = (path.clone(), side);
    let changes = &mut session.changes;
    let saved = changes.saved.contains(path);
    let reviewing = changes.selection.as_ref() == Some(&key);
    let selected = changes.picked.contains(path, side);
    let unresolved = file.unmerged && !saved;
    let partial = file.staged.is_some() && file.unstaged.is_some();
    let label = if depth > 0 {
        path.file_name().unwrap_or_default()
    } else {
        path.as_os_str()
    }
    .to_string_lossy();
    let state = status_for(file, side).unwrap();
    let color = match state {
        'U' if saved => AMBER,
        'D' | 'U' => CORAL,
        'A' | '?' => GREEN,
        _ => AMBER,
    };
    let action = if unresolved { "Resolve" } else { verb(side) };
    let r = ui.max_rect();
    let restore_focus = ui.is_enabled() && changes.focus_file.as_ref() == Some(&key);
    let button = file_button(ui, r, action);
    let path_area = Rect::from_min_max(r.min, pos2(button.left() - 4., r.bottom()));
    let hit = ui.interact(path_area, ui.id().with("file"), Sense::click_and_drag());
    let focus_stage =
        restore_focus && std::mem::take(&mut changes.focus_stage) && saved && side == Unstaged;
    if restore_focus {
        changes.focus_file = None;
        if !focus_stage {
            hit.request_focus();
        }
        hit.scroll_to_me(None);
    }
    let dragging = hit.dragged() && !unresolved;
    let p = ui.painter();
    if selected || hit.hovered() {
        p.rect_filled(r, 4, if selected { SELECTED } else { TOOLBAR });
        if selected {
            p.rect_filled(Rect::from_min_size(r.min, vec2(2., r.height())), 1, BLUE);
        }
    }
    if hit.has_focus() {
        p.rect_stroke(path_area, 4, (1., TEAL), StrokeKind::Inside);
    }
    let y = r.center().y;
    let x = r.left() + 14. + indent(depth, path_area.width());
    p.text(
        pos2(x, y),
        Align2::CENTER_CENTER,
        match state {
            'U' if saved => 'M',
            'U' => '!',
            '?' => 'A',
            c => c,
        },
        FontId::monospace(12.),
        color,
    );
    let name_x = x + 15.;
    let width = (path_area.right() - name_x - 3.).max(0.);
    let show_partial = partial && width > 84.;
    let name_width = if show_partial { width - 45. } else { width };
    let font = FontId::proportional(13.);
    text(
        p,
        name_x,
        y,
        name_width,
        &label,
        font.clone(),
        if dragging { MUTED } else { TEXT },
    );
    if show_partial {
        let tag_x = name_x + heading_width(ui, &label, font).min(name_width) + 7.;
        p.text(
            pos2(tag_x, y),
            Align2::LEFT_CENTER,
            "Partial",
            FontId::proportional(11.),
            AMBER,
        );
    }
    let shortcut = if unresolved {
        String::new()
    } else {
        format!("\nSpace to {}", verb(side).to_lowercase())
    };
    let mut tip = format!(
        "{} · {side:?}{}{}\nDouble-click or press Enter to open{shortcut}",
        path.display(),
        if state == '?' { " · Untracked" } else { "" },
        if partial { " · Partially staged" } else { "" }
    );
    if let Some([original, current, incoming]) = status.rename_paths(path) {
        tip.push_str(&format!(
            "\nCompeting renames of {} to {} and {}",
            original.display(),
            current.display(),
            incoming.display()
        ));
    }
    if !changes.paused {
        tip.push_str(if ui.ctx().os().is_mac() {
            "\nCommand-click to toggle · Shift-click for a range"
        } else {
            "\nCtrl-click or Ctrl+Space to toggle · Shift-click for a range"
        });
        if selected && changes.picked.multiple() {
            tip.push_str(&format!(
                "\nSpace moves all {} selected files",
                changes.picked.paths.len()
            ));
        }
    }
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &tip));
    if !unresolved {
        hit.dnd_set_drag_payload(DragPath {
            snapshot: status.clone(),
            key: key.clone(),
            folder: false,
        });
    }
    if hit.gained_focus() || (reviewing && changes.reveal_file) {
        hit.scroll_to_me(None);
    }
    enum Space {
        Toggle,
        Move,
        Held,
    }
    let space = if hit.has_focus() && hit.enabled() {
        ui.input_mut(|input| {
            let fresh = input.events.iter().any(|e| {
                matches!(
                    e,
                    Event::Key {
                        key: Key::Space,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            });
            if !changes.paused && input.consume_key(Modifiers::CTRL, Key::Space) {
                Some(if fresh { Space::Toggle } else { Space::Held })
            } else if !unresolved && input.consume_key(Modifiers::NONE, Key::Space) {
                Some(if fresh { Space::Move } else { Space::Held })
            } else {
                None
            }
        })
    } else {
        None
    };
    if let Some(Space::Move | Space::Held) = space {
        // A held key must not toggle the selection or reverse a move after refresh.
        if matches!(space, Some(Space::Move)) && !session.viewer.as_ref().is_some_and(|v| v.busy())
        {
            changes.focus_file = Some(key.clone());
            session.branches.request = Some(if selected && changes.picked.multiple() {
                changes.picked.request(status, side)
            } else {
                Request::Changes(Box::new(Write::File(status.clone(), key.clone())))
            });
        }
    } else if matches!(space, Some(Space::Toggle))
        || (hit.clicked()
            && !changes.paused
            && ui.input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.shift))
    {
        hit.request_focus();
        if ui.input(|i| i.modifiers.shift) {
            changes.picked.range(rows, &status.files, index, side);
        } else {
            changes.picked.toggle(path, side);
        }
    } else if hit.clicked()
        || (hit.enabled() && hit.has_focus() && ui.input(|k| k.key_pressed(Key::Enter)))
    {
        let open = file_double_click(&hit) || ui.input(|k| k.key_pressed(Key::Enter));
        hit.request_focus();
        if !reviewing
            && session.viewer.as_mut().is_some_and(|viewer| {
                viewer.defer_switch(crate::viewer::NextFile::Changes(path.clone(), side))
            })
        {
            ui.ctx().request_repaint();
        } else if open && (file.unmerged || saved) {
            changes.editor = Some(resolve::Editor::new(ui.ctx(), &session.repo, path.clone()));
        } else {
            if !reviewing {
                changes.select(ui.ctx(), &session.repo, key.clone());
            } else {
                changes.picked.only(path, side);
            }
            if open && session.viewer.is_none() {
                changes.open_viewer = Some(crate::viewer::Mode::Diff);
            }
        }
    }
    file_menu(&hit, session, status, path, side);
    let focused = hit.has_focus();
    hit.on_hover_cursor(if unresolved {
        CursorIcon::PointingHand
    } else {
        CursorIcon::Grab
    })
    .on_hover_text(tip);
    let ink = if side == Staged { TEXT } else { TEAL };
    let mut actions = pane(ui, button, "file action");
    if session.viewer.as_ref().is_some_and(|v| v.busy()) {
        actions.disable();
    }
    let action_button = outlined(&mut actions, button, action, ink)
        .on_hover_text(format!("{action} {}", path.display()))
        .on_disabled_hover_text("Save or discard the open edits first");
    if focus_stage {
        action_button.request_focus();
    }
    if action_button.clicked() {
        if unresolved {
            session.changes.editor =
                Some(resolve::Editor::new(ui.ctx(), &session.repo, path.clone()));
        } else {
            session.branches.request =
                Some(Request::Changes(Box::new(Write::File(status.clone(), key))));
        }
    }
    focused || action_button.has_focus()
}

fn indent(depth: usize, width: f32) -> f32 {
    (depth as f32 * 18.).min((width - 110.).max(0.))
}

fn folder_line(
    ui: &mut Ui,
    session: &mut Session,
    status: &Arc<WorkingChanges>,
    side: ChangeSide,
    folder: &Folder,
    unresolved: bool,
    depth: usize,
) -> (bool, bool) {
    let changes = &mut session.changes;
    let key = (folder.path.clone(), side);
    let mut collapsed = changes.filter.is_empty() && changes.folders.is_collapsed(&key);
    let row = ui.max_rect();
    let action = if side == Staged {
        "Unstage folder"
    } else {
        "Stage folder"
    };
    let button = file_button(ui, row, action);
    let r = Rect::from_min_max(row.min, pos2(button.left() - 4., row.bottom()));
    let blocked = if !changes.filter.is_empty() {
        Some("Clear the path filter to act on the whole folder")
    } else if session.viewer.as_ref().is_some_and(|v| v.busy()) {
        Some("Save or discard the open edits first")
    } else if unresolved {
        Some("Resolve and save all conflicts in this folder first")
    } else {
        None
    };
    let hit = ui.interact(r, ui.id().with("fold"), Sense::click_and_drag());
    if blocked.is_none() {
        hit.dnd_set_drag_payload(DragPath {
            snapshot: status.clone(),
            key: key.clone(),
            folder: true,
        });
    }
    let toggled = hit.clicked() && changes.filter.is_empty();
    if toggled {
        collapsed = !collapsed;
        changes.folders.set_collapsed(key.clone(), collapsed);
    }
    if hit.gained_focus() {
        hit.scroll_to_me(None);
    }
    hit.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            changes.filter.is_empty(),
            folder.path.display().to_string(),
        )
    });
    let p = ui.painter();
    if hit.hovered() {
        p.rect_filled(r, 4, TOOLBAR);
    }
    if hit.has_focus() {
        p.rect_stroke(r, 3, (1., TEAL), StrokeKind::Inside);
    }
    let y = r.center().y;
    let origin = pos2(r.left() + indent(depth, r.width()) + 10., y);
    icons::paint(
        ui,
        if collapsed { "Chevron" } else { "Down" },
        origin,
        10.,
        MUTED,
    );
    icons::paint(ui, "Folder", origin + vec2(19., 0.), 16., MUTED);
    let count = folder.count.to_string();
    let font = FontId::proportional(12.);
    let count_width = heading_width(ui, &count, font.clone());
    p.text(
        r.right_center() - vec2(4., 0.),
        Align2::RIGHT_CENTER,
        count,
        font.clone(),
        MUTED,
    );
    text(
        p,
        origin.x + 34.,
        y,
        r.right() - origin.x - 46. - count_width,
        &folder.name,
        font,
        MUTED,
    );
    let focused = hit.has_focus();
    hit.on_hover_cursor(if blocked.is_none() {
        CursorIcon::Grab
    } else {
        CursorIcon::Default
    })
    .on_hover_text(folder.path.display().to_string());
    let mut actions = pane(ui, button, "folder action");
    if blocked.is_some() {
        actions.disable();
    }
    let ink = if side == Staged { TEXT } else { TEAL };
    let action_button = outlined(&mut actions, button, action, ink)
        .on_hover_text(format!(
            "{action} {} including subfolders",
            folder.path.display()
        ))
        .on_disabled_hover_text(blocked.unwrap_or_default());
    if action_button.clicked() {
        session.branches.stage_group(status, side, Some(key.0));
    }
    (focused || action_button.has_focus(), toggled)
}

// Reserve the whole scroll extent, including mixed file and folder heights.
// Keep one extra row alive for focus while the viewport scrolls to it.
fn visible_rows(
    ui: &mut Ui,
    session: &mut Session,
    status: &Arc<WorkingChanges>,
    side: ChangeSide,
    group: &mut Group,
) -> bool {
    let rows = &group.rows;
    let (_, area) = ui.allocate_space(vec2(ui.available_width(), group.height));
    let clip = ui.clip_rect().expand(32.);
    let start = rows.partition_point(|r| r.top + r.height() < clip.top() - area.top());
    let end = rows.partition_point(|r| r.top <= clip.bottom() - area.top());
    let changes = &session.changes;
    let target = changes
        .focus_file
        .as_ref()
        .or_else(|| changes.selection.as_ref().filter(|_| changes.reveal_file))
        .filter(|(_, s)| *s == side)
        .and_then(|(path, _)| {
            rows.iter()
                .position(|row| row.file(&status.files).is_some_and(|f| f.path == *path))
        })
        .or(group.focused.take());
    let before = target.filter(|&i| i < start);
    let after = target.filter(|&i| i >= end);
    let mut folded = false;
    for i in before.into_iter().chain(start..end).chain(after) {
        let row = &rows[i];
        let rect = Rect::from_min_size(
            area.min + vec2(0., row.top),
            vec2(area.width(), row.height()),
        );
        let child = UiBuilder::new().max_rect(rect);
        let focused = match &row.item {
            Item::File(index) => {
                let mut line = ui.new_child(child.id_salt(&status.files[*index].path));
                path_line(&mut line, session, status, side, rows, i)
            }
            Item::Folder(folder, unresolved) => {
                let mut line = ui.new_child(child.id_salt(("folder", &folder.path)));
                let (focus, changed) = folder_line(
                    &mut line,
                    session,
                    status,
                    side,
                    folder,
                    *unresolved,
                    row.depth,
                );
                folded |= changed;
                focus
            }
        };
        if focused {
            group.focused = Some(i);
        }
    }
    folded
}

fn group(
    ui: &mut Ui,
    session: &mut Session,
    status: &Arc<WorkingChanges>,
    side: ChangeSide,
    group: &mut Group,
    tree: bool,
    missing_saved: &[usize],
) -> bool {
    let total = group.total;
    let r = ui.max_rect();
    let drop = ui.interact(r, ui.id().with("drop"), Sense::hover());
    if let Some(payload) = DragAndDrop::payload::<DragPath>(ui.ctx())
        // A refresh or a tab switch invalidates the reviewed set of files.
        && Arc::ptr_eq(&payload.snapshot, status)
        && payload.key.1 != side
        && (!payload.folder || (tree && session.changes.filter.is_empty()))
        && !session.viewer.as_ref().is_some_and(|v| v.busy())
    {
        let over = drop.contains_pointer();
        let (bg, line) = if over {
            (Color32::from_rgb(29, 60, 58), TEAL)
        } else {
            (
                Color32::from_rgb(27, 44, 49),
                Color32::from_rgb(54, 117, 104),
            )
        };
        ui.painter().rect_filled(r, 0, bg);
        ui.painter()
            .rect_stroke(r, 0, (if over { 2. } else { 1. }, line), StrokeKind::Inside);
        if drop.dnd_release_payload::<DragPath>().is_some() {
            if payload.folder {
                session
                    .branches
                    .stage_group(status, payload.key.1, Some(payload.key.0.clone()));
            } else {
                let write = Write::File(status.clone(), payload.key.clone());
                session.branches.request = Some(Request::Changes(Box::new(write)));
            }
        }
    }
    let hidden = group.matched < total;
    let batch = session.changes.picked.side == Some(side) && session.changes.picked.multiple();
    let second_row = batch && r.width() < if side == Unstaged { 385. } else { 290. };
    let header = if second_row {
        54.
    } else if r.height() < 99. {
        31.
    } else {
        42.
    };
    let (top, body) = r.split_top_bottom_at_y(r.top() + header);
    let (top, actions) = if second_row {
        top.split_top_bottom_at_y(top.top() + 26.)
    } else {
        (top, top)
    };
    let mut title = pane(ui, top.shrink2(vec2(12., 0.)), "title");
    let actions = title
        .horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let mut job = text::LayoutJob::default();
            job.append(&format!("{side:?}"), 0., TextFormat::simple(bold(13.), INK));
            let count = if hidden {
                format!("   {} of {total} visible", group.matched)
            } else {
                format!("   {total}")
            };
            job.append(
                &count,
                0.,
                TextFormat::simple(FontId::proportional(13.), MUTED),
            );
            ui.label(job);
            if second_row {
                actions.shrink2(vec2(12., 0.))
            } else {
                ui.available_rect_before_wrap()
            }
        })
        .inner;
    let filter_was_open = session.changes.filter_open;
    pane(ui, actions, "actions").with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        let clear = session.changes.filter.is_empty();
        let picked = &session.changes.picked;
        if batch {
            let label = format!("{} selected ({})", verb(side), picked.paths.len());
            if ui
                .add_enabled(
                    !session.viewer.as_ref().is_some_and(|v| v.busy()),
                    Button::new(RichText::new(label).size(12.).color(TEAL)).frame(false),
                )
                .on_hover_text("Space on a selected file")
                .clicked()
            {
                session.branches.request = Some(picked.request(status, side));
            }
        } else if group.matched > 0
            && clear
            && !group.unresolved
            && ui
                .add_enabled(
                    !session.viewer.as_ref().is_some_and(|v| v.busy()),
                    Button::new(RichText::new(format!("{} all", verb(side))).size(12.))
                        .frame(false),
                )
                .clicked()
        {
            session.branches.stage_group(status, side, None);
        }
        if side == Unstaged {
            if (status.files.len() > 6 || !clear || session.changes.filter_open)
                && icons::button(ui, "Filter", "Filter paths", session.changes.filter_open)
                    .clicked()
            {
                session.changes.filter_open = !session.changes.filter_open;
                if !session.changes.filter_open {
                    session.changes.filter.clear();
                }
            }
            if icons::button(ui, "List", "List", !tree).clicked() {
                session.workspace.prefs.tree = false;
            }
            if icons::button(ui, "Tree", "Tree", tree).clicked() {
                session.workspace.prefs.tree = true;
            }
        }
    });
    let mut list = pane(ui, body.shrink2(vec2(8., 0.)), "paths");
    list.spacing_mut().item_spacing.y = 0.;
    let mut scroll = ScrollArea::vertical()
        .id_salt(side)
        .min_scrolled_height(0.)
        .auto_shrink(false);
    if side == Unstaged && !filter_was_open && session.changes.filter_open {
        // The text box is at the top even when the file viewport is at the end.
        scroll = scroll.vertical_scroll_offset(0.);
    }
    scroll
        .show(&mut list, |ui| {
            if side == Unstaged
                && session.changes.filter_open
                && ui
                    .add(
                        TextEdit::singleline(&mut session.changes.filter)
                            .hint_text("Filter paths")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
            {
                session.changes.picked = Default::default();
            }
            if !tree {
                session.workspace.prefs.file_order.headings(ui);
            }
            if group.matched == 0 {
                let msg = if !session.changes.filter.is_empty() {
                    "No files match.".into()
                } else if status.files.is_empty() {
                    if side == Staged {
                        "No staged files".into()
                    } else {
                        "Working tree clean".into()
                    }
                } else {
                    format!("Drop files here to {}", verb(other(side)).to_lowercase())
                };
                ui.add_space(6.);
                ui.label(RichText::new(msg).size(12.).color(MUTED));
            }
            let folded = visible_rows(ui, session, status, side, group);
            if side == Staged {
                for &index in missing_saved {
                    let path = &session.changes.saved[index];
                    if ui
                        .add_enabled(
                            !session.viewer.as_ref().is_some_and(|v| v.busy()),
                            Button::new(format!("Edit result   {}", path.display())),
                        )
                        .clicked()
                    {
                        session.changes.editor =
                            Some(resolve::Editor::new(ui.ctx(), &session.repo, path.clone()));
                    }
                }
            }
            ui.add_space(5.);
            folded
        })
        .inner
}

// The composer uses the same filtered set that the user sees, including
// aliases for a competing rename. The filter never changes commit scope.
fn groups(ui: &mut Ui, session: &mut Session, status: &Arc<WorkingChanges>) -> usize {
    let changes = &mut session.changes;
    let prefs = &session.workspace.prefs;
    let default_changed = changes.folders.set_default(prefs.collapse_folders);
    let mut rebuild = default_changed;
    if prefs.tree && changes.filter.is_empty() {
        // Focus follows a keyboard stage/unstage even without a selected patch.
        let reveal = changes
            .selection
            .as_ref()
            .filter(|_| changes.reveal_file && !default_changed);
        for (path, side) in reveal.into_iter().chain(&changes.focus_file) {
            rebuild |= reveal_parents(&mut changes.folders, path, *side);
        }
    }
    let mut projection = changes
        .projection
        .take()
        .filter(|p| !rebuild && p.matches(changes, prefs))
        .unwrap_or_else(|| {
            let projection = Projection::new(changes, status, prefs);
            // Returning from List or folding a parent must immediately remove
            // hidden batch targets, even if they are far outside the viewport.
            if prefs.tree
                && let Some(side) = changes.picked.side
            {
                let rows = &projection.groups[usize::from(side == Staged)].rows;
                changes.picked.paths.retain(|p| {
                    rows.binary_search_by(|row| row.path(&status.files).cmp(p))
                        .is_ok()
                });
            }
            projection
        });
    let [unstaged, staged] = &mut projection.groups;
    let area = ui.max_rect();
    let h = area.height();
    let min = h.min(200.) * 0.5;
    let height = session
        .changes
        .split
        .map_or_else(
            || (h + (unstaged.estimate - staged.estimate).clamp(-h * 0.4, h * 0.4)) / 2.,
            |fraction| fraction * h,
        )
        .round()
        .clamp(min, h - min);
    let y = area.top() + height;
    let (upper, lower) = area.split_top_bottom_at_y(y);
    let upper_changed = group(
        &mut pane(ui, upper, "unstaged"),
        session,
        status,
        Unstaged,
        unstaged,
        projection.tree,
        &[],
    );
    let lower_changed = group(
        &mut pane(ui, lower, "staged"),
        session,
        status,
        Staged,
        staged,
        projection.tree,
        &projection.missing_saved,
    );
    let hidden = staged.total - staged.matched;
    if upper_changed || lower_changed {
        ui.ctx().request_repaint();
    } else {
        session.changes.projection = Some(projection);
    }
    let grip = Rect::from_center_size(pos2(area.center().x, y), vec2(area.width(), 7.));
    let hit = ui
        .interact(grip, ui.id().with("divider"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Slider, true, "Height of unstaged files"));
    if hit.double_clicked() {
        session.changes.split = None;
    } else if hit.dragged()
        && let Some(p) = hit.interact_pointer_pos()
    {
        session.changes.split = Some(((p.y - area.top()) / h).clamp(0., 1.));
    } else if hit.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                hit.id,
                EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
        let dy = ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::ArrowDown) as i32
                - i.consume_key(Modifiers::NONE, Key::ArrowUp) as i32
        });
        if dy != 0 {
            session.changes.split = Some(((height + dy as f32 * 8.) / h).clamp(0., 1.));
        }
    }
    let hot = hit.hovered() || hit.dragged() || hit.has_focus();
    ui.painter()
        .hline(area.x_range(), y, if hot { (2., TEAL) } else { (1., LINE) });
    session.changes.reveal_file = false;
    hidden
}

pub(super) fn show(ui: &mut Ui, session: &mut Session) {
    let Some(status) = session.changes.snapshot.clone() else {
        if let Some(reason) = &session.changes.error {
            ui.colored_label(AMBER, reason);
        } else {
            ui.spinner();
        }
        return;
    };
    let r = ui.max_rect();
    if r.height() < 390. && r.width() >= 538. {
        let x = r.left() + (r.width() * 0.49).max(267.);
        let (left, right) = r.split_left_right_at_x(x);
        let hidden = groups(&mut pane(ui, left, "files"), session, &status);
        ui.painter().vline(x, r.y_range(), (1., LINE));
        composer::show(&mut pane(ui, right, "commit"), session, status, hidden);
    } else if r.height() < 345. {
        ScrollArea::vertical()
            .id_salt("short panel")
            .auto_shrink(false)
            .show(ui, |ui| {
                let (_, list) = ui.allocate_space(vec2(ui.available_width(), 245.));
                let hidden = groups(&mut pane(ui, list, "files"), session, &status);
                let (_, commit) = ui.allocate_space(vec2(
                    ui.available_width(),
                    composer::height(ui, session, &status),
                ));
                composer::show(&mut pane(ui, commit, "commit"), session, status, hidden);
            });
    } else {
        let commit = composer::height(ui, session, &status).min(r.height() - 190.);
        let (list, bottom) = r.split_top_bottom_at_y(r.bottom() - commit);
        let hidden = groups(&mut pane(ui, list, "files"), session, &status);
        ui.painter().hline(r.x_range(), bottom.top(), (1., LINE));
        composer::show(&mut pane(ui, bottom, "commit"), session, status, hidden);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshed_selection_follows_only_the_last_change_for_the_same_path() {
        let path = PathBuf::from("src/toolbar.rs");
        let mut file = WorkingFile::default();
        file.path = path.clone();
        file.staged = Some('M');
        file.unstaged = Some('M');
        let selected = |file: &WorkingFile, side| {
            after_refresh(std::slice::from_ref(file), (path.clone(), side)).map(|(_, s)| s)
        };
        assert_eq!(selected(&file, Unstaged), Some(Unstaged));
        assert_eq!(selected(&file, Staged), Some(Staged));
        file.unstaged = None;
        assert_eq!(selected(&file, Unstaged), Some(Staged));
        file.staged = None;
        file.unstaged = Some('?');
        assert_eq!(selected(&file, Staged), Some(Unstaged));
        file.path = "other/toolbar.rs".into();
        assert_eq!(selected(&file, Staged), None);
    }

    #[test]
    fn file_actions_fit_one_line_in_compact_rows() {
        let ctx = Context::default();
        setup(&ctx);
        let mut buttons = vec![];
        let output = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                buttons.clear();
                for label in [
                    "Stage",
                    "Unstage",
                    "Resolve",
                    "Stage folder",
                    "Unstage folder",
                ] {
                    let height = if label.ends_with("folder") { 26. } else { 32. };
                    let (_, row) = ui.allocate_space(vec2(252., height));
                    let button = file_button(ui, row, label);
                    buttons.push((label, outlined(ui, button, label, TEAL).rect));
                }
            });
        });
        for (label, button) in buttons {
            let text = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => Some(t),
                    _ => None,
                })
                .unwrap();
            assert_eq!(text.galley.rows.len(), 1);
            let actual = text.galley.rect.translate(text.pos.to_vec2());
            assert!(
                button.shrink(2.).contains_rect(actual),
                "{label} {actual:?} outside {button:?}"
            );
        }
    }
}
