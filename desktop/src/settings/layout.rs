//! A single preview spans popup frames. Persistent settings and unrelated
//! workspace edits only reach disk after the graph preview has ended.
use super::*;
use std::path::PathBuf;

pub(super) struct Preview {
    popup: Id,
    root: PathBuf,
    row: f32,
    lane: f32,
    curve: Curve,
    share_stash_lines: bool,
    row_text: String,
    lane_text: String,
    top: f32,
    visible_rows: f32,
    height: f32,
    anchor: f32,
    focus_curve: bool,
}

impl Preview {
    fn new(popup: Id, session: &Session, view: &Profile, height: f32) -> Self {
        let rows = session.graph_rows();
        let top = session.top;
        // Anchor by the selected node's center. With no visible selection,
        // preserve the first row's leading edge, including a partial row.
        let anchor = session
            .selected
            .map(|index| rows.visual(index) as f32 + 0.5)
            .filter(|center| (top..top + session.visible_rows).contains(center))
            .unwrap_or_else(|| top.floor());
        Self {
            popup,
            root: session.repo.root.clone(),
            row: view.row,
            lane: view.lane,
            curve: view.curve,
            share_stash_lines: view.share_stash_lines,
            row_text: view.row.to_string(),
            lane_text: view.lane.to_string(),
            top,
            visible_rows: session.visible_rows,
            height,
            anchor,
            focus_curve: true,
        }
    }

    fn reposition(&self, session: &mut Session, height: f32, pane: f32) {
        let offset = (self.anchor - self.top) * self.height;
        let count = session.graph_rows().visual(session.entries.len()) as f32;
        session.visible_rows = pane / height;
        session.top =
            (self.anchor - offset / height).clamp(0., (count - session.visible_rows).max(0.));
    }
}

impl Settings {
    pub fn row_height(&self, ui: &Ui) -> f32 {
        effective(ui, self.view.row)
    }

    pub fn layout_popup(&mut self, button: &Response, session: &mut Session) {
        let id = button.id.with(("layout", &session.repo.root));
        let width = (button.ctx.content_rect().width() - 34.).clamp(300., 400.);
        Popup::menu(button)
            .id(id)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(width + 28.)
            .frame(
                crate::branches::visuals::menu_frame()
                    .fill(TOOLBAR)
                    .corner_radius(9)
                    .inner_margin(14),
            )
            .show(|ui| {
                ui.set_width(width);
                let height = self.row_height(ui);
                let compact = ui.ctx().content_rect().height() < 560.;
                sheet::style(ui);
                ui.spacing_mut().item_spacing = vec2(6., if compact { 2. } else { 6. });
                ui.spacing_mut().interact_size.y = if compact { 22. } else { 26. };
                ui.spacing_mut().button_padding = vec2(7., 4.);
                ui.style_mut().visuals.slider_trailing_fill = true;
                let pane = session.visible_rows * height;
                let preview = self
                    .layout
                    .get_or_insert_with(|| Preview::new(id, session, &self.view, height));
                let mut columns = false;
                let mut accessibility = false;
                let mut save_curve = false;
                let mut valid = true;
                ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() - 166.).max(130.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (tile, _) =
                                ui.allocate_exact_size(Vec2::splat(30.), Sense::hover());
                            ui.painter().rect_filled(tile, 8, sheet::ACCENT_BG);
                            crate::icons::paint(ui, "Layout", tile.center(), 18., TEAL);
                            ui.label(RichText::new("Layout").font(bold(17.)).color(INK));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .button(RichText::new("Reset pane sizes").size(12.))
                                    .on_hover_text("Restore pane sizes for this repository")
                                    .clicked()
                                {
                                    session.workspace.prefs.reset_sizes();
                                    session.changes.reset_sizes();
                                    ui.close();
                                }
                                accessibility = ui
                                    .button(RichText::new("Accessibility…").size(12.).color(TEAL))
                                    .clicked();
                            });
                        });
                        sheet::panel(ui, |ui| crate::workspace::menu(ui, session));

                        heading(ui, "Lane spacing", |ui| {
                            if ui
                                .button(RichText::new("Default · 29 px").size(12.).color(TEAL))
                                .clicked()
                            {
                                self.view.lane = 29.;
                                preview.lane_text = "29".into();
                            }
                        });
                        valid &= pixels(ui, 14, &mut self.view.lane, &mut preview.lane_text);
                        heading(ui, "Graph curves", |ui| {
                            columns = ui
                                .button(RichText::new("Graph columns…").size(12.).color(TEAL))
                                .clicked();
                        });
                        let focus_curve =
                            !ui.is_sizing_pass() && std::mem::take(&mut preview.focus_curve);
                        save_curve = curves(ui, &mut self.view.curve, focus_curve);
                        sheet::toggle(ui, "Share stash lines by commit", &mut self.view.share_stash_lines)
                            .on_hover_text("Show one dotted line for stashes based on the same commit. Each stash keeps its own row.");
                        heading(ui, "Commit row height", |ui| {
                            let actual = effective(ui, self.view.row);
                            let full = full_rows(pane, actual);
                            let label = if actual > self.view.row {
                                format!("{full} rows · {actual} px effective")
                            } else {
                                format!("{full} full rows")
                            };
                            ui.label(RichText::new(label).size(12.).color(MUTED));
                        });
                        let heights = [20., 24., 32.];
                        let selected = heights
                            .iter()
                            .position(|&px| px == self.view.row)
                            .unwrap_or(heights.len());
                        if let Some(index) = sheet::sections_with_hints(
                            ui,
                            selected,
                            &["Dense", "Compact", "Comfortable"],
                            &["20 px", "24 px", "32 px"],
                        ) {
                            self.view.row = heights[index];
                            preview.row_text = self.view.row.to_string();
                        }
                        valid &= pixels(ui, 20, &mut self.view.row, &mut preview.row_text);
                    });
                let updated = effective(ui, self.view.row);
                if updated != height {
                    preview.reposition(session, updated, pane);
                    ui.ctx().request_repaint();
                }
                let direct =
                    save_curve && self.view.row == preview.row && self.view.lane == preview.lane
                    && self.view.share_stash_lines == preview.share_stash_lines;
                let action = footer(ui, valid, None);
                if valid && (direct || action == Action::Apply) {
                    self.layout = None;
                    ui.close();
                } else if columns || accessibility || action == Action::Cancel {
                    ui.close();
                    if accessibility {
                        self.accessibility = Some((self.view.zoom, self.view.high_contrast));
                    } else if columns {
                        self.open_columns();
                    }
                }
            });
    }

    /// Run after the toolbar, including on frames where the old tab vanished
    /// or another popup took over. This prevents a preview leaking to disk.
    pub fn finish_layout(&mut self, ctx: &Context, tabs: &mut [Session], active: usize) {
        let Some(preview) = &self.layout else { return };
        if Popup::is_id_open(ctx, preview.popup)
            && tabs
                .get(active)
                .is_some_and(|s| s.repo.root == preview.root)
        {
            return;
        }
        let preview = self.layout.take().unwrap();
        Popup::close_id(ctx, preview.popup);
        if self.view.row != preview.row
            && let Some(session) = tabs.iter_mut().find(|s| s.repo.root == preview.root)
        {
            session.top = preview.top;
            session.visible_rows = preview.visible_rows;
        }
        self.view.row = preview.row;
        self.view.lane = preview.lane;
        self.view.curve = preview.curve;
        self.view.share_stash_lines = preview.share_stash_lines;
        ctx.request_repaint();
    }
}

fn full_rows(height: f32, row: f32) -> usize {
    (height / row).floor() as usize
}

fn effective(ui: &Ui, requested: f32) -> f32 {
    requested
        .max(ui.text_style_height(&TextStyle::Body).ceil())
        .max(20.)
}

fn heading(ui: &mut Ui, label: &str, right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).font(bold(13.)).color(INK));
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
}

fn parse(text: &str, min: u8) -> Option<f32> {
    text.parse::<u8>()
        .ok()
        .filter(|n| (min..=56).contains(n) && text.bytes().all(|b| b.is_ascii_digit()))
        .map(f32::from)
}

fn pixels(ui: &mut Ui, min: u8, value: &mut f32, text: &mut String) -> bool {
    ui.horizontal(|ui| {
        ui.spacing_mut().slider_width = ui.available_width() - 87.;
        if ui
            .add(
                Slider::new(value, f32::from(min)..=56.)
                    .integer()
                    .show_value(false),
            )
            .changed()
        {
            *text = value.to_string();
        }
        let field = ui.add(
            TextEdit::singleline(text)
                .desired_width(40.)
                .font(FontId::monospace(13.))
                .horizontal_align(Align::Center),
        );
        if field.changed()
            && let Some(px) = parse(text, min)
        {
            *value = px;
        }
        ui.label(RichText::new("px").color(MUTED).size(12.));
    });
    let valid = parse(text, min).is_some();
    if !valid {
        ui.label(
            RichText::new(format!("Enter a whole number from {min} to 56."))
                .color(CORAL)
                .size(12.),
        );
    }
    valid
}

fn curves(ui: &mut Ui, curve: &mut Curve, initial_focus: bool) -> bool {
    let mut keep = false;
    ui.horizontal(|ui| {
        let w = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
        let mut focus = initial_focus;
        let buttons = [Curve::Rounded, Curve::Bezier].map(|style| {
            let (rect, hit) = ui.allocate_exact_size(vec2(w, 32.), Sense::click());
            hit.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::SelectableLabel,
                    ui.is_enabled(),
                    *curve == style,
                    style.title(),
                )
            });
            if hit.clicked() {
                *curve = style;
                keep = true;
            }
            (style, rect, hit)
        });
        if buttons.iter().any(|(_, _, hit)| hit.has_focus())
            && ui.input_mut(|input| {
                [
                    Key::ArrowUp,
                    Key::ArrowDown,
                    Key::ArrowLeft,
                    Key::ArrowRight,
                ]
                .iter()
                .any(|&key| input.consume_key(Modifiers::NONE, key))
            })
        {
            *curve = if *curve == Curve::Rounded {
                Curve::Bezier
            } else {
                Curve::Rounded
            };
            focus = true;
        }
        for (style, rect, hit) in buttons {
            let selected = style == *curve;
            if focus && selected {
                hit.request_focus();
            }
            if hit.has_focus() {
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        hit.id,
                        EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    )
                });
            }
            let p = ui.painter();
            let ink = if selected { TEAL } else { TEXT };
            p.rect_filled(
                rect,
                5,
                if selected {
                    sheet::ACCENT_BG
                } else if hit.hovered() {
                    LINE
                } else {
                    INPUT
                },
            );
            if hit.has_focus() {
                p.rect_stroke(rect, 5, (1., TEAL), StrokeKind::Inside);
            }
            let left = rect.left_center() + vec2(12., -7.);
            p.add(crate::lanes::bend(
                style,
                left,
                left + vec2(18., 14.),
                18.,
                ink,
                false,
            ));
            text(
                p,
                rect.left() + 39.,
                rect.center().y,
                rect.width() - 42.,
                style.title(),
                FontId::proportional(12.),
                ink,
            );
            hit.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Arrow keys preview · Enter keeps the style · Esc cancels");
        }
    });
    keep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_graph_rows_count_at_each_height() {
        let heights = [20., 24., 32., 27.];
        assert_eq!(heights.map(|h| full_rows(576., h)), [28, 24, 18, 21]);
        assert_eq!(heights.map(|h| full_rows(288., h)), [14, 12, 9, 10]);
        for invalid in ["", "+24", "19", "57", "23.5", " 32"] {
            assert_eq!(parse(invalid, 20), None);
        }
        assert_eq!(parse("14", 14), Some(14.));
        assert_eq!(parse("56", 14), Some(56.));
    }

    #[test]
    fn larger_graph_text_raises_the_effective_height_without_changing_the_preference() {
        let ctx = Context::default();
        let mut settings = Settings::default();
        settings.view.row = 20.;
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.style_mut()
                    .text_styles
                    .insert(TextStyle::Body, FontId::proportional(27.));
                assert!(settings.row_height(ui) > 20.);
                assert!(settings.row_height(ui) >= ui.text_style_height(&TextStyle::Body));
            });
        });
        assert_eq!(settings.view.row, 20.);
    }
}
