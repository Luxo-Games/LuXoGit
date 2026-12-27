use eframe::egui::*;

pub const CANVAS: Color32 = Color32::from_rgb(23, 26, 33);
pub const PANEL: Color32 = Color32::from_rgb(28, 32, 40);
pub const TOOLBAR: Color32 = Color32::from_rgb(32, 37, 46);
pub const LINE: Color32 = Color32::from_rgb(48, 54, 65);
pub const SELECTED: Color32 = Color32::from_rgb(31, 55, 75);
pub const TEXT: Color32 = Color32::from_rgb(213, 221, 233);
pub const MUTED: Color32 = Color32::from_rgb(157, 170, 190);
pub const BLUE: Color32 = Color32::from_rgb(85, 181, 255);
pub const TEAL: Color32 = Color32::from_rgb(66, 215, 182);
pub const GREEN: Color32 = Color32::from_rgb(84, 215, 145);
pub const LIME: Color32 = Color32::from_rgb(181, 214, 99);
pub const AMBER: Color32 = Color32::from_rgb(244, 191, 107);
pub const CORAL: Color32 = Color32::from_rgb(255, 139, 138);

pub fn setup(ctx: &Context) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::{
            Input::KeyboardAndMouse::GetDoubleClickTime,
            WindowsAndMessaging::{GetSystemMetrics, SM_CXDRAG, SM_CYDRAG},
        };
        let scale = ctx.pixels_per_point();
        // These system queries take no pointers or application-owned handles.
        let (delay, drag) = unsafe {
            (
                GetDoubleClickTime(),
                GetSystemMetrics(SM_CXDRAG).min(GetSystemMetrics(SM_CYDRAG)),
            )
        };
        ctx.options_mut(|o| {
            o.input_options.max_double_click_delay = f64::from(delay) / 1000.0;
            o.input_options.max_click_dist = (drag as f32 / scale).max(1.0);
        });
    }
    ctx.set_theme(Theme::Dark);
    ctx.style_mut(|s| {
        s.visuals.panel_fill = CANVAS;
        s.visuals.window_fill = PANEL;
        s.visuals.faint_bg_color = TOOLBAR;
        s.visuals.widgets.noninteractive.bg_stroke.color = LINE;
        s.visuals.widgets.noninteractive.fg_stroke.color = TEXT;
        s.visuals.widgets.inactive.fg_stroke.color = TEXT;
        s.visuals.widgets.inactive.weak_bg_fill = LINE;
        s.visuals.widgets.hovered.weak_bg_fill = SELECTED;
        s.visuals.selection.bg_fill = SELECTED;
        s.visuals.selection.stroke = Stroke::new(1.0_f32, TEAL);
        s.visuals.hyperlink_color = BLUE;
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(15.0));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(15.0));
    });

    #[cfg(windows)]
    if let Some(dir) = std::env::var_os("WINDIR")
        && let Ok(font) = std::fs::read(std::path::Path::new(&dir).join("Fonts/segoeui.ttf"))
    {
        let mut fonts = FontDefinitions::default();
        fonts
            .font_data
            .insert("Segoe UI".into(), FontData::from_owned(font).into());
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "Segoe UI".into());
        ctx.set_fonts(fonts);
    }
}

pub fn cup() -> IconData {
    let rgba: &[u8; 128 * 128 * 4] = include_bytes!(concat!(env!("OUT_DIR"), "/cup.rgba"));
    IconData {
        width: 128,
        height: 128,
        rgba: rgba.to_vec(),
    }
}

pub fn primary(ui: &mut Ui, title: &str) -> Response {
    ui.add(
        Button::new(RichText::new(title).color(CANVAS).strong())
            .fill(TEAL)
            .corner_radius(5)
            .min_size(vec2(0.0, 32.0)),
    )
}

pub fn checkmark(p: &Painter, center: Pos2) {
    p.add(Shape::line(
        vec![
            center + vec2(-5.0, 0.0),
            center + vec2(-1.5, 3.5),
            center + vec2(5.5, -4.0),
        ],
        Stroke::new(1.8_f32, GREEN),
    ));
}

// egui counts successive pointer clicks across widgets. An unrelated click
// that opened a file list must not count as the first click on a filename.
pub fn file_double_click(hit: &Response) -> bool {
    if !hit.clicked_by(PointerButton::Primary) {
        return false;
    }
    let Some(pos) = hit.interact_pointer_pos() else {
        return false;
    };
    let now = hit.ctx.input(|i| i.time);
    let options = hit.ctx.options(|o| o.input_options);
    let key = Id::new("last clicked file");
    hit.ctx.data_mut(|d| {
        let old = d.get_temp::<(Id, Pos2, f64)>(key);
        let twice = old.is_some_and(|(id, point, time)| {
            id == hit.id
                && pos.distance(point) <= options.max_click_dist
                && now - time <= options.max_double_click_delay
        });
        if twice {
            d.remove::<(Id, Pos2, f64)>(key);
        } else {
            d.insert_temp(key, (hit.id, pos, now));
        }
        twice
    })
}

pub fn text(p: &Painter, left: f32, y: f32, width: f32, value: &str, font: FontId, color: Color32) {
    if width < 4.0 {
        return;
    }
    let mut job = text::LayoutJob::simple_singleline(value.into(), font, color);
    job.wrap = text::TextWrapping::truncate_at_width(width);
    let galley = p.layout_job(job);
    p.galley(pos2(left, y - galley.size().y * 0.5), galley, color);
}
