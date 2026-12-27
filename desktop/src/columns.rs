use crate::{
    dates::Mode,
    profile::{Author, Column, Columns},
    session::Entry,
    settings::Settings,
    theme::*,
};
use eframe::egui::*;

#[derive(Clone, Copy)]
struct Cell {
    id: Column,
    rect: Rect,
}

pub struct Grid {
    pub first_lane: f32,
    cells: Vec<Cell>,
    author: Author,
    wide: bool,
}

fn measure(p: &Painter, value: &str, font: FontId) -> f32 {
    p.layout_no_wrap(value.to_owned(), font, TEXT).size().x
}

fn value(entry: &Entry, col: Column, columns: &Columns, now: i64) -> String {
    let c = &entry.commit;
    match col {
        Column::Author => c.author.clone(),
        Column::Committer => c.committer.clone(),
        Column::Id => c.id[..7].to_owned(),
        Column::Subject if c.subject.is_empty() => "(no subject)".into(),
        Column::Subject => c.subject.clone(),
        Column::Date => columns.dates.label(entry.timestamp.as_ref(), now),
    }
}

fn font(id: Column, wide: bool) -> FontId {
    match id {
        Column::Id => FontId::monospace(if wide { 13.5 } else { 12.0 }),
        Column::Subject => FontId::proportional(if wide { 15.0 } else { 14.0 }),
        _ => FontId::proportional(if wide { 14.0 } else { 12.5 }),
    }
}

fn date_reserve(p: &Painter, columns: &Columns) -> f32 {
    // Hybrid reserves both forms so a time boundary never moves a column.
    // A stored calendar pattern has no effect in Relative mode.
    let relative = || {
        measure(
            p,
            "59 min ago",
            font(Column::Date, p.ctx().content_rect().width() >= 1320.),
        )
    };
    let calendar = || {
        // A Wednesday in September exercises the longest English field names.
        let sample = chrono::DateTime::parse_from_rfc3339("2026-09-23T23:58:58+10:00").unwrap();
        measure(
            p,
            &columns.dates.pattern.render(&sample),
            font(Column::Date, p.ctx().content_rect().width() >= 1320.),
        )
    };
    let width = match columns.dates.mode {
        Mode::Relative => relative(),
        Mode::Calendar => calendar(),
        Mode::Hybrid => relative().max(calendar()),
    };
    width.ceil() + 20.0
}

fn fit<'a>(
    p: &Painter,
    visible: impl Iterator<Item = &'a Entry>,
    cols: &Columns,
    id: Column,
    now: i64,
) -> u16 {
    let extra = if id == Column::Author && cols.author == Author::Both {
        24.0
    } else {
        0.0
    };
    let cell_font = font(id, p.ctx().content_rect().width() >= 1320.);
    let width = visible
        .map(|e| measure(p, &value(e, id, cols, now), cell_font.clone()) + extra)
        .fold(measure(p, id.title(), FontId::proportional(14.0)), f32::max);
    let bounds = id.limits();
    ((width + 20.0).ceil() as u16).clamp(*bounds.start(), *bounds.end())
}

fn avatar(p: &Painter, center: Pos2, radius: f32, author: &str) {
    p.circle_filled(center, radius, Color32::from_rgb(41, 74, 88));
    if author.is_empty() {
        p.circle_stroke(center - vec2(0.0, 2.4), 2.3, (1.0, TEAL));
        p.add(Shape::line(
            vec![
                center + vec2(-4.0, 4.0),
                center + vec2(-2.0, 1.5),
                center + vec2(2.0, 1.5),
                center + vec2(4.0, 4.0),
            ],
            (1.0, TEAL),
        ));
    } else {
        portrait(p, center, radius * 2., author);
    }
}

impl Grid {
    /// This is a per-frame projection. Never store temporary hiding or
    /// avatar-only collapse back into the user's column preferences.
    pub fn new(header: Rect, lanes: f32, prefs: &Columns, date_min: f32) -> Self {
        let w = header.width();
        let refs = if w < 390. {
            110.
        } else if w < 570. {
            130.
        } else if w >= 840. {
            176.
        } else {
            138.
        };
        let gap = if w < 480. {
            4.
        } else if w >= 840. {
            14.
        } else {
            7.
        };
        let first_lane = header.left() + refs + gap + if w >= 840. { 19. } else { 14. };
        let start = first_lane + lanes + 10.;
        let space = header.right() - start - 8.0;
        let mut author = prefs.author;
        let mut widths: Vec<_> = prefs
            .order
            .iter()
            .filter(|s| s.visible)
            .map(|s| {
                let width = match s.id {
                    Column::Author if author == Author::Avatar => 40.0,
                    Column::Date => f32::from(s.width).max(date_min),
                    _ => f32::from(s.width),
                };
                (s.id, width)
            })
            .collect();
        let mut available = space - widths.iter().map(|(_, width)| width).sum::<f32>();
        let min_subject = if space < 300.0 { 116.0 } else { 126.0 };
        for optional in [Column::Committer, Column::Id, Column::Date, Column::Author] {
            if available >= min_subject {
                break;
            }
            let Some(i) = widths.iter().position(|(id, _)| *id == optional) else {
                continue;
            };
            if optional == Column::Author {
                let min = if author == Author::Name { 58.0 } else { 40.0 };
                if available + widths[i].1 - min >= 72.0 {
                    if author != Author::Name {
                        author = Author::Avatar;
                    }
                    available += widths[i].1 - min;
                    widths[i].1 = min;
                    break;
                }
            }
            available += widths.remove(i).1;
        }
        let mut left = start;
        let cells = widths
            .into_iter()
            .map(|(id, width)| {
                let width = if id == Column::Subject {
                    available
                } else {
                    width
                };
                let rect =
                    Rect::from_min_size(pos2(left, header.top()), vec2(width, header.height()));
                left += width;
                Cell { id, rect }
            })
            .collect();
        Self {
            first_lane,
            cells,
            author,
            wide: false,
        }
    }

    pub fn layout(ui: &Ui, header: Rect, lanes: f32, columns: &Columns) -> Self {
        Self {
            wide: ui.ctx().content_rect().width() >= 1320.,
            ..Self::new(header, lanes, columns, date_reserve(ui.painter(), columns))
        }
    }

    pub fn header<'a>(
        &self,
        ui: &mut Ui,
        header: Rect,
        settings: &mut Settings,
        find: &mut crate::find::Find,
        visible: impl Iterator<Item = &'a Entry> + Clone,
        now: i64,
    ) {
        let p = ui.painter();
        p.rect_filled(header, 0, CANVAS);
        p.hline(header.x_range(), header.bottom(), (1.0, LINE));
        let y = header.center().y;
        let mut open = find.scope_button(
            ui,
            Rect::from_min_max(header.min, self.cells[0].rect.left_bottom()),
        );
        let subject = self
            .cells
            .iter()
            .position(|c| c.id == Column::Subject)
            .unwrap();
        let mut change = None;
        for (i, &Cell { id, rect }) in self.cells.iter().enumerate() {
            let key = ui.id().with(("header", id));
            let hit = ui.interact(rect.shrink2(vec2(4.0, 0.0)), key, Sense::click_and_drag());
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, id.title()));
            hit.dnd_set_drag_payload(id);
            if hit.hovered() || hit.has_focus() || hit.dragged() {
                p.rect_filled(rect.shrink(2.0), 3, LINE);
            }
            if hit.has_focus() {
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        key,
                        EventFilter {
                            horizontal_arrows: true,
                            ..Default::default()
                        },
                    )
                });
                p.hline(rect.x_range(), rect.bottom() - 1.0, (2.0, TEAL));
                let step = ui.input_mut(|input| {
                    if input.consume_key(Modifiers::SHIFT, Key::ArrowLeft) {
                        -1
                    } else if input.consume_key(Modifiers::SHIFT, Key::ArrowRight) {
                        1
                    } else {
                        0
                    }
                });
                if step != 0
                    && let Some(target) = self.cells.get(i.saturating_add_signed(step))
                {
                    change = Some((id, target.id));
                    hit.request_focus();
                }
                open |= ui.input_mut(|input| input.consume_key(Modifiers::SHIFT, Key::F10));
            }
            if hit.dnd_hover_payload::<Column>().is_some() {
                p.rect_stroke(rect.shrink(1.0), 3, (1.5, TEAL), StrokeKind::Inside);
            }
            if let Some(from) = hit.dnd_release_payload::<Column>() {
                change = Some((*from, id));
            }
            open |= hit.secondary_clicked();
            if id == Column::Date {
                Popup::menu(&hit).show(|ui| settings.date_menu(ui));
                let x = rect.right() - 15.;
                p.add(Shape::line(
                    vec![
                        pos2(x, y - 2.0),
                        pos2(x + 4.0, y + 2.0),
                        pos2(x + 8.0, y - 2.0),
                    ],
                    (1.3, MUTED),
                ));
            } else if hit.clicked() {
                hit.request_focus();
            }
            hit.on_hover_cursor(if id == Column::Date {
                CursorIcon::PointingHand
            } else {
                CursorIcon::Grab
            })
            .on_hover_text(format!(
                "{} · Drag or Shift+Left/Right to move\nRight-click for graph columns",
                id.title()
            ));
            if id == Column::Author && self.author == Author::Avatar {
                avatar(p, rect.center(), 8.0, "");
            } else {
                text(
                    p,
                    if id == Column::Date {
                        rect.right() - 52.
                    } else {
                        rect.left() + 6.
                    },
                    y,
                    rect.width() - 10.0,
                    id.title(),
                    bold(if self.wide { 14. } else { 13. }),
                    MUTED,
                );
            }
            if i != 0 {
                p.vline(rect.left(), y - 8.0..=y + 8.0, (1.0, LINE));
            }
            if id == Column::Subject || (id == Column::Author && self.author == Author::Avatar) {
                continue;
            }
            // Each divider faces the flexible subject so only one preferred
            // width changes, even when a column is moved before the subject.
            let before = i < subject;
            let x = if before { rect.right() } else { rect.left() };
            let grip = ui
                .interact(
                    Rect::from_center_size(pos2(x, y), vec2(8.0, header.height())),
                    key.with("resize"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text("Drag to resize · Double-click to fit visible values");
            if grip.hovered() || grip.dragged() {
                p.vline(x, rect.y_range(), (2.0, TEAL));
            }
            open |= grip.secondary_clicked();
            let cols = &mut settings.view.columns;
            let index = cols.index(id);
            if grip.double_clicked() {
                cols.order[index].width = fit(p, visible.clone(), cols, id, now);
            } else if grip.dragged()
                && let Some(pointer) = grip.interact_pointer_pos()
            {
                let w = if before {
                    pointer.x - rect.left()
                } else {
                    rect.right() - pointer.x
                };
                let bounds = id.limits();
                cols.order[index].width = (w.round() as u16).clamp(*bounds.start(), *bounds.end());
            }
        }
        if let Some((from, to)) = change {
            let cols = &mut settings.view.columns;
            cols.move_to(cols.index(from), cols.index(to));
        }
        if open {
            settings.open_columns();
        }
    }

    pub fn paint(
        &self,
        p: &Painter,
        rect: Rect,
        entry: &Entry,
        cols: &Columns,
        now: i64,
        selected: bool,
    ) {
        let y = rect.center().y;
        for &Cell { id, rect: bounds } in &self.cells {
            if bounds.left() > p.clip_rect().right() || bounds.right() < p.clip_rect().left() {
                continue;
            }
            let mut left = bounds.left() + 6.0;
            if id == Column::Author && self.author != Author::Name {
                let radius = if rect.height() <= 20.0 { 8.0 } else { 9.0 };
                let x = if self.author == Author::Avatar {
                    bounds.center().x
                } else {
                    left + 9.0
                };
                avatar(p, pos2(x, y), radius, &entry.commit.author);
                if self.author == Author::Avatar {
                    continue;
                }
                left += 24.0;
            }
            let value = value(entry, id, cols, now);
            if id == Column::Date {
                let w = measure(p, &value, font(id, self.wide));
                left = left.max(bounds.right() - w - 6.);
            }
            let ink = if id == Column::Subject && selected {
                INK
            } else if id != Column::Subject {
                MUTED
            } else {
                TEXT
            };
            text(
                p,
                left,
                y,
                bounds.right() - left - 5.0,
                &value,
                if id == Column::Subject && selected {
                    bold(if self.wide { 15. } else { 14. })
                } else {
                    font(id, self.wide)
                },
                ink,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hybrid_reserves_both_date_formats() {
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let p = ctx.debug_painter();
            let mut columns = Columns::default();
            let mut reserve = |mode, pattern: &str| {
                columns.dates.mode = mode;
                columns.dates.pattern = crate::dates::Pattern::parse(pattern).unwrap();
                date_reserve(&p, &columns)
            };
            let long = "dddd d MMMM yyyy HH:mm:ss Z";
            let short = "HH:mm";
            let relative = reserve(Mode::Relative, short);
            assert_eq!(reserve(Mode::Relative, long), relative);
            assert!(reserve(Mode::Calendar, short) < relative);
            assert_eq!(reserve(Mode::Hybrid, short), relative);
            assert!(reserve(Mode::Calendar, long) > relative);
            assert_eq!(reserve(Mode::Hybrid, long), reserve(Mode::Calendar, long));
        });
    }

    #[test]
    fn temporary_collapse_reverses_without_changing_preferences() {
        let mut columns = Columns::default();
        columns.order[4].visible = true;
        columns.move_to(1, 0);
        let original = columns.clone();
        let layout = |w| {
            Grid::new(
                Rect::from_min_size(Pos2::ZERO, vec2(w, 40.0)),
                29.0,
                &columns,
                138.0,
            )
        };
        let shown = |w| layout(w).cells.iter().map(|c| c.id).collect::<Vec<_>>();
        let all = [
            Column::Author,
            Column::Subject,
            Column::Id,
            Column::Date,
            Column::Committer,
        ];
        assert_eq!(shown(1000.0), all);
        assert_eq!(shown(700.0), all[..4]);
        assert_eq!(
            shown(620.0),
            [Column::Author, Column::Subject, Column::Date]
        );
        assert_eq!(shown(500.0), all[..2]);
        assert_eq!(layout(385.0).author, Author::Avatar);
        assert_eq!(shown(1000.0), all);
        assert_eq!(columns, original);
    }
}
