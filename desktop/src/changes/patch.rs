//! Working-patch rows retain the indices of Git's original comparison.
//! One interaction covers every visual line of a long wrapped addition.
use super::*;
use crate::diff_selection::Selection;

#[derive(Default)]
pub(super) struct Layout {
    rows: Vec<Row>,
    columns: usize,
    height: f32,
    visible: Option<Anchor>,
    edit: Option<Anchor>,
    selection: Selection,
    explicit: bool,
    pub(super) find: crate::document_find::Find,
}

const ACTION_WIDTH: f32 = 84.;

// Staging changes the index. The worktree line number in an unstaged
// comparison, or HEAD line number in a staged comparison, stays useful
// even when Git removes a hunk or merges two hunks after a write.
#[derive(Clone, Copy)]
struct Anchor {
    axis: usize,
    position: [usize; 2],
    offset: f32,
    kind: Option<StageSelection>,
    keyboard: bool,
}

impl Anchor {
    fn new(row: &Row, side: ChangeSide, top: f32) -> Self {
        let axis = usize::from(side == Unstaged);
        Self {
            axis,
            position: row.cursors,
            offset: row.y - top,
            kind: None,
            keyboard: false,
        }
    }
    fn nearest(self, rows: &[Row]) -> Option<usize> {
        rows.iter()
            .enumerate()
            .min_by_key(|(_, row)| {
                let same = matches!(
                    (self.kind, row.choice),
                    (Some(StageSelection::Hunk(_)), Some(StageSelection::Hunk(_)))
                        | (Some(StageSelection::Line(_)), Some(StageSelection::Line(_)))
                );
                (
                    self.kind.is_some() && !same,
                    row.cursors[self.axis].abs_diff(self.position[self.axis]),
                    row.cursors[1 - self.axis].abs_diff(self.position[1 - self.axis]),
                    row.choice.is_none(),
                )
            })
            .map(|(i, _)| i)
    }
}

struct Row {
    cursors: [usize; 2],
    choice: Option<StageSelection>,
    y: f32,
    height: f32,
    old: usize,
    new: usize,
}

fn number(range: Option<&str>) -> usize {
    range
        .and_then(|s| s.get(1..))
        .and_then(|s| s.split(',').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_default()
}

// Keep tabs intact for both egui and the clipboard. Never split one tab
// between two visual rows.
fn wrapped(mut text: &str, columns: usize) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let start = offset;
        let mut width = 0;
        for (byte, ch) in text.char_indices() {
            width += if ch == '\t' { 4 } else { 1 };
            if width > columns {
                let part = &text[..byte];
                text = &text[byte..];
                return Some((start, part));
            }
            offset += 1;
        }
        done = true;
        Some((start, text))
    })
}

impl Layout {
    pub(super) fn clear(&mut self) {
        self.invalidate();
        self.visible = None;
        self.edit = None;
    }
    pub(super) fn invalidate(&mut self) {
        self.find.invalidate();
        self.selection = Selection::default();
        self.columns = 0;
        self.rows.clear();
    }

    fn measure(&mut self, diff: &WorkingDiff, columns: usize) {
        if self.columns == columns {
            return;
        }
        self.columns = columns;
        self.rows.clear();
        let mut y = 0.;
        let (mut old, mut new) = (0, 0);
        for line in &diff.lines {
            let code = line.text.as_bytes().first();
            let header = code == Some(&b'@');
            if header {
                let mut fields = line.text.split_ascii_whitespace().skip(1);
                old = number(fields.next());
                new = number(fields.next());
                if !self.rows.is_empty() {
                    y += 8.;
                }
            }
            let left = matches!(code, Some(b' ' | b'-'));
            let right = matches!(code, Some(b' ' | b'+'));
            let height = if header {
                37.
            } else {
                let content = line
                    .text
                    .strip_prefix([' ', '+', '-'])
                    .unwrap_or(&line.text);
                26. + (wrapped(content, columns).count() - 1) as f32 * 20.
            };
            self.rows.push(Row {
                cursors: [old, new],
                choice: line.selection,
                y,
                height,
                old: if left { old } else { 0 },
                new: if right { new } else { 0 },
            });
            old += usize::from(left);
            new += usize::from(right);
            y += height + if header { 5. } else { 0. };
        }
        self.height = y + 8.;
    }
}

fn arrow(p: &Painter, center: Pos2, side: ChangeSide, color: Color32) {
    let s = if side == Staged { -1. } else { 1. };
    let c = center - vec2(0., 1.5);
    let stroke = Stroke::new(1.45_f32, color);
    p.vline(c.x, c.y - 4.5..=c.y + 4.5, stroke);
    p.add(Shape::line(
        vec![
            c + vec2(-4., 0.5 * s),
            c + vec2(0., 4.5 * s),
            c + vec2(4., 0.5 * s),
        ],
        stroke,
    ));
    p.add(Shape::line(
        vec![
            center + vec2(-6., 3.),
            center + vec2(-6., 6.),
            center + vec2(6., 6.),
            center + vec2(6., 3.),
        ],
        stroke,
    ));
}

fn hunk(
    ui: &mut Ui,
    r: Rect,
    diff: &WorkingDiff,
    index: usize,
    discard: bool,
    enabled: bool,
    layout: &mut Layout,
) -> bool {
    let side = diff.side;
    let range = &diff.lines[index].text;
    let p = ui.painter();
    p.rect_filled(r, 0, Color32::from_rgb(30, 41, 54));
    let line = Color32::from_rgb(41, 56, 73);
    p.hline(r.x_range(), r.top() + 0.5, (1., line));
    p.hline(r.x_range(), r.bottom() - 0.5, (1., line));
    let width = if side == Staged || discard {
        118.
    } else {
        103.
    };
    let button = Rect::from_center_size(
        pos2(r.right() - 11. - width / 2., r.center().y),
        vec2(width, 27.),
    );
    let ink = Color32::from_rgb(158, 188, 215);
    let mut job = text::LayoutJob::simple_singleline(range.clone(), FontId::monospace(12.), ink);
    job.wrap = text::TextWrapping::truncate_at_width(if enabled {
        button.left() - r.left() - 24.
    } else {
        r.width() - 30.
    });
    let galley = p.layout_job(job);
    let pos = pos2(r.left() + 16., r.center().y - galley.size().y * 0.5);
    layout.find.paint(p, index, 0, pos, &galley);
    layout.selection.paint(p, index, 0, r, pos, &galley);
    p.galley(pos, galley, ink);
    if !enabled {
        return false;
    }
    let hit = ui
        .interact(button, ui.id().with(index), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if hit.gained_focus() {
        hit.scroll_to_me(None);
    }
    let hot = hit.hovered() || hit.has_focus();
    let ink = if discard {
        CORAL
    } else {
        Color32::from_rgb(188, 225, 255)
    };
    p.rect_filled(
        button,
        5,
        if hot {
            SELECTED
        } else {
            Color32::from_rgb(39, 58, 73)
        },
    );
    p.rect_stroke(
        button,
        5,
        (
            1.,
            if hot {
                BLUE
            } else {
                Color32::from_rgb(60, 85, 105)
            },
        ),
        StrokeKind::Inside,
    );
    arrow(p, button.left_center() + vec2(17., 0.), side, ink);
    let caption = format!("{} hunk", if discard { "Discard" } else { verb(side) });
    p.text(
        button.left_center() + vec2(32., 0.),
        Align2::LEFT_CENTER,
        &caption,
        bold(12.),
        ink,
    );
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{caption} {range}")));
    hit.clicked()
}

fn line(
    ui: &mut Ui,
    r: Rect,
    layout: &mut Layout,
    index: usize,
    diff: &WorkingDiff,
    discard: bool,
    interactive: bool,
) -> bool {
    let row = &layout.rows[index];
    let line = &diff.lines[index];
    let enabled = interactive && line.selection.is_some();
    let code = line.text.as_bytes().first();
    let side = diff.side;
    if code == Some(&b'@') {
        return hunk(ui, r, diff, index, discard, enabled, layout);
    }
    // Keep one button on the first visual row. The selection surface
    // underneath owns clicks on every part of the text, including wraps.
    let target = if layout.explicit {
        Rect::from_min_size(
            pos2(r.right() - ACTION_WIDTH - 6., r.top() + 2.),
            vec2(ACTION_WIDTH, 22.),
        )
    } else {
        r
    };
    let hit = ui.interact(
        target,
        ui.id().with(index),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if hit.gained_focus() {
        hit.scroll_to_me(None);
    }
    let hot = enabled && (hit.has_focus() || hit.hovered());
    let p = ui.painter();
    let (ink, bg) = match code {
        Some(b'+') => (GREEN, Color32::from_rgb(27, 52, 48)),
        Some(b'-') => (CORAL, Color32::from_rgb(54, 39, 47)),
        Some(b'\\') => (MUTED, CANVAS),
        _ => (TEXT, CANVAS),
    };
    p.rect_filled(
        r,
        0,
        if hot {
            Color32::from_rgb(40, 67, 85)
        } else {
            bg
        },
    );
    if hot {
        p.rect_filled(Rect::from_min_size(r.min, vec2(3., r.height())), 0, BLUE);
    }
    let narrow = r.width() < 500.;
    let gutter = if narrow { 27. } else { 38. };
    let base = r.left() + 4.;
    let center = r.top() + 13.;
    for (col, number) in [(1., row.old), (2., row.new)] {
        if number > 0 {
            p.text(
                pos2(base + gutter * col - 6., center),
                Align2::RIGHT_CENTER,
                number.to_string(),
                FontId::monospace(12.),
                MUTED,
            );
        }
    }
    let split = base + gutter * 2.;
    p.vline(split, r.top() + 2. ..=r.bottom() - 2., (1., LINE));
    let color = if hot { INK } else { ink };
    let sign = if code == Some(&b'\\') {
        ""
    } else {
        line.text.get(..1).unwrap_or_default()
    };
    let content = &line.text[sign.len()..];
    let font = FontId::monospace(13.);
    let start = split + if narrow { 20. } else { 26. };
    let offset = if narrow { 4. } else { 7. };
    for (n, (column, value)) in wrapped(content, layout.columns).enumerate() {
        let cy = center + n as f32 * 20.;
        if cy + 11. < ui.clip_rect().top() {
            continue;
        }
        if cy - 11. > ui.clip_rect().bottom() {
            break;
        }
        let (x, start_col, galley) = if n == 0 && !sign.is_empty() {
            let mut job = text::LayoutJob::default();
            let style = TextFormat::simple(font.clone(), color);
            job.append(sign, 0., style.clone());
            job.append(value, start - split - offset - 8., style);
            (split + offset, 0, p.layout_job(job))
        } else {
            (
                start,
                column + sign.len(),
                p.layout_no_wrap(value.into(), font.clone(), color),
            )
        };
        let pos = pos2(x, cy - galley.size().y * 0.5);
        let band = r
            .with_min_y(if n == 0 { r.top() } else { cy - 10. })
            .with_max_y(if cy + 13. >= r.bottom() {
                r.bottom()
            } else {
                cy + 10.
            });
        layout.find.paint(p, index, start_col, pos, &galley);
        layout
            .selection
            .paint(p, index, start_col, band, pos, &galley);
        p.galley(pos, galley, color);
    }
    if !enabled {
        return false;
    }
    let verb = if discard { "Discard" } else { verb(side) };
    let description = format!(
        "{verb} {} line {}",
        if code == Some(&b'+') {
            "added"
        } else {
            "removed"
        },
        row.old.max(row.new)
    );
    hit.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            true,
            format!("{description} · {content}"),
        )
    });
    if layout.explicit {
        let ink = if discard { CORAL } else { TEAL };
        p.rect_filled(target, 4, if hot { SELECTED } else { PANEL });
        p.rect_stroke(
            target,
            4,
            if hit.has_focus() {
                (2., BLUE)
            } else if hot {
                (1., ink)
            } else {
                (1., LINE)
            },
            StrokeKind::Inside,
        );
        p.text(
            target.center(),
            Align2::CENTER_CENTER,
            format!("{verb} line"),
            bold(11.5),
            ink,
        );
        return hit
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{description} · Enter or Space"))
            .clicked();
    }
    let at = r.right_center() - vec2(if narrow { 16. } else { 22. }, 0.);
    if discard {
        p.text(at, Align2::CENTER_CENTER, "×", bold(17.), CORAL);
    } else {
        arrow(
            p,
            at,
            side,
            if hot { TEAL } else { ink.gamma_multiply(0.7) },
        );
    }
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!(
            "Click to {} · Drag to copy",
            description.to_lowercase()
        ))
        .clicked()
}

pub(super) fn show(ui: &mut Ui, session: &mut Session, interactive: bool) {
    let c = &mut session.changes;
    let Some((path, side)) = c.selection.clone() else {
        return;
    };
    let saved = c.saved.contains(&path);
    let conflict = c
        .snapshot
        .as_ref()
        .is_some_and(|s| s.files.iter().any(|f| f.path == path && f.unmerged));
    let area = ui.max_rect();
    let (head, mut body) =
        area.split_top_bottom_at_y(area.top() + if area.height() < 208. { 37. } else { 50. });
    let p = ui.painter();
    p.hline(head.x_range(), head.bottom() - 0.5, (1., LINE));
    let mut right = head.right() - 15.;
    if interactive
        && !conflict
        && !saved
        && c.snapshot.as_ref().is_some_and(|s| s.operations.is_empty())
    {
        let width = if c.discard_mode { 80. } else { 58. };
        let rect =
            Rect::from_center_size(pos2(right - width / 2., head.center().y), vec2(width, 28.));
        edit::file_menu(ui, session, rect);
        right -= width + 10.;
    }
    let c = &mut session.changes;
    if conflict || saved {
        let label = if saved { "Edit result" } else { "Resolve" };
        let size = vec2(80., 30.);
        if panel::outlined(
            ui,
            Rect::from_center_size(pos2(right - size.x / 2., head.center().y), size),
            label,
            TEXT,
        )
        .clicked()
        {
            c.editor = Some(resolve::Editor::new(ui.ctx(), &session.repo, path.clone()));
        }
        right -= size.x + 11.;
    }
    let partial = c.snapshot.as_ref().is_some_and(|s| {
        s.files
            .iter()
            .any(|file| file.path == path && file.staged.is_some() && file.unstaged.is_some())
    });
    if interactive && partial {
        let (caption, width) = if side == Staged {
            ("Show unstaged", 108.)
        } else {
            ("Show staged", 93.)
        };
        let button =
            Rect::from_center_size(pos2(right - width / 2., head.center().y), vec2(width, 28.));
        if panel::outlined(ui, button, caption, TEAL)
            .on_hover_text(if side == Staged {
                "Compare the index with your working copy"
            } else {
                "Compare HEAD with the index"
            })
            .clicked()
        {
            c.select(ui.ctx(), &session.repo, (path, other(side)));
            return;
        }
        right -= width + 10.;
    }
    let p = ui.painter();
    let y = head.center().y;
    if right - head.left() > 224. && c.diff.is_some() && c.additions + c.deletions > 0 {
        for (caption, color) in [
            (format!("−{}", c.deletions), CORAL),
            (format!("+{}", c.additions), GREEN),
        ] {
            let rect = p.text(
                pos2(right, y),
                Align2::RIGHT_CENTER,
                caption,
                FontId::proportional(13.),
                color,
            );
            right = rect.left() - 9.;
        }
    }
    let (scope, color) = if side == Staged {
        ("Staged", TEAL)
    } else if saved
        && conflict
        && c.diff
            .as_ref()
            .is_none_or(|d| d.notice.is_none() || d.lines.is_empty())
    {
        ("✓ Saved", TEAL)
    } else {
        ("Unstaged", MUTED)
    };
    let display = path.to_string_lossy();
    let left = head.left() + 15.;
    let width = (right - left - 67.).max(0.);
    let font = bold(13.);
    text(p, left, y, width, &display, font.clone(), INK);
    let name_width = p
        .layout_no_wrap(display.to_string(), font, INK)
        .size()
        .x
        .min(width);
    p.text(
        pos2(left + name_width + 9., y),
        Align2::LEFT_CENTER,
        scope,
        FontId::proportional(12.),
        color,
    );
    ui.interact(
        head.split_left_right_at_x(right).0,
        ui.id().with("scope"),
        Sense::hover(),
    )
    .on_hover_text(display.as_ref());
    if let Some(reason) = c.diff_error.as_deref() {
        ui.put(
            body.shrink(12.),
            Label::new(RichText::new(reason).color(AMBER)).wrap(),
        );
        return;
    }
    let Some(diff) = &c.diff else {
        ui.put(body, Spinner::new());
        return;
    };
    if conflict && !saved {
        ui.put(
            body,
            Label::new(RichText::new("Resolve this conflict to review the result.").color(MUTED)),
        );
        return;
    }
    if let Some(images) = &c.images {
        let mut preview = pane(ui, body.shrink(8.), "working images");
        images.show(&mut preview, ui.id().with((&path, side)), &mut c.image_zoom);
        return;
    }
    if let Some(note) = diff.notice.as_ref() {
        let msg = if saved && conflict && note.starts_with("No text changes") {
            "The saved result matches the current file. Stage it to confirm the resolution."
        } else {
            note
        };
        let height = ui
            .painter()
            .layout(
                msg.into(),
                FontId::proportional(13.),
                MUTED,
                (body.width() - 24.).max(40.),
            )
            .size()
            .y
            + 22.;
        let (notice, remaining) = body.split_top_bottom_at_y(body.top() + height);
        ui.put(
            notice.shrink(10.),
            Label::new(RichText::new(msg).size(13.).color(MUTED)).wrap(),
        );
        body = remaining;
    }
    if diff.lines.is_empty() || body.height() <= 0. {
        return;
    }
    let mut patch = pane(ui, body, "lines");
    let target = c.layout.find.bar(
        &mut patch,
        Id::new(("working diff", &path, side)),
        "Find in diff",
        diff.lines.iter().map(|line| line.text.as_str()),
    );
    body = patch.available_rect_before_wrap();
    if !body.is_positive() {
        return;
    }
    let char_width = patch.fonts_mut(|f| f.glyph_width(&FontId::monospace(13.), 'M'));
    let layout = &mut c.layout;
    layout.explicit = interactive && session.workspace.prefs.explicit_line_actions;
    let narrow = body.width() < 500.;
    let reserved = if layout.explicit {
        ACTION_WIDTH + if narrow { 106. } else { 134. }
    } else if narrow {
        119.
    } else {
        154.
    };
    let columns = ((body.width() - reserved) / char_width).max(4.) as usize;
    let measured = layout.columns != columns;
    layout.measure(diff, columns);
    let mut scroll = ScrollArea::vertical()
        .id_salt(("patch", &session.repo.root, &path, side))
        .min_scrolled_height(0.)
        .auto_shrink(false);
    let mut focus = None;
    if measured
        && let Some(anchor) = layout.edit.take().or(layout.visible)
        && let Some(i) = anchor.nearest(&layout.rows)
    {
        let row = &layout.rows[i];
        let offset = anchor
            .offset
            .min((body.height() - row.height.min(36.)).max(0.));
        scroll = scroll.vertical_scroll_offset(
            (row.y - offset).clamp(0., (layout.height - body.height()).max(0.)),
        );
        if anchor.keyboard && row.choice.is_some() {
            focus = Some(i);
        }
    }
    if let Some(hit) = target
        && let Some(row) = layout.rows.get(hit.row)
    {
        let text = &diff.lines[hit.row].text;
        let code = text.strip_prefix([' ', '+', '-']).unwrap_or(text);
        let subrow = wrapped(code, columns)
            .take_while(|(start, _)| *start <= hit.start.saturating_sub(text.len() - code.len()))
            .count()
            .saturating_sub(1);
        scroll = scroll
            .vertical_scroll_offset((row.y + subrow as f32 * 20. - body.height() * 0.4).max(0.));
    }
    scroll.show_viewport(&mut patch, |ui, viewport| {
        ui.set_min_size(vec2(ui.available_width(), layout.height));
        layout
            .selection
            .begin(ui, body, ui.id().with("selection"), diff.lines.len(), |i| {
                Some(&diff.lines[i].text)
            });
        let origin = ui.min_rect().min;
        let midpoint = (viewport.top() + viewport.bottom().min(layout.height)) * 0.5;
        let center = layout.rows.partition_point(|r| r.y + r.height < midpoint);
        layout.visible = layout
            .rows
            .get(center)
            .map(|row| Anchor::new(row, side, viewport.top()));
        if let Some(i) = focus {
            ui.memory_mut(|m| m.request_focus(ui.id().with(i)));
        }
        let first = layout
            .rows
            .partition_point(|r| r.y + r.height < viewport.top() - 60.);
        for i in first..layout.rows.len() {
            let row = &layout.rows[i];
            if row.y > viewport.bottom() + 60. {
                break;
            }
            let r = Rect::from_min_size(
                origin + vec2(0., row.y),
                vec2(ui.available_width(), row.height),
            );
            if line(ui, r, layout, i, diff, c.discard_mode, interactive)
                && let Some(choice) = diff.lines[i].selection
                // Focus follows a keyboard action after refresh. Repeating
                // the held key must not also move the next change.
                && !ui.input(|input| {
                    input.events.iter().any(|event| {
                        matches!(
                            event,
                            Event::Key {
                                key: Key::Space | Key::Enter,
                                pressed: true,
                                repeat: true,
                                ..
                            }
                        )
                    })
                })
            {
                if c.discard_mode {
                    session.branches.edit = Some(EditReview::discard(diff.clone(), Some(choice)));
                    continue;
                }
                let mut anchor = Anchor::new(&layout.rows[i], side, viewport.top());
                anchor.kind = Some(choice);
                anchor.keyboard =
                    ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
                layout.edit = Some(anchor);
                session.branches.request = Some(Request::Changes(Box::new(Write::Partial(
                    diff.clone(),
                    choice,
                ))));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapped_rows_keep_character_offsets_and_whole_tabs() {
        let rows: Vec<_> = wrapped("café\t雪", 6).collect();
        assert_eq!(rows, [(0, "café"), (4, "\t雪")]);
        assert_eq!(wrapped("", 12).count(), 1);
    }

    #[test]
    fn anchor_tracks_worktree_when_staging_and_head_when_unstaging() {
        let row = |old, new, choice| Row {
            cursors: [old, new],
            choice,
            y: 700.,
            height: 26.,
            old,
            new,
        };
        let clicked = row(100, 300, Some(StageSelection::Line(42)));
        let rows = [
            row(99, 99, Some(StageSelection::Line(1))),
            row(100, 300, None),
            row(275, 301, Some(StageSelection::Line(20))),
            row(400, 500, Some(StageSelection::Line(28))),
        ];
        for (side, expected) in [(Unstaged, 2), (Staged, 0)] {
            let mut anchor = Anchor::new(&clicked, side, 610.);
            assert_eq!(anchor.offset, 90.);
            assert_eq!(anchor.nearest(&rows), Some(1));
            anchor.kind = clicked.choice;
            assert_eq!(anchor.nearest(&rows), Some(expected));
        }
    }

    #[test]
    fn disappearing_hunk_prefers_a_nearby_hunk_header() {
        let header = |n| Row {
            cursors: [n, n],
            choice: Some(StageSelection::Hunk(n)),
            y: 80.,
            height: 37.,
            old: 0,
            new: 0,
        };
        let old = header(245);
        let mut anchor = Anchor::new(&old, Unstaged, 30.);
        anchor.kind = old.choice;
        let nearby_line = Row {
            choice: Some(StageSelection::Line(244)),
            ..header(244)
        };
        assert_eq!(
            anchor.nearest(&[header(50), nearby_line, header(285)]),
            Some(2)
        );
        assert_eq!(anchor.nearest(&[]), None);
    }

    #[test]
    fn ranges_cover_deleted_and_added_files_and_omitted_counts() {
        assert_eq!(number(Some("-0,0")), 0);
        assert_eq!(number(Some("+14")), 14);
        assert_eq!(number(Some("-735,7")), 735);
    }
}
