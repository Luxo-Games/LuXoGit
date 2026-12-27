use crate::theme::*;
use eframe::egui::*;

const NAMES: &[&str] = include!(concat!(env!("OUT_DIR"), "/icon_names.rs"));
const DATA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/art.rgba"));

pub fn draw(p: &Painter, name: &str, center: Pos2, size: f32, color: Color32) {
    let Some(index) = NAMES.iter().position(|&n| n == name) else {
        debug_assert!(false, "Unknown icon {name}");
        return;
    };
    let ctx = p.ctx();
    let key = Id::new("LuXoGit symbols");
    let handle = ctx
        .data(|d| d.get_temp::<TextureHandle>(key))
        .unwrap_or_else(|| {
            let image = ColorImage::from_rgba_unmultiplied([64, 64 * NAMES.len()], DATA);
            let handle = ctx.load_texture("LuXoGit symbols", image, TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
            handle
        });
    let y = |i: usize| i as f32 / NAMES.len() as f32;
    // Sample within the outer texel centers. At fractional screen positions
    // Direct3D can otherwise blend the sampler's white border into the icon.
    let uv = Rect::from_min_max(pos2(0., y(index)), pos2(1., y(index + 1)))
        .shrink2(vec2(0.5 / 64., 0.5 / (64. * NAMES.len() as f32)));
    p.image(
        handle.id(),
        Rect::from_center_size(center, Vec2::splat(size)),
        uv,
        color,
    );
}

pub fn paint(ui: &Ui, name: &str, center: Pos2, size: f32, color: Color32) {
    draw(ui.painter(), name, center, size, color);
}

#[cfg(test)]
pub fn test_id(name: &str) -> Id {
    Id::new(("icon", name.to_owned()))
}

pub fn tool(ui: &mut Ui, name: &str, label: &str, menu: bool, enabled: bool) -> Response {
    let font = FontId::proportional(14.);
    let width = if label.is_empty() {
        0.
    } else {
        6. + ui
            .painter()
            .layout_no_wrap(label.to_owned(), font.clone(), TEXT)
            .size()
            .x
    };
    let width = 38. + width + if menu { 17. } else { 0. };
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, hit) = ui.allocate_exact_size(vec2(width, 36.), Sense::click());
        let color = tool_bg(ui, &hit, name);
        paint(ui, name, rect.left_center() + vec2(19., 0.), 22., color);
        if !label.is_empty() {
            ui.painter().text(
                rect.left_center() + vec2(36., 0.),
                Align2::LEFT_CENTER,
                label,
                font,
                color,
            );
        }
        if menu {
            paint(ui, "Down", rect.right_center() - vec2(13., -2.), 12., MUTED);
        }
        hit
    })
    .inner
}

pub fn tool_bg(ui: &Ui, hit: &Response, name: &str) -> Color32 {
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(test_id(name), hit.rect.center()));
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
    if hit.hovered() || hit.has_focus() || hit.is_pointer_button_down_on() {
        ui.painter().rect_filled(hit.rect, 5, LINE);
        INK
    } else {
        TEXT
    }
}

pub fn button(ui: &mut Ui, name: &str, tip: &str, active: bool) -> Response {
    let (rect, hit) = ui.allocate_exact_size(vec2(27., 29.), Sense::click());
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(test_id(name), rect.center()));
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), tip));
    if hit.hovered() || hit.has_focus() {
        ui.painter().rect_filled(rect, 4, LINE);
    }
    if active {
        ui.painter().rect_filled(
            Rect::from_min_max(rect.left_bottom() + vec2(0., -2.), rect.right_bottom()),
            1,
            TEAL,
        );
    }
    paint(
        ui,
        name,
        rect.center(),
        18.,
        if active {
            TEAL
        } else if hit.hovered() {
            INK
        } else {
            TEXT
        },
    );
    hit.on_hover_text(tip)
}
