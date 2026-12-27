use crate::{
    session::{Entry, Session},
    theme::*,
};
use chrono::{DateTime, Local, Utc};
use eframe::egui::*;
use luxogit_core::{Ref, RefKind, graph::Row};
use std::time::Duration;

pub struct Spacing {
    pub row: f32,
    pub lane: f32,
}

impl Default for Spacing {
    fn default() -> Self {
        Self {
            row: 24.0,
            lane: 29.0,
        }
    }
}

fn hybrid(date: Option<i64>, now: i64) -> String {
    let Some(t) = date else {
        return "Unknown".into();
    };
    let elapsed = now - t;
    if elapsed >= 7 * 86400 {
        return DateTime::from_timestamp(t, 0)
            .map(|dt| {
                dt.with_timezone(&Local)
                    .format("%d.%m.%Y %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "Unknown".into());
    }
    let age = elapsed.abs();
    let (n, unit) = match age {
        0..60 => return "just now".into(),
        60..3600 => (age / 60, "minute"),
        3600..86400 => (age / 3600, "hour"),
        _ => (age / 86400, "day"),
    };
    let unit = format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    if elapsed < 0 {
        format!("in {unit}")
    } else {
        format!("{unit} ago")
    }
}

fn lane_color(lane: usize) -> Color32 {
    const COLORS: [Color32; 6] = [GREEN, BLUE, LIME, CORAL, AMBER, TEAL];
    COLORS[lane % COLORS.len()]
}

/// Two rounded corners keep a fork and a join on the same row distinct.
fn turn(p: &Painter, from: Pos2, to: Pos2, color: Color32) {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let r = 5.0_f32.min(dy.abs() * 0.4).min(dx.abs() * 0.25);
    let mid = (from.y + to.y) * 0.5;
    let mut points = vec![from];
    for step in 0..=6 {
        let a = std::f32::consts::FRAC_PI_2 * step as f32 / 6.0;
        points.push(pos2(
            from.x + dx.signum() * r * (1.0 - a.cos()),
            mid - dy.signum() * r * (1.0 - a.sin()),
        ));
    }
    for step in 0..=6 {
        let a = std::f32::consts::FRAC_PI_2 * step as f32 / 6.0;
        points.push(pos2(
            to.x - dx.signum() * r * (1.0 - a.sin()),
            mid + dy.signum() * r * (1.0 - a.cos()),
        ));
    }
    points.push(to);
    p.add(Shape::line(points, Stroke::new(2.0_f32, color)));
}

fn draw_lanes(p: &Painter, rect: Rect, first: f32, gap: f32, row: &Row, head: bool) {
    let x = |lane: usize| first + lane as f32 * gap;
    let center = pos2(x(row.lane), rect.center().y);
    for &lane in &row.incoming {
        let start = pos2(x(lane), rect.top() - 0.5);
        let color = lane_color(lane);
        if row.joins.contains(&lane) {
            turn(p, start, center, color);
        } else {
            let end = if lane == row.lane {
                center
            } else {
                pos2(start.x, rect.bottom() + 0.5)
            };
            p.line_segment([start, end], (2.0, color));
        }
    }
    for &lane in &row.parents {
        let end = pos2(x(lane), rect.bottom() + 0.5);
        if lane == row.lane {
            p.line_segment([center, end], (2.0, lane_color(lane)));
        } else {
            turn(p, end, center, lane_color(lane));
        }
    }
    let color = if head { GREEN } else { lane_color(row.lane) };
    p.circle_filled(center, 6.0, CANVAS);
    if head {
        p.circle_stroke(center, 7.1, (1.5, GREEN));
    }
    if row.parents.len() > 1 {
        p.circle_stroke(center, 4.1, (2.0, color));
    } else {
        p.circle_filled(center, 4.4, color);
    }
}

fn symbol(p: &Painter, center: Pos2, kind: RefKind, color: Color32) {
    let stroke = Stroke::new(1.3_f32, color);
    match kind {
        RefKind::Local => {
            p.rect_stroke(
                Rect::from_center_size(center - vec2(0.0, 1.0), vec2(12.0, 8.0)),
                1,
                stroke,
                StrokeKind::Middle,
            );
            p.line_segment([center + vec2(-7.0, 5.0), center + vec2(7.0, 5.0)], stroke);
        }
        RefKind::Remote => {
            p.circle_stroke(center, 6.3, stroke);
            p.add(Shape::ellipse_stroke(center, vec2(2.7, 6.3), stroke));
            p.line_segment([center - vec2(6.0, 0.0), center + vec2(6.0, 0.0)], stroke);
        }
        RefKind::Tag => {
            p.text(
                center,
                Align2::CENTER_CENTER,
                "#",
                FontId::monospace(14.0),
                color,
            );
        }
    }
}

fn reference(ui: &mut Ui, r: &Ref, checked: bool, paired: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let p = ui.painter();
    let color = if checked { GREEN } else { TEXT };
    if response.hovered() || response.has_focus() {
        p.rect_filled(rect, 4, LINE);
    }
    symbol(p, rect.left_center() + vec2(13.0, 0.0), r.kind, color);
    let mut left = rect.left() + 28.0;
    if paired {
        symbol(p, pos2(left + 5.0, rect.center().y), RefKind::Remote, color);
        left += 18.0;
    }
    if checked {
        checkmark(p, rect.right_center() - vec2(12.0, 0.0));
    }
    text(
        p,
        left,
        rect.center().y,
        rect.right() - left - 22.0,
        r.short(),
        FontId::proportional(14.0),
        color,
    );
    let mut tooltip = r.name.clone();
    if let Some(upstream) = &r.upstream {
        tooltip.push_str(&format!("\nTracks {upstream}"));
    }
    if checked {
        tooltip.push_str("\nChecked out");
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
        .clicked()
}

fn paired(session: &Session, local: &Ref) -> bool {
    local.kind == RefKind::Local
        && local.upstream.as_ref().is_some_and(|upstream| {
            session.tips[&local.tip].iter().any(|&i| {
                let other = &session.repo.refs[i];
                other.kind == RefKind::Remote && other.name == *upstream
            })
        })
}

pub fn sidebar(ui: &mut Ui, session: &mut Session) {
    let mut jump = None;
    ui.add_space(6.0);
    ui.label(RichText::new("Repository").strong().size(16.0));
    ui.add_space(4.0);
    ui.separator();
    ScrollArea::vertical().id_salt("refs").show(ui, |ui| {
        for (kind, title) in [
            (RefKind::Local, "Local branches"),
            (RefKind::Remote, "Remotes"),
            (RefKind::Tag, "Tags"),
        ] {
            let refs = &session.repo.refs;
            let start = refs.partition_point(|r| r.kind < kind);
            let end = refs.partition_point(|r| r.kind <= kind);
            if start == end {
                continue;
            }
            ui.add_space(6.0);
            CollapsingHeader::new(RichText::new(format!("{title}   {}", end - start)).color(MUTED))
                .default_open(kind != RefKind::Tag)
                .show_unindented(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for r in &refs[start..end] {
                        let current = Some(&r.name) == session.repo.branch.as_ref();
                        if reference(ui, r, current, paired(session, r)) {
                            jump = Some(r.tip.clone());
                        }
                    }
                });
        }
    });
    if let Some(id) = jump {
        session.seek(ui.ctx(), id, true);
    }
}

struct Columns {
    first_lane: f32,
    subject: f32,
    subject_end: f32,
    author: Option<f32>,
    hash: Option<f32>,
    date: Option<f32>,
}

impl Columns {
    fn new(left: f32, width: f32, lanes: f32) -> Self {
        let first_lane = left + if width - lanes > 750.0 { 204.0 } else { 152.0 };
        let subject = first_lane + lanes + 24.0;
        let mut right = left + width - 10.0;
        let space = right - subject;
        let compact = space < 600.0;
        let date = (space > 405.0).then(|| {
            right -= if compact { 128.0 } else { 153.0 };
            right
        });
        let hash = (space > 470.0).then(|| {
            right -= if compact { 88.0 } else { 98.0 };
            right
        });
        let author = (space > 285.0).then(|| {
            right -= if compact { 105.0 } else { 148.0 };
            right
        });
        Self {
            first_lane,
            subject,
            subject_end: right - 12.0,
            author,
            hash,
            date,
        }
    }

    fn header(&self, p: &Painter, rect: Rect) {
        p.rect_filled(rect, 0, PANEL);
        p.hline(rect.x_range(), rect.bottom(), (1.0, LINE));
        for (left, title) in [
            (Some(rect.left() + 16.0), "All branches"),
            (Some(self.subject), "Subject"),
            (self.author, "Author"),
            (self.hash, "Commit ID"),
            (self.date, "Date"),
        ] {
            if let Some(x) = left {
                let y = rect.center().y;
                if x > rect.left() + 20.0 {
                    p.vline(x - 9.0, y - 7.0..=y + 7.0, (1.0, LINE));
                }
                p.text(
                    pos2(x, y),
                    Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(14.0),
                    MUTED,
                );
            }
        }
    }

    fn cells(&self, p: &Painter, y: f32, entry: &Entry, now: i64) {
        let commit = &entry.commit;
        let subject = if commit.subject.is_empty() {
            "(no subject)"
        } else {
            &commit.subject
        };
        text(
            p,
            self.subject,
            y,
            self.subject_end - self.subject,
            subject,
            FontId::proportional(15.0),
            TEXT,
        );
        if let Some(x) = self.author {
            let initials: String = commit
                .author
                .split_whitespace()
                .take(2)
                .filter_map(|s| s.chars().next())
                .collect();
            p.circle_filled(pos2(x + 9.0, y), 9.0, Color32::from_rgb(41, 74, 88));
            p.text(
                pos2(x + 9.0, y),
                Align2::CENTER_CENTER,
                initials,
                FontId::proportional(10.0),
                TEAL,
            );
            text(
                p,
                x + 24.0,
                y,
                self.hash.or(self.date).map_or(65.0, |next| next - x - 40.0),
                &commit.author,
                FontId::proportional(14.0),
                TEXT,
            );
        }
        if let Some(x) = self.hash {
            text(
                p,
                x,
                y,
                88.0,
                &commit.id[..8],
                FontId::monospace(13.0),
                MUTED,
            );
        }
        if let Some(x) = self.date {
            let date = DateTime::parse_from_rfc3339(&commit.committed)
                .ok()
                .map(|t| t.timestamp());
            text(
                p,
                x,
                y,
                145.0,
                &hybrid(date, now),
                FontId::proportional(14.0),
                MUTED,
            );
        }
    }

    fn labels(&self, p: &Painter, rect: Rect, session: &Session, entry: &Entry, head: bool) {
        let tips = session
            .tips
            .get(&entry.commit.id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let detached = head && session.repo.branch.is_none();
        if tips.is_empty() && !detached {
            return;
        }
        let y = rect.center().y;
        let mut x = self.first_lane - 17.0;
        let color = if head {
            GREEN
        } else {
            lane_color(entry.row.lane)
        };
        let mut label = "HEAD".to_string();
        let mut kind = None;
        let mut dual = false;
        let mut extra = tips.len();
        if !detached {
            let r = &session.repo.refs[tips[0]];
            kind = Some(r.kind);
            dual = paired(session, r);
            label = r.short().to_owned();
            extra -= 1 + usize::from(dual);
        }
        let badge = if head && !detached { 20.0 } else { 0.0 };
        let icons = if dual {
            36.0
        } else if kind.is_some() {
            18.0
        } else {
            0.0
        };
        let extra_space = if extra > 0 { 33.0 } else { 0.0 };
        let font = FontId::proportional(13.5);
        let width = (p
            .layout_no_wrap(label.clone(), font.clone(), color)
            .size()
            .x
            + icons
            + badge
            + 14.0)
            .min(x - rect.left() - 6.0 - extra_space);
        p.hline(
            x..=self.first_lane - 8.0,
            y,
            (1.0, color.gamma_multiply(0.55)),
        );
        x -= width;
        let pill = Rect::from_min_size(pos2(x, y - 10.0), vec2(width, 20.0));
        p.rect_filled(pill, 4, color.gamma_multiply(0.18));
        if extra > 0 {
            p.text(
                pos2(x - 4.0, y),
                Align2::RIGHT_CENTER,
                format!("+{extra}"),
                FontId::proportional(12.0),
                MUTED,
            );
        }
        if let Some(k) = kind {
            symbol(p, pos2(x + 13.0, y), k, color);
        }
        if dual {
            symbol(p, pos2(x + 31.0, y), RefKind::Remote, color);
        }
        text(
            p,
            x + icons + 7.0,
            y,
            width - icons - badge - 13.0,
            &label,
            font,
            color,
        );
        if badge > 0.0 {
            checkmark(p, pill.right_center() - vec2(12.0, 0.0));
        }
    }
}

pub fn graph(ui: &mut Ui, session: &mut Session, spacing: &Spacing) {
    if session.entries.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(90.0);
            ui.heading("No commits yet");
            ui.colored_label(MUTED, "Create the first commit in Git, then refresh.");
        });
        return;
    }
    let now = Utc::now().timestamp();
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    ui.spacing_mut().item_spacing.y = 0.0;
    let lanes = (session.lane_count - 1) as f32 * spacing.lane;
    let width = ui.available_width().max(lanes + 360.0);
    let mut selected = None;
    let mut next = false;
    ScrollArea::horizontal()
        .id_salt("graph_x")
        .auto_shrink(false)
        .show(ui, |ui| {
            let (header, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
            let columns = Columns::new(header.left(), width, lanes);
            columns.header(ui.painter(), header);
            let area = ScrollArea::vertical()
                .id_salt(("history", &session.repo.root))
                .auto_shrink(false);
            if let Some(i) = session.scroll_to.take() {
                let visible = ui.available_height() / spacing.row;
                let index = i as f32;
                if index < session.top || index + 1.0 > session.top + visible {
                    session.top = (index - visible * 0.4).max(0.0);
                }
            }
            let output = area
                .vertical_scroll_offset(session.top * spacing.row)
                .show_rows(ui, spacing.row, session.entries.len(), |ui, range| {
                    next = range.end + 30 >= session.entries.len();
                    for index in range {
                        let entry = &session.entries[index];
                        let head = session.repo.head.as_ref() == Some(&entry.commit.id);
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(width, spacing.row), Sense::click());
                        let p = ui.painter();
                        if session.selected == Some(index) {
                            p.rect_filled(rect, 0, SELECTED);
                            p.vline(rect.left() + 1.5, rect.y_range(), (3.0, BLUE));
                        } else if response.hovered() {
                            p.rect_filled(rect, 0, TOOLBAR);
                        }
                        columns.labels(p, rect, session, entry, head);
                        draw_lanes(p, rect, columns.first_lane, spacing.lane, &entry.row, head);
                        columns.cells(p, rect.center().y, entry, now);
                        let response = response
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_ui(|ui| {
                                ui.set_max_width(480.0);
                                ui.label(&entry.commit.subject);
                                ui.colored_label(
                                    MUTED,
                                    format!("{} · {}", entry.commit.author, entry.commit.committed),
                                );
                                ui.monospace(&entry.commit.id);
                                if let Some(tips) = session.tips.get(&entry.commit.id) {
                                    for &i in tips {
                                        ui.colored_label(TEAL, &session.repo.refs[i].name);
                                    }
                                }
                            });
                        if response.clicked() {
                            selected = Some(index);
                        }
                    }
                });
            session.top = output.state.offset.y / spacing.row;
        });
    if next {
        session.load_more(ui.ctx());
    }
    if let Some(index) = selected {
        session.select(ui.ctx(), index, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hybrid_uses_elapsed_time_before_rounding() {
        let now = 1768041420;
        assert_eq!(hybrid(None, now), "Unknown");
        assert_eq!(hybrid(Some(now - 60), now), "1 minute ago");
        assert_eq!(hybrid(Some(now - 7380), now), "2 hours ago");
        assert_eq!(hybrid(Some(now + 120), now), "in 2 minutes");
        assert_eq!(hybrid(Some(now - 604799), now), "6 days ago");
        let boundary = DateTime::from_timestamp(now - 604800, 0)
            .unwrap()
            .with_timezone(&Local);
        assert_eq!(
            hybrid(Some(now - 604800), now),
            boundary.format("%d.%m.%Y %H:%M").to_string()
        );
    }
}
