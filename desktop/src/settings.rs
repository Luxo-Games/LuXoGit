use crate::{
    accounts::sheet,
    dates::{Dates, Mode, PRESETS, Pattern},
    profile::{self, Author, Column, Columns, Curve, Profile},
    session::Session,
    theme::*,
};
mod accessibility;
mod layout;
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
    layout: Option<layout::Preview>,
    accessibility: Option<(u16, bool)>,
    zoom_notice: Option<f64>,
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
        self.columns.is_some()
            || self.pattern.is_some()
            || self.layout.is_some()
            || self.accessibility.is_some()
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
        let path = profile::path()?;
        match self.view.save(&path) {
            Ok(()) => {
                self.saved = self.view.clone();
                None
            }
            Err(e) => Some(format!("Couldn't save graph settings. {e}")),
        }
    }

    pub fn flush_for_restart(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        // Never overwrite another instance's account or workspace changes.
        if Profile::load(path)? != self.saved {
            return Err(std::io::Error::other(
                "Settings changed on disk. Reopen LuXoGit before updating.",
            ));
        }
        if self.saved != self.view {
            self.view.save(path)?;
            self.saved = self.view.clone();
        }
        Ok(())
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
        if self.accessibility.is_some() {
            self.accessibility_dialog(ctx);
            return;
        }
        let sample = session
            .entries
            .get(session.selected.unwrap_or_else(|| session.top_commit()))
            .and_then(|e| e.timestamp.as_ref());
        if let Some(editor) = &mut self.pattern {
            let (title, subtitle) = if self.view.columns.dates.mode == Mode::Hybrid {
                (
                    "Hybrid dates",
                    "Show relative dates for recent commits, then a date and time.",
                )
            } else {
                (
                    "Custom date and time",
                    "Choose how commit dates appear in the graph.",
                )
            };
            let result = dialog(
                ctx,
                "pattern",
                Align2::LEFT_BOTTOM,
                "History",
                title,
                subtitle,
                |ui| editor.show(ui, &mut self.view.columns.dates, sample),
            );
            self.finish_pattern(result);
        } else if let Some(editor) = &mut self.columns {
            let mut pattern = false;
            let result = dialog(
                ctx,
                "columns",
                Align2::RIGHT_BOTTOM,
                "Layout",
                "Graph columns",
                "Drag rows or use the arrows. The graph stays on the left.",
                |ui| editor.show(ui, &mut self.view.columns, sample, &mut pattern),
            );
            if pattern && result == Action::None {
                self.start_pattern(self.view.columns.dates.mode == Mode::Hybrid);
            }
            self.finish_columns(result);
        }
    }
}

fn dialog(
    ctx: &Context,
    id: &str,
    align: Align2,
    icon: &str,
    title: &str,
    subtitle: &str,
    show: impl FnOnce(&mut Ui) -> Action,
) -> Action {
    let key = Id::new(("graph_settings", id));
    let offset = vec2(
        if align == Align2::RIGHT_BOTTOM {
            -16.0
        } else {
            16.0
        },
        -42.0,
    );
    // Keep the live graph visible beside the editor.
    let height = (ctx.content_rect().height() - 98.0).max(204.0);
    let width = (ctx.content_rect().width() - 84.0).clamp(310.0, 458.0);
    let response = sheet::modal(ctx, key)
        .area(
            Modal::default_area(key)
                .default_size(vec2(width + 40.0, height))
                .anchor(align, offset),
        )
        .backdrop_color(Color32::from_black_alpha(20))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.set_max_height(height);
            sheet::style(ui);
            let close = sheet::header(ui, icon, title, subtitle);
            ui.add_space(8.0);
            if close { Action::Cancel } else { show(ui) }
        });
    if response.should_close() {
        Action::Cancel
    } else {
        response.inner
    }
}

fn footer(ui: &mut Ui, valid: bool, reset: Option<&mut bool>) -> Action {
    match sheet::footer_with(ui, "Apply", valid, true, |ui| {
        if let Some(reset) = reset {
            *reset = ui
                .add(Button::new(RichText::new("Reset columns").color(MUTED)).frame(false))
                .clicked();
        }
    }) {
        sheet::Reply::Accept => Action::Apply,
        sheet::Reply::Cancel => Action::Cancel,
        sheet::Reply::Wait => Action::None,
    }
}

fn date_preview(ui: &mut Ui, value: &str) {
    sheet::panel(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            sheet::note(ui, "Preview");
            ui.label(RichText::new(value).font(bold(14.0)).color(TEAL));
        });
    });
}

fn valid_days(text: &str) -> Option<u32> {
    text.parse()
        .ok()
        .filter(|n| *n > 0 && text.bytes().all(|b| b.is_ascii_digit()))
}

fn days_input(ui: &mut Ui, days: &mut String) -> bool {
    ui.horizontal(|ui| {
        ui.label("Relative for");
        let response = ui.add(
            TextEdit::singleline(days)
                .desired_width(50.0)
                .margin(Margin::symmetric(8, 5)),
        );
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
        let valid = sheet::body(ui, "columns", |ui| self.content(ui, cols, sample, pattern));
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
        sheet::panel(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.spacing_mut().button_padding = vec2(9., 4.);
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
                                    ui.painter().circle_filled(
                                        rect.center() + vec2(x, y),
                                        1.25,
                                        MUTED,
                                    );
                                }
                            }
                            handle
                                .on_hover_cursor(CursorIcon::Grab)
                                .dnd_set_drag_payload(id);
                            let label_width = (ui.available_width() - 164.).max(95.);
                            ui.allocate_ui(vec2(label_width, 26.0), |ui| {
                                ui.set_min_width(label_width);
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
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
        });
        ui.add_space(4.0);
        sheet::heading(ui, "Author display");
        let authors = [Author::Both, Author::Name, Author::Avatar];
        let selected = authors.iter().position(|a| *a == cols.author).unwrap();
        if let Some(index) = sheet::sections(ui, selected, &authors.map(author_title)) {
            cols.author = authors[index];
        }
        let mut valid = true;
        let visible = cols.order[cols.index(Column::Date)].visible;
        ui.add_enabled_ui(visible, |ui| {
            sheet::pair(
                ui,
                185.,
                |ui| sheet::heading(ui, "Date format"),
                |ui| {
                    let can_edit =
                        cols.dates.mode != Mode::Hybrid || valid_days(&self.days).is_some();
                    *pattern = ui
                        .add_enabled_ui(can_edit, |ui| sheet::action(ui, "Pattern…"))
                        .inner
                        .clicked();
                },
            );
            let modes = [Mode::Relative, Mode::Calendar, Mode::Hybrid];
            let selected = modes.iter().position(|m| *m == cols.dates.mode).unwrap();
            if let Some(index) = sheet::sections(ui, selected, &modes.map(Mode::title)) {
                cols.dates.mode = modes[index];
            }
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
            date_preview(ui, &value);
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
        sheet::body(ui, "pattern", |ui| self.content(ui, dates, sample));
        footer(ui, self.error.is_none(), None)
    }

    fn content(&mut self, ui: &mut Ui, dates: &mut Dates, sample: Option<&DateTime<FixedOffset>>) {
        let hybrid = dates.mode == Mode::Hybrid;
        let mut changed = false;
        if hybrid {
            changed |= days_input(ui, &mut self.days);
        }
        sheet::pair(
            ui,
            250.,
            |ui| sheet::step_heading(ui, "Date pattern"),
            |ui| {
                ui.menu_button(RichText::new("Presets").color(TEAL), |ui| {
                    for preset in PRESETS {
                        if ui.button(RichText::new(preset).monospace()).clicked() {
                            self.source = preset.into();
                            changed = true;
                            ui.close();
                        }
                    }
                });
            },
        );
        let response = ui.add(
            TextEdit::singleline(&mut self.source)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 8))
                .font(TextStyle::Monospace),
        );
        changed |= response.changed();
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
        date_preview(ui, &example);
        ui.collapsing("Format help", |ui| {
            for (meaning, pattern) in [
                ("Day or weekday", "d dd ddd dddd"),
                ("Month", "M MM MMM MMMM"),
                ("Year", "yy yyyy"),
                ("24 or 12 hours", "H HH / h hh"),
                ("Minutes or seconds", "m mm / s ss"),
                ("AM, PM or UTC offset", "a A / Z"),
            ] {
                sheet::pair(ui, 290., |ui| {ui.label(meaning);}, |ui| {
                    ui.label(RichText::new(pattern).monospace().color(TEAL));
                });
            }
            ui.separator();
            sheet::note(ui, "Use m or mm for minutes after hours or before seconds. Elsewhere they mean month. Quote words with ' and use '' for an apostrophe.");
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
