use eframe::egui::*;

pub const INK: Color32 = Color32::from_rgb(242, 245, 250);
pub const RAIL: Color32 = Color32::from_rgb(21, 24, 30);
pub const MENU: Color32 = Color32::from_rgb(36, 42, 52);
pub const INPUT: Color32 = Color32::from_rgb(22, 27, 35);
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
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    ctx.add_plugin(Accessibility::default());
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
        s.visuals.extreme_bg_color = INPUT;
        s.visuals.window_stroke = Stroke::new(1.0_f32, LINE);
        s.visuals.window_corner_radius = 7.into();
        s.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        s.visuals.widgets.inactive.bg_fill = INPUT;
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(59, 70, 85));
        s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, MUTED);
        s.visuals.widgets.hovered.fg_stroke.color = INK;
        s.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, TEAL);
        s.visuals.widgets.active.weak_bg_fill = SELECTED;
        s.visuals.widgets.active.fg_stroke.color = TEAL;
        s.visuals.widgets.open.weak_bg_fill = MENU;
        s.visuals.widgets.open.fg_stroke.color = INK;
        s.spacing.scroll.bar_width = 7.;
        s.spacing.scroll.floating_width = 3.;
        s.spacing.menu_margin = 6.into();
        s.spacing.interact_size.y = 25.;
        s.visuals.widgets.hovered.weak_bg_fill = SELECTED;
        s.visuals.selection.bg_fill = SELECTED;
        s.visuals.selection.stroke = Stroke::new(1.0_f32, TEAL);
        s.visuals.hyperlink_color = BLUE;
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.0));
    });

    let mut fonts = FontDefinitions::default();
    let semibold = FontFamily::Name("Semibold".into());
    fonts.families.insert(
        semibold.clone(),
        fonts.families[&FontFamily::Proportional].clone(),
    );
    #[cfg(windows)]
    if let Some(dir) = std::env::var_os("WINDIR") {
        let path = std::path::Path::new(&dir).join("Fonts");
        for (file, family) in [
            ("segoeui.ttf", FontFamily::Proportional),
            ("seguisb.ttf", semibold.clone()),
            ("consola.ttf", FontFamily::Monospace),
        ] {
            if let Ok(font) = std::fs::read(path.join(file)) {
                fonts
                    .font_data
                    .insert(file.into(), FontData::from_owned(font).into());
                fonts
                    .families
                    .get_mut(&family)
                    .unwrap()
                    .insert(0, file.into());
            }
        }
        if let Ok(font) = std::fs::read(path.join("seguisym.ttf")) {
            fonts
                .font_data
                .insert("Symbols".into(), FontData::from_owned(font).into());
            for family in fonts.families.values_mut() {
                family.push("Symbols".into());
            }
        }
    }
    ctx.set_fonts(fonts);
}

pub(crate) fn key_hint(ctx: &Context, modifiers: Modifiers, key: Key) -> String {
    ctx.format_shortcut(&KeyboardShortcut::new(modifiers, key))
}

/// A held key must not keep toggling a setting or popup. Match modifiers
/// exactly so AltGr combinations can still reach the editor.
pub(crate) fn toggle_shortcut(input: &mut InputState, modifiers: Modifiers, key: Key) -> bool {
    let mut toggle = false;
    input.events.retain(|event| {
        if let Event::Key {
            key: pressed,
            pressed: true,
            repeat,
            modifiers: actual,
            ..
        } = event
            && *pressed == key
            && actual.matches_exact(modifiers)
        {
            toggle |= !repeat;
            false
        } else {
            true
        }
    });
    toggle
}

/// The graph, diff and toolbar use custom painting as well as native egui
/// widgets. Apply the same palette to both, without touching image pixels,
/// hit rectangles or cached font meshes.
#[derive(Default)]
pub(crate) struct Accessibility {
    pub high_contrast: bool,
    keyboard: bool,
}

impl Plugin for Accessibility {
    fn debug_name(&self) -> &'static str {
        "LuXoGit accessibility"
    }

    fn on_begin_pass(&mut self, ctx: &Context) {
        ctx.input(|input| {
            for event in &input.events {
                match event {
                    Event::Key { pressed: true, .. } => self.keyboard = true,
                    Event::PointerButton { pressed: true, .. } => self.keyboard = false,
                    _ => {}
                }
            }
        });
    }

    fn on_end_pass(&mut self, ctx: &Context) {
        if !self.keyboard {
            return;
        }
        let Some(id) = ctx.memory(|m| m.focused()) else {
            return;
        };
        let Some(hit) = ctx.read_response(id) else {
            return;
        };
        let rect = hit.interact_rect.intersect(ctx.content_rect());
        if !hit.enabled() || rect.width() < 5. || rect.height() < 5. {
            return;
        }
        // Paint on the widget's own layer, so a popup always covers the
        // controls behind it. The dark edge also works on a filled CTA.
        let painter = ctx.layer_painter(hit.layer_id);
        let width = if self.high_contrast { 2. } else { 1.5 };
        painter.rect_stroke(rect, 3, (width + 1., Color32::BLACK), StrokeKind::Inside);
        painter.rect_stroke(rect, 3, (width, Color32::WHITE), StrokeKind::Inside);
    }

    fn output_hook(&mut self, output: &mut FullOutput) {
        if self.high_contrast {
            for clipped in &mut output.shapes {
                contrast_shape(&mut clipped.shape);
            }
        }
    }
}

fn contrast(color: Color32) -> Color32 {
    match color {
        CANVAS | INPUT | RAIL => Color32::BLACK,
        TOOLBAR | PANEL => Color32::from_rgb(8, 11, 16),
        MENU => Color32::from_rgb(15, 19, 26),
        SELECTED => Color32::from_rgb(23, 71, 107),
        TEXT | INK => Color32::WHITE,
        MUTED => Color32::from_rgb(222, 230, 242),
        TEAL => Color32::from_rgb(103, 255, 219),
        GREEN => Color32::from_rgb(122, 255, 177),
        BLUE => Color32::from_rgb(147, 214, 255),
        AMBER => Color32::from_rgb(255, 226, 117),
        CORAL => Color32::from_rgb(255, 178, 176),
        LINE => Color32::from_rgb(148, 166, 190),
        _ => color,
    }
}

fn contrast_shape(shape: &mut Shape) {
    match shape {
        Shape::Vec(group) => group.iter_mut().for_each(contrast_shape),
        Shape::Text(text) => {
            // Keep syntax highlighting in multi-color editors. A whole
            // line of text can be recolored without cloning the galley.
            if let [section] = text.galley.job.sections.as_slice() {
                let mut color = text.override_text_color.unwrap_or(section.format.color);
                if color == Color32::PLACEHOLDER {
                    color = text.fallback_color;
                }
                let adjusted = contrast(color);
                if adjusted != color {
                    text.override_text_color = Some(adjusted);
                }
            }
        }
        Shape::Rect(rect) if rect.brush.is_some() => {}
        Shape::Rect(rect) => {
            // LINE doubles as a dark hover fill. Only brighten its stroke.
            if rect.fill != LINE {
                rect.fill = contrast(rect.fill);
            }
            rect.stroke.color = contrast(rect.stroke.color);
        }
        Shape::Mesh(_) | Shape::Callback(_) => {}
        _ => epaint::shape_transform::adjust_colors(shape, |color| *color = contrast(*color)),
    }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Semibold".into()))
}

pub fn portrait(p: &Painter, center: Pos2, diameter: f32, author: &str) {
    // The sample project's portraits live in the prototype. Other authors
    // use a stable monogram without making requests to avatar services.
    let face = match author {
        "Maya Chen" => Some("lx-portrait-0"),
        "Leo Rossi" => Some("lx-portrait-1"),
        "Nia Brooks" => Some("lx-portrait-2"),
        "Sam Rivera" => Some("lx-portrait-3"),
        _ => None,
    };
    if let Some(name) = face {
        crate::icons::draw(p, name, center, diameter, Color32::WHITE);
        return;
    }
    let colors = [
        Color32::from_rgb(66, 79, 108),
        Color32::from_rgb(39, 92, 99),
        Color32::from_rgb(105, 74, 96),
        Color32::from_rgb(89, 80, 130),
    ];
    let index = author.bytes().fold(0u8, |n, c| n.wrapping_add(c));
    let initials: String = author
        .split_whitespace()
        .filter_map(|s| s.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    p.circle_filled(
        center,
        diameter * 0.5,
        colors[index as usize % colors.len()],
    );
    p.text(
        center,
        Align2::CENTER_CENTER,
        initials,
        bold(diameter * 0.49),
        INK,
    );
}

pub fn avatar(ui: &Ui, center: Pos2, diameter: f32, author: &str) {
    portrait(ui.painter(), center, diameter, author);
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
        Button::new(RichText::new(title).color(CANVAS).font(bold(14.)))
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
        Stroke::new(1.8_f32, TEAL),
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
