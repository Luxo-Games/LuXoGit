mod details;
mod overview;
mod rebase;
#[path = "transplant.rs"]
mod transplant;

use crate::{
    branches::{
        Mode, Pair, name,
        visuals::{arrows, branch_icon},
    },
    inspector::{FileView, Read},
    operation::Request,
    session::Job,
    theme::*,
    workspace::{Preferences, pane},
};
use eframe::egui::*;
use luxogit_core::{
    Diff, Forecast, MergePlan, RebasePlan, RebasePreview, Repository, Review, Revision, Side,
};
use std::{cell::Cell, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Tips,
    Incoming,
    Current,
    Commits,
    Conflicts,
}

pub enum Action {
    Stay,
    Close,
    Inspect(String),
    LocalChanges,
    ReviewInWorktree(luxogit_core::WorktreeInUse),
    Request(Request),
}

enum Content {
    Standard(Review),
    Rebase(RebasePlan, Cell<RebasePreview>),
    Transplant(luxogit_core::Transplant, Box<luxogit_core::TransplantPlan>),
}

const COMMIT_PAGE: usize = 100;
type CommitJob = Job<Vec<(String, String)>>;

pub struct ReviewView {
    pull: bool,
    pair: Pair,
    mode: Mode,
    data: Read<Content>,
    pages: [Option<CommitJob>; 2],
    scope: Scope,
    files: Option<(Scope, FileView)>,
    limit: usize,
    lifetime: Arc<()>,
}

impl ReviewView {
    pub(crate) fn reload_marks(&mut self) {
        if let Some((_, files)) = &mut self.files {
            files.reload_marks();
        }
    }

    pub(crate) fn search_shortcuts(&mut self, ctx: &Context) {
        if let Some((_, files)) = &mut self.files {
            files.search_shortcuts(ctx, false);
        }
    }

    pub fn recheck_in(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        // Keep the selected comparison and pinned tips. The target's own
        // index, working files and merge checks decide what can run there.
        self.files = None;
        self.pages = Default::default();
        self.lifetime = Arc::default();
        self.data = Self::load(ctx, repo, &self.pair, self.mode, self.limit, &self.lifetime);
    }

    pub fn interrupted(pair: Pair, error: std::io::Error) -> Self {
        Self {
            pull: false,
            pair,
            mode: Mode::Merge,
            data: Read::Ready(Err(error)),
            pages: Default::default(),
            scope: Scope::Incoming,
            files: None,
            limit: COMMIT_PAGE,
            lifetime: Arc::default(),
        }
    }

    pub fn new(ctx: &Context, repo: &Arc<Repository>, pair: Pair, mode: Mode) -> Self {
        let limit = if mode == Mode::Rebase {
            32
        } else {
            COMMIT_PAGE
        };
        let lifetime = Arc::default();
        Self {
            pull: false,
            data: Self::load(ctx, repo, &pair, mode, limit, &lifetime),
            pages: Default::default(),
            lifetime,
            pair,
            mode,
            limit,
            scope: if mode == Mode::Rebase {
                Scope::Commits
            } else if mode == Mode::Merge {
                Scope::Incoming
            } else {
                Scope::Tips
            },
            files: None,
        }
    }

    // Pull always starts from the same pinned upstream → local pair.
    // Rebase replays local commits on upstream, reversing that direction.
    pub fn pull(ctx: &Context, repo: &Arc<Repository>, mut pair: Pair, mode: Mode) -> Self {
        if mode == Mode::Rebase {
            pair.swap();
        }
        Self {
            pull: true,
            ..Self::new(ctx, repo, pair, mode)
        }
    }

    fn load(
        ctx: &Context,
        repo: &Arc<Repository>,
        pair: &Pair,
        mode: Mode,
        limit: usize,
        lifetime: &Arc<()>,
    ) -> Read<Content> {
        if mode == Mode::Rebase {
            return Self::load_rebase(ctx, repo, pair, limit, lifetime, RebasePreview::default());
        }
        if matches!(mode, Mode::CherryPick | Mode::Squash | Mode::Revert) {
            let op = if mode == Mode::Squash {
                luxogit_core::Transplant::Squash
            } else if mode == Mode::Revert {
                luxogit_core::Transplant::Revert(None)
            } else {
                luxogit_core::Transplant::CherryPick(None)
            };
            return transplant::load(ctx, repo, pair, op);
        }
        let pair = pair.clone();
        let repo = repo.clone();
        Read::Loading(Job::spawn(ctx, move || {
            repo.review(&pair.source, &pair.target, mode == Mode::Merge, limit)
                .map(Content::Standard)
        }))
    }

    fn load_rebase(
        ctx: &Context,
        repo: &Arc<Repository>,
        pair: &Pair,
        limit: usize,
        lifetime: &Arc<()>,
        mut preview: RebasePreview,
    ) -> Read<Content> {
        let pair = pair.clone();
        let repo = repo.clone();
        let alive = Arc::downgrade(lifetime);
        Read::Loading(Job::spawn(ctx, move || {
            let plan = repo.rebase_page(
                &pair.source,
                &pair.target,
                limit,
                Some(&mut preview),
                || alive.upgrade().is_none(),
            )?;
            Ok(Content::Rebase(plan, Cell::new(preview)))
        }))
    }

    // Jobs belong to this exact review. Swapping, rechecking or opening
    // the target's worktree drops the old receivers and their late results.
    fn poll_pages(&mut self) -> std::io::Result<()> {
        let Read::Ready(Ok(Content::Standard(review))) = &mut self.data else {
            return Ok(());
        };
        for (page, side) in self
            .pages
            .iter_mut()
            .zip([&mut review.incoming, &mut review.current])
        {
            let Some(result) = page.as_ref().and_then(Job::poll) else {
                continue;
            };
            *page = None;
            side.commits.extend(result?);
        }
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui, repo: &Arc<Repository>, prefs: &mut Preferences) -> Action {
        if let Err(error) = self.poll_pages() {
            // A moved tip invalidates the plan as well as both lists.
            self.pages = Default::default();
            self.files = None;
            self.data = Read::Ready(Err(error));
        }
        let mut action = Action::Stay;
        let area = ui.available_rect_before_wrap();
        let mut panel = ui.new_child(
            UiBuilder::new()
                .id((
                    "branch review",
                    &repo.root,
                    self.pair.source.id(),
                    self.pair.target.id(),
                ))
                .max_rect(area),
        );
        let ui = &mut panel;
        let small = area.width() < 920.0 || area.height() < 470.0;
        let gutter = if small {
            14.0
        } else {
            (area.width() * 0.027).clamp(20.0, 36.0)
        };
        let top = if small { 90.0 } else { 113.0 };
        let bottom = if small {
            75.0
        } else {
            (area.height() * 0.16).clamp(88.0, 114.0)
        };
        let (header, rest) = area.split_top_bottom_at_y(area.top() + top);
        let (body, footer) = rest.split_top_bottom_at_y((rest.bottom() - bottom).max(rest.top()));
        let p = ui.painter().clone();
        p.rect_filled(footer, 0, PANEL);
        p.hline(footer.x_range(), footer.top() + 0.5, (1.0, LINE));
        let body = body.shrink2(vec2(gutter, if small { 6.0 } else { 18.0 }));
        let mut footer = pane(ui, footer.shrink2(vec2(gutter, 0.0)), "preview footer");
        let mut main = pane(ui, body, "branch preview");
        let header = header.shrink2(vec2(gutter, 0.0));
        p.hline(header.x_range(), header.bottom() - 0.5, (1.0, LINE));
        let (summary, tabs_rect) = header.split_top_bottom_at_y(header.bottom() - 34.0);
        let mut tabs_ui = pane(ui, tabs_rect, "review scopes");
        let failed = self.mode == Mode::Merge && matches!(self.data, Read::Ready(Err(_)));
        let head = controls(
            ui, summary, &self.pair, self.mode, failed, &self.data, self.pull,
        );
        match head {
            Control::Close => return Action::Close,
            Control::Keep => {}
            control => {
                // Recheck the exact selected mainline; changing the parent
                // would produce a different patch for a merge commit.
                if matches!(control, Control::Recheck)
                    && let Read::Ready(Ok(Content::Transplant(op, _))) = &self.data
                {
                    self.files = None;
                    self.data = transplant::load(ui.ctx(), repo, &self.pair, *op);
                    return action;
                }
                let mut pair = self.pair.clone();
                if matches!(control, Control::Swap) {
                    pair.swap();
                }
                let mode = if let Control::Switch(mode) = control {
                    mode
                } else {
                    self.mode
                };
                if self.pull {
                    if self.mode == Mode::Rebase {
                        pair.swap();
                    }
                    *self = Self::pull(ui.ctx(), repo, pair, mode);
                    return action;
                }
                let mode = if pair.supports(mode) {
                    mode
                } else {
                    Mode::Compare
                };
                *self = Self::new(ui.ctx(), repo, pair, mode);
                return action;
            }
        }
        let pair = &self.pair;
        if self.mode == Mode::Merge
            && let Read::Ready(Err(error)) = &self.data
        {
            main.label(
                RichText::new("Review the branches again")
                    .font(bold(19.0))
                    .color(AMBER),
            );
            main.label(error.to_string());
            main.horizontal(|ui| {
                if primary(ui, "Refresh preview").clicked() {
                    action = Action::Request(Request::Refresh(pair.clone()));
                }
                if ui.button("View local changes").clicked() {
                    action = Action::LocalChanges;
                }
            });
            return action;
        }
        let Some(data) = self.data.show(&mut main) else {
            if self.mode == Mode::Merge && matches!(self.data, Read::Ready(Err(_))) {
                ui.ctx().request_repaint();
            }
            return action;
        };
        let detail = match data {
            Content::Standard(review) => {
                let n = review.incoming.count;
                let m = review.current.count;
                format!(
                    "{n} incoming commit{}   ·   {m} commit{} only on {}",
                    plural(n),
                    plural(m),
                    name(&pair.target)
                )
            }
            Content::Rebase(plan, _) => rebase::subtitle(pair, plan),
            Content::Transplant(_, plan) => plan
                .message
                .lines()
                .next()
                .unwrap_or("(No subject)")
                .to_owned(),
        };
        let r = Rect::from_min_max(
            summary.left_bottom() + vec2(42.0, -24.0),
            summary.right_bottom(),
        );
        text(
            ui.painter(),
            r.left(),
            r.center().y,
            r.width(),
            &detail,
            FontId::proportional(if small { 13.0 } else { 15.0 }),
            MUTED,
        );
        ui.interact(r, ui.id().with("preview description"), Sense::hover())
            .on_hover_text(detail);
        let data = match data {
            Content::Standard(review) => review,
            Content::Transplant(op, plan) => {
                if let Some(next) =
                    transplant::show(&mut tabs_ui, &mut footer, pair, *op, plan, &mut action)
                {
                    self.files = None;
                    self.data = transplant::load(ui.ctx(), repo, pair, next);
                } else {
                    transplant::comparison(
                        &mut main,
                        repo,
                        prefs,
                        &mut self.files,
                        plan,
                        pair,
                        *op,
                    );
                }
                return action;
            }
            Content::Rebase(plan, preview) => {
                let mut tabs = vec![
                    (Scope::Commits, "Replay order".to_owned()),
                    (Scope::Tips, "Tip diff".to_owned()),
                ];
                if plan.base.is_some() {
                    tabs.push((Scope::Incoming, "Incoming files".to_owned()));
                }
                scopes(&mut tabs_ui, &mut self.scope, tabs);
                let callout = self.scope == Scope::Commits
                    && main.available_height() > 288.0
                    && rebase::checkout_required(pair, plan);
                rebase::actions(&mut footer, pair, plan, &mut action, callout);
                if self.scope == Scope::Commits {
                    if rebase::show(&mut main, pair, plan, &mut action, callout) {
                        self.limit = self.limit.saturating_add(32);
                        self.files = None;
                        self.data = Self::load_rebase(
                            ui.ctx(),
                            repo,
                            pair,
                            self.limit,
                            &self.lifetime,
                            preview.take(),
                        );
                    }
                } else {
                    let base = if self.scope == Scope::Incoming {
                        plan.base.as_deref()
                    } else {
                        None
                    };
                    let files = view(&mut self.files, &main, repo, self.scope, || {
                        let conflicts = rebase::conflicts(plan);
                        (
                            Diff::between(base.unwrap_or(pair.target.id()), pair.source.id()),
                            conflicts,
                        )
                    });
                    files.preview(&mut main, prefs, "Proposed history", |ui| {
                        rebase::graph(ui, pair, plan)
                    });
                }
                return action;
            }
        };
        let base = match data.bases.as_slice() {
            [id] => Some(id.as_str()),
            _ => None,
        };
        let conflicts = match &data.plan {
            Some(MergePlan {
                forecast: Forecast::Conflicts(paths),
                ..
            }) => paths.as_slice(),
            _ => &[],
        };
        if (base.is_none() && matches!(self.scope, Scope::Incoming | Scope::Current))
            || (self.scope == Scope::Conflicts && conflicts.is_empty())
        {
            self.scope = Scope::Tips;
        }
        let mut tabs = vec![(Scope::Tips, "Tip diff".to_owned())];
        if base.is_some() {
            tabs.push((Scope::Incoming, "Incoming files".into()));
            tabs.push((Scope::Current, "Target changes".into()));
        }
        tabs.push((Scope::Commits, "Commits".into()));
        if !conflicts.is_empty() {
            tabs.push((Scope::Conflicts, format!("Conflicts ({})", conflicts.len())));
        }
        scopes(&mut tabs_ui, &mut self.scope, tabs);
        overview::actions(&mut footer, pair, data, self.scope, &mut action);
        let ui = &mut main;
        match self.scope {
            Scope::Commits => {
                ui.columns(2, |cols| {
                    for (col, rev, other, side) in [
                        (0, &pair.source, &pair.target, &data.incoming),
                        (1, &pair.target, &pair.source, &data.current),
                    ] {
                        let ui = &mut cols[col];
                        let page = &mut self.pages[col];
                        let more = ui
                            .push_id(col, |ui| {
                                commits(
                                    ui,
                                    rev,
                                    side,
                                    if col == 0 { BLUE } else { TEAL },
                                    &mut action,
                                    page.is_some(),
                                )
                            })
                            .inner;
                        if more {
                            let (repo, rev, other) = (repo.clone(), rev.clone(), other.clone());
                            let offset = side.commits.len();
                            let count = COMMIT_PAGE.min(side.count - offset);
                            *page = Some(Job::spawn(ui.ctx(), move || {
                                repo.review_commits(&rev, &other, offset, count)
                            }));
                        }
                    }
                });
            }
            Scope::Conflicts => conflict_list(ui, conflicts),

            scope => {
                let files = view(&mut self.files, ui, repo, scope, || {
                    let a = pair.source.id();
                    let b = pair.target.id();
                    let range = match scope {
                        Scope::Incoming => Diff::between(base.unwrap(), a),
                        Scope::Current => Diff::between(base.unwrap(), b),
                        _ => Diff::between(b, a),
                    };
                    (range, conflicts)
                });
                let heading = if data.plan.is_some() {
                    "Proposed history"
                } else {
                    "Current history"
                };
                if self.mode == Mode::Compare
                    && !self.pull
                    && pair.source.local()
                    && pair.target.local()
                    && let (Revision::Named(source), Revision::Named(target)) =
                        (&pair.source, &pair.target)
                {
                    let (kind, base) = match scope {
                        Scope::Incoming => ("incoming", base.unwrap()),
                        Scope::Current => ("target", base.unwrap()),
                        _ => ("tips", ""),
                    };
                    files.track_review([
                        &source.name,
                        &source.tip,
                        &target.name,
                        &target.tip,
                        kind,
                        base,
                    ]);
                }
                files.preview(ui, prefs, heading, |ui| overview::graph(ui, pair, data));
            }
        }
        action
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn view<'a, 'b>(
    slot: &'a mut Option<(Scope, FileView)>,
    ui: &Ui,
    repo: &Arc<Repository>,
    scope: Scope,
    source: impl FnOnce() -> (Diff, &'b [std::path::PathBuf]),
) -> &'a mut FileView {
    if slot.as_ref().is_none_or(|(s, _)| *s != scope) {
        let (range, conflicts) = source();
        let mut files = FileView::new(ui.ctx(), repo.clone(), range);
        files.mark_conflicts(conflicts);
        *slot = Some((scope, files));
    }
    &mut slot.as_mut().unwrap().1
}

enum Control {
    Keep,
    Close,
    Recheck,
    Swap,
    Switch(Mode),
}

fn previews(ui: &mut Ui, pair: &Pair) -> Control {
    let options = [
        (Mode::Merge, "Merge preview", TEAL),
        (Mode::Rebase, "Rebase preview", BLUE),
    ];
    if !options.iter().any(|(mode, ..)| pair.supports(*mode)) {
        return Control::Keep;
    }
    let hit = ui
        .button("Previews")
        .on_hover_text("Choose an integration preview   F2");
    let keyboard = hit.enabled() && ui.input_mut(|i| toggle_shortcut(i, Modifiers::NONE, Key::F2));
    if keyboard {
        Popup::toggle_id(ui.ctx(), Popup::default_response_id(&hit));
    }
    let mut result = Control::Keep;
    Popup::from_toggle_button_response(&hit)
        .width(330.)
        .show(|ui| {
            ui.set_width(314.);
            let mut first = keyboard || hit.clicked();
            for (next, label, color) in options {
                if !pair.supports(next) {
                    continue;
                }
                let choice = ui.add_sized(
                    [ui.available_width(), 26.],
                    Button::new(RichText::new(label).color(color)),
                );
                if first {
                    choice.request_focus();
                    first = false;
                }
                let direction = pair.title(next);
                ui.add(Label::new(&direction).truncate())
                    .on_hover_text(direction);
                if choice.clicked() {
                    result = Control::Switch(next);
                    ui.close();
                }
            }
        });
    result
}

fn controls(
    ui: &mut Ui,
    area: Rect,
    pair: &Pair,
    mode: Mode,
    failed: bool,
    data: &Read<Content>,
    pull: bool,
) -> Control {
    let mut result = Control::Keep;
    let narrow = area.width() < 900.0;
    let mid = area.top() + (area.height() - 24.0) * 0.55;
    let bar = Rect::from_center_size(pos2(area.center().x, mid), vec2(area.width(), 32.0));
    let mut ui = pane(ui, bar, "preview title");
    let (color, merge) = if matches!(mode, Mode::Merge | Mode::Squash) {
        (TEAL, true)
    } else {
        (BLUE, false)
    };
    let center = pos2(area.left() + 15.0, mid);
    if mode == Mode::Compare {
        arrows(ui.painter(), center, true, color);
    } else {
        branch_icon(ui.painter(), center, color, merge);
    }
    ui.spacing_mut().button_padding = vec2(if narrow { 6.0 } else { 10.0 }, 4.0);
    ui.spacing_mut().item_spacing.x = if narrow { 2.0 } else { 6.0 };
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui
            .button("Close")
            .on_hover_text("Back to history   Esc")
            .clicked()
        {
            result = Control::Close;
        }
        details::button(ui, pair, mode, data);
        if !failed
            && ui
                .button("Recheck")
                .on_hover_text("Verify these tips and worktree again")
                .clicked()
        {
            result = Control::Recheck;
        }
        let picked = matches!(mode, Mode::CherryPick | Mode::Revert);
        if !pull && !picked && ui.button("Swap sides").clicked() {
            result = Control::Swap;
        }
        if !pull && narrow && mode == Mode::Compare {
            let preview = previews(ui, pair);
            if matches!(preview, Control::Switch(_)) {
                result = preview;
            }
        }
        for (next, label, accent) in [
            (Mode::Rebase, "Rebase preview", BLUE),
            (Mode::Merge, "Merge preview", TEAL),
            (Mode::Compare, "Compare", BLUE),
        ] {
            if next == mode
                || (!pull && narrow && next != Mode::Compare)
                || (picked && next != Mode::Compare)
            {
                continue;
            }
            let label = match (pull, next) {
                (true, Mode::Merge) => "Review merge",
                (true, Mode::Rebase) => "Review rebase",
                _ => label,
            };
            let supported = if pull && (mode == Mode::Rebase) != (next == Mode::Rebase) {
                let mut reversed = pair.clone();
                reversed.swap();
                reversed.supports(next)
            } else {
                pair.supports(next)
            };
            if !supported && !pull {
                continue;
            }
            if ui
                .add_enabled(
                    supported,
                    Button::new(RichText::new(label).color(accent)).frame_when_inactive(false),
                )
                .on_disabled_hover_text(details::unavailable(next))
                .clicked()
            {
                result = Control::Switch(next);
            }
        }
        let title = pair.title(mode);
        let x = area.left() + 42.0;
        let width = (ui.available_rect_before_wrap().right() - x - 8.0).max(0.0);
        text(
            ui.painter(),
            x,
            mid,
            width,
            &title,
            bold(if narrow { 19.0 } else { 24.0 }),
            INK,
        );
        ui.interact(
            Rect::from_min_size(pos2(x, bar.top()), vec2(width, bar.height())),
            ui.id().with("title"),
            Sense::hover(),
        )
        .on_hover_text(title);
    });
    result
}

fn scopes(ui: &mut Ui, current: &mut Scope, tabs: Vec<(Scope, String)>) {
    ScrollArea::horizontal()
        .id_salt("review scopes")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding = vec2(11.0, 5.0);
                for (scope, label) in tabs {
                    let active = *current == scope;
                    let accent = if scope == Scope::Conflicts {
                        AMBER
                    } else {
                        TEAL
                    };
                    let ink = if active || scope == Scope::Conflicts {
                        accent
                    } else {
                        TEXT
                    };
                    let hit = ui
                        .add(
                            Button::new(RichText::new(&label).color(ink))
                                .frame_when_inactive(false),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if active {
                        let r = hit.rect.shrink2(vec2(7.0, 0.0));
                        ui.painter()
                            .hline(r.x_range(), hit.rect.bottom() + 1.0, (2.0, accent));
                    }
                    hit.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::SelectableLabel,
                            hit.enabled(),
                            active,
                            &label,
                        )
                    });
                    if hit.gained_focus() {
                        hit.scroll_to_me(None);
                    }
                    if hit.clicked() {
                        *current = scope;
                    }
                }
            });
        });
}

fn footer(
    ui: &mut Ui,
    headline: &str,
    detail: &str,
    notice: Option<(&str, Color32)>,
    label: Option<&str>,
    action: &mut Action,
) -> bool {
    let area = ui.available_rect_before_wrap();
    let compact = area.width() < 900.0;
    let button_width = label.map_or(0.0, |label| {
        let text = ui
            .painter()
            .layout_no_wrap(label.to_owned(), bold(15.0), CANVAS);
        (text.size().x + 36.0)
            .max(if compact { 126.0 } else { 164.0 })
            .min(area.width() * 0.38)
    });
    let mut start = false;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if let Some(label) = label {
            start = ui
                .add_sized(
                    [button_width, if compact { 36.0 } else { 42.0 }],
                    Button::new(RichText::new(label).font(bold(15.0)).color(CANVAS))
                        .fill(TEAL)
                        .corner_radius(6)
                        .truncate(),
                )
                .on_hover_text(format!("{label}\n{detail}"))
                .clicked();
        }
        if ui
            .add(
                Button::new(
                    RichText::new(if label.is_some() { "Cancel" } else { "Done" })
                        .size(if compact { 14.0 } else { 15.5 }),
                )
                .frame_when_inactive(false)
                .min_size(vec2(if compact { 65.0 } else { 92.0 }, 36.0)),
            )
            .clicked()
        {
            *action = Action::Close;
        }
        let mut left = ui.available_rect_before_wrap();
        left.max.x -= 10.0;
        let y = left.center().y;
        let dy = if compact { 11.0 } else { 14.0 };
        let font = bold(if compact { 14.0 } else { 16.0 });
        let mut w = left.width();
        if let Some((note, color)) = notice {
            let width = ui
                .painter()
                .layout_no_wrap(note.to_owned(), FontId::proportional(14.0), color)
                .size()
                .x
                .min(w * 0.52);
            text(
                ui.painter(),
                left.right() - width,
                y - dy,
                width + 1.0,
                note,
                FontId::proportional(14.0),
                color,
            );
            w -= width + 16.0;
            if color == AMBER {
                ui.painter().text(
                    pos2(left.right() - width - 9., y - dy),
                    Align2::CENTER_CENTER,
                    "!",
                    bold(16.),
                    AMBER,
                );
                w -= 14.;
            }
        }
        text(ui.painter(), left.left(), y - dy, w, headline, font, INK);
        text(
            ui.painter(),
            left.left(),
            y + dy,
            left.width(),
            detail,
            FontId::proportional(if compact { 13.0 } else { 14.5 }),
            MUTED,
        );
        let hit = ui.interact(
            left,
            ui.id().with("outcome"),
            Sense::focusable_noninteractive(),
        );
        let message = format!(
            "{headline}\n{detail}{}",
            notice.map(|(n, _)| format!("\n{n}")).unwrap_or_default()
        );
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Label, hit.enabled(), &message));
        if hit.has_focus() && !hit.hovered() {
            hit.show_tooltip_text(&message);
        }
        hit.on_hover_text(message);
    });
    start
}

fn commits(
    ui: &mut Ui,
    rev: &Revision,
    side: &Side,
    color: Color32,
    action: &mut Action,
    loading: bool,
) -> bool {
    let mut more = false;
    let title = format!("{} only on {}", side.count, name(rev));
    let (header, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    ui.painter()
        .rect_filled(header, 5, color.gamma_multiply(0.08));
    text(
        ui.painter(),
        header.left() + 14.0,
        header.center().y,
        header.width() - 28.0,
        &title,
        FontId::proportional(15.0),
        color,
    );
    response.on_hover_text(title);
    let rows = side.commits.len() + usize::from(side.count > side.commits.len());
    ScrollArea::vertical()
        .id_salt(rev.id())
        .show_rows(ui, 32.0, rows, |ui, range| {
            for index in range {
                let Some((id, subject)) = side.commits.get(index) else {
                    if loading {
                        ui.spinner();
                    } else {
                        more = ui.button("Show more commits").clicked();
                    }
                    continue;
                };
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, subject));
                let p = ui.painter();
                if response.hovered() || response.has_focus() {
                    p.rect_filled(r, 5, TOOLBAR);
                }
                let node = r.left_center() + vec2(17.0, 0.0);
                if index > 0 {
                    p.vline(
                        node.x,
                        r.top() - 6.0..=node.y,
                        (1.5, color.gamma_multiply(0.48)),
                    );
                }
                if index + 1 < side.commits.len() {
                    p.vline(
                        node.x,
                        node.y..=r.bottom(),
                        (1.5, color.gamma_multiply(0.48)),
                    );
                }
                p.circle(node, 4.0, CANVAS, (1.8, color));
                text(
                    p,
                    node.x + 15.0,
                    node.y,
                    r.width() - 128.0,
                    subject,
                    FontId::proportional(15.0),
                    TEXT,
                );
                p.text(
                    r.right_center() - vec2(12.0, 0.0),
                    Align2::RIGHT_CENTER,
                    &id[..8],
                    FontId::monospace(13.0),
                    MUTED,
                );
                if response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!("{id}\n{subject}\nOpen in history"))
                    .clicked()
                {
                    *action = Action::Inspect(id.clone());
                }
            }
        });
    more
}

fn conflict_list(ui: &mut Ui, paths: &[std::path::PathBuf]) {
    ui.colored_label(
        MUTED,
        "Git predicts conflicts in these paths. No merge has started.",
    );
    ScrollArea::vertical().show_rows(ui, 34.0, paths.len(), |ui, range| {
        for path in &paths[range] {
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, 5, if response.hovered() { TOOLBAR } else { PANEL });
            let c = rect.left_center() + vec2(20.0, 0.0);
            p.circle_stroke(c, 8.0, (1.5, AMBER));
            p.text(
                c,
                Align2::CENTER_CENTER,
                "!",
                FontId::monospace(13.0),
                AMBER,
            );
            let value = path.to_string_lossy();
            text(
                p,
                c.x + 20.0,
                c.y,
                rect.width() - 50.0,
                &value,
                FontId::monospace(14.0),
                TEXT,
            );
            response.on_hover_text(value.as_ref());
        }
    });
}
