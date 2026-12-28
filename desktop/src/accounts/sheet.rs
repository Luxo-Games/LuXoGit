//! Shared sheet geometry for settings and clone. Keep the footer accessible
//! when the window is too short to show all fields at once.
use crate::{icons, theme::*};
use eframe::egui::*;
use std::path::Path;

pub(crate) fn modal(ctx: &Context, id: Id) -> Modal {
    let frame = Frame::popup(&ctx.style())
        .fill(TOOLBAR)
        .inner_margin(19)
        .stroke((1.0, Color32::from_rgb(63, 73, 87)))
        .corner_radius(9);
    Modal::new(id)
        .frame(frame)
        .backdrop_color(Color32::from_rgba_unmultiplied(8, 14, 24, 122))
}

pub(crate) fn style(ui: &mut Ui) {
    let style = ui.style_mut();
    style.wrap_mode = Some(TextWrapMode::Wrap);
    style.spacing.item_spacing = vec2(8.0, 6.0);
    style.spacing.button_padding = vec2(10.0, 6.0);
    style.spacing.interact_size.y = 26.0;
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.0));
    style.visuals.extreme_bg_color = CANVAS;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(67, 78, 93));
    style.visuals.widgets.inactive.corner_radius = 5.into();
}

pub(crate) const ACCENT_BG: Color32 = Color32::from_rgb(32, 63, 62);

pub(super) fn account_header(ui: &mut Ui, title: &str, subtitle: &str) -> bool {
    settings_header(ui, "Remote", title, subtitle)
}

pub(super) fn settings_header(ui: &mut Ui, icon: &str, title: &str, subtitle: &str) -> bool {
    let area = ui.ctx().content_rect().size();
    ui.set_width((area.x - 64.0).clamp(200.0, 546.0));
    ui.set_max_height((area.y - 64.0).max(204.0));
    style(ui);
    header(ui, icon, title, subtitle)
}

pub(crate) fn header(ui: &mut Ui, icon: &str, title: &str, subtitle: &str) -> bool {
    let compact = ui.available_width() < 325.0;
    ui.horizontal(|ui| {
        if !compact {
            let (tile, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            ui.painter().rect_filled(tile, 12, ACCENT_BG);
            icons::paint(ui, icon, tile.center(), 27.0, TEAL);
            ui.add_space(4.0);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let close = icons::button(ui, "Close", "Close", false).clicked();
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(title)
                        .font(bold(if compact { 16.0 } else { 20.0 }))
                        .color(INK),
                );
                ui.add(Label::new(RichText::new(subtitle).color(MUTED)).truncate())
                    .on_hover_text(subtitle);
            });
            close
        })
        .inner
    })
    .inner
}

// Keep the heading and actions reachable even in a short window.
pub(crate) fn body<R>(ui: &mut Ui, id: impl std::hash::Hash, body: impl FnOnce(&mut Ui) -> R) -> R {
    ScrollArea::vertical()
        .id_salt(id)
        .max_height((ui.available_height() - 64.0).max(50.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add_space(4.0);
            body(ui)
        })
        .inner
}

pub(super) fn step<R>(ui: &mut Ui, number: u8, total: u8, body: impl FnOnce(&mut Ui) -> R) -> R {
    let row = ui.horizontal_top(|ui| {
        let (marker, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
        let center = marker.center();
        ui.painter().circle_filled(center, 13.0, ACCENT_BG);
        ui.painter()
            .text(center, Align2::CENTER_CENTER, number, bold(14.0), TEAL);
        ui.add_space(4.0);
        (center, ui.vertical(body).inner)
    });
    let (p, result) = row.inner;
    if number < total {
        ui.add_space(14.0);
        ui.painter()
            .vline(p.x, p.y + 17.0..=ui.cursor().top() - 4.0, (1.0, LINE));
    }
    result
}

pub(crate) fn step_heading(ui: &mut Ui, title: &str) {
    ui.add(Label::new(RichText::new(title).font(bold(15.0)).color(INK)).wrap());
}

// Keep the control beside its label, or stack the pair on narrow screens.
pub(crate) fn pair(
    ui: &mut Ui,
    min_width: f32,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui),
) {
    if ui.available_width() < min_width {
        ui.horizontal_wrapped(left);
        right(ui);
    } else {
        ui.horizontal(|ui| {
            left(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), right);
        });
    }
}

pub(crate) fn panel<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(PANEL)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            content(ui)
        })
        .inner
}

pub(crate) fn shortcut(ui: &mut Ui, keys: &str, description: &str) {
    ui.horizontal_wrapped(|ui| {
        Frame::new()
            .fill(ACCENT_BG)
            .corner_radius(4)
            .inner_margin(Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.label(RichText::new(keys).font(bold(12.0)).color(TEAL));
            });
        note(ui, description);
    });
}

pub(crate) fn toggle(ui: &mut Ui, label: &str, value: &mut bool) -> Response {
    let (row, mut hit) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if hit.clicked() {
        *value = !*value;
        hit.mark_changed();
    }
    hit.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, hit.enabled(), *value, label));
    let p = ui.painter();
    text(
        p,
        row.left(),
        row.center().y,
        (row.width() - 48.0).max(0.0),
        label,
        bold(14.0),
        INK,
    );
    let track = Rect::from_center_size(row.right_center() - vec2(18.0, 0.0), vec2(36.0, 20.0));
    p.rect_filled(
        track,
        10,
        if *value {
            TEAL
        } else {
            Color32::from_rgb(70, 81, 99)
        },
    );
    let x = if *value { 8.0 } else { -8.0 };
    p.circle_filled(
        track.center() + vec2(x, 0.0),
        7.0,
        if *value { CANVAS } else { INK },
    );
    if hit.hovered() || hit.has_focus() {
        p.rect_stroke(track.expand(2.0), 12, (1.0, MUTED), StrokeKind::Outside);
    }
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn show(
    ctx: &Context,
    key: &str,
    kicker: &str,
    title: &str,
    body: impl FnOnce(&mut Ui),
) -> bool {
    let area = ctx.content_rect().size();
    let width = (area.x - 64.0).clamp(200.0, 452.0);
    let response = modal(ctx, Id::new(key)).show(ctx, |ui| {
        ui.set_width(width);
        // Area reuses its previous content height. Let the scroll region
        // grow again when changing pages or showing more linked accounts.
        ui.set_max_height((area.y - 64.0).max(162.0));
        style(ui);
        ui.label(RichText::new(kicker).font(bold(12.0)).color(TEAL));
        let closed = ui
            .horizontal(|ui| {
                ui.set_height(27.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close = icons::button(ui, "Close", "Close", false).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            Label::new(RichText::new(title).font(bold(17.0)).color(INK)).truncate(),
                        );
                    });
                    close
                })
                .inner
            })
            .inner;
        ui.add_space(3.0);
        ScrollArea::vertical()
            .id_salt(key)
            .max_height((area.y - 145.0).max(95.0))
            .auto_shrink([false, true])
            .show(ui, body);
        closed
    });
    response.inner || response.should_close()
}

pub fn sections(ui: &mut Ui, selected: usize, labels: &[&str]) -> Option<usize> {
    sections_with_hints(ui, selected, labels, &[])
}

pub(crate) fn sections_with_hints(
    ui: &mut Ui,
    selected: usize,
    labels: &[&str],
    hints: &[&str],
) -> Option<usize> {
    let w = ui.available_width();
    let columns = if w < 352.0 {
        labels.len().min(2)
    } else if labels.len() == 7 {
        4
    } else if labels.len() >= 5 && w < 86.0 * labels.len() as f32 {
        3
    } else {
        labels.len()
    };
    let rows = labels.len().div_ceil(columns);
    let (bar, _) = ui.allocate_exact_size(vec2(w, 3.0 + 31.0 * rows as f32), Sense::hover());
    ui.painter().rect_filled(bar, 7, CANVAS);
    let mut choice = None;
    let weights: &[f32] = if labels.first() == Some(&"URL") && columns == 4 {
        &[0.175, 0.205, 0.265, 0.355]
    } else {
        &[]
    };
    let mut x = bar.left() + 3.0;
    for (i, &label) in labels.iter().enumerate() {
        if i % columns == 0 {
            x = bar.left() + 3.0;
        }
        let count = columns.min(labels.len() - (i / columns) * columns);
        let width = (w - 3.0) * weights.get(i).copied().unwrap_or(1.0 / count as f32);
        let y = bar.top() + 3.0 + 31.0 * (i / columns) as f32;
        let rect = Rect::from_min_size(pos2(x, y), vec2(width - 3.0, 28.0));
        x += width;
        let hit = ui.interact(rect, ui.id().with(("section", label)), Sense::click());
        let active = selected == i;
        hit.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, hit.enabled(), active, label)
        });
        if let Some(hint) = hints.get(i) {
            hit.clone().on_hover_text(*hint);
        }
        let p = ui.painter();
        if active {
            p.rect_filled(rect, 5, TEAL);
            p.rect_filled(
                rect.with_max_y(rect.bottom() - 2.0),
                5,
                Color32::from_rgb(36, 68, 64),
            );
        } else if hit.hovered() {
            p.rect_filled(rect, 5, LINE);
        }
        if hit.has_focus() {
            p.rect_stroke(rect, 5, (1.0, BLUE), StrokeKind::Inside);
        }
        let font = if active {
            bold(12.0)
        } else {
            FontId::proportional(12.0)
        };
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            if active {
                Color32::from_rgb(128, 235, 209)
            } else {
                TEXT
            },
        );
        if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            choice = Some(i);
        }
    }
    ui.add_space(4.0);
    choice
}

pub fn note(ui: &mut Ui, message: &str) {
    ui.label(RichText::new(message).color(MUTED).size(12.0));
}

pub fn path(ui: &mut Ui, value: &str) {
    ui.add(Label::new(RichText::new(value).monospace().size(12.0).color(MUTED)).wrap());
}

pub fn heading(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(bold(13.0)).color(INK));
}

pub fn input(ui: &mut Ui, value: &mut String, hint: &str) -> Response {
    ui.add(
        TextEdit::singleline(value)
            .hint_text(hint)
            .font(FontId::proportional(13.0))
            .text_color(INK)
            .margin(Margin::symmetric(8, 7))
            .desired_width(f32::INFINITY),
    )
}

pub fn action(ui: &mut Ui, title: &str) -> Response {
    ui.add(
        Button::new(RichText::new(title).color(TEAL))
            .fill(Color32::from_rgb(40, 52, 58))
            .stroke(Stroke::NONE)
            .corner_radius(5)
            .min_size(vec2(0.0, 32.0)),
    )
}

pub fn parent(ui: &mut Ui, path: &mut String) -> bool {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let changed = ui
            .add(
                TextEdit::singleline(path)
                    .font(FontId::proportional(13.0))
                    .text_color(INK)
                    .hint_text("Absolute path")
                    .margin(Margin::symmetric(8, 7))
                    .desired_width((ui.available_width() - 47.0).max(65.0)),
            )
            .changed();
        if icons::button(ui, "Folder", "Browse for parent folder…", false).clicked()
            && let Some(selected) =
                crate::folders::pick(ui.ctx(), "Choose parent folder", Some(Path::new(path)))
        {
            *path = selected.display().to_string();
            return true;
        }
        changed
    })
    .inner
}

#[derive(PartialEq, Eq)]
pub enum Reply {
    Wait,
    Accept,
    Cancel,
}
pub fn footer(ui: &mut Ui, label: &str, enabled: bool, cancel: bool) -> Reply {
    footer_with(ui, label, enabled, cancel, |_| {})
}

pub(crate) fn footer_with(
    ui: &mut Ui,
    label: &str,
    enabled: bool,
    cancel: bool,
    leading: impl FnOnce(&mut Ui),
) -> Reply {
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(1.0);
    ui.horizontal(|ui| {
        ui.set_height(33.0);
        leading(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut reply = Reply::Wait;
            if ui
                .add_enabled_ui(enabled, |ui| {
                    ui.add(
                        Button::new(
                            RichText::new(label)
                                .font(bold(13.0))
                                .color(Color32::from_rgb(12, 48, 44)),
                        )
                        .corner_radius(5)
                        .min_size(vec2(58.0, 33.0))
                        .fill(Color32::from_rgb(88, 209, 187))
                        .stroke(Stroke::NONE),
                    )
                })
                .inner
                .clicked()
            {
                reply = Reply::Accept;
            }
            if cancel && ui.add(Button::new("Cancel").frame(false)).clicked() {
                reply = Reply::Cancel;
            }
            reply
        })
        .inner
    })
    .inner
}
