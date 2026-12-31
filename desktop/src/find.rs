//! Search and graph scope are per-worktree. Each tab keeps one active
//! pinned log reader and at most one replacement waiting for it to exit.
mod filters;
mod reflog;
use crate::{Job, Session, session::Latest, theme::*};
use eframe::egui::*;
use luxogit_core::{Commit, RefKind, Repository};
use std::{
    sync::{Arc, atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};

struct BranchHit {
    id: String,
    title: String,
    detail: String,
}

// A broad search can keep every matching commit until the dialog closes.
// Move just these fields out of the page and format only visible results.
struct Hit {
    id: Box<str>,
    subject: Box<str>,
    author: Box<str>,
}

impl Hit {
    fn commit(commit: Commit) -> Self {
        Self {
            id: commit.id.into_boxed_str(),
            subject: commit.subject.into_boxed_str(),
            author: commit.author.into_boxed_str(),
        }
    }
}

struct Search {
    pages: mpsc::Receiver<Vec<Hit>>,
    done: Job<()>,
}

impl Search {
    fn start(
        ctx: &Context,
        worker: &Latest,
        read: impl FnOnce(&AtomicBool, &mut dyn FnMut(Vec<Commit>) -> bool) -> std::io::Result<()>
        + Send
        + 'static,
    ) -> Self {
        let (sender, pages) = mpsc::channel();
        let wake = ctx.clone();
        let done = worker.submit(ctx, move |cancel| {
            read(cancel, &mut |page| {
                let update = !page.is_empty();
                // Collecting in place can keep the full input allocation
                // in the channel, even when the filter removed every row.
                let mut hits = Vec::with_capacity(page.len());
                hits.extend(page.into_iter().map(Hit::commit));
                let sent = sender.send(hits).is_ok();
                if update && sent {
                    wake.request_repaint();
                }
                sent
            })
        });
        Self { pages, done }
    }
}

// A history search belongs to one live session. Drop the rendered hits and
// worker on close. A fresh reader checks the saved commit against today's tips.
struct Position {
    id: String,
    screen_y: f32,
}

#[derive(Default)]
struct LastSearch {
    query: String,
    filters: filters::Fields,
    position: Option<Position>,
}

#[derive(Default)]
struct Dialog {
    branches: bool,
    query: String,
    focus: bool,
    cursor: usize,
    position: Option<Position>,
    restoring: bool,
    scanned: usize,
    queued_step: isize,
    resume_offset: Option<f32>,
    accept: bool,
    next: Option<Instant>,
    search: Option<Search>,
    hits: Vec<Hit>,
    branch_hits: Vec<BranchHit>,
    error: Option<String>,
    filters: filters::Fields,
    reflog: Option<reflog::Viewer>,
}

impl Dialog {
    fn update(&mut self, ctx: &Context, session: &Session) {
        if self.branches {
            let query = self.query.trim().to_lowercase();
            if "all branches".contains(&query) {
                self.branch_hits.push(BranchHit {
                    id: String::new(),
                    title: "All branches".into(),
                    detail: "Show all tips, tags and HEAD".into(),
                });
            }
            self.branch_hits.extend(
                session
                    .repo
                    .refs
                    .iter()
                    .filter(|r| {
                        r.kind == RefKind::Local && r.short().to_lowercase().contains(&query)
                    })
                    .map(|r| BranchHit {
                        id: r.name.clone(),
                        title: r.short().into(),
                        detail: format!("{}\n{}", r.name, r.tip),
                    }),
            );
            let active = session.find.scope.as_deref().unwrap_or_default();
            if let Some(selected) = self.branch_hits.iter_mut().find(|row| row.id == active) {
                selected.title.insert_str(0, "✓  ");
            }
        } else if !self.query.trim().is_empty() || self.filters.active() {
            let filters = match self.filters.parse() {
                Ok(filters) => filters,
                Err(error) => {
                    self.error = Some(error.into());
                    self.accept = false;
                    return;
                }
            };
            let repo = session.repo.clone();
            let tips = session.entries.tips.clone();
            let query = self.query.clone();
            self.search = Some(Search::start(
                ctx,
                &session.find.worker,
                move |cancel, emit| {
                    repo.search_graph_cancellable(tips, &query, &filters, cancel, emit)
                },
            ));
        }
    }

    fn poll(&mut self, ctx: &Context, session: &Session) {
        if let Some(deadline) = self.next {
            let wait = deadline.saturating_duration_since(Instant::now());
            if !self.accept && !wait.is_zero() {
                ctx.request_repaint_after(wait);
                return;
            }
            self.next = None;
            self.update(ctx, session);
        }
        if let Some(job) = &self.search {
            let result = job.done.poll();
            for hits in job.pages.try_iter() {
                self.hits.extend(hits);
            }
            if let Some(result) = result {
                self.error = result.err().map(|e| e.to_string());
                self.search = None;
            }
        }
    }

    fn show(&mut self, ui: &mut Ui, session: &mut Session) -> Option<String> {
        let ctx = ui.ctx().clone();
        if let Some(viewer) = &mut self.reflog {
            if viewer.show(ui, session) {
                self.reflog = None;
                self.focus = true;
                self.restoring = self.position.is_some();
                self.scanned = 0;
                self.queued_step = 0;
            }
            return None;
        }
        let mut clear = false;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.), Sense::hover());
            crate::icons::paint(
                ui,
                if self.branches { "History" } else { "Find" },
                r.center(),
                22.,
                TEAL,
            );
            ui.label(
                RichText::new(if self.branches {
                    "History"
                } else {
                    "Find in history"
                })
                .font(bold(18.))
                .color(INK),
            );
            if !self.branches {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    clear = ui
                        .button("Clear search")
                        .on_hover_text("Clear the query, filters and current match")
                        .clicked();
                    ui.add(
                        Label::new(RichText::new(session.find.title()).size(12.).color(MUTED))
                            .truncate(),
                    );
                });
            }
        });
        if clear {
            *self = Self {
                focus: true,
                ..Default::default()
            };
        }
        let enter = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let input = ui.add(
            TextEdit::singleline(&mut self.query)
                .id_salt(("query", self.branches))
                .margin(Margin::symmetric(10, 8))
                .hint_text(if self.branches {
                    "Filter local branches"
                } else {
                    "Subject, branch, author or ID"
                })
                .desired_width(f32::INFINITY),
        );
        let changed = !self.branches && self.advanced(ui, &session.repo);
        if self.reflog.is_some() {
            self.search = None;
            return None;
        }
        let fresh = input.changed() || self.focus || changed;
        if input.changed() || changed {
            self.restoring = false;
            self.position = None;
            self.scanned = 0;
            self.queued_step = 0;
        }
        if self.focus {
            input.request_focus();
            if !self.query.is_empty() {
                let mut state = TextEdit::load_state(&ctx, input.id).unwrap_or_default();
                state.cursor.set_char_range(Some(text::CCursorRange::two(
                    text::CCursor::new(0),
                    text::CCursor::new(self.query.chars().count()),
                )));
                state.store(&ctx, input.id);
            }
            self.focus = false;
        }
        if fresh {
            self.cursor = 0;
            self.resume_offset = None;
            self.search = None;
            self.accept = false;
            self.hits.clear();
            self.branch_hits.clear();
            self.error = None;
            self.next = Some(
                Instant::now()
                    + if self.branches || self.restoring {
                        Duration::ZERO
                    } else if self.filters.active() {
                        Duration::from_millis(450)
                    } else {
                        Duration::from_millis(150)
                    },
            );
        }
        self.accept |= enter && !clear;
        self.poll(&ctx, session);
        let initial = !self.branches && self.query.trim().is_empty() && !self.filters.active();
        let len = if initial {
            session.entries.len()
        } else if self.branches {
            self.branch_hits.len()
        } else {
            self.hits.len()
        };
        let waiting = !initial && (self.search.is_some() || self.next.is_some());
        let row_height = 28. + ui.spacing().item_spacing.y;
        if self.restoring
            && let Some(previous) = &self.position
        {
            let found = (self.scanned..len).find(|&i| {
                if initial {
                    session.entries[i].commit.id == previous.id
                } else {
                    self.hits[i].id.as_ref() == previous.id
                }
            });
            self.scanned = len;
            if let Some(i) = found {
                self.cursor = i;
                self.resume_offset = Some((i as f32 * row_height - previous.screen_y).max(0.));
                self.restoring = false;
            } else if initial && session.more() {
                session.load_more(&ctx);
            }
        }
        let locating = waiting || (initial && session.more());
        if let Some(error) = &self.error {
            ui.colored_label(AMBER, error);
        } else if self.restoring && !locating {
            self.accept = false;
            self.queued_step = 0;
            ui.colored_label(AMBER, "The previous result is no longer in these matches.");
        } else if waiting {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Searching…  {len} matches"));
            });
        } else if len == 0 {
            ui.label(if self.branches {
                "No matching local branches"
            } else {
                "No matching commits"
            });
            self.accept = false;
        } else if !initial && !self.branches {
            ui.label(if len == 1 {
                "1 match".to_owned()
            } else {
                format!("{len} matches")
            });
        }
        let mut moved = ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                1
            } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                -1
            } else {
                0
            }
        });
        if self.restoring && locating {
            self.queued_step += moved;
            moved = 0;
        } else if self.restoring && moved != 0 && len > 0 {
            // Only an explicit navigation gesture can replace a missing result.
            self.restoring = false;
            self.cursor = if moved < 0 { len - 1 } else { 0 };
        } else if !self.restoring {
            moved += std::mem::take(&mut self.queued_step);
            let target = self.cursor.saturating_add_signed(moved);
            if moved > 0 && target >= len && locating {
                // Do not turn Down followed by Enter at a page boundary into
                // another visit to the last row of the previous page.
                self.queued_step = moved;
                moved = 0;
            } else {
                self.cursor = target.min(len.saturating_sub(1));
            }
        }
        let mut pick = None;
        let mut more = false;
        // A centered modal can inherit a tiny viewport while the search is
        // pending. Lay out the first results at full height, still shrinking
        // for short lists, so a restored row is immediately visible.
        let height = (ctx.content_rect().height() - if self.filters.open { 360. } else { 250. })
            .clamp(60.0, 352.0);
        let mut area = ScrollArea::vertical()
            .id_salt(("find results", self.branches))
            .min_scrolled_height(height)
            .max_height(height)
            .auto_shrink([false, true]);
        if ui.input(|input| input.raw_scroll_delta.y != 0. || input.pointer.any_pressed()) {
            self.resume_offset = None;
        }
        if let Some(offset) = self.resume_offset {
            // Until enough rows arrive below the anchor, egui would clamp
            // the offset to the temporary end of the list and forget it.
            let max = (len as f32 * row_height - ui.spacing().item_spacing.y - height).max(0.);
            area = area.vertical_scroll_offset(offset.min(max));
            if !locating || moved != 0 || offset <= max {
                self.resume_offset = None;
            }
        } else if fresh {
            area = area.vertical_scroll_offset(0.);
        }
        let scrolled = area.show_rows(ui, 28.0, len, |ui, range| {
            more = initial && range.end + 20 >= len;
            if moved != 0 && !range.contains(&self.cursor) {
                let idx = self.cursor as f32 - range.start as f32;
                let top = ui.cursor().min + vec2(0.0, idx * (28.0 + ui.spacing().item_spacing.y));
                ui.scroll_to_rect(
                    Rect::from_min_size(top, vec2(1.0, 28.0)),
                    Some(Align::Center),
                );
            }
            for i in range {
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::click());
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                let selected = !self.restoring && i == self.cursor;
                if selected || response.hovered() {
                    ui.painter()
                        .rect_filled(r, 4, if selected { SELECTED } else { LINE });
                }
                let (id, response) = if self.branches {
                    let hit = &self.branch_hits[i];
                    response
                        .widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &hit.title));
                    crate::icons::paint(
                        ui,
                        if hit.id.is_empty() {
                            "History"
                        } else {
                            "Branch"
                        },
                        r.left_center() + vec2(16., 0.),
                        18.,
                        MUTED,
                    );
                    text(
                        ui.painter(),
                        r.left() + 33.,
                        r.center().y,
                        r.width() - 60.,
                        &hit.title,
                        FontId::proportional(14.),
                        TEXT,
                    );
                    if session.find.scope.as_deref().unwrap_or_default() == hit.id {
                        checkmark(ui.painter(), r.right_center() - vec2(15., 0.));
                    }
                    (hit.id.as_str(), response.on_hover_text(&hit.detail))
                } else {
                    let (id, subject, author): (&str, &str, &str) = if initial {
                        let commit = &session.entries[i].commit;
                        (&commit.id, &commit.subject, &commit.author)
                    } else {
                        let hit = &self.hits[i];
                        (&hit.id, &hit.subject, &hit.author)
                    };
                    let short = &id[..8];
                    response.widget_info(|| {
                        WidgetInfo::labeled(
                            WidgetType::Button,
                            true,
                            format!("{short}   {subject}"),
                        )
                    });
                    text(
                        ui.painter(),
                        r.left() + 10.,
                        r.center().y,
                        70.,
                        short,
                        FontId::monospace(13.),
                        if selected { TEAL } else { MUTED },
                    );
                    text(
                        ui.painter(),
                        r.left() + 80.,
                        r.center().y,
                        r.width() - 90.,
                        subject,
                        FontId::proportional(14.),
                        TEXT,
                    );
                    (
                        id,
                        response.on_hover_ui(|ui| {
                            ui.set_max_width(ui.spacing().tooltip_width);
                            ui.label(format!("{subject}\n{author}\n{id}"));
                        }),
                    )
                };
                if response.clicked() {
                    self.cursor = i;
                    self.restoring = false;
                    self.queued_step = 0;
                    pick = Some(id.to_owned());
                }
                if moved != 0 && i == self.cursor {
                    response.scroll_to_me(None);
                }
            }
        });
        if more || (initial && (self.queued_step > 0 || self.resume_offset.is_some())) {
            session.load_more(&ctx);
        }
        if !self.restoring && len > 0 {
            let id: &str = if initial {
                &session.entries[self.cursor].commit.id
            } else if self.branches {
                &self.branch_hits[self.cursor].id
            } else {
                &self.hits[self.cursor].id
            };
            if !self.branches {
                self.position = Some(Position {
                    id: id.to_owned(),
                    screen_y: self.cursor as f32 * row_height
                        - self.resume_offset.unwrap_or(scrolled.state.offset.y),
                });
            }
            if self.accept && self.queued_step == 0 {
                pick = Some(id.to_owned());
            }
        }
        pick
    }
}

#[derive(Default)]
pub struct Find {
    pub scope: Option<String>,
    pub trail: std::collections::VecDeque<crate::session::Location>,
    pub back_requested: bool,
    worker: Latest,
    dialog: Option<Dialog>,
    last: LastSearch,
    browser: Option<Box<crate::inspector::Browser>>,
}

impl Find {
    pub fn busy(&self) -> bool {
        self.dialog.is_some() || self.browser.is_some()
    }

    pub fn open(&mut self) {
        let previous = std::mem::take(&mut self.last);
        self.dialog = Some(Dialog {
            query: previous.query,
            filters: previous.filters,
            restoring: previous.position.is_some(),
            position: previous.position,
            focus: true,
            ..Default::default()
        });
    }

    pub fn find_id(&mut self, id: String) {
        self.dialog = Some(Dialog {
            query: id,
            focus: true,
            next: Some(Instant::now()),
            ..Default::default()
        });
    }

    pub fn close(&mut self) {
        if let Some(dialog) = self.dialog.take() {
            self.remember(dialog);
        }
        self.browser = None;
    }

    fn remember(&mut self, dialog: Dialog) {
        if !dialog.branches {
            self.last = LastSearch {
                query: dialog.query,
                filters: dialog.filters,
                position: dialog.position,
            };
        }
    }

    pub(crate) fn restore(&mut self, previous: &mut Self) {
        previous.close();
        self.worker = std::mem::take(&mut previous.worker);
        self.trail = std::mem::take(&mut previous.trail);
        self.last = std::mem::take(&mut previous.last);
    }

    fn title(&self) -> &str {
        self.scope
            .as_deref()
            .and_then(|b| b.strip_prefix("refs/heads/"))
            .unwrap_or("All branches")
    }

    pub fn scope_button(&mut self, ui: &Ui, mut rect: Rect) -> bool {
        if let Some(location) = self.trail.back() {
            let wide = rect.width() >= 180.;
            let (button, rest) =
                rect.split_left_right_at_x(rect.left() + if wide { 66. } else { 34. });
            let button = button.shrink2(vec2(4., 8.));
            let hit = ui.interact(button, ui.id().with("history back"), Sense::click());
            hit.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, hit.enabled(), "Back in history")
            });
            if hit.hovered() || hit.has_focus() {
                ui.painter().rect_filled(button, 4, SELECTED);
            }
            ui.painter().text(
                button.center(),
                Align2::CENTER_CENTER,
                if wide { "← Back" } else { "←" },
                FontId::proportional(14.),
                TEAL,
            );
            self.back_requested = hit
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "Back to {}   {}",
                    &location.id[..8],
                    key_hint(ui.ctx(), Modifiers::ALT, Key::ArrowLeft),
                ))
                .clicked();
            rect = rest;
        }
        let response = ui.interact(rect, ui.id().with("graph_heading"), Sense::click());
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                response.enabled(),
                format!("History · {}", self.title()),
            )
        });
        let p = ui.painter();
        if response.hovered() || response.has_focus() {
            p.rect_filled(rect.shrink(2.0), 3, LINE);
        }
        let color = if self.scope.is_some() { TEAL } else { MUTED };
        text(
            p,
            rect.left() + 12.0,
            rect.center().y,
            rect.width() - 34.0,
            self.title(),
            bold(13.),
            color,
        );
        let title_width = p
            .layout_no_wrap(self.title().to_string(), bold(13.), color)
            .size()
            .x;
        crate::icons::draw(
            p,
            "Down",
            pos2(
                (rect.left() + title_width + 25.).min(rect.right() - 10.),
                rect.center().y + 2.,
            ),
            13.,
            color,
        );
        if response.clicked() {
            self.dialog = Some(Dialog {
                branches: true,
                focus: true,
                ..Default::default()
            });
        }
        response
            .on_hover_text(format!("{} · Choose history scope", self.title()))
            .secondary_clicked()
    }
}

pub fn button(ui: &mut Ui, session: &mut Session) {
    if crate::icons::tool(ui, "Find", "", false, true)
        .on_hover_text(format!(
            "Find in history   {}",
            key_hint(ui.ctx(), Modifiers::COMMAND, Key::F)
        ))
        .clicked()
    {
        session.find.open();
    }
}

pub fn dialogs(ctx: &Context, session: &mut Session) {
    if let Some(browser) = session.inspector.as_mut().and_then(|i| i.take_browser(ctx)) {
        session.find.browser = Some(Box::new(browser));
    }
    if let Some(browser) = &mut session.find.browser {
        if !browser.show(ctx, &session.repo) {
            session.find.browser = None;
        }
        return;
    }
    let Some(mut dialog) = session.find.dialog.take() else {
        return;
    };
    let response = Modal::new(Id::new(("find history", &session.repo.root)))
        .frame(crate::branches::visuals::menu_frame().inner_margin(15))
        .show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 60.0).clamp(210.0, 530.0));
            let selection = dialog.show(ui, session);
            ui.separator();
            (selection, ui.button("Done").clicked())
        });
    let close = response.should_close() || response.inner.1;
    if close {
        session.find.remember(dialog);
        return;
    }
    if let Some(id) = response.inner.0 {
        session.branches.review = None;
        if dialog.branches {
            session.choose_scope(ctx, (!id.is_empty()).then_some(id));
        } else {
            session.find.remember(dialog);
            session.follow(ctx, id);
        }
    } else {
        session.find.dialog = Some(dialog);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn sample_commit(n: usize) -> Commit {
        Commit {
            id: format!("{n:040x}"),
            subject: "s".repeat(80),
            author: "a".repeat(16),
            parents: Vec::new(),
            authored: String::new(),
            committer: String::new(),
            committed: String::new(),
        }
    }

    #[test]
    fn sparse_search_pages_keep_only_the_matches_in_order() {
        let worker = Latest::default();
        let search = Search::start(&Context::default(), &worker, |_, emit| {
            emit(Vec::with_capacity(512));
            let mut page = Vec::with_capacity(512);
            page.extend([sample_commit(7), sample_commit(3)]);
            emit(page);
            Ok(())
        });
        wait_idle(&worker);
        let empty = search.pages.try_recv().unwrap();
        let hits = search.pages.try_recv().unwrap();
        assert_eq!(empty.capacity(), 0);
        assert_eq!(hits.capacity(), 2);
        assert_eq!(hits[0].id.as_ref(), sample_commit(7).id);
        assert_eq!(hits[1].id.as_ref(), sample_commit(3).id);
    }

    #[test]
    fn history_hit_storage() {
        let mut hits = Vec::with_capacity(100_000);
        for n in 0..100_000 {
            hits.push(Hit::commit(sample_commit(n)));
        }
        // Box<str> retains exactly the bytes in the slice, with no spare capacity.
        let heap = hits
            .iter()
            .map(|hit| hit.id.len() + hit.subject.len() + hit.author.len())
            .sum::<usize>();
        let inline = hits.capacity() * size_of::<Hit>();
        eprintln!(
            "history storage: heap={heap} inline={inline} total={}",
            heap + inline
        );
        assert_eq!(heap, 100_000 * (40 + 80 + 16));
        assert!(size_of::<Hit>() <= 3 * size_of::<Box<str>>());
    }

    fn wait_idle(worker: &Latest) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !worker.idle() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn replacing_or_closing_a_search_cancels_the_reader_and_only_runs_the_latest_query() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let ctx = Context::default();
        let mut tab = Session::open(dir.path().into()).unwrap();
        let timeout = Duration::from_secs(8);
        for close in [false, true] {
            // Hold the first reader even after cancellation. None of the
            // replacements may start until it has released its child.
            let (started, starts) = mpsc::channel();
            let first = started.clone();
            let (release, wait) = mpsc::channel();
            let (done, cancelled) = mpsc::channel();
            let stale = tab.entries[1].commit.clone();
            let search = Search::start(&ctx, &tab.find.worker, move |cancel, emit| {
                first.send(()).unwrap();
                wait.recv_timeout(timeout).unwrap();
                done.send(cancel.load(Ordering::Relaxed)).unwrap();
                emit(vec![stale]);
                Err(std::io::Error::other("obsolete query"))
            });
            starts.recv_timeout(timeout).unwrap();
            let mut dialog = Dialog {
                query: "Revision 259".into(),
                search: Some(search),
                ..Default::default()
            };
            if close {
                tab.find.dialog = Some(std::mem::take(&mut dialog));
                tab.find.close();
            } else {
                for _ in 0..16 {
                    let started = started.clone();
                    dialog.search = Some(Search::start(&ctx, &tab.find.worker, move |_, _| {
                        started.send(()).unwrap();
                        Ok(())
                    }));
                }
                dialog.update(&ctx, &tab);
            }
            release.send(()).unwrap();
            assert!(cancelled.recv_timeout(timeout).unwrap());
            wait_idle(&tab.find.worker);
            assert!(starts.try_recv().is_err());
            if close {
                assert_eq!(tab.find.last.query, "Revision 259");
            } else {
                dialog.poll(&ctx, &tab);
                assert!(dialog.error.is_none());
                assert_eq!(dialog.hits.len(), 1);
                assert_eq!(dialog.hits[0].id.as_ref(), tab.entries[0].commit.id);
            }
        }
        let mut dialog = Dialog {
            search: Some(Search::start(&ctx, &tab.find.worker, |_, _| {
                Err(std::io::Error::other("active query"))
            })),
            ..Default::default()
        };
        wait_idle(&tab.find.worker);
        dialog.poll(&ctx, &tab);
        assert_eq!(dialog.error.as_deref(), Some("active query"));
    }

    fn wait(tab: &mut Session, ctx: &Context) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while tab.loading() || tab.seeking() {
            assert!(Instant::now() < deadline);
            tab.poll(ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(tab.warning.is_none(), "{:?}", tab.warning);
    }

    #[test]
    fn scope_navigates_without_checkout_and_restores_across_refresh() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let ctx = Context::default();
        let mut tab = Session::open(dir.path().into()).unwrap();
        let head = tab.repo.head.clone().unwrap();
        tab.choose_scope(&ctx, Some("refs/heads/side".into()));
        wait(&mut tab, &ctx);
        assert_eq!(tab.find.title(), "side");
        assert_eq!(tab.entries.len(), 2);
        assert_eq!(tab.entries[0].commit.subject, "Revision 3");
        assert_eq!(tab.selected, Some(0));
        assert_eq!(tab.repo.head.as_ref(), Some(&head));
        let mut refreshed = Session::open(dir.path().into()).unwrap();
        refreshed.restore(&ctx, &mut tab);
        wait(&mut refreshed, &ctx);
        assert_eq!(refreshed.find.title(), "side");
        assert_eq!(refreshed.entries.len(), 2);
        refreshed.seek(&ctx, head.clone(), false);
        wait(&mut refreshed, &ctx);
        assert_eq!(refreshed.find.title(), "All branches");
        assert_eq!(
            refreshed.entries[refreshed.selected.unwrap()].commit.id,
            head
        );
        assert_eq!(Repository::open(dir.path()).unwrap().head.unwrap(), head);
    }

    #[test]
    fn resume_waits_for_the_next_page_before_accepting_a_keyboard_step() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let ctx = Context::default();
        crate::theme::setup(&ctx);
        let mut tab = Session::open(dir.path().into()).unwrap();
        // Control page delivery independently of Git speed. The saved row was
        // near the top of the viewport when the next page was visible.
        let (sender, pages) = mpsc::channel();
        let (_release, gate) = mpsc::channel::<()>();
        let done = Job::spawn(&ctx, move || {
            let _ = gate.recv();
            Ok(())
        });
        let hit = |n| Hit {
            id: format!("{n:040x}").into(),
            subject: format!("Match {n}").into(),
            author: "".into(),
        };
        let mut dialog = Dialog {
            query: "Match".into(),
            restoring: true,
            position: Some(Position {
                id: hit(512).id.into(),
                screen_y: 48.,
            }),
            search: Some(Search { pages, done }),
            ..Default::default()
        };
        let mut frame = |key: Option<Key>| {
            let events = key
                .into_iter()
                .map(|key| Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .collect();
            let mut selected = None;
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        selected = dialog.show(ui, &mut tab);
                    });
                },
            );
            selected
        };
        assert_eq!(frame(Some(Key::ArrowDown)), None);
        sender.send((1..=512).map(hit).collect()).unwrap();
        assert_eq!(frame(None), None);
        assert_eq!(frame(Some(Key::Enter)), None);
        sender.send((513..=530).map(hit).collect()).unwrap();
        assert_eq!(frame(None), Some(hit(513).id.into()));
        let position = dialog.position.unwrap();
        assert!(position.screen_y > 48. && position.screen_y < 100.);
    }

    #[test]
    fn background_match_can_jump_to_an_unloaded_row() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let ctx = Context::default();
        let mut tab = Session::open(dir.path().into()).unwrap();
        let mut dialog = Dialog {
            query: tab
                .repo
                .history()
                .unwrap()
                .next_page(300)
                .unwrap()
                .last()
                .unwrap()
                .id
                .clone(),
            ..Default::default()
        };
        dialog.update(&ctx, &tab);
        let deadline = Instant::now() + Duration::from_secs(8);
        while dialog.search.is_some() {
            assert!(Instant::now() < deadline);
            dialog.poll(&ctx, &tab);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(dialog.hits.len(), 1);
        assert_eq!(tab.entries.len(), 256);
        tab.seek(&ctx, dialog.hits[0].id.to_string(), true);
        wait(&mut tab, &ctx);
        let selected = tab.selected.unwrap();
        assert!(selected >= 256);
        assert_eq!(tab.entries[selected].commit.subject, "Revision 1");
        assert!(tab.showing_details());
    }
}
