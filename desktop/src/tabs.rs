//! A tab's identity is its worktree, independent of its position in the strip.
use crate::{App, theme::*};
use eframe::egui::*;
use std::path::PathBuf;

#[derive(Clone)]
struct DragTab(PathBuf);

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

impl App {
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
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        dismiss = ui.button("Dismiss").clicked();
                        accept = ui
                            .add_enabled_ui(
                                self.opening.is_none() && self.operation.is_none(),
                                |ui| primary(ui, action),
                            )
                            .inner
                            .clicked();
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            let title = format!(
                                "{} is already checked out in another worktree",
                                target.branch()
                            );
                            ui.add(Label::new(RichText::new(&title).strong()).truncate())
                                .on_hover_text(title);
                            let path = target.path().display().to_string();
                            ui.add(Label::new(RichText::new(&path).color(MUTED)).truncate())
                                .on_hover_text(path);
                        });
                    });
                });
            });
        if accept || dismiss {
            let target = self.tabs[self.active].branches.worktree.take().unwrap();
            if accept {
                self.error = None;
                self.opening = Some(crate::Opening::worktree(ctx, target));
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
        let strip_id = Id::new("worktree tab");
        let current = &self.tabs[self.active].repo.root;
        let reveal = ui.data_mut(|d| {
            let changed = d.get_temp::<PathBuf>(last).as_ref() != Some(current);
            if changed {
                d.insert_temp(last, current.clone());
            }
            changed
        });
        ui.horizontal(|ui| {
            ui.set_height(38.0);
            ui.add_space(3.0);
            ui.image((self.logo.id(), vec2(38.0, 38.0)));
            ScrollArea::horizontal()
                .id_salt("tabs")
                .max_width((ui.available_width() - 52.0).max(0.0))
                .min_scrolled_height(38.0)
                .max_height(38.0)
                .show(ui, |ui| {
                    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let clip = ui.clip_rect();
                        let drag = DragAndDrop::payload::<DragTab>(ui.ctx());
                        if drag.is_some()
                            && let Some(p) = pointer.filter(|p| clip.contains(*p))
                        {
                            let direction = (p.x < clip.left() + 24.0) as i32
                                - (p.x > clip.right() - 24.0) as i32;
                            if direction != 0 {
                                ui.scroll_with_delta(vec2(direction as f32 * 8.0, 0.0));
                                ui.ctx().request_repaint();
                            }
                        }
                        for (i, tab) in self.tabs.iter().enumerate() {
                            let path = &tab.repo.root;
                            let name = path
                                .file_name()
                                .unwrap_or(path.as_os_str())
                                .to_string_lossy();
                            let duplicate = self.tabs.iter().enumerate().any(|(j, s)| {
                                j != i && s.repo.root.file_name() == path.file_name()
                            });
                            let label = if duplicate
                                && let Some(parent) = path.parent().and_then(|p| p.file_name())
                            {
                                format!("{name} · {}", parent.to_string_lossy())
                            } else {
                                name.to_string()
                            };
                            let (_, rect) = ui
                                .allocate_space(vec2(if duplicate { 215.0 } else { 165.0 }, 38.0));
                            let id = strip_id.with(path);
                            let hit = ui.interact(rect, id, Sense::click_and_drag());
                            hit.widget_info(|| {
                                WidgetInfo::labeled(WidgetType::Button, true, &label)
                            });
                            hit.dnd_set_drag_payload(DragTab(path.clone()));
                            let active = i == self.active;
                            if active && reveal {
                                hit.scroll_to_me(None);
                            }
                            if hit.has_focus() {
                                ui.memory_mut(|m| {
                                    m.set_focus_lock_filter(
                                        id,
                                        EventFilter {
                                            horizontal_arrows: true,
                                            ..Default::default()
                                        },
                                    )
                                });
                                if ui.input_mut(|k| k.consume_key(Modifiers::NONE, Key::Delete)) {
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
                                    } else if ui.input_mut(|k| k.consume_key(Modifiers::NONE, key))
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
                            let paint = ui.painter();
                            if active || hit.hovered() || hit.has_focus() {
                                paint.rect_filled(rect, 0, if active { TOOLBAR } else { PANEL });
                            }
                            if active || hit.has_focus() {
                                paint.hline(
                                    rect.x_range(),
                                    rect.top() + 1.0,
                                    (2.0, if hit.has_focus() { BLUE } else { TEAL }),
                                );
                            }
                            if tab.changes.paused() {
                                paint.text(
                                    rect.left_center() + vec2(8.0, 0.0),
                                    Align2::CENTER_CENTER,
                                    "◆",
                                    FontId::proportional(11.0),
                                    CORAL,
                                );
                            } else if tab.changes.counts().is_some_and(|(n, _)| n > 0) {
                                paint.circle_filled(
                                    rect.left_center() + vec2(7.0, 0.0),
                                    3.0,
                                    AMBER,
                                );
                            }
                            text(
                                paint,
                                rect.left() + 14.0,
                                rect.center().y,
                                rect.width() - 44.0,
                                &label,
                                FontId::proportional(15.0),
                                TEXT,
                            );
                            paint.text(
                                rect.right_center() - vec2(16.0, 0.0),
                                Align2::CENTER_CENTER,
                                "×",
                                FontId::proportional(18.0),
                                MUTED,
                            );
                            if let Some(source) = &drag
                                && hit.contains_pointer()
                                && pointer.is_some_and(|p| clip.contains(p))
                            {
                                let from = self.tabs.iter().position(|t| t.repo.root == source.0);
                                if let Some(from) = from
                                    && from != i
                                {
                                    paint.vline(
                                        if from < i { rect.right() } else { rect.left() },
                                        rect.y_range(),
                                        (3.0, TEAL),
                                    );
                                    if hit.dnd_release_payload::<DragTab>().is_some() {
                                        reorder = Some((from, i));
                                    }
                                }
                            }
                            let hit = hit
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(path.display().to_string());
                            if hit.middle_clicked()
                                || (hit.clicked()
                                    && hit
                                        .interact_pointer_pos()
                                        .is_some_and(|p| p.x > rect.right() - 30.0))
                            {
                                close = Some(i);
                            } else if hit.clicked() {
                                switch = Some(i);
                            }
                        }
                    });
                });
            ui.menu_button(RichText::new("+").size(21.0), |ui| {
                ui.set_min_width(210.0);
                if ui.button("Open repository…").clicked() {
                    ui.close();
                    self.pick(ui.ctx());
                }
                if ui.button("Clone repository…").clicked() {
                    ui.close();
                    self.start_clone();
                }
                ui.separator();
                ui.colored_label(MUTED, "Settings");
                if ui.button("Repository account…").clicked() {
                    ui.close();
                    self.manage_accounts(true);
                }
                if ui.button("Hosting accounts…").clicked() {
                    ui.close();
                    self.manage_accounts(false);
                }
                if ui.button("Cloning…").clicked() {
                    ui.close();
                    self.clone_settings();
                }
            })
            .response
            .on_hover_text("Open, clone or manage accounts");
        });
        if reorder.is_some() || switch.is_some() {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
        }
        if let Some(i) = close {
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
            let mut closed = self.tabs.remove(i);
            closed.suspend();
            self.closed.insert(closed.repo.root.clone(), closed);
            if self.active > i || self.active == self.tabs.len() {
                self.active = self.active.saturating_sub(1);
            }
            self.error = None;
        } else if let Some((from, to)) = reorder {
            let moved = self.tabs.remove(from);
            self.tabs.insert(to, moved);
            self.active = moved_index(self.active, from, to);
            ui.data_mut(|d| d.remove::<PathBuf>(last));
        } else if let Some(i) = switch {
            self.active = i;
            self.error = None;
            ui.memory_mut(|m| m.request_focus(strip_id.with(&self.tabs[i].repo.root)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
