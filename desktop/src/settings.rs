use crate::{
    dates::{Dates, Mode, PRESETS, Pattern},
    profile::{self, Author, Column, Columns, Curve, Profile},
    session::Session,
    theme::*,
};
use chrono::{DateTime, FixedOffset, Local, Utc};
use eframe::egui::*;

#[derive(Default)]
pub struct Settings {
    #[cfg(any(test, feature = "g4"))]
    pub transient: bool,
    pub view: Profile,
    saved: Profile,
    columns: Option<ColumnEditor>,
    pattern: Option<PatternEditor>,
    curves: bool,
}

struct ColumnEditor {
    before: Columns,
    days: String,
}

struct PatternEditor {
    before: Dates,
    source: String,
    days: String,
    error: Option<String>,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Action {
    #[default]
    None,
    Apply,
    Cancel,
}

impl Settings {
    pub fn load() -> (Self, Option<String>) {
        let Some(path) = profile::path() else {
            return (
                Self::default(),
                Some("Couldn't locate your desktop profile.".into()),
            );
        };
        match Profile::load(&path) {
            Ok(view) => (
                Self {
                    saved: view.clone(),
                    view,
                    ..Self::default()
                },
                None,
            ),
            Err(error) => (
                Self::default(),
                Some(format!("Couldn't read graph settings. {error}")),
            ),
        }
    }

    pub fn editing(&self) -> bool {
        self.columns.is_some() || self.pattern.is_some() || self.curves
    }

    pub fn persist(&mut self, ctx: &Context) -> Option<String> {
        #[cfg(any(test, feature = "g4"))]
        if self.transient {
            return None;
        }
        if self.editing() || ctx.input(|i| i.pointer.any_down()) || self.saved == self.view {
            return None;
        }
        // Save once per completed edit, including direct header gestures.
        self.saved = self.view.clone();
        let path = profile::path()?;
        self.view
            .save(&path)
            .err()
            .map(|e| format!("Couldn't save graph settings. {e}"))
    }

    pub fn layout_menu(&mut self, ui: &mut Ui, session: &mut Session) {
        if crate::branches::quick::item(ui, "Layout", "Graph columns…", false).clicked() {
            self.open_columns();
            ui.close();
        }
        if crate::branches::quick::item(ui, "Branch", "Graph curves…", false)
            .on_hover_text(self.view.curve.title())
            .clicked()
        {
            self.curves = true;
            ui.close();
        }
        ui.separator();
        ui.label(
            RichText::new("Commit row height")
                .font(bold(12.))
                .color(MUTED),
        );
        ui.add(
            Slider::new(&mut self.view.row, 20.0..=56.0)
                .integer()
                .suffix(" px"),
        );
        ui.label(RichText::new("Lane spacing").font(bold(12.)).color(MUTED));
        ui.add(
            Slider::new(&mut self.view.lane, 14.0..=56.0)
                .integer()
                .suffix(" px"),
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding.x = 6.;
            if ui.button("Reset spacing").clicked() {
                self.view.row = 24.0;
                self.view.lane = 29.0;
            }
            if ui
                .button("Reset pane sizes")
                .on_hover_text("Restore default pane sizes for this repository")
                .clicked()
            {
                session.workspace.prefs.reset_sizes();
                session.changes.reset_sizes();
                ui.close();
            }
        });
    }

    pub fn open_columns(&mut self) {
        self.columns = Some(ColumnEditor {
            before: self.view.columns.clone(),
            days: self.view.columns.dates.days.to_string(),
        });
    }

    fn start_pattern(&mut self, hybrid: bool) {
        let dates = &mut self.view.columns.dates;
        self.pattern = Some(PatternEditor {
            before: dates.clone(),
            source: dates.pattern.source.clone(),
            days: dates.days.to_string(),
            error: None,
        });
        dates.mode = if hybrid { Mode::Hybrid } else { Mode::Calendar };
    }

    pub fn date_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(182.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new("Date format").color(MUTED));
        let current = self.view.columns.dates.mode;
        for mode in [Mode::Relative, Mode::Calendar, Mode::Hybrid] {
            let title = if mode == Mode::Hybrid {
                format!("Hybrid · {} days…", self.view.columns.dates.days)
            } else {
                mode.title().to_string()
            };
            if ui.selectable_label(current == mode, title).clicked() {
                if mode == Mode::Hybrid {
                    self.start_pattern(true);
                } else {
                    self.view.columns.dates.mode = mode;
                }
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Customize…").clicked() {
            self.start_pattern(current == Mode::Hybrid);
            ui.close();
        }
    }

    fn finish_pattern(&mut self, action: Action) {
        if action == Action::None {
            return;
        }
        let editor = self.pattern.take().unwrap();
        if action == Action::Cancel {
            self.view.columns.dates = editor.before;
        } else if let Some(panel) = &mut self.columns {
            panel.days = self.view.columns.dates.days.to_string();
        }
    }

    fn finish_columns(&mut self, action: Action) {
        if action == Action::None {
            return;
        }
        let editor = self.columns.take().unwrap();
        if action == Action::Cancel {
            self.view.columns = editor.before;
        }
    }

    pub fn dialogs(&mut self, ctx: &Context, session: &Session) {
        let sample = session
            .entries
            .get(session.selected.unwrap_or_else(|| session.top_commit()))
            .and_then(|e| e.timestamp.as_ref());
        if let Some(editor) = &mut self.pattern {
            let result = dialog(ctx, "pattern", Align2::LEFT_BOTTOM, |ui| {
                editor.show(ui, &mut self.view.columns.dates, sample)
            });
            self.finish_pattern(result);
        } else if let Some(editor) = &mut self.columns {
            let mut pattern = false;
            let result = dialog(ctx, "columns", Align2::RIGHT_BOTTOM, |ui| {
                editor.show(ui, &mut self.view.columns, sample, &mut pattern)
            });
            if pattern && result == Action::None {
                self.start_pattern(self.view.columns.dates.mode == Mode::Hybrid);
            }
            self.finish_columns(result);
        } else if self.curves {
            let result = dialog(ctx, "curves", Align2::RIGHT_BOTTOM, |ui| {
                ui.label(RichText::new("Graph curves").font(bold(18.)).color(INK));
                let curve = &mut self.view.curve;
                if ui.input(|i| {
                    [
                        Key::ArrowUp,
                        Key::ArrowDown,
                        Key::ArrowLeft,
                        Key::ArrowRight,
                    ]
                    .iter()
                    .any(|key| i.key_pressed(*key))
                }) {
                    *curve = if *curve == Curve::Rounded {
                        Curve::Bezier
                    } else {
                        Curve::Rounded
                    };
                }
                for style in [Curve::Rounded, Curve::Bezier] {
                    let response = ui.add_sized(
                        vec2(300.0, 40.0),
                        Button::selectable(*curve == style, style.title()),
                    );
                    let p = ui.painter();
                    let from = response.rect.left_center() + vec2(12.0, -13.0);
                    p.add(crate::lanes::bend(
                        style,
                        from,
                        from + vec2(28.0, 26.0),
                        28.0,
                        BLUE,
                        false,
                    ));
                    if response.clicked() {
                        *curve = style;
                        return Action::Apply;
                    }
                }
                ui.colored_label(MUTED, "Arrow keys preview · Enter saves · Esc cancels");
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    Action::Apply
                } else {
                    Action::None
                }
            });
            if result == Action::Cancel {
                self.view.curve = self.saved.curve;
            }
            self.curves = result == Action::None;
        }
    }
}

fn dialog(ctx: &Context, id: &str, align: Align2, show: impl FnOnce(&mut Ui) -> Action) -> Action {
    let key = Id::new(("graph_settings", id));
    let offset = vec2(
        if align == Align2::RIGHT_BOTTOM {
            -16.0
        } else {
            16.0
        },
        -42.0,
    );
    let height = ctx.content_rect().height() - 88.0;
    let response = Modal::new(key)
        .area(
            Modal::default_area(key)
                .default_size(vec2(424.0, height))
                .anchor(align, offset),
        )
        .frame(
            crate::branches::visuals::menu_frame()
                .inner_margin(16)
                .fill(TOOLBAR),
        )
        .backdrop_color(Color32::from_black_alpha(20))
        .show(ctx, |ui| {
            ui.set_width(if id == "curves" { 310.0 } else { 390.0 });
            ui.set_max_height(height);
            show(ui)
        });
    if response.should_close() {
        Action::Cancel
    } else {
        response.inner
    }
}

// Keep Apply and Cancel in reach even with Format help open on a short screen.
fn scroll_content<T>(ui: &mut Ui, show: impl FnOnce(&mut Ui) -> T) -> T {
    ScrollArea::vertical()
        .max_height(ui.available_height() - 48.0)
        .auto_shrink([false, true])
        .show(ui, show)
        .inner
}

fn footer(ui: &mut Ui, valid: bool, reset: Option<&mut bool>) -> Action {
    ui.separator();
    let mut action = Action::None;
    ui.horizontal(|ui| {
        if let Some(reset) = reset {
            *reset = ui.button("Reset columns").clicked();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled_ui(valid, |ui| primary(ui, "Apply"))
                .inner
                .clicked()
            {
                action = Action::Apply;
            }
            if ui.button("Cancel").clicked() {
                action = Action::Cancel;
            }
        });
    });
    action
}

fn valid_days(text: &str) -> Option<u32> {
    text.parse()
        .ok()
        .filter(|n| *n > 0 && text.bytes().all(|b| b.is_ascii_digit()))
}

fn days_input(ui: &mut Ui, days: &mut String) -> bool {
    ui.horizontal(|ui| {
        ui.label("Relative for");
        let response = ui.add(TextEdit::singleline(days).desired_width(68.0));
        ui.label(if days == "1" { "day" } else { "days" });
        response.changed()
    })
    .inner
}

const DAYS_ERROR: &str = "Enter a positive whole number of days.";

impl ColumnEditor {
    fn show(
        &mut self,
        ui: &mut Ui,
        cols: &mut Columns,
        sample: Option<&DateTime<FixedOffset>>,
        pattern: &mut bool,
    ) -> Action {
        let valid = scroll_content(ui, |ui| self.content(ui, cols, sample, pattern));
        let mut reset = false;
        let action = footer(ui, valid, Some(&mut reset));
        if reset {
            *cols = Columns::default();
            self.days = cols.dates.days.to_string();
        }
        action
    }

    fn content(
        &mut self,
        ui: &mut Ui,
        cols: &mut Columns,
        sample: Option<&DateTime<FixedOffset>>,
        pattern: &mut bool,
    ) -> bool {
        ui.label(RichText::new("Graph columns").font(bold(18.)).color(INK));
        ui.colored_label(MUTED, "Graph stays on the left. Drag rows to reorder.");
        ui.separator();
        let mut movement = None;
        let count = cols.order.len();
        for (index, spec) in cols.order.iter_mut().enumerate() {
            let id = spec.id;
            let row = ui
                .push_id(id, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_width(ui.available_width());
                        let (rect, handle) =
                            ui.allocate_exact_size(vec2(18.0, 26.0), Sense::drag());
                        for x in [-2.5, 2.5] {
                            for y in [-5.0, 0.0, 5.0] {
                                ui.painter()
                                    .circle_filled(rect.center() + vec2(x, y), 1.25, MUTED);
                            }
                        }
                        handle
                            .on_hover_cursor(CursorIcon::Grab)
                            .dnd_set_drag_payload(id);
                        ui.allocate_ui(vec2(143.0, 26.0), |ui| {
                            ui.set_min_width(143.0);
                            ui.add_enabled(
                                id != Column::Subject,
                                Checkbox::new(&mut spec.visible, id.title()),
                            );
                        });
                        if ui
                            .add_enabled(index > 0, Button::new("↑"))
                            .on_hover_text("Move earlier")
                            .clicked()
                        {
                            movement = Some((index, index - 1));
                        }
                        if ui
                            .add_enabled(index + 1 < count, Button::new("↓"))
                            .on_hover_text("Move later")
                            .clicked()
                        {
                            movement = Some((index, index + 1));
                        }
                        if id == Column::Subject {
                            ui.colored_label(MUTED, "Fill");
                        } else if id == Column::Author && cols.author == Author::Avatar {
                            ui.colored_label(MUTED, "Avatar");
                        } else {
                            ui.add_enabled(
                                spec.visible,
                                DragValue::new(&mut spec.width)
                                    .speed(1.0)
                                    .range(id.limits())
                                    .suffix(" px"),
                            );
                        }
                    });
                })
                .response;
            if row.dnd_hover_payload::<Column>().is_some() {
                ui.painter()
                    .hline(row.rect.x_range(), row.rect.bottom(), (1.5, TEAL));
            }
            if let Some(source) = row.dnd_release_payload::<Column>() {
                movement = Some((cols.index(*source), index));
                break;
            }
        }
        if let Some((from, to)) = movement {
            cols.move_to(from, to);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.add_sized(vec2(90.0, 26.0), Label::new("Author").halign(Align::Min));
            ComboBox::from_id_salt("author_mode")
                .selected_text(author_title(cols.author))
                .show_ui(ui, |ui| {
                    for mode in [Author::Both, Author::Name, Author::Avatar] {
                        ui.selectable_value(&mut cols.author, mode, author_title(mode));
                    }
                });
        });
        let mut valid = true;
        let visible = cols.order[cols.index(Column::Date)].visible;
        ui.add_enabled_ui(visible, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized(
                    vec2(90.0, 26.0),
                    Label::new("Date format").halign(Align::Min),
                );
                ComboBox::from_id_salt("date_mode")
                    .selected_text(cols.dates.mode.title())
                    .show_ui(ui, |ui| {
                        for mode in [Mode::Relative, Mode::Calendar, Mode::Hybrid] {
                            ui.selectable_value(&mut cols.dates.mode, mode, mode.title());
                        }
                    });
                let can_edit = cols.dates.mode != Mode::Hybrid || valid_days(&self.days).is_some();
                *pattern = ui.add_enabled(can_edit, Button::new("Pattern…")).clicked();
            });
            if cols.dates.mode == Mode::Hybrid {
                days_input(ui, &mut self.days);
                if let Some(days) = valid_days(&self.days) {
                    cols.dates.days = days;
                } else if visible {
                    valid = false;
                    ui.colored_label(CORAL, DAYS_ERROR);
                }
            }
            let value = cols.dates.label(sample, Utc::now().timestamp());
            ui.colored_label(TEAL, format!("Preview   {value}"));
        });
        valid
    }
}

fn author_title(mode: Author) -> &'static str {
    match mode {
        Author::Both => "Avatar and name",
        Author::Name => "Name only",
        Author::Avatar => "Avatar only",
    }
}

impl PatternEditor {
    fn preview(&mut self, dates: &mut Dates) {
        let days = if dates.mode == Mode::Hybrid {
            valid_days(&self.days)
        } else {
            Some(dates.days)
        };
        let Some(days) = days else {
            self.error = Some(DAYS_ERROR.into());
            return;
        };
        match Pattern::parse(&self.source) {
            Ok(pattern) => {
                self.error = None;
                dates.pattern = pattern;
                dates.days = days;
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        dates: &mut Dates,
        sample: Option<&DateTime<FixedOffset>>,
    ) -> Action {
        scroll_content(ui, |ui| self.content(ui, dates, sample));
        footer(ui, self.error.is_none(), None)
    }

    fn content(&mut self, ui: &mut Ui, dates: &mut Dates, sample: Option<&DateTime<FixedOffset>>) {
        let hybrid = dates.mode == Mode::Hybrid;
        ui.heading(if hybrid {
            "Hybrid dates"
        } else {
            "Custom date and time"
        });
        let mut changed = false;
        if hybrid {
            changed |= days_input(ui, &mut self.days);
        }
        ui.label(if hybrid { "Then use" } else { "Pattern" });
        let response = ui.add(
            TextEdit::singleline(&mut self.source)
                .desired_width(f32::INFINITY)
                .font(TextStyle::Monospace),
        );
        changed |= response.changed();
        ui.menu_button("Presets", |ui| {
            for preset in PRESETS {
                if ui.button(RichText::new(preset).monospace()).clicked() {
                    self.source = preset.into();
                    changed = true;
                    ui.close();
                }
            }
        });
        if changed {
            self.preview(dates);
        }
        if let Some(error) = &self.error {
            ui.colored_label(CORAL, error);
            if error != DAYS_ERROR {
                ui.painter().rect_stroke(
                    response.rect.expand(2.0),
                    3,
                    (1.0, CORAL),
                    StrokeKind::Outside,
                );
            }
        }
        let example = sample
            .map(|date| {
                dates
                    .pattern
                    .render(&date.with_timezone(&Local).fixed_offset())
            })
            .unwrap_or_else(|| "Unknown".into());
        ui.colored_label(TEAL, format!("Preview   {example}"));
        ui.collapsing("Format help", |ui| {
            for line in [
                "d dd ddd dddd    Day or weekday",
                "M MM MMM MMMM    Month",
                "yy yyyy          Year",
                "H HH / h hh      24 or 12 hours",
                "m mm / s ss      Minutes or seconds",
                "a A / Z          am, AM or UTC offset",
            ] { ui.monospace(line); }
            ui.label("Use m or mm for minutes after hours or before seconds. Elsewhere they mean month. Quote words with ' and use '' for an apostrophe.");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_edits_keep_the_last_valid_preview_and_cancel_restores_the_original() {
        let mut settings = Settings::default();
        settings.view.columns.dates.mode = Mode::Relative;
        let original = settings.view.clone();
        settings.start_pattern(true);
        let editor = settings.pattern.as_mut().unwrap();
        let dates = &mut settings.view.columns.dates;
        editor.source = PRESETS[2].into();
        editor.days = "3".into();
        editor.preview(dates);
        assert!(editor.error.is_none());
        assert_eq!(dates.mode, Mode::Hybrid);
        assert_eq!(dates.days, 3);
        assert_eq!(dates.pattern.source, PRESETS[2]);
        let valid = dates.clone();
        editor.source = PRESETS[3].into();
        for invalid in ["", "-1", "0", "1.5", "4294967296"] {
            editor.days = invalid.into();
            editor.preview(dates);
            assert!(editor.error.is_some());
            assert_eq!(*dates, valid);
        }
        editor.days = "1".into();
        for invalid in ["", "zz", "HH '"] {
            editor.source = invalid.into();
            editor.preview(dates);
            assert!(editor.error.is_some());
            assert_eq!(*dates, valid);
        }
        settings.finish_pattern(Action::Cancel);
        assert_eq!(settings.view, original);
        assert!(!settings.editing());
    }

    #[test]
    fn applied_pattern_is_still_a_draft_until_columns_are_applied() {
        for action in [Action::Cancel, Action::Apply] {
            let mut settings = Settings::default();
            settings.view.columns.dates.mode = Mode::Relative;
            settings.view.curve = Curve::Bezier;
            settings.view.row = 32.0;
            let original = settings.view.clone();
            settings.open_columns();
            settings.view.columns.move_to(1, 0);
            settings.start_pattern(false);
            let editor = settings.pattern.as_mut().unwrap();
            editor.source = PRESETS[1].into();
            editor.preview(&mut settings.view.columns.dates);
            settings.finish_pattern(Action::Apply);
            assert!(settings.editing());
            let preview = settings.view.clone();
            assert_eq!(preview.columns.dates.mode, Mode::Calendar);
            assert_eq!(preview.columns.dates.pattern.source, PRESETS[1]);
            assert_eq!(preview.columns.order[0].id, Column::Author);
            settings.finish_columns(action);
            assert!(!settings.editing());
            assert_eq!(
                settings.view,
                if action == Action::Apply {
                    preview
                } else {
                    original
                }
            );
        }
    }
}
