//! Per-worktree branch interactions. A drop can only open a menu or comparison.
pub(crate) mod admin;
mod commit;
mod picks;
pub(crate) mod quick;
pub(crate) mod visuals;

use crate::{
    history::Pill, inspector::Read, operation::Request, review::ReviewView, session::Job, theme::*,
};
use eframe::egui::*;
use luxogit_core::{Checkout, Ref, RefKind, Repository, Revision};
use std::sync::Arc;

pub fn name(rev: &Revision) -> String {
    match rev {
        Revision::Named(r) => ref_label(r),
        Revision::Commit(id) => format!("Commit {}", &id[..8]),
    }
}

fn ref_label(r: &Ref) -> String {
    match r.kind {
        RefKind::Local => r.short().into(),
        RefKind::Remote => format!("Remote · {}", r.short()),
        RefKind::Tag => format!("Tag · {}", r.short()),
    }
}

fn same(a: &Revision, b: &Revision) -> bool {
    match (a, b) {
        (Revision::Named(a), Revision::Named(b)) => a.name == b.name,
        (Revision::Commit(a), Revision::Commit(b)) => a == b,
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Merge,
    Compare,
    Rebase,
    Squash,
    CherryPick,
    Revert,
}

#[derive(Clone)]
pub struct Pair {
    pub source: Revision,
    pub target: Revision,
}

impl Pair {
    pub fn swap(&mut self) {
        std::mem::swap(&mut self.source, &mut self.target);
    }

    pub fn supports(&self, mode: Mode) -> bool {
        match mode {
            Mode::CherryPick | Mode::Revert => {
                matches!(self.source, Revision::Commit(_)) && self.target.local()
            }
            Mode::Squash => self.source.local() && self.target.local(),
            Mode::Compare => true,
            Mode::Merge => matches!(self.source, Revision::Named(_)) && self.target.local(),
            Mode::Rebase => self.source.can_rebase_onto(&self.target),
        }
    }

    pub fn title(&self, mode: Mode) -> String {
        let a = name(&self.source);
        let b = name(&self.target);
        match mode {
            Mode::Squash => format!("Squash merge {a} into {b}"),
            Mode::CherryPick => format!("Cherry-pick {} onto {b}", &self.source.id()[..8]),
            Mode::Revert => format!("Revert {} on {b}", &self.source.id()[..8]),
            Mode::Merge => format!("Merge {a} into {b}"),
            Mode::Compare => format!("Compare {b} → {a}"),
            Mode::Rebase => format!("Rebase {a} onto {b}"),
        }
    }

    fn validate(&self, ctx: &Context, repo: &Arc<Repository>) -> Read<()> {
        let repo = repo.clone();
        let pair = self.clone();
        Read::Loading(Job::spawn(ctx, move || {
            repo.verify_pair(&pair.source, &pair.target)
        }))
    }
}

struct Drag {
    source: Revision,
    style: Pill,
    origin: Id,
    from: Option<Rect>,
    target: Option<(Revision, Rect)>,
}

struct LabelClick {
    id: Id,
    branch: Ref,
    pos: Pos2,
    deadline: f64,
}

struct Menu {
    pair: Pair,
    origin: Option<Id>,
    at: Option<Rect>,
    checked: Read<()>,
    focus_action: Option<Mode>,
    anchor: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Manage(admin::Action),
    CopyName,
    Preview(Mode),
    Checkout,
    Pick,
    Create,
    NewWorktree,
    Copy,
    Snapshot,
}

#[derive(Default)]
pub struct Branches {
    pub(crate) worktree_start: Option<Revision>,
    pub(crate) picks: picks::Picks,
    admin: Option<admin::Dialog>,
    click: Option<LabelClick>,
    pub request: Option<Request>,
    pub receipt: Option<String>,
    pub published: Option<(luxogit_core::tools::Access, String)>,
    pub after: Option<crate::navigation::After>,
    pub worktree: Option<luxogit_core::WorktreeInUse>,
    pub checkout_blocker: Option<String>,
    commit: Option<commit::Menu>,
    drag: Option<Drag>,
    menu: Option<Menu>,
    restore_focus: Option<Id>,
    pub review: Option<ReviewView>,
    pub edit: Option<crate::changes::EditReview>,
}

impl Branches {
    pub fn pushed(&mut self, route: &luxogit_core::sync::Destination) {
        self.published = route
            .request_access()
            .map(|access| (access, route.branch().into()));
    }

    /// Delay opening the inspector. On a small layout it can replace the
    /// entire graph before the second press reaches the original label.
    pub fn inspect_click(&mut self, hit: &Response, branch: &Ref, checked: bool) -> bool {
        if !hit.clicked() {
            return false;
        }
        let previous = self.click.take();
        if checked || !hit.clicked_by(PointerButton::Primary) {
            return true;
        }
        let Some(pos) = hit.interact_pointer_pos() else {
            return true;
        };
        let ctx = &hit.ctx;
        let time = ctx.input(|i| i.time);
        let (delay, distance) = ctx.options(|o| {
            (
                o.input_options.max_double_click_delay,
                o.input_options.max_click_dist,
            )
        });
        if let Some(first) = previous
            && first.id == hit.id
            && time <= first.deadline
            && first.pos.distance(pos) <= distance
            && first.branch.name == branch.name
            && first.branch.tip == branch.tip
        {
            self.activate(first.branch, hit.id);
        } else {
            self.click = Some(LabelClick {
                id: hit.id,
                branch: branch.clone(),
                pos,
                deadline: time + delay,
            });
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay));
        }
        ctx.request_repaint();
        false
    }

    fn activate(&mut self, branch: Ref, origin: Id) {
        self.click = None;
        match branch.kind {
            RefKind::Remote => self.commit = Some(commit::Menu::remote(branch, origin)),
            RefKind::Tag => self.commit = Some(commit::Menu::tag(branch, origin)),
            RefKind::Local => self.request = Some(Request::Checkout(Checkout::Branch(branch))),
        }
    }

    pub fn single_click(&mut self, ctx: &Context) -> Option<String> {
        let click = self.click.as_ref()?;
        let distance = ctx.options(|o| o.input_options.max_click_dist);
        let (cancel, down, remaining) = ctx.input(|i| {
            let cancel = !i.focused
                || i.raw_scroll_delta != Vec2::ZERO
                || i.events
                    .iter()
                    .any(|e| matches!(e, Event::Key { pressed: true, .. }))
                || (i.pointer.any_pressed()
                    && (!i.pointer.primary_pressed()
                        || i.pointer
                            .interact_pos()
                            .is_none_or(|p| click.pos.distance(p) > distance)));
            (cancel, i.pointer.any_down(), click.deadline - i.time)
        });
        if cancel {
            self.click = None;
        } else if remaining > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
        } else if !down {
            return self.click.take().map(|c| c.branch.tip);
        }
        None
    }

    pub fn busy(&self) -> bool {
        self.admin.is_some()
            || self.edit.is_some()
            || self.drag.is_some()
            || self.menu.is_some()
            || self.commit.is_some()
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn picker(
        &mut self,
        ctx: &Context,
        repo: &Arc<Repository>,
        source: Option<&Ref>,
        origin: Option<Id>,
    ) {
        self.click = None;
        let Some(first) = repo.refs.first() else {
            return;
        };
        let source = source.unwrap_or_else(|| repo.refs.get(1).unwrap_or(first));
        let target = repo
            .refs
            .iter()
            .find(|r| r.name != source.name)
            .unwrap_or(first);
        let pair = Pair {
            source: Revision::Named(source.clone()),
            target: Revision::Named(target.clone()),
        };
        self.open(ctx, repo, pair, origin, None);
    }

    // Anchor to the clicked row, but return focus to the +N button if the row is transient.
    fn ref_actions(&mut self, repo: &Arc<Repository>, r: &Ref, hit: &Response, origin: Id) -> bool {
        let ctx = &hit.ctx;
        let requested = hit.secondary_clicked()
            || (hit.has_focus() && ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F10)));
        if !requested {
            return false;
        }
        self.picker(ctx, repo, Some(r), Some(origin));
        if let Some(menu) = &mut self.menu {
            menu.anchor = Some(hit.rect);
        }
        true
    }

    pub fn choose_action(&mut self, ctx: &Context, repo: &Arc<Repository>, mode: Mode) {
        self.picker(ctx, repo, None, None);
        if let Some(menu) = &mut self.menu {
            menu.focus_action = Some(mode);
        }
    }

    fn open(
        &mut self,
        ctx: &Context,
        repo: &Arc<Repository>,
        pair: Pair,
        origin: Option<Id>,
        at: Option<Rect>,
    ) {
        self.menu = Some(Menu {
            checked: pair.validate(ctx, repo),
            anchor: None,
            focus_action: Some(if pair.supports(Mode::CherryPick) {
                Mode::CherryPick
            } else if pair.supports(Mode::Merge) {
                Mode::Merge
            } else {
                Mode::Compare
            }),
            pair,
            origin,
            at,
        });
        ctx.request_repaint();
    }

    /// The same painted rect is used for picking and targeting a label in
    /// either pane. A name, not just its commit, identifies the branch.
    pub fn reference(
        &mut self,
        ui: &Ui,
        repo: &Arc<Repository>,
        r: &Ref,
        response: &Response,
        style: Pill,
    ) {
        let ctx = ui.ctx();
        if response.drag_started_by(PointerButton::Primary) {
            self.click = None;
            self.drag = Some(Drag {
                source: Revision::Named(r.clone()),
                style,
                origin: response.id,
                from: None,
                target: None,
            });
            ctx.request_repaint();
        }
        self.ref_actions(repo, r, response, response.id);
        let is_ref = |rev: &Revision| matches!(rev, Revision::Named(other) if r.name == other.name);
        if let Some(drag) = &mut self.drag {
            let rect = response.rect.intersect(ui.clip_rect());
            if response.id == drag.origin && rect.is_positive() {
                drag.from = Some(rect);
                visuals::highlight(ui.painter(), response.rect, BLUE, false);
            } else if response.contains_pointer() && !is_ref(&drag.source) {
                drag.target = Some((Revision::Named(r.clone()), rect));
                visuals::highlight(ui.painter(), response.rect, TEAL, true);
            }
        } else if let Some(menu) = &self.menu {
            let source = is_ref(&menu.pair.source);
            if source || is_ref(&menu.pair.target) {
                let color = if source { BLUE } else { TEAL };
                if menu.origin == Some(response.id)
                    || menu.at.is_some_and(|r| r.intersects(response.rect))
                {
                    visuals::highlight(ui.painter(), response.rect, color, !source);
                } else {
                    ui.painter()
                        .rect_filled(response.rect, 4, color.gamma_multiply(0.10));
                }
            }
        } else if self.click.as_ref().is_some_and(|c| c.id == response.id) {
            visuals::highlight(ui.painter(), response.rect, BLUE, false);
        } else if response.has_focus() {
            ui.painter()
                .rect_stroke(response.rect, 4, (1.5, TEAL), StrokeKind::Inside);
        }
    }

    pub fn row_target(&mut self, ui: &Ui, response: &Response, id: &str) {
        if response.drag_started_by(PointerButton::Primary) && self.drag.is_none() {
            self.click = None;
            self.drag = Some(Drag {
                source: Revision::Commit(id.into()),
                style: Pill {
                    kind: None,
                    owner: None,
                    dual: false,
                    checked: false,
                    color: BLUE,
                },
                origin: response.id,
                from: None,
                target: None,
            });
        }
        if let Some(drag) = &mut self.drag
            && drag.origin == response.id
        {
            drag.from = Some(response.rect.intersect(ui.clip_rect()));
            visuals::highlight(ui.painter(), response.rect, BLUE, false);
            return;
        }
        if let Some(drag) = &mut self.drag
            && response.contains_pointer()
        {
            let rect = response.rect.intersect(ui.clip_rect());
            drag.target = Some((Revision::Commit(id.into()), rect));
            let p = ui.painter();
            p.rect_filled(rect, 3, TEAL.gamma_multiply(0.09));
            p.rect_stroke(
                rect,
                3,
                (1.0, TEAL.gamma_multiply(0.64)),
                StrokeKind::Inside,
            );
            p.vline(rect.left() + 2.0, rect.y_range(), (3.0, TEAL));
        }
    }

    fn finish_drag(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        let Some(drag) = &mut self.drag else { return };
        let target = drag.target.take();
        let from = drag.from.take();
        if ctx.input_mut(|i| !i.focused || i.consume_key(Modifiers::NONE, Key::Escape)) {
            ctx.memory_mut(|m| m.request_focus(drag.origin));
            ctx.stop_dragging();
            self.drag = None;
            return;
        }
        let pointer = ctx.pointer_interact_pos();
        if !ctx.input(|i| i.pointer.primary_down()) {
            let drag = self.drag.take().unwrap();
            if ctx.input(|i| i.pointer.primary_released())
                && let Some((target, rect)) = target
            {
                let pair = Pair {
                    source: drag.source,
                    target,
                };
                if pair.supports(Mode::Merge) || pair.supports(Mode::CherryPick) {
                    self.open(ctx, repo, pair, Some(drag.origin), Some(rect));
                } else {
                    self.review = Some(ReviewView::new(ctx, repo, pair, Mode::Compare));
                }
            }
            ctx.request_repaint();
            return;
        }
        ctx.set_cursor_icon(if target.is_some() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::NoDrop
        });
        if let Some(pos) = pointer {
            visuals::drag_badge(
                ctx,
                pos,
                match &drag.source {
                    Revision::Named(r) => r.short(),
                    Revision::Commit(id) => &id[..8],
                },
                drag.style,
                from,
                target.as_ref(),
            );
        }
    }

    pub fn overlay(&mut self, ctx: &Context, repo: &Arc<Repository>, always_preview: bool) {
        if self.edit.is_some() {
            self.edit_overlay(ctx, repo);
            return;
        }
        // The modal still owns input for one frame after dismissal. Wait
        // until the underlying graph and sidebar have registered again.
        if let Some(origin) = self.restore_focus.take() {
            ctx.memory_mut(|m| m.request_focus(origin));
            ctx.request_repaint();
        }
        self.finish_drag(ctx, repo);
        if self.commit.is_some() {
            self.commit_overlay(ctx, repo);
            return;
        }
        let Some(menu) = &mut self.menu else { return };
        let id = Id::new(("Branch actions", &repo.root));
        let mut modal = Modal::new(id)
            .backdrop_color(Color32::from_black_alpha(54))
            .frame(visuals::menu_frame());
        let automatic = !always_preview
            && matches!(&menu.pair.target,Revision::Named(r) if repo.branch.as_ref()==Some(&r.name));
        if let Some(rect) = menu.at.or(menu.anchor) {
            let size = if menu.at.is_some() {
                vec2(356., 230.)
            } else {
                vec2(378., 700_f32.min(ctx.content_rect().height() - 24.))
            };
            let pos = visuals::place(ctx.content_rect(), rect, size);
            modal = modal.area(
                Area::new(id)
                    .kind(UiKind::Modal)
                    .order(Order::Foreground)
                    .sense(Sense::hover())
                    .fixed_pos(pos)
                    .constrain(true),
            );
        }
        let result = modal.show(ctx, |ui| {
            if menu.anchor.is_some() {
                ui.set_width(346.);
                // The first pass can contain only the tip-check spinner.
                // Don't limit subsequent passes to that cached tiny height.
                let height = (ctx.content_rect().height() - 52.).max(125.);
                ui.set_max_height(height);
                ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| menu.show(ui, repo, automatic))
                    .inner
            } else {
                menu.show(ui, repo, automatic)
            }
        });
        if result.should_close() || !ctx.input(|i| i.focused) {
            self.restore_focus = menu.origin;
            ctx.request_repaint();
            self.menu = None;
        } else if let Some(choice) = result.inner {
            match choice {
                Choice::Preview(Mode::Merge) if automatic && !ctx.input(|i| i.modifiers.shift) => {
                    self.request = Some(Request::MergeIfClean(menu.pair.clone()));
                }
                Choice::Preview(mode) => {
                    self.review = Some(ReviewView::new(ctx, repo, menu.pair.clone(), mode))
                }
                other => {
                    let menu = self.menu.take().unwrap();
                    let origin = menu.origin.unwrap_or(id);
                    if let Revision::Named(branch) = menu.pair.source {
                        match other {
                            Choice::Manage(action) => {
                                self.manage(ctx, repo, action, branch, origin)
                            }
                            Choice::CopyName => {
                                ctx.copy_text(branch.short().to_owned());
                                self.restore_focus = Some(origin);
                            }
                            Choice::Checkout => self.activate(branch, origin),
                            Choice::Pick => self.picker(ctx, repo, Some(&branch), Some(origin)),
                            Choice::Create => self.create_here(ctx, &branch.tip, origin),
                            Choice::NewWorktree => {
                                self.worktree_start = Some(Revision::Named(branch))
                            }
                            Choice::Copy => ctx.copy_text(branch.tip[..7].to_owned()),
                            Choice::Snapshot => {
                                self.commit = Some(commit::Menu::snapshot(branch.tip, origin))
                            }
                            Choice::Preview(_) => unreachable!(),
                        }
                        ctx.request_repaint();
                    }
                    return;
                }
            }
            self.menu = None;
        }
    }
}

fn picker(ui: &mut Ui, repo: &Repository, label: &str, rev: &mut Revision, color: Color32) -> bool {
    let mut changed = false;
    ui.allocate_ui_with_layout(vec2(184.0, 56.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(184.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(13.0).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(&rev.id()[..8])
                        .monospace()
                        .size(12.0)
                        .color(MUTED),
                )
                .on_hover_text(rev.id());
            });
        });
        ComboBox::from_id_salt(label)
            .width(184.0)
            .truncate()
            .selected_text(name(rev))
            .show_ui(ui, |ui| {
                ui.set_width(265.0);
                for r in &repo.refs {
                    let selected = matches!(rev, Revision::Named(old) if r.name == old.name);
                    if ui
                        .add(Button::selectable(selected, ref_label(r)).truncate())
                        .on_hover_text(&r.name)
                        .clicked()
                        && !selected
                    {
                        *rev = Revision::Named(r.clone());
                        changed = true;
                    }
                }
            })
            .response
            .on_hover_text(name(rev));
    });
    changed
}

impl Menu {
    fn show(&mut self, ui: &mut Ui, repo: &Arc<Repository>, automatic: bool) -> Option<Choice> {
        let context = self.anchor.is_some();
        let quick = self.at.is_some() || context;
        ui.set_width(if quick { 346. } else { 410. });
        ui.spacing_mut().item_spacing.y = if context { 1. } else { 2. };
        let title = if context {
            format!(
                "{} · {}",
                name(&self.pair.source),
                &self.pair.source.id()[..7]
            )
        } else if quick {
            format!("{} → {}", name(&self.pair.source), name(&self.pair.target))
        } else {
            "Branch actions".into()
        };
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.), Sense::hover());
        text(
            ui.painter(),
            header.left() + 6.,
            header.center().y,
            header.width() - 38.,
            &title,
            bold(13.),
            MUTED,
        );
        let close = ui.interact(
            Rect::from_center_size(header.right_center() - vec2(12., 0.), Vec2::splat(25.)),
            ui.id().with("close"),
            Sense::click(),
        );
        crate::icons::paint(
            ui,
            "Close",
            close.rect.center(),
            19.,
            if close.hovered() { INK } else { MUTED },
        );
        if close.on_hover_text("Cancel   Esc").clicked() {
            ui.close();
        }
        let changed = !quick
            && ui
                .horizontal(|ui| {
                    let source = picker(ui, repo, "Source", &mut self.pair.source, BLUE);
                    let (gap, _) = ui.allocate_exact_size(vec2(26.0, 56.0), Sense::hover());
                    ui.painter().arrow(
                        gap.center() + vec2(-8.0, 10.0),
                        vec2(16.0, 0.0),
                        (1.6, MUTED),
                    );
                    let target = picker(ui, repo, "Target", &mut self.pair.target, TEAL);
                    source || target
                })
                .inner;
        if changed {
            self.checked = self.pair.validate(ui.ctx(), repo);
        }
        ui.separator();
        if self.checked.show(ui).is_none() {
            if matches!(self.checked, Read::Loading(_)) {
                ui.colored_label(MUTED, "Checking branch tips…");
            }
            return None;
        }
        let mut actions = Vec::new();
        let mut add = |ui: &mut Ui, label: &str, icon: &str, choice: Choice, enabled: bool| {
            let hit = ui
                .add_enabled_ui(enabled, |ui| quick::item(ui, icon, label, false))
                .inner;
            if enabled {
                actions.push((choice, hit.on_hover_text(label)));
            }
        };
        if self.at.is_none()
            && let Revision::Named(r) = &self.pair.source
            && repo.branch.as_ref() != Some(&r.name)
        {
            let label = match r.kind {
                RefKind::Remote => format!("Track {}…", r.short()),
                RefKind::Tag => format!("Checkout tag {}…", r.short()),
                RefKind::Local => format!("Checkout {}", r.short()),
            };
            add(ui, &label, "Branch", Choice::Checkout, true);
        }
        if context {
            add(ui, "Checkout commit…", "History", Choice::Snapshot, true);
            add(ui, "New branch here…", "Plus", Choice::Create, true);
            ui.separator();
            add(
                ui,
                "Compare or integrate with…",
                "Branch",
                Choice::Pick,
                true,
            );
        }

        if same(&self.pair.source, &self.pair.target) {
            ui.colored_label(MUTED, "Choose two different refs to preview changes.");
        } else {
            let modes: &[Mode] = if matches!(self.pair.source, Revision::Commit(_)) {
                &[Mode::CherryPick, Mode::Compare]
            } else if self.pair.source.local() {
                &[Mode::Merge, Mode::Compare, Mode::Squash, Mode::Rebase]
            } else {
                &[Mode::Merge, Mode::Compare]
            };
            for &mode in modes {
                let label = match mode {
                    Mode::Compare if matches!(self.pair.source, Revision::Commit(_)) => {
                        "Compare commits".to_owned()
                    }
                    Mode::Compare => "Compare branches".to_owned(),
                    Mode::Merge if automatic => self.pair.title(mode),
                    _ => format!("{}…", self.pair.title(mode)),
                };
                let enabled = self.pair.supports(mode);
                let icon = if mode == Mode::Compare {
                    "History"
                } else {
                    "Branch"
                };
                add(ui, &label, icon, Choice::Preview(mode), enabled);
                if mode == Mode::Merge && enabled && automatic {
                    ui.label(
                        RichText::new("         Merge if clean  ·  Shift to preview")
                            .size(12.)
                            .color(TEAL),
                    );
                }
            }
        }
        if context {
            use admin::Action::*;
            ui.separator();
            add(
                ui,
                "New branch in worktree…",
                "Plus",
                Choice::NewWorktree,
                true,
            );
            if let Revision::Named(r) = &self.pair.source {
                if r.kind == RefKind::Local {
                    add(ui, "Push branch…", "Push", Choice::Manage(Push), true);
                    add(ui, "Set upstream…", "Remote", Choice::Manage(Set), true);
                    add(
                        ui,
                        "Unset upstream",
                        "Remote",
                        Choice::Manage(Unset),
                        r.upstream.is_some(),
                    );
                    if r.upstream.is_none() {
                        ui.small("         No upstream configured");
                    }
                    ui.separator();
                    add(ui, "Rename branch…", "Branch", Choice::Manage(Rename), true);
                }
                if r.kind != RefKind::Tag {
                    add(ui, "Copy branch name", "Copy", Choice::CopyName, true);
                }
            }
            add(ui, "Copy short ID", "Copy", Choice::Copy, true);
            if let Revision::Named(r) = &self.pair.source {
                match r.kind {
                    RefKind::Local => {
                        ui.separator();
                        add(
                            ui,
                            "Bulk branch cleanup…",
                            "Local",
                            Choice::Manage(Bulk),
                            true,
                        );
                        add(
                            ui,
                            "Delete local branch…",
                            "Close",
                            Choice::Manage(Delete),
                            true,
                        );
                    }
                    RefKind::Remote => {
                        ui.separator();
                        add(
                            ui,
                            "Prune stale branches…",
                            "Remote",
                            Choice::Manage(Prune),
                            true,
                        );
                        add(
                            ui,
                            "Delete remote branch…",
                            "Close",
                            Choice::Manage(DeleteRemote),
                            true,
                        );
                    }
                    RefKind::Tag => (),
                }
            }
        }
        let mut focus = self.focus_action.take().map(Choice::Preview);
        if !actions.is_empty() && !Popup::is_any_open(ui.ctx()) {
            let step = ui.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    actions.len() - 1
                } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    1
                } else {
                    0
                }
            });
            if step > 0 {
                // Consume arrows once, skipping actions disabled for these refs.
                ui.memory_mut(|m| m.move_focus(FocusDirection::None));
                let at = actions.iter().position(|(_, r)| r.has_focus()).unwrap_or(0);
                focus = Some(actions[(at + step) % actions.len()].0);
            }
        }
        let mut chosen = None;
        for (choice, response) in actions {
            if focus == Some(choice) {
                response.request_focus();
                response.scroll_to_me(None);
                ui.ctx().request_repaint();
            }
            if response.clicked() {
                chosen = Some(choice);
            }
        }
        if !quick && quick::item(ui, "Close", "Cancel", false).clicked() {
            ui.close();
        }
        chosen
    }
}
