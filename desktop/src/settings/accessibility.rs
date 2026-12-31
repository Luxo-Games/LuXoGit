//! Scale the whole interface so graph geometry, hit rectangles, command
//! labels and editor gutters always use the same coordinate system.
use super::*;

const STEPS: [u16; 8] = [80, 90, 100, 110, 125, 150, 175, 200];

fn zoom_for_window(requested: u16, native: Vec2) -> u16 {
    // Match the native minimum window. Account for rounding at fractional
    // display scales, and never replace the user's preferred percentage.
    let fit = (native.x / 760.).min(native.y / 480.);
    let ceiling = ((fit * 100. + 0.01).floor() as u16).clamp(100, 200);
    requested.clamp(80, ceiling)
}

fn applied(ctx: &Context, requested: u16) -> u16 {
    zoom_for_window(requested, ctx.content_rect().size() * ctx.zoom_factor())
}

impl Settings {
    pub fn apply_accessibility(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let mut notify = false;
        ctx.input_mut(|input| {
            let cmd = Modifiers::COMMAND;
            let zoom = &mut self.view.zoom;
            if input.modifiers.alt {
                return;
            }
            if input.consume_key(cmd, Key::Num0) {
                *zoom = 100;
                notify = true;
            } else if input.consume_key(cmd, Key::Plus) || input.consume_key(cmd, Key::Equals) {
                *zoom = STEPS.into_iter().find(|&n| n > *zoom).unwrap_or(200);
                notify = true;
            } else if input.consume_key(cmd, Key::Minus) {
                *zoom = STEPS.into_iter().rev().find(|&n| n < *zoom).unwrap_or(80);
                notify = true;
            }
            if toggle_shortcut(input, cmd | Modifiers::SHIFT, Key::H) {
                self.view.high_contrast = !self.view.high_contrast;
                notify = true;
            }
        });
        let effective = applied(ctx, self.view.zoom);
        if !ctx.input(|input| input.pointer.any_down()) {
            ctx.set_zoom_factor(f32::from(effective) / 100.);
        }
        ctx.with_plugin(|access: &mut Accessibility| {
            access.high_contrast = self.view.high_contrast;
        });
        if notify && self.accessibility.is_none() {
            self.zoom_notice = Some(now + 2.);
        }
        if let Some(until) = self.zoom_notice {
            if until <= now {
                self.zoom_notice = None;
                return;
            }
            let contrast = if self.view.high_contrast {
                "High contrast on"
            } else {
                "High contrast off"
            };
            let label = if effective != self.view.zoom {
                format!(
                    "{contrast}   ·   {effective}% zoom   ·   Enlarge window for {}%",
                    self.view.zoom
                )
            } else {
                format!("{contrast}   ·   {effective}% zoom")
            };
            let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("zoom feedback")));
            let galley = p.layout_no_wrap(label, bold(13.), INK);
            let area = Rect::from_center_size(
                ctx.content_rect().center_bottom() - vec2(0., 34.),
                galley.size() + vec2(24., 16.),
            );
            p.rect(area, 6, MENU, (1., MUTED), StrokeKind::Inside);
            p.galley(area.min + vec2(12., 8.), galley, INK);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
        }
    }

    pub(super) fn accessibility_dialog(&mut self, ctx: &Context) {
        let Some((zoom, contrast)) = self.accessibility else {
            return;
        };
        let result = dialog(
            ctx,
            "accessibility",
            Align2::RIGHT_BOTTOM,
            "Tools",
            "Accessibility",
            "Display preferences apply to all repositories.",
            |ui| {
                sheet::body(ui, "display", |ui| {
                    sheet::panel(ui, |ui| {
                        sheet::toggle(ui, "High contrast", &mut self.view.high_contrast);
                        let shortcut = key_hint(ctx, Modifiers::COMMAND | Modifiers::SHIFT, Key::H);
                        sheet::shortcut(ui, &shortcut, "Switch contrast at any time.");
                    });
                    ui.add_space(5.);
                    sheet::step_heading(ui, "Interface zoom");
                    let levels = [100, 125, 150, 200];
                    let selected = levels
                        .iter()
                        .position(|&n| n == self.view.zoom)
                        .unwrap_or(levels.len());
                    if let Some(index) =
                        sheet::sections(ui, selected, &["100%", "125%", "150%", "200%"])
                    {
                        self.view.zoom = levels[index];
                    }
                    ui.spacing_mut().slider_width = (ui.available_width() - 70.).max(60.);
                    ui.style_mut().visuals.slider_trailing_fill = true;
                    ui.add(Slider::new(&mut self.view.zoom, 80..=200).suffix("%"));
                    let limit = applied(ctx, self.view.zoom);
                    if limit < self.view.zoom {
                        ui.colored_label(
                            AMBER,
                            format!(
                                "Using {limit}% to fit this window. Enlarge it to use {}%.",
                                self.view.zoom
                            ),
                        );
                    }
                    let zoom_key = |key| key_hint(ctx, Modifiers::COMMAND, key);
                    sheet::note(
                        ui,
                        &format!(
                            "{} or {} adjusts zoom. {} restores 100%.",
                            zoom_key(Key::Plus),
                            zoom_key(Key::Minus),
                            zoom_key(Key::Num0),
                        ),
                    );
                });
                footer(ui, true, None)
            },
        );
        if result == Action::Cancel {
            self.view.zoom = zoom;
            self.view.high_contrast = contrast;
        }
        if result != Action::None {
            self.accessibility = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_preserves_the_minimum_working_area_and_restores_the_preference() {
        assert_eq!(zoom_for_window(150, vec2(760., 480.)), 100);
        assert_eq!(zoom_for_window(150, vec2(950., 650.)), 125);
        assert_eq!(zoom_for_window(150, vec2(1440., 690.)), 143);
        assert_eq!(zoom_for_window(150, vec2(1440., 960.)), 150);
        assert_eq!(zoom_for_window(90, vec2(760., 480.)), 90);
    }
}
