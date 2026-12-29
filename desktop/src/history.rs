use crate::{
    columns::Grid,
    icons, lanes,
    session::{Entry, Session},
    settings::Settings,
    theme::*,
};
use chrono::Utc;
use eframe::egui::*;
use luxogit_core::{Ref, RefKind};
use std::time::Duration;

fn symbol(p: &Painter, center: Pos2, kind: RefKind, color: Color32, owner: Option<TextureId>) {
    match kind {
        RefKind::Local => icons::draw(p, "Local", center, 16., color),
        RefKind::Remote => owners::paint(p, owner, center, 16., color),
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

pub mod owners;
mod tracking;

fn reference(ui: &mut Ui, rect: Rect, r: &Ref, style: Pill, label: &str) -> Response {
    let checked = style.checked;
    let response = ui.interact(rect, ui.id().with(&r.name), Sense::click_and_drag());
    let p = ui.painter();
    let color = if checked { INK } else { TEXT };
    if response.hovered() || response.has_focus() {
        p.rect_filled(rect, 4, LINE);
    }
    if r.kind == RefKind::Tag {
        symbol(p, rect.left_center() + vec2(20., 0.), r.kind, color, None);
    } else if r.kind == RefKind::Remote {
        owners::paint(
            p,
            style.owner,
            rect.left_center() + vec2(21., 0.),
            19.,
            color,
        );
    } else {
        icons::draw(p, "Local", rect.left_center() + vec2(21., 0.), 19., color);
        if style.dual {
            owners::paint(
                p,
                style.owner,
                rect.left_center() + vec2(42., 0.),
                18.,
                color,
            );
        }
    }
    let left = rect.left() + if style.dual { 60. } else { 40. };
    if checked {
        checkmark(p, rect.right_center() - vec2(12.0, 0.0));
    }
    text(
        p,
        left,
        rect.center().y,
        rect.right() - left - if checked { 21. } else { 3. },
        label,
        if checked {
            bold(13.5)
        } else {
            FontId::proportional(13.5)
        },
        color,
    );
    response
}

fn edge_scroll(ui: &Ui) {
    if let Some(pos) = ui.ctx().pointer_interact_pos() {
        let area = ui.clip_rect();
        if area.contains(pos) {
            let edge = (pos.y - area.top() < 24.0) as i32 - (area.bottom() - pos.y < 24.0) as i32;
            if edge != 0 {
                ui.scroll_with_delta(vec2(
                    0.0,
                    edge as f32 * ui.input(|i| i.stable_dt.min(0.05)) * 220.0,
                ));
                ui.ctx().request_repaint();
            }
        }
    }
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

fn navigation(ui: &mut Ui, icon: &str, title: &str, active: bool) -> Response {
    let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 35.), Sense::click());
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), title));
    let p = ui.painter();
    if active || hit.hovered() || hit.has_focus() {
        p.rect_filled(
            rect,
            5,
            if active {
                Color32::from_rgb(36, 50, 62)
            } else {
                TOOLBAR
            },
        );
    }
    let ink = if icon == "Tools" { MUTED } else { TEXT };
    icons::draw(
        p,
        icon,
        rect.left_center() + vec2(18., 0.),
        19.,
        if active { TEAL } else { ink },
    );
    text(
        p,
        rect.left() + 37.,
        rect.center().y,
        rect.width() - 40.,
        title,
        if active {
            bold(13.5)
        } else {
            FontId::proportional(13.5)
        },
        if active { INK } else { ink },
    );
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

fn section(ui: &mut Ui, session: &mut Session, label: &str, open: bool, remote: bool) -> bool {
    let id = ui.id().with(("section", remote, label));
    let toggled = &mut session.workspace.toggled;
    let remote_key;
    let key = if remote {
        remote_key = format!("remote/{label}");
        &remote_key
    } else {
        label
    };
    let mut expanded = open ^ toggled.contains(key);
    let (_, mut rect) = ui.allocate_space(vec2(ui.available_width(), 34.));
    if remote {
        rect.max.x -= 27.;
    }
    let hit = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if hit.clicked() {
        expanded = !expanded;
        if !toggled.remove(key) {
            toggled.insert(key.to_owned());
        }
    }
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    if hit.hovered() || hit.has_focus() {
        ui.painter().rect_filled(rect, 4, TOOLBAR);
    }
    let arrow = if remote {
        rect.right_center() - vec2(10., 0.)
    } else {
        rect.left_center() + vec2(12., 1.)
    };
    icons::paint(
        ui,
        if expanded { "Down" } else { "Chevron" },
        arrow,
        12.,
        MUTED,
    );
    if remote {
        owners::header(ui, &hit, rect, session, label);
        text(
            ui.painter(),
            rect.left() + 40.,
            rect.center().y,
            rect.width() - 61.,
            label,
            FontId::proportional(13.5),
            TEXT,
        );
    } else {
        text(
            ui.painter(),
            rect.left() + 24.,
            rect.center().y,
            rect.width() - 26.,
            label,
            bold(if ui.ctx().content_rect().width() >= 1320. {
                14.
            } else {
                12.
            }),
            MUTED,
        );
    }
    expanded
}

// Keep one scroll area for the entire rail, laying out only visible names.
fn ref_rows(
    ui: &mut Ui,
    session: &mut Session,
    start: usize,
    end: usize,
    remote: bool,
) -> Option<String> {
    let pitch = if ui.ctx().content_rect().width() >= 1320. {
        40.
    } else {
        37.
    };
    let (_, block) = ui.allocate_space(vec2(ui.available_width(), (end - start) as f32 * pitch));
    let clip = ui.clip_rect();
    let first = ((clip.top() - block.top()) / pitch).floor() as usize;
    let last = ((clip.bottom() - block.top()) / pitch).ceil() as usize;
    let mut jump = None;
    for i in first..last.min(end - start) {
        let r = &session.repo.refs[start + i];
        let mut rect = Rect::from_min_size(
            block.min + vec2(0., i as f32 * pitch),
            vec2(block.width(), pitch - 2.),
        );
        let mut label = r.short();
        if remote {
            rect.min.x += 10.;
            label = label.split_once('/').map_or(label, |(_, name)| name);
        }
        let current = Some(&r.name) == session.repo.branch.as_ref();
        let dual = paired(session, r);
        let style = Pill {
            kind: Some(r.kind),
            owner: owners::for_ref(ui.ctx(), &session.repo.root, &session.sync, r, dual),
            dual,
            checked: current,
            color: if current { GREEN } else { BLUE },
        };
        let response = tracking::describe(
            reference(ui, rect, r, style, label),
            &session.repo,
            r,
            current,
            style.dual,
            style.owner,
        );
        session
            .branches
            .reference(ui, &session.repo, r, &response, style);
        if session.branches.inspect_click(&response, r, current) {
            jump = Some(r.tip.clone());
        }
    }
    jump
}

pub fn sidebar(ui: &mut Ui, session: &mut Session) {
    let mut jump = None;
    let wide = ui.ctx().content_rect().width() >= 1320.;
    ui.spacing_mut().item_spacing.y = if wide { 5. } else { 2. };
    ui.add_space(7.);
    if navigation(ui, "History", "History", !session.changes.open).clicked() {
        session.changes.open = false;
    }
    let count = session.changes.counts().map_or(0, |(n, _)| n);
    let changes = if count == 0 {
        "Changes".to_owned()
    } else {
        format!("Changes · {count}")
    };
    if navigation(ui, "Changes", &changes, session.changes.open).clicked() {
        session.changes.open = true;
        if session.has_changes_row() {
            session.reveal_changes();
        }
    }
    let available = (ui.available_height() - 40.).max(60.);
    ScrollArea::vertical()
        .id_salt("refs")
        .auto_shrink([false, false])
        .max_height(available)
        .show(ui, |ui| {
            if session.branches.dragging() {
                edge_scroll(ui);
            }
            for (kind, title) in [
                (RefKind::Local, "Local branches"),
                (RefKind::Remote, "Remotes"),
                (RefKind::Tag, "Tags"),
            ] {
                ui.add_space(if wide { 25. } else { 15. });
                if !section(ui, session, title, kind != RefKind::Tag, false) {
                    continue;
                }
                let mut start = session.repo.refs.partition_point(|r| r.kind < kind);
                let end = session.repo.refs.partition_point(|r| r.kind <= kind);
                if start == end {
                    ui.label(
                        RichText::new(format!("      No {}", title.to_lowercase()))
                            .size(12.)
                            .color(MUTED),
                    );
                } else if kind == RefKind::Remote {
                    let repo = session.repo.clone();
                    while start < end {
                        let refs = &repo.refs[start..end];
                        let remote = refs[0].short().split('/').next().unwrap_or_default();
                        let next = start
                            + refs.partition_point(|r| r.short().split('/').next() == Some(remote));
                        if section(ui, session, remote, false, true) {
                            jump = ref_rows(ui, session, start, next, true).or(jump.take());
                        }
                        start = next;
                    }
                } else {
                    jump = ref_rows(ui, session, start, end, false).or(jump.take());
                }
            }
            ui.add_space(if wide { 25. } else { 15. });
            if section(ui, session, "Stashes", false, false) {
                session.stash.sidebar(ui, &session.repo);
            }
        });
    if navigation(ui, "Tools", "Settings", false).clicked() {
        session.workspace.open_settings = true;
    }
    if let Some(id) = jump {
        session.follow(ui.ctx(), id);
    }
}

/// Shared by graph references and the paint-only copy carried by the pointer.
#[derive(Clone, Copy)]
pub struct Pill {
    pub kind: Option<RefKind>,
    pub owner: Option<TextureId>,
    pub dual: bool,
    pub checked: bool,
    pub color: Color32,
}

impl Pill {
    fn font(p: &Painter) -> FontId {
        bold(if p.ctx().content_rect().width() >= 1320. {
            14.
        } else {
            12.
        })
    }

    fn icons(self) -> f32 {
        if self.dual {
            36.0
        } else if self.kind.is_some() {
            18.0
        } else {
            0.0
        }
    }

    fn badge(self) -> f32 {
        if self.checked { 16.0 } else { 0.0 }
    }

    pub fn width(self, p: &Painter, label: &str) -> f32 {
        p.layout_no_wrap(label.to_owned(), Self::font(p), self.color)
            .size()
            .x
            + self.icons()
            + self.badge()
            + 14.0
    }

    pub fn paint(self, p: &Painter, pill: Rect, label: &str) {
        let y = pill.center().y;
        let x = pill.left();
        p.rect_filled(pill, 4, self.color.gamma_multiply(0.12));
        if let Some(k) = self.kind {
            symbol(p, pos2(x + 13.0, y), k, self.color, self.owner);
        }
        if self.dual {
            symbol(
                p,
                pos2(x + 31.0, y),
                RefKind::Remote,
                self.color,
                self.owner,
            );
        }
        text(
            p,
            x + self.icons() + 7.0,
            y,
            pill.width() - self.icons() - self.badge() - 13.0,
            label,
            Self::font(p),
            self.color,
        );
        if self.checked {
            checkmark(p, pill.right_center() - vec2(12.0, 0.0));
        }
    }
}

#[derive(Default)]
struct Labels {
    primary: Option<(Rect, usize, Pill)>,
    more: Option<Rect>,
}

fn labels(
    first_lane: f32,
    node_x: f32,
    p: &Painter,
    rect: Rect,
    session: &Session,
    entry: &Entry,
    head: bool,
) -> Labels {
    let tips = session
        .tips
        .get(&entry.commit.id)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let detached = head && session.repo.branch.is_none();
    if tips.is_empty() && !detached {
        return Labels::default();
    }
    let y = rect.center().y;
    let mut x = first_lane - 17.0;
    let lane = lanes::color(entry.row.lane);
    let color = if head {
        if detached { AMBER } else { GREEN }
    } else {
        lane
    };
    p.hline(x..=node_x - 8.0, y, (1.0, color.gamma_multiply(0.55)));

    // Keep a branch at the same commit available for double-clicking.
    // Only the named pill is interactive. HEAD is a position marker.
    if detached {
        let marker = Pill {
            owner: None,
            kind: None,
            dual: false,
            checked: false,
            color: AMBER,
        };
        let width = marker.width(p, "HEAD");
        x -= width;
        marker.paint(
            p,
            Rect::from_min_size(pos2(x, y - 10.0), vec2(width, 20.0)),
            "HEAD",
        );
        x -= 5.0;
    }
    let Some(&index) = tips.first() else {
        return Labels::default();
    };
    let r = &session.repo.refs[index];
    let dual = paired(session, r);
    let extra = tips.len() - 1 - usize::from(dual);
    let style = Pill {
        owner: owners::for_ref(p.ctx(), &session.repo.root, &session.sync, r, dual),
        kind: Some(r.kind),
        dual,
        checked: head && !detached,
        color: if r.kind == RefKind::Remote {
            TEXT
        } else if detached {
            BLUE
        } else {
            color
        },
    };
    let count = |right: f32, n: usize| {
        let bounds = p.text(
            pos2(right - 4., y),
            Align2::RIGHT_CENTER,
            format!("+{n}"),
            FontId::proportional(12.),
            MUTED,
        );
        bounds.expand2(vec2(4., 2.))
    };
    let extra_space = if extra == 0 {
        0.
    } else {
        18. + extra.ilog10() as f32 * 7.
    };
    let mut label = r.short();
    let mut width = style.width(p, label);
    let room = x - rect.left() - 6.0 - extra_space;
    // Keep sibling branches distinguishable when a long common namespace
    // would otherwise consume most of a pill. Hover still shows the full ref.
    let abbreviated;
    if width > room
        && r.kind == RefKind::Local
        && let Some((prefix, leaf)) = label.rsplit_once('/')
        && prefix.chars().count() > 2
    {
        abbreviated = format!("…/{leaf}");
        label = &abbreviated;
        width = style.width(p, label);
    }
    let width = width.min(room);
    if width < style.icons() + 16.0 {
        return Labels {
            primary: None,
            more: Some(count(x, tips.len())),
        };
    }
    x -= width;
    let pill = Rect::from_min_size(pos2(x, y - 10.0), vec2(width, 20.0));
    style.paint(p, pill, label);
    Labels {
        primary: Some((pill, index, style)),
        more: (extra > 0).then(|| count(x, extra)),
    }
}

// The timeline handles arrow navigation in visual order, including rows
// whose nearest widget geometrically would be a reference or a header.
pub fn lock_graph_arrows(hit: &Response) {
    if hit.has_focus() {
        hit.ctx.memory_mut(|m| {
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
}

pub fn graph(ui: &mut Ui, session: &mut Session, settings: &mut Settings) {
    if session.entries.is_empty() {
        session.changes.row(
            ui,
            session.working_id(),
            ui.available_width(),
            settings.row_height(ui),
            ui.next_widget_position().x + 151.,
            ui.next_widget_position().x + 174.,
        );
        ui.vertical_centered(|ui| {
            ui.add_space(90.0);
            ui.heading("No commits yet");
            ui.colored_label(
                MUTED,
                "Add files to the folder and use Changes to make your first commit.",
            );
        });
        return;
    }
    let clock = Utc::now();
    let now = clock.timestamp();
    // Also check for a changed clock or local offset while idle.
    let mut refresh = 10;
    ui.spacing_mut().item_spacing.y = 0.0;
    let share = settings.view.share_stash_lines;
    let lanes = session
        .graph_rows()
        .with_shared_lines(share)
        .lane_count(session.lane_count);
    let extent = (lanes - 1) as f32 * settings.view.lane;
    let width = ui.available_width().max(extent + 360.0);
    let mut selected = None;
    let mut next = false;
    ScrollArea::horizontal()
        .id_salt(("graph_x", &session.repo.root))
        .auto_shrink(false)
        .show(ui, |ui| {
            let (header, _) = ui.allocate_exact_size(vec2(width, 50.0), Sense::hover());
            let columns = Grid::layout(ui, header, extent, &settings.view.columns);
            let rows = session.entries.graph_rows(session.has_changes_row());
            let count = rows.visual(session.entries.len());
            let area = ScrollArea::vertical()
                .id_salt(("history", &session.repo.root))
                .auto_shrink(false);
            let height = settings.row_height(ui);
            let visible = ui.available_height() / height;
            if !session.changes.open && visible < session.visible_rows
                && let Some(index) = session.selected
                && (session.top..session.top + session.visible_rows).contains(&(rows.visual(index) as f32))
            {
                session.scroll_to = Some(index);
            }
            session.visible_rows = visible;
            if let Some(i) = session.scroll_to.take() {
                let index = rows.visual(i) as f32;
                if index < session.top || index + 1.0 > session.top + visible {
                    session.top = (index - visible * 0.4).max(0.0);
                }
            }
            // egui normally handles the wheel after the ScrollArea paints.
            // Consume only this pane's vertical movement before show_rows so
            // that the frame receiving the event also draws the new rows.
            if ui.is_enabled()
                && !settings.editing()
                && !Popup::is_any_open(ui.ctx())
                && ui.ctx().dragged_id().is_none()
                && ui.rect_contains_pointer(ui.available_rect_before_wrap())
            {
                ui.input_mut(|input| {
                    let delta = input.smooth_scroll_delta.y;
                    let max = (count as f32 - visible).max(0.0);
                    if (delta > 0.0 && session.top > 0.0) || (delta < 0.0 && session.top < max) {
                        session.top = (session.top - delta / height).clamp(0.0, max);
                        input.smooth_scroll_delta.y = 0.0;
                    }
                });
            }
            let start = rows.commit((session.top as usize).min(count));
            let end = rows.commit(((session.top + visible).ceil() as usize).min(count));
            columns.header(
                ui,
                header,
                settings,
                &mut session.find,
                (start..end).map(|i| &session.entries[i]),
                now,
            );
            let output = area.vertical_scroll_offset(session.top * height).show_rows(
                ui,
                height,
                count,
                |ui, range| {
                    if session.branches.dragging() {
                        edge_scroll(ui);
                    }
                    next = range.end + 30 >= count;
                    let origin = pos2(
                        columns.first_lane,
                        ui.next_widget_position().y + height / 2.0,
                    );
                    let rows = session.entries.graph_rows(session.has_changes_row()).with_shared_lines(share);
                    let node_x = |item, lane| columns.first_lane + rows.lane(item, lane) as f32 * settings.view.lane;
                    for item in range.clone() {
                        if rows.changes && item == 0 {
                            session.changes.row(ui, session.working_id(), width, height, columns.first_lane, columns.first_lane + extent + 16.);
                            continue;
                        }
                        if let Some(stash) = rows.stash(item) {
                            let (_, rect) = ui.allocate_space(vec2(width, height));
                            let entry = &stash.entry;
                            let commit = &entry.commit;
                            let label = format!("stash@{{{}}}", stash.index);
                            let tip = format!("{label} · {}\n{}\nSaved on {}", commit.subject, commit.id, commit.parents[0]);
                            let hit = ui.interact(rect, stash.id(), Sense::click());
                            lock_graph_arrows(&hit);
                            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, hit.enabled(), &tip));
                            let p = ui.painter();
                            if hit.hovered() || hit.has_focus() {
                                p.rect_filled(rect, 0, TOOLBAR);
                            }
                            let y = rect.center().y;
                            let x = columns.first_lane - 17.;
                            let node = node_x(item, entry.row.lane);
                            p.hline(x..=node - 8., y, (1., lanes::STASH.gamma_multiply(0.55)));
                            let badge = p.text(pos2(x - 7., y), Align2::RIGHT_CENTER, label, bold(13.), lanes::STASH);
                            p.rect_filled(badge.expand2(vec2(7., 2.)), 4, lanes::STASH.gamma_multiply(0.12));
                            columns.paint(p, rect, entry, &settings.view.columns, now, false);
                            let hit = hit.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
                            if hit.clicked() || hit.secondary_clicked() {
                                session.stash.review_entry(ui.ctx(), &session.repo, commit.id.clone());
                            }
                            continue;
                        }
                        let index = rows.commit(item);
                        let entry = &session.entries[index];
                        let head = session.repo.head.as_ref() == Some(&entry.commit.id);
                        let (_, rect) = ui.allocate_space(vec2(width, height));
                        let response = ui.interact(rect, session.row_id(index), Sense::click_and_drag());
                        if session.workspace.focus_graph && session.selected == Some(index) {
                            response.request_focus();
                            session.workspace.focus_graph = false;
                        }
                        lock_graph_arrows(&response);
                        let p = ui.painter();
                        if session.selected == Some(index) && !session.changes.open {
                            p.rect_filled(rect, 0, SELECTED);
                            p.vline(rect.left() + 1.5, rect.y_range(), (3.0, BLUE));
                        } else if response.hovered() || response.has_focus() {
                            p.rect_filled(rect, 0, TOOLBAR);
                        }
                        let pill = labels(
                            columns.first_lane,
                            node_x(item, entry.row.lane),
                            p,
                            rect,
                            session,
                            entry,
                            head,
                        );
                        let mut on_label = false;
                        if let Some(bounds)=pill.more {
                            let siblings=&session.tips[&entry.commit.id];
                            let hit=ui.interact(bounds,response.id.with("more refs"),Sense::click())
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text("All refs at this commit");
                            hit.widget_info(||WidgetInfo::labeled(WidgetType::Button,hit.enabled(),"All refs at this commit"));
                            on_label=hit.contains_pointer();
                            if hit.has_focus()||hit.hovered(){p.rect_stroke(bounds,4,(1.,MUTED),StrokeKind::Inside);}
                            Popup::menu(&hit).width(264.).show(|ui|{
                                ui.set_width(250.);
                                ui.spacing_mut().item_spacing.y=1.;
                                ui.label(RichText::new(format!("Refs at {}",&entry.commit.id[..7])).font(bold(12.)).color(MUTED));
                                ScrollArea::vertical().max_height(280.).show_rows(ui,34.,siblings.len(),|ui,range|{
                                    for n in range{
                                        let r=&session.repo.refs[siblings[n]];
                                        let owner=owners::for_ref(ui.ctx(),&session.repo.root,&session.sync,r,false);
                                        session.branches.shared_ref_item(ui,&session.repo,r,owner,hit.id);
                                    }
                                });
                            });
                        }
                        if let Some((pill, i, style)) = pill.primary {
                            let r = &session.repo.refs[i];
                            let hit = ui.interact(pill, response.id.with(&r.name), Sense::click_and_drag());
                            let hit = tracking::describe(hit, &session.repo, r, style.checked, style.dual,style.owner);
                            session
                                .branches
                                .reference(ui, &session.repo, r, &hit, style);
                            on_label |= hit.contains_pointer();
                            if session.branches.inspect_click(&hit, r, style.checked) {
                                selected = Some(index);
                            }
                        }
                        if !on_label {
                            session.branches.row_target(ui, &response, &entry.commit.id);
                        }
                        if (!on_label && response.secondary_clicked())
                            || (response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F10)))
                        {
                            session.branches.commit_menu(
                                ui.ctx(), &entry.commit, &session.repo, response.id,
                                response.interact_pointer_pos(),
                            );
                        }
                        if session.branches.menu_commit() == Some(&entry.commit.id) {
                            p.rect_stroke(rect.shrink(0.5), 3, (1.0, BLUE), StrokeKind::Inside);
                        }
                        columns.paint(p, rect, entry, &settings.view.columns, now,session.selected==Some(index) && !session.changes.open);
                        if let Some(wait) = entry
                            .timestamp
                            .as_ref()
                            .and_then(|date| settings.view.columns.dates.next_change(date, now))
                        {
                            refresh = refresh.min(wait);
                        }
                        let commit = &entry.commit;
                        response.widget_info(|| {
                            WidgetInfo::labeled(
                                WidgetType::Button,
                                true,
                                format!(
                                    "{} · {} · {}",
                                    commit.subject, commit.author, commit.committed
                                ),
                            )
                        });
                        let tip = |ui: &mut Ui| {
                            ui.set_max_width(480.0);
                            ui.label(&commit.subject);
                            ui.colored_label(MUTED, format!("Author   {}", commit.author));
                            ui.colored_label(
                                MUTED,
                                format!("Committed by {} · {}", commit.committer, commit.committed),
                            );
                            ui.monospace(&commit.id);
                            if let Some(tips) = session.tips.get(&commit.id) {
                                for &i in tips {
                                    ui.colored_label(TEAL, &session.repo.refs[i].name);
                                }
                            }
                        };
                        if response.has_focus()
                            && !response.hovered()
                            // A keyboard tooltip can cover the next branch
                            // and take its first press after Esc closes details.
                            && !ui.ctx().pointer_hover_pos().is_some_and(|pos| ui.clip_rect().contains(pos))
                            && !session.showing_details()
                            && !session.branches.busy()
                        {
                            Tooltip::for_widget(&response).show(tip);
                        }
                        if response
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_ui(tip)
                            .clicked()
                            && !on_label
                        {
                            selected = Some(index);
                        }
                    }
                    lanes::draw(ui.painter(), session, range, origin, &settings.view, height);
                },
            );
            session.top = output.state.offset.y / height;
        });
    ui.ctx().request_repaint_after(
        Duration::from_secs(refresh as u64)
            - Duration::from_nanos(clock.timestamp_subsec_nanos().into()),
    );
    if next {
        session.load_more(ui.ctx());
    }
    if std::mem::take(&mut session.find.back_requested) {
        session.back(ui.ctx());
    } else if let Some(index) = selected {
        session.select(ui.ctx(), index, true);
    }
}
