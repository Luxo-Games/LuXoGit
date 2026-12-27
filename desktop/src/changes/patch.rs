//! Working-patch rows retain the indices of Git's original comparison.
//! One interaction covers every visual line of a long wrapped addition.
use super::*;

#[derive(Default)]
pub(super) struct Layout {
    rows: Vec<Row>,
    columns: usize,
    height: f32,
}

struct Row {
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

impl Layout {
    pub(super) fn clear(&mut self) {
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
                let len = line
                    .text
                    .chars()
                    .skip(1)
                    .map(|c| if c == '\t' { 4 } else { 1 })
                    .sum::<usize>();
                26. + len.div_ceil(columns).saturating_sub(1) as f32 * 20.
            };
            self.rows.push(Row {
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

fn hunk(ui: &mut Ui, r: Rect, side: ChangeSide, range: &str, index: usize, enabled: bool) -> bool {
    let p = ui.painter();
    p.rect_filled(r, 0, Color32::from_rgb(30, 41, 54));
    let line = Color32::from_rgb(41, 56, 73);
    p.hline(r.x_range(), r.top() + 0.5, (1., line));
    p.hline(r.x_range(), r.bottom() - 0.5, (1., line));
    let width = if side == Staged { 118. } else { 103. };
    let button = Rect::from_center_size(
        pos2(r.right() - 11. - width / 2., r.center().y),
        vec2(width, 27.),
    );
    text(
        p,
        r.left() + 16.,
        r.center().y,
        if enabled {
            button.left() - r.left() - 24.
        } else {
            r.width() - 30.
        },
        range,
        FontId::monospace(12.),
        Color32::from_rgb(158, 188, 215),
    );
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
    let ink = Color32::from_rgb(188, 225, 255);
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
    let caption = format!("{} hunk", verb(side));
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

fn line(ui: &mut Ui, r: Rect, row: &Row, index: usize, diff: &WorkingDiff, columns: usize) -> bool {
    let line = &diff.lines[index];
    let enabled = line.selection.is_some();
    let code = line.text.as_bytes().first();
    let side = diff.side;
    if code == Some(&b'@') {
        return hunk(ui, r, side, &line.text, index, enabled);
    }
    let hit = ui.interact(
        r,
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
    let content = line.text[sign.len()..].replace('\t', "    ");
    let mut chars = content.chars();
    let font = FontId::monospace(13.);
    let start = split + if narrow { 20. } else { 26. };
    let offset = if narrow { 4. } else { 7. };
    let rows = 1 + ((row.height - 26.) / 20.) as usize;
    for n in 0..rows {
        let cy = center + n as f32 * 20.;
        if cy + 11. < ui.clip_rect().top() {
            chars.by_ref().take(columns).for_each(drop);
            continue;
        }
        if cy - 11. > ui.clip_rect().bottom() {
            break;
        }
        let value = chars.by_ref().take(columns).collect::<String>();
        if n == 0 && !sign.is_empty() {
            let mut job = text::LayoutJob::default();
            let style = TextFormat::simple(font.clone(), color);
            job.append(sign, 0., style.clone());
            job.append(&value, start - split - offset - 8., style);
            let galley = ui.painter().layout_job(job);
            p.galley(
                pos2(split + offset, cy - galley.size().y * 0.5),
                galley,
                color,
            );
        } else {
            p.text(
                pos2(start, cy),
                Align2::LEFT_CENTER,
                value,
                font.clone(),
                color,
            );
        }
    }
    if !enabled {
        return false;
    }
    arrow(
        p,
        r.right_center() - vec2(if narrow { 16. } else { 22. }, 0.),
        side,
        if hot { TEAL } else { ink.gamma_multiply(0.7) },
    );
    let description = format!(
        "{} {} line {}",
        verb(side),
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
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(description)
        .clicked()
}

pub(super) fn show(ui: &mut Ui, session: &mut Session) {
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
    let p = ui.painter();
    let y = head.center().y;
    if c.diff.is_some() && c.additions + c.deletions > 0 {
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
    let char_width = patch.fonts_mut(|f| f.glyph_width(&FontId::monospace(13.), 'M'));
    let columns = ((body.width() - if body.width() < 500. { 119. } else { 154. }) / char_width)
        .max(12.) as usize;
    let layout = &mut c.layout;
    layout.measure(diff, columns);
    ScrollArea::vertical()
        .id_salt(("patch", &path))
        .min_scrolled_height(0.)
        .auto_shrink(false)
        .show_viewport(&mut patch, |ui, viewport| {
            ui.set_min_size(vec2(ui.available_width(), layout.height));
            let origin = ui.min_rect().min;
            let first = layout
                .rows
                .partition_point(|r| r.y + r.height < viewport.top() - 60.);
            for (i, row) in layout.rows.iter().enumerate().skip(first) {
                if row.y > viewport.bottom() + 60. {
                    break;
                }
                let r = Rect::from_min_size(
                    origin + vec2(0., row.y),
                    vec2(ui.available_width(), row.height),
                );
                if line(ui, r, row, i, diff, columns)
                    && let Some(choice) = diff.lines[i].selection
                {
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
    fn ranges_cover_deleted_and_added_files_and_omitted_counts() {
        assert_eq!(number(Some("-0,0")), 0);
        assert_eq!(number(Some("+14")), 14);
        assert_eq!(number(Some("-735,7")), 735);
    }
}
