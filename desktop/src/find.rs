//! Search and graph scope are per-worktree. Search uses its own pinned log
//! reader, and dropping the dialog cancels it at the next page boundary.
mod filters;
mod reflog;
use crate::{Job, Session, theme::*};
use eframe::egui::*;
use luxogit_core::{Commit, RefKind, Repository};
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

struct Hit {
    id: String,
    title: String,
    detail: String,
}

impl Hit {
    fn commit(commit: &Commit) -> Self {
        Self {
            title: format!("{}   {}", &commit.id[..8], commit.subject),
            detail: format!("{}\n{}\n{}", commit.subject, commit.author, commit.id),
            id: commit.id.clone(),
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
        repo: Arc<Repository>,
        scope: Option<String>,
        query: String,
        filters: luxogit_core::explore::Filters,
    ) -> Self {
        let (sender, pages) = mpsc::channel();
        let wake = ctx.clone();
        let done = Job::spawn(ctx, move || {
            repo.search_filtered(scope.as_deref(), &query, &filters, |page| {
                let update = !page.is_empty();
                let sent = sender.send(page.iter().map(Hit::commit).collect()).is_ok();
                if update && sent {
                    wake.request_repaint();
                }
                sent
            })
        });
        Self { pages, done }
    }
}

#[derive(Default)]
struct Dialog {
    branches: bool,
    query: String,
    focus: bool,
    cursor: usize,
    accept: bool,
    next: Option<Instant>,
    search: Option<Search>,
    hits: Vec<Hit>,
    error: Option<String>,
    filters: filters::Fields,
    reflog: Option<reflog::Viewer>,
}

impl Dialog {
    fn update(&mut self, ctx: &Context, session: &Session) {
        if self.branches {
            let query = self.query.trim().to_lowercase();
            if "all branches".contains(&query) {
                self.hits.push(Hit {
                    id: String::new(),
                    title: "All branches".into(),
                    detail: "Show all tips, tags and HEAD".into(),
                });
            }
            self.hits.extend(
                session
                    .repo
                    .refs
                    .iter()
                    .filter(|r| {
                        r.kind == RefKind::Local && r.short().to_lowercase().contains(&query)
                    })
                    .map(|r| Hit {
                        id: r.name.clone(),
                        title: r.short().into(),
                        detail: format!("{}\n{}", r.name, r.tip),
                    }),
            );
            let active = session.find.scope.as_deref().unwrap_or_default();
            if let Some(selected) = self.hits.iter_mut().find(|row| row.id == active) {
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
            self.search = Some(Search::start(
                ctx,
                session.repo.clone(),
                session.find.scope.clone(),
                self.query.clone(),
                filters,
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
            }
            return None;
        }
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
                    ui.add(
                        Label::new(RichText::new(session.find.title()).size(12.).color(MUTED))
                            .truncate(),
                    );
                });
            }
        });
        let enter = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let input = ui.add(
            TextEdit::singleline(&mut self.query)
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
        if self.focus {
            input.request_focus();
            self.focus = false;
        }
        if fresh {
            self.cursor = 0;
            self.search = None;
            self.accept = false;
            self.hits.clear();
            self.error = None;
            self.next = Some(
                Instant::now()
                    + if self.branches {
                        Duration::ZERO
                    } else if self.filters.active() {
                        Duration::from_millis(450)
                    } else {
                        Duration::from_millis(150)
                    },
            );
        }
        self.accept |= enter;
        self.poll(&ctx, session);
        let initial = !self.branches && self.query.trim().is_empty() && !self.filters.active();
        let len = if initial {
            session.entries.len()
        } else {
            self.hits.len()
        };
        let waiting = !initial && (self.search.is_some() || self.next.is_some());
        if let Some(error) = &self.error {
            ui.colored_label(AMBER, error);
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
            ui.label(format!("{len} matches"));
        }
        let moved = ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                1
            } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                -1
            } else {
                0
            }
        });
        self.cursor = self
            .cursor
            .saturating_add_signed(moved)
            .min(len.saturating_sub(1));
        let mut pick = None;
        let mut more = false;
        let mut area = ScrollArea::vertical()
            .id_salt("find results")
            .max_height(
                (ctx.content_rect().height() - if self.filters.open { 360. } else { 250. })
                    .clamp(60.0, 352.0),
            )
            .auto_shrink([false, true]);
        if fresh {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show_rows(ui, 28.0, len, |ui, range| {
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
                let loaded;
                let hit = if initial {
                    loaded = Hit::commit(&session.entries[i].commit);
                    &loaded
                } else {
                    &self.hits[i]
                };
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::click());
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &hit.title));
                if i == self.cursor || response.hovered() {
                    ui.painter()
                        .rect_filled(r, 4, if self.cursor == i { SELECTED } else { LINE });
                }
                if self.branches {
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
                } else {
                    let (id, subject) = hit.title.split_once("   ").unwrap_or(("", &hit.title));
                    text(
                        ui.painter(),
                        r.left() + 10.,
                        r.center().y,
                        70.,
                        id,
                        FontId::monospace(13.),
                        if i == self.cursor { TEAL } else { MUTED },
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
                }
                let response = response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(&hit.detail);
                if response.clicked() {
                    pick = Some(hit.id.clone());
                }
                if moved != 0 && i == self.cursor {
                    response.scroll_to_me(None);
                }
            }
        });
        if more {
            session.load_more(&ctx);
        }
        if self.accept && len > 0 {
            pick = Some(if initial {
                session.entries[self.cursor].commit.id.clone()
            } else {
                self.hits[self.cursor].id.clone()
            });
        }
        pick
    }
}

#[derive(Default)]
pub struct Find {
    pub scope: Option<String>,
    pub trail: std::collections::VecDeque<crate::session::Location>,
    pub back_requested: bool,
    dialog: Option<Dialog>,
    browser: Option<Box<crate::inspector::Browser>>,
}

impl Find {
    pub fn busy(&self) -> bool {
        self.dialog.is_some() || self.browser.is_some()
    }

    pub fn open(&mut self) {
        self.dialog = Some(Dialog {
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
        self.dialog = None;
        self.browser = None;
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
                .on_hover_text(format!("Back to {}   Alt+Left", &location.id[..8]))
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
        .on_hover_text("Find in history   Ctrl+F")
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
        return;
    }
    if let Some(id) = response.inner.0 {
        session.branches.review = None;
        if dialog.branches {
            session.choose_scope(ctx, (!id.is_empty()).then_some(id));
        } else {
            session.follow(ctx, id);
        }
    } else {
        session.find.dialog = Some(dialog);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        tab.seek(&ctx, dialog.hits[0].id.clone(), true);
        wait(&mut tab, &ctx);
        let selected = tab.selected.unwrap();
        assert!(selected >= 256);
        assert_eq!(tab.entries[selected].commit.subject, "Revision 1");
        assert!(tab.showing_details());
    }
}
