//! Shared sheet geometry for settings and clone. Keep the footer accessible
//! when the window is too short to show all fields at once.
use crate::{icons, theme::*};
use eframe::egui::*;
use std::path::Path;

pub fn show(
    ctx: &Context,
    key: &str,
    kicker: &str,
    title: &str,
    body: impl FnOnce(&mut Ui),
) -> bool {
    let area = ctx.content_rect().size();
    let width = (area.x - 64.0).clamp(200.0, 452.0);
    let frame = Frame::popup(&ctx.style())
        .fill(TOOLBAR)
        .inner_margin(19)
        .stroke((1.0, Color32::from_rgb(63, 73, 87)))
        .corner_radius(9);
    let response = Modal::new(Id::new(key))
        .frame(frame)
        .backdrop_color(Color32::from_rgba_unmultiplied(8, 14, 24, 122))
        .show(ctx, |ui| {
            ui.set_width(width);
            // Area reuses its previous content height. Let the scroll region
            // grow again when changing pages or showing more linked accounts.
            ui.set_max_height((area.y - 64.0).max(162.0));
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
            style.visuals.widgets.inactive.bg_stroke =
                Stroke::new(1.0_f32, Color32::from_rgb(67, 78, 93));
            style.visuals.widgets.inactive.corner_radius = 5.into();
            ui.label(RichText::new(kicker).font(bold(12.0)).color(TEAL));
            let closed = ui
                .horizontal(|ui| {
                    ui.set_height(27.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close = icons::button(ui, "Close", "Close", false).clicked();
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(
                                Label::new(RichText::new(title).font(bold(17.0)).color(INK))
                                    .truncate(),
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
    let w = ui.available_width();
    let columns = if w < 352.0 {
        labels.len().min(2)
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
        let width = (w - 3.0) * weights.get(i).copied().unwrap_or(1.0 / columns as f32);
        let y = bar.top() + 3.0 + 31.0 * (i / columns) as f32;
        let rect = Rect::from_min_size(pos2(x, y), vec2(width - 3.0, 28.0));
        x += width;
        let hit = ui.interact(rect, ui.id().with(("section", label)), Sense::click());
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, hit.enabled(), label));
        let active = selected == i;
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
        if icons::button(ui, "Folder", "Browse for parent folder…", false).clicked() {
            let mut dialog = rfd::FileDialog::new().set_title("Choose parent folder");
            if Path::new(path).is_absolute() {
                dialog = dialog.set_directory(&*path);
            }
            if let Some(selected) = dialog.pick_folder() {
                *path = selected.display().to_string();
                return true;
            }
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
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(1.0);
    ui.horizontal(|ui| {
        ui.set_height(33.0);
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
