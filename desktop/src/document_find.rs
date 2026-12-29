//! Search the rows actually rendered by the current comparison. Locations
//! use character offsets, so they also work with egui and wrapped patches.
use crate::{Session, theme::*, workspace::pane};
use eframe::egui::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Hit {
    pub row: usize,
    pub start: usize,
    end: usize,
}

#[derive(Default)]
pub(crate) struct Find {
    open: bool,
    query: String,
    source: Option<Id>,
    hits: Vec<Hit>,
    current: usize,
    reveal: bool,
    focus: bool,
    previous: Option<Id>,
    field: Option<Id>,
    last_text_frame: Option<u64>,
}

impl Session {
    pub(crate) fn document_shortcuts(&mut self, ctx: &Context) {
        if self.find.busy() || self.changes.editor.is_some() || self.changes.reviewing_draft() {
            return;
        }
        if let Some(review) = &mut self.branches.review {
            review.search_shortcuts(ctx);
        } else if self.changes.open {
            self.changes.search_shortcuts(ctx, self.viewer.is_some());
        } else if self.showing_details()
            && let Some(details) = &mut self.inspector
        {
            details.search_shortcuts(ctx, self.viewer.is_some());
        }
    }

    pub(crate) fn document_search(&mut self) -> Option<&mut Find> {
        if self.changes.open {
            Some(self.changes.search())
        } else {
            self.inspector.as_mut().map(|inspector| inspector.search())
        }
    }
}

impl Find {
    /// Record that the surface is visible and return whether to draw its bar.
    pub fn visible(&mut self, ctx: &Context) -> bool {
        self.last_text_frame = Some(ctx.cumulative_frame_nr());
        self.open
    }

    pub fn invalidate(&mut self) {
        self.source = None;
        self.hits.clear();
    }

    fn close(&mut self, ctx: &Context) {
        self.open = false;
        self.invalidate();
        if let Some(id) = self.previous.take() {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        ctx.request_repaint();
    }

    pub fn shortcuts(&mut self, ctx: &Context, active: bool) {
        // A selected path can outlive its patch (filters, diagrams, images).
        // Shortcuts run before painting, so only the last displayed text may
        // claim them. Keep the query across asynchronous comparison loads.
        if self
            .last_text_frame
            .is_none_or(|frame| ctx.cumulative_frame_nr().saturating_sub(frame) > 1)
        {
            return;
        }
        let focus = ctx.memory(|m| m.focused());
        let in_field = self.field.is_some() && self.field == focus;
        if self.open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.close(ctx);
        } else if (active || in_field)
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F))
        {
            if !self.open {
                self.previous = focus;
            }
            self.open = true;
            self.focus = true;
        } else if self.open && in_field {
            if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter)) {
                self.step(true);
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                self.step(false);
            }
        }
    }

    fn step(&mut self, backwards: bool) {
        let len = self.hits.len();
        if len != 0 {
            self.current = (self.current + if backwards { len - 1 } else { 1 }) % len;
            self.reveal = true;
        }
    }

    fn scan<'a>(&mut self, lines: impl Iterator<Item = &'a str>) {
        self.hits.clear();
        self.current = 0;
        self.reveal = true;
        if self.query.is_empty() {
            return;
        }
        let length = self.query.chars().count();
        for (row, line) in lines.enumerate() {
            let (mut byte, mut column) = (0, 0);
            for (offset, _) in line.match_indices(&self.query) {
                let start = column + line[byte..offset].chars().count();
                let end = start + length;
                self.hits.push(Hit { row, start, end });
                byte = offset + self.query.len();
                column = end;
            }
        }
    }

    /// Return a scroll request only when the query, source or active hit changes.
    pub fn bar<'a>(
        &mut self,
        ui: &mut Ui,
        key: Id,
        label: &str,
        lines: impl Iterator<Item = &'a str>,
    ) -> Option<Hit> {
        if !self.visible(ui.ctx()) {
            return None;
        }
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::hover());
        ui.painter().rect_filled(bar, 0, TOOLBAR);
        let mut row = pane(ui, bar.shrink2(vec2(5., 0.)), "find bar");
        let field = *self
            .field
            .get_or_insert_with(|| row.id().with(("search", key)));
        row.spacing_mut().item_spacing.x = 4.;
        row.spacing_mut().button_padding = vec2(5., 4.);
        row.horizontal_centered(|ui| {
            let wide = bar.width() > 425.;
            if wide {
                ui.label(RichText::new(label).color(MUTED).size(12.));
            }
            let width = (ui.available_width() - if wide { 228. } else { 159. }).max(48.);
            let response = ui.add(
                TextEdit::singleline(&mut self.query)
                    .id(field)
                    .desired_width(width)
                    .hint_text(label),
            );
            if std::mem::take(&mut self.focus) {
                response.request_focus();
                let mut state = TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
                state.cursor.set_char_range(Some(text::CCursorRange::two(
                    text::CCursor::new(0),
                    text::CCursor::new(self.query.chars().count()),
                )));
                state.store(ui.ctx(), field);
            }
            if response.changed() || self.source != Some(key) {
                self.scan(lines);
                self.source = Some(key);
            }
            let count = if self.query.is_empty() {
                String::new()
            } else if self.hits.is_empty() {
                "No results".into()
            } else {
                format!("{} / {}", self.current + 1, self.hits.len())
            };
            ui.add_sized(
                vec2(if wide { 90. } else { 71. }, 22.),
                Label::new(RichText::new(&count).size(12.)).truncate(),
            )
            .on_hover_text(count);
            for (backwards, name, compact, hint) in [
                (true, "Previous", "↑", "Previous match · Shift+Enter"),
                (false, "Next", "↓", "Next match · Enter"),
            ] {
                if ui
                    .add_enabled(
                        !self.hits.is_empty(),
                        Button::new(if wide { name } else { compact }),
                    )
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.step(backwards);
                    response.request_focus();
                }
            }
            if ui.button("×").on_hover_text("Close search · Esc").clicked() {
                self.close(ui.ctx());
            }
        });
        if std::mem::take(&mut self.reveal) {
            self.hits.get(self.current).copied()
        } else {
            None
        }
    }

    pub fn paint(&self, p: &Painter, row: usize, offset: usize, pos: Pos2, galley: &Galley) {
        if self.hits.is_empty() {
            return;
        }
        let clip = p.clip_rect();
        // A whole-file galley can contain hundreds of thousands of matches.
        // Only visit hits on visible rows and inside the horizontal viewport.
        let mut base = offset;
        for line in &galley.rows {
            let bounds = line.rect().translate(pos.to_vec2());
            if bounds.top() > clip.bottom() {
                break;
            }
            if bounds.intersects(clip) {
                let column = |x| line.glyphs.partition_point(|g| bounds.left() + g.pos.x < x);
                let first = base + column(clip.left()).saturating_sub(1);
                let last = base + column(clip.right());
                let start = self
                    .hits
                    .partition_point(|h| (h.row, h.end) <= (row, first));
                for (i, h) in self.hits.iter().enumerate().skip(start) {
                    if h.row != row || h.start >= last {
                        break;
                    }
                    let x = |n: usize| bounds.left() + line.x_offset(n.saturating_sub(base));
                    let rect = Rect::from_x_y_ranges(x(h.start)..=x(h.end), bounds.y_range());
                    let active = i == self.current;
                    p.rect_filled(
                        rect,
                        1,
                        Color32::from_rgba_unmultiplied(
                            255,
                            185,
                            55,
                            if active { 115 } else { 56 },
                        ),
                    );
                    if active {
                        p.rect_stroke(rect, 1, (1., AMBER), StrokeKind::Inside);
                    }
                }
            }
            base += line.char_count_including_newline();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_hits_paint_only_the_visible_rows_and_mark_the_current_match() {
        let ctx = Context::default();
        crate::theme::setup(&ctx);
        let mut find = Find {
            query: "é".into(),
            ..Default::default()
        };
        let value = "é offscreen\n雪é é";
        find.scan(std::iter::once(value));
        assert_eq!(find.hits.len(), 3);
        find.step(false);
        assert_eq!(find.hits[1].start, "é offscreen\n雪".chars().count());
        let out = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let galley =
                    ui.painter()
                        .layout_no_wrap(value.into(), FontId::monospace(14.), TEXT);
                let clip = galley.rows[1].rect().shrink(0.5);
                find.paint(
                    &ui.painter().with_clip_rect(clip),
                    0,
                    0,
                    Pos2::ZERO,
                    &galley,
                );
            });
        });
        let count = |alpha| {
            out.shapes.iter().filter(|item| matches!(&item.shape, Shape::Rect(r) if r.fill == Color32::from_rgba_unmultiplied(255,185,55,alpha))).count()
        };
        assert_eq!(count(115), 1);
        assert_eq!(count(56), 1);
    }
}
