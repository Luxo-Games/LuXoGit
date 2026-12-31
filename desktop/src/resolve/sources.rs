//! Both inputs share a vertical scroll position and a single row layout.
//! The taller wrapped line sets each pair's height. Gaps never acquire a number.
use super::{
    bars::{CURRENT, INCOMING},
    *,
};
use crate::workspace::pane;

const FILL: [Color32; 2] = [Color32::from_rgb(32, 54, 46), Color32::from_rgb(29, 48, 67)];
const ON: [Color32; 2] = [Color32::from_rgb(38, 68, 56), Color32::from_rgb(36, 60, 82)];
const EXTRA: [Color32; 2] = [
    Color32::from_rgb(44, 86, 68),
    Color32::from_rgb(37, 78, 112),
];
const ACCENT: [Color32; 2] = [CURRENT, INCOMING];
const HUNK_HEIGHT: f32 = 28.;
const PADDING: f32 = 8.;

enum Pick {
    Line(usize),
    Hunk { block: usize, side: usize },
}

#[derive(Default)]
pub(super) struct Sources {
    width: f32,
    scale: f32,
    result_line: Option<usize>,
    rows: Vec<Row>,
    height: f32,
    reveal: Option<usize>,
    started: bool,
    pub(super) block: usize,
    sides: Vec<Option<usize>>,
}

struct Row {
    y: f32,
    height: f32,
    changed: bool,
    header: Option<usize>,
    cells: [Option<Cell>; 2],
}

struct Cell {
    id: usize,
    number: usize,
    text: Arc<Galley>,
}

fn difference(value: &str, peer: &str) -> Range<usize> {
    let prefix = value
        .chars()
        .zip(peer.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let suffix = value[prefix..]
        .chars()
        .rev()
        .zip(peer[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    prefix..value.len() - suffix
}

fn code(width: f32) -> (FontId, f32, f32) {
    let (size, step, gutter) = if width < 476. {
        (11., 20., 23.)
    } else if width < 640. {
        (12., 23., 45.)
    } else if width < 797. {
        (12., 23., 52.)
    } else if width < 984. {
        (13., 23., 65.)
    } else {
        (14., 24., 65.)
    };
    (FontId::monospace(size), step, gutter)
}

pub(super) fn wanted_height(comparison: &Comparison, width: f32) -> f32 {
    let (_, step, _) = code(width);
    let rows = comparison.rows.len().clamp(6, 12);
    let headers = comparison.blocks.partition_point(|hunk| hunk.row < rows);
    rows as f32 * step + headers as f32 * HUNK_HEIGHT + 2. * PADDING
}

// egui's fixed line_height leaves extra leading below the baseline.
// Center each native row in its slot, retaining glyph and cursor metrics.
fn layout_code(ui: &Ui, job: text::LayoutJob, step: f32) -> Arc<Galley> {
    let mut galley = ui.painter().layout_job(job);
    let g = Arc::make_mut(&mut galley);
    for (i, row) in g.rows.iter_mut().enumerate() {
        let y = i as f32 * step + (step - row.size.y) * 0.5;
        row.pos.y = (y * g.pixels_per_point).round() / g.pixels_per_point;
    }
    g.rect.max.y = g.rows.len() as f32 * step;
    g.mesh_bounds.max.y = g.mesh_bounds.max.y.max(g.rect.max.y);
    galley
}

impl Sources {
    pub(super) fn jump(&mut self, blocks: &[Hunk], forward: bool) {
        if blocks.is_empty() {
            return;
        }
        self.block = if forward {
            self.block + 1
        } else {
            self.block + blocks.len() - 1
        } % blocks.len();
        self.reveal = Some(blocks[self.block].row);
        self.started = true;
    }

    fn layout(&mut self, ui: &Ui, comparison: &Comparison, width: f32) {
        let scale = ui.ctx().pixels_per_point();
        if self.width == width && self.scale == scale {
            return;
        }
        self.width = width;
        self.scale = scale;
        let (font, step, gutter) = code(width);
        self.rows.clear();
        self.sides = vec![None; comparison.lines.len()];
        let mut y = PADDING;
        let mut numbers = [0usize; 2];
        let mut blocks = comparison.blocks.iter().enumerate().peekable();
        for (row, ids) in comparison.rows.iter().enumerate() {
            let changed = ids[0] != ids[1];
            let header = blocks.next_if(|(_, hunk)| hunk.row == row).map(|(i, _)| i);
            if header.is_some() {
                y += HUNK_HEIGHT;
                if !self.started {
                    self.started = true;
                    self.reveal = Some(row);
                }
            }
            let mut height = step;
            let cells = [0, 1].map(|side| {
                let id = ids[side]?;
                numbers[side] += 1;
                let value = &comparison.lines[id];
                let mut job = text::LayoutJob::default();
                job.wrap.max_width = (width * 0.5 - gutter - 10.).max(20.);
                let style = TextFormat::simple(
                    font.clone(),
                    if changed {
                        Color32::from_rgb(224, 233, 244)
                    } else {
                        Color32::from_rgb(185, 195, 207)
                    },
                );
                if changed {
                    self.sides[id] = Some(side);
                    let peer = ids[1 - side].map_or("", |i| comparison.lines[i].as_str());
                    let diff = difference(value, peer);
                    let mut highlight = style.clone();
                    highlight.background = EXTRA[side];
                    highlight.color = ACCENT[side];
                    job.append(&value[..diff.start], 0., style.clone());
                    job.append(&value[diff.clone()], 0., highlight);
                    job.append(&value[diff.end..], 0., style);
                } else {
                    job.append(value, 0., style);
                }
                let text = layout_code(ui, job, step);
                height = height.max(text.size().y);
                Some(Cell {
                    id,
                    number: numbers[side],
                    text,
                })
            });
            self.rows.push(Row {
                y,
                height,
                changed,
                header,
                cells,
            });
            y += height;
        }
        self.height = y + PADDING;
    }

    fn paint_hunk(
        ui: &Ui,
        r: Rect,
        block: usize,
        side: usize,
        count: usize,
        caption: &str,
    ) -> bool {
        let accent = ACCENT[side];
        let (label, width) = if count == 0 {
            ("Use deletion", 88.)
        } else {
            ("Use hunk", 74.)
        };
        let button = Rect::from_min_size(r.min + vec2(6., 3.), vec2(width, HUNK_HEIGHT - 6.));
        let hit = ui
            .interact(
                button.intersect(r),
                ui.id().with(("hunk", block, side)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        if hit.gained_focus() {
            hit.scroll_to_me(None);
        }
        let hot = hit.hovered() || hit.has_focus();
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, 0, PANEL);
        if hot {
            p.rect_filled(button, 4, EXTRA[side]);
        }
        let edge = if hot {
            accent
        } else {
            accent.gamma_multiply(0.55)
        };
        p.rect_stroke(button, 4, (1., edge), StrokeKind::Inside);
        p.text(
            button.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.),
            accent,
        );
        let lines = if count == 1 {
            "1 line".to_owned()
        } else {
            format!("{count} lines")
        };
        if r.width() > 166. {
            p.text(
                button.right_center() + vec2(9., 0.),
                Align2::LEFT_CENTER,
                &lines,
                FontId::proportional(12.),
                MUTED,
            );
        }
        let title = format!(
            "Use {caption} for hunk {} ({lines}). Replace this hunk’s selections and keep manual edits.",
            block + 1
        );
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &title));
        hit.on_hover_text(title).clicked()
    }

    fn paint_row(ui: &Ui, r: Rect, cell: &Cell, side: usize, changed: bool, on: bool) -> bool {
        let width = r.width() * 2.;
        let (_, step, gutter) = code(width);
        let line_center = r.top() + step * 0.5;
        let accent = ACCENT[side];
        let p = ui.painter();
        let mut clicked = false;
        if changed {
            let hit = ui
                .interact(r, ui.id().with(("select", cell.id)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if hit.gained_focus() {
                hit.scroll_to_me(None);
            }
            let hot = hit.hovered() || hit.has_focus();
            p.rect_filled(
                r,
                0,
                if hot {
                    EXTRA[side]
                } else if on {
                    ON[side]
                } else {
                    FILL[side]
                },
            );
            if on {
                p.rect_filled(Rect::from_min_size(r.min, vec2(3., r.height())), 0, accent);
            }
            if hit.has_focus() {
                p.rect_stroke(r, 0, (1., accent), StrokeKind::Inside);
            }
            let c = pos2(r.left() + if width < 797. { 13. } else { 16. }, line_center);
            let mark = Rect::from_center_size(c, Vec2::splat(16.));
            if on {
                p.rect_filled(mark, 4, accent);
                p.add(Shape::line(
                    vec![c + vec2(-4., 0.), c + vec2(-1., 3.), c + vec2(4., -3.)],
                    (1.7, Color32::from_rgb(21, 35, 41)),
                ));
            } else {
                p.rect_stroke(mark, 4, (1., accent), StrokeKind::Inside);
            }
            let title = format!(
                "{} {} line {}",
                if on { "Remove" } else { "Include" },
                if side == 0 { "current" } else { "incoming" },
                cell.number
            );
            hit.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    true,
                    format!("{title} · {}", cell.text.text()),
                )
            });
            clicked = hit.on_hover_text(title).clicked();
        }
        if width >= 476. {
            p.text(
                pos2(
                    r.left() + gutter - if width < 797. { 7. } else { 13. },
                    line_center,
                ),
                Align2::RIGHT_CENTER,
                cell.number.to_string(),
                FontId::monospace(if cell.number > 999 && width < 797. {
                    10.
                } else {
                    12.
                }),
                MUTED,
            );
        }
        p.galley(r.min + vec2(gutter, 0.), cell.text.clone(), TEXT);
        clicked
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        comparison: &Comparison,
        selected: &[bool],
        captions: [&str; 2],
    ) -> Option<Pick> {
        let area = ui.max_rect();
        self.layout(ui, comparison, area.width());
        let mut pick = None;
        let mut scroll = ScrollArea::vertical()
            .id_salt("aligned")
            // egui's background drag includes movement *before* a press in the
            // same frame. Wait for a real drag so clicks stay on their target.
            .scroll_source(scroll_area::ScrollSource {
                drag: ui.input(|i| !i.pointer.could_any_button_be_click()),
                ..Default::default()
            })
            .min_scrolled_height(0.)
            .auto_shrink(false);
        if let Some(row) = self.reveal.take() {
            scroll = scroll.vertical_scroll_offset(
                (self.rows[row].y - HUNK_HEIGHT - area.height() * 0.25).max(0.),
            );
        }
        ScrollArea::show_viewport(scroll, ui, |ui, viewport| {
            ui.set_min_size(vec2(area.width(), self.height));
            let origin = ui.min_rect().min;
            let first = self
                .rows
                .partition_point(|row| row.y + row.height < viewport.top() - 48.);
            for (index, row) in self.rows.iter().enumerate().skip(first) {
                if row.y > viewport.bottom() + 48. {
                    break;
                }
                let r =
                    Rect::from_min_size(origin + vec2(0., row.y), vec2(area.width(), row.height));
                let (a, b) = r.split_left_right_at_x(r.center().x);
                if let Some(block) = row.header {
                    for (side, slot) in [a, b].into_iter().enumerate() {
                        let header =
                            Rect::from_min_max(slot.min - vec2(0., HUNK_HEIGHT), slot.right_top());
                        let count = comparison.blocks[block].sides[side].len();
                        if Self::paint_hunk(ui, header, block, side, count, captions[side]) {
                            self.block = block;
                            pick = Some(Pick::Hunk { block, side });
                        }
                    }
                }
                for (side, slot) in [a, b].into_iter().enumerate() {
                    if let Some(cell) = &row.cells[side] {
                        if Self::paint_row(ui, slot, cell, side, row.changed, selected[cell.id]) {
                            self.block = comparison
                                .blocks
                                .partition_point(|hunk| hunk.row <= index)
                                .saturating_sub(1);
                            pick = Some(Pick::Line(cell.id));
                        }
                    } else {
                        let p = ui.painter().with_clip_rect(slot);
                        let visible = slot.intersect(ui.clip_rect());
                        let h = visible.height().max(0.);
                        let mut x = slot.left() - h;
                        while x < slot.right() {
                            p.line_segment(
                                [pos2(x, visible.bottom()), pos2(x + h, visible.top())],
                                (4., Color32::from_rgb(27, 30, 38)),
                            );
                            x += 11.;
                        }
                    }
                }
                if comparison.blocks.len() > 1 && row.header == Some(self.block) {
                    ui.painter().hline(r.x_range(), r.top() + 0.5, (1., TEAL));
                }
            }
        });
        ui.painter().vline(
            area.center().x,
            area.y_range(),
            (1., Color32::from_rgb(66, 75, 88)),
        );
        pick
    }
}

pub(super) fn ancestor(ui: &mut Ui, r: Rect, base: Option<&str>) {
    ui.painter()
        .rect_filled(r, 0, Color32::from_rgb(18, 22, 28));
    ui.painter()
        .hline(r.x_range(), r.bottom() - 0.5, (1., LINE));
    let mut body = pane(ui, r.shrink2(vec2(16., 5.)), "ancestor");
    ScrollArea::vertical()
        .min_scrolled_height(0.)
        .auto_shrink(false)
        .show(&mut body, |ui| match base {
            None => {
                ui.colored_label(MUTED, "File absent");
            }
            Some("") => {
                ui.colored_label(MUTED, "Empty file");
            }
            Some(value) => {
                ui.add(Label::new(RichText::new(value).monospace().color(TEXT)).wrap());
            }
        });
}

pub(super) fn inputs(ui: &mut Ui, area: Rect, doc: &mut Document) -> usize {
    let mut selected = vec![false; doc.comparison.lines.len()];
    for &origin in &doc.draft.origins {
        match origin {
            Origin::Line(i) => selected[i] = true,
            Origin::Combined(a, b) => {
                selected[a] = true;
                selected[b] = true;
            }
            Origin::Manual => {}
        }
    }
    let mut panel = pane(ui, area, "source lines");
    ui.painter().rect_filled(area, 0, CANVAS);
    let captions = bars::captions(doc.input.operation);
    if let Some(pick) = doc
        .sources
        .show(&mut panel, &doc.comparison, &selected, captions)
    {
        let before = doc.draft.clone();
        let changed = match pick {
            Pick::Line(id) => {
                selected[id] = !selected[id];
                Some(doc.draft.toggle(&doc.comparison, id))
            }
            Pick::Hunk { block, side } => {
                let hunk = &doc.comparison.blocks[block];
                selected[hunk.sides[side].clone()].fill(true);
                selected[hunk.sides[1 - side].clone()].fill(false);
                doc.draft.choose_hunk(&doc.comparison, hunk, side)
            }
        };
        if let Some(line) = changed {
            doc.remember(before);
            doc.sources.result_line = Some(line);
            ui.ctx().request_repaint();
        }
    }
    selected
        .into_iter()
        .zip(&doc.sources.sides)
        .filter(|(on, side)| *on && side.is_some())
        .count()
}

pub(super) fn result(ui: &mut Ui, r: Rect, doc: &mut Document) {
    let (font, step, _) = code(r.width());
    let gutter = if r.width() < 476. { 36. } else { 58. };
    let (numbers, body) = r.split_left_right_at_x(r.left() + gutter);
    let p = ui.painter().clone();
    p.rect_filled(r, 0, Color32::from_rgb(21, 24, 31));
    p.rect_filled(numbers, 0, Color32::from_rgb(23, 27, 34));
    p.vline(numbers.right() - 0.5, r.y_range(), (1., LINE));
    let mut edit = pane(ui, body, "merged text");
    let id = edit.id().with("draft");
    let mut layouter = |ui: &Ui, text: &dyn TextBuffer, _: f32| {
        let style = TextFormat::simple(font.clone(), Color32::from_rgb(227, 234, 243));
        let mut job = text::LayoutJob::default();
        job.append(text.as_str(), 0., style);
        layout_code(ui, job, step)
    };
    let area = ScrollArea::both()
        .id_salt("merged")
        .min_scrolled_height(0.)
        .auto_shrink(false)
        .show(&mut edit, |ui| {
            let before = doc.draft.clone();
            let output = TextEdit::multiline(&mut doc.draft.text)
                .id(id)
                .code_editor()
                .frame(false)
                .font(font.clone())
                .layouter(&mut layouter)
                .desired_rows(1)
                .desired_width((body.width() - 28.).max(16.))
                .min_size(body.size())
                .margin(Margin::symmetric(14, 10))
                .show(ui);
            if output.response.changed() {
                doc.draft.edited(&before);
                doc.remember(before);
                ui.ctx().request_repaint();
            }
            if output.response.has_focus() {
                p.rect_stroke(
                    r,
                    0,
                    (1., Color32::from_rgb(56, 152, 128)),
                    StrokeKind::Inside,
                );
            }
            if let Some(line) = doc.sources.result_line.take() {
                let index = line.min(output.galley.rows.len().saturating_sub(1));
                let y = output.galley_pos.y + (index as f32 + 0.5) * step;
                let target = Rect::from_center_size(pos2(body.center().x, y), vec2(1., step));
                if !body.contains_rect(target) {
                    ui.scroll_to_rect(target, Some(Align::Center));
                }
            }
            output.galley_pos.y
        });
    let p = p.with_clip_rect(numbers);
    let y = area.inner;
    let first = ((r.top() - y) / step).floor().max(0.) as usize;
    let end = ((r.bottom() - y) / step).ceil().max(0.) as usize;
    let total = doc.draft.origins.len()
        + usize::from(doc.draft.text.ends_with('\n') || doc.draft.text.is_empty());
    for i in first..end.min(total) {
        let line = Rect::from_min_size(
            pos2(numbers.left(), y + i as f32 * step),
            vec2(gutter, step),
        );
        let color = match doc.draft.origins.get(i) {
            Some(Origin::Line(id)) => doc.sources.sides[*id].map(|side| {
                p.rect_filled(line, 0, FILL[side]);
                ACCENT[side]
            }),
            Some(Origin::Combined(..)) => Some(TEAL),
            Some(Origin::Manual) => Some(AMBER),
            _ => None,
        };
        if let Some(color) = color {
            p.rect_filled(Rect::from_min_size(line.min, vec2(3., step)), 0, color);
        }
        p.text(
            line.right_center() - vec2(if gutter < 40. { 7. } else { 14. }, 0.),
            Align2::RIGHT_CENTER,
            (i + 1).to_string(),
            FontId::monospace(12.),
            color.unwrap_or(MUTED),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excluded_source_lines_have_empty_boxes_on_both_sides() {
        let ctx = Context::default();
        setup(&ctx);
        let source =
            Comparison::new("one\nsame\n", &format!("{}\nsame\n", "two ".repeat(100))).unwrap();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 160.))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                Sources::default().show(
                    ui,
                    &source,
                    &[false, false, true],
                    bars::captions("Merge"),
                );
            });
        });
        let line_number = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "1" => {
                    Some(t.pos.y + t.galley.rect.center().y)
                }
                _ => None,
            })
            .unwrap();
        for accent in ACCENT {
            let mark = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Rect(r)
                        if r.stroke.color == accent && r.rect.size() == Vec2::splat(16.) =>
                    {
                        Some(r)
                    }
                    _ => None,
                })
                .expect("missing source line checkbox");
            assert_eq!(mark.fill, Color32::TRANSPARENT);
            assert!((mark.rect.center().y - line_number).abs() <= 1.);
            assert!(
                !output.shapes.iter().any(|s| {
                    let bounds = s.shape.visual_bounding_rect();
                    bounds.is_positive() && mark.rect.shrink(1.).contains_rect(bounds)
                }),
                "excluded line has a glyph inside its box"
            );
        }
    }

    #[test]
    fn preferred_height_includes_visible_hunk_headers() {
        let ctx = Context::default();
        setup(&ctx);
        let source =
            Comparison::new("a\nb\nc\nd\ne\nf\ng\nh\n", "a\nx\nc\nd\ne\ny\ng\nh\n").unwrap();
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let mut panes = Sources::default();
                for width in [1004., 760., 420.] {
                    panes.layout(ui, &source, width);
                    assert_eq!(wanted_height(&source, width), panes.height);
                }
            });
        });
    }

    #[test]
    fn hunk_actions_support_enter_and_space_on_both_sides() {
        for (side, key) in [
            (0usize, Key::Enter),
            (1, Key::Enter),
            (0, Key::Space),
            (1, Key::Space),
        ] {
            let ctx = Context::default();
            setup(&ctx);
            let mut clicked = false;
            let mut frame = |events: Vec<Event>| {
                let _ = ctx.run(
                    RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            let id = ui.id().with(("hunk", 0usize, side));
                            ui.memory_mut(|m| m.request_focus(id));
                            let r = Rect::from_min_size(ui.max_rect().min, vec2(200., HUNK_HEIGHT));
                            clicked |= Sources::paint_hunk(
                                ui,
                                r,
                                0,
                                side,
                                side * 2,
                                bars::captions("Rebase")[side],
                            );
                        });
                    },
                );
            };
            frame(vec![]);
            frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
            assert!(clicked);
        }
    }

    #[test]
    fn source_navigation_groups_adjacent_changes_and_wraps_across_gaps() {
        let comparison =
            Comparison::new("one\nremoved\nsame\nend\n", "two\nsame\nextra\nend\n").unwrap();
        assert_eq!(
            comparison.blocks.iter().map(|b| b.row).collect::<Vec<_>>(),
            [0, 3]
        );
        let mut panes = Sources::default();
        for (forward, expected) in [(false, 3), (true, 0), (true, 3), (false, 0)] {
            panes.jump(&comparison.blocks, forward);
            assert_eq!(panes.reveal, Some(expected));
        }
    }

    #[test]
    fn wrapped_sources_keep_centered_line_pairs_and_numbered_gaps() {
        let ctx = Context::default();
        setup(&ctx);
        let source = Comparison::new(
            "one\nshort\nend\n",
            &format!("one\n{}\nextra\nend\n", "wrap ".repeat(40)),
        )
        .unwrap();
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let mut panes = Sources::default();
                for width in [1004., 760., 420.] {
                    panes.layout(ui, &source, width);
                    let (_, step, _) = code(width);
                    let pair = &panes.rows[1];
                    assert_eq!(pair.header, Some(0));
                    assert_eq!(pair.y, panes.rows[0].y + step + HUNK_HEIGHT);
                    assert!(panes.rows[2].header.is_none());
                    let longer = &pair.cells[1].as_ref().unwrap().text;
                    assert!(pair.height > step);
                    assert_eq!(pair.height, longer.size().y);
                    for (n, row) in longer.rows.iter().enumerate() {
                        let center = (n as f32 + 0.5) * step;
                        assert!((row.rect().center().y - center).abs() <= 0.51);
                    }
                    assert_eq!(panes.rows[2].y, pair.y + pair.height);
                    assert!(panes.rows[2].cells[0].is_none());
                    assert_eq!(panes.rows[3].cells[0].as_ref().unwrap().number, 3);
                    assert_eq!(panes.rows[3].cells[1].as_ref().unwrap().number, 4);
                }
            });
        });
    }

    #[test]
    fn highlights_on_unicode_character_boundaries() {
        for (left, right, expected) in [
            ("🐈Ärger", "🐈Örger", "Ä"),
            ("same", "same", ""),
            ("ab", "a", "b"),
            ("only", "", "only"),
        ] {
            assert_eq!(&left[difference(left, right)], expected);
        }
    }
}
