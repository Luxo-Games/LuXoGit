//! Per-worktree branch interactions. A drop can only open a menu or comparison.
pub(crate) mod visuals;

use crate::{history::Pill, inspector::Read, review::ReviewView, session::Job, theme::*};
use eframe::egui::*;
use luxogit_core::{Ref, RefKind, Repository, Revision};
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
            Mode::Compare => true,
            Mode::Merge => matches!(self.source, Revision::Named(_)) && self.target.local(),
            Mode::Rebase => self.source.local() && self.target.local(),
        }
    }

    pub fn title(&self, mode: Mode) -> String {
        let a = name(&self.source);
        let b = name(&self.target);
        match mode {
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
    source: Ref,
    style: Pill,
    origin: Id,
    from: Option<Rect>,
    target: Option<(Revision, Rect)>,
}

struct Menu {
    pair: Pair,
    origin: Option<Id>,
    at: Option<Rect>,
    checked: Read<()>,
    focus_action: Option<Mode>,
}

#[derive(Default)]
pub struct Branches {
    drag: Option<Drag>,
    menu: Option<Menu>,
    restore_focus: Option<Id>,
    pub review: Option<ReviewView>,
}

impl Branches {
    pub fn busy(&self) -> bool {
        self.drag.is_some() || self.menu.is_some()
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
            focus_action: Some(if pair.supports(Mode::Merge) {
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
            self.drag = Some(Drag {
                source: r.clone(),
                style,
                origin: response.id,
                from: None,
                target: None,
            });
            ctx.request_repaint();
        }
        if response.secondary_clicked()
            || (response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F10)))
        {
            self.picker(ctx, repo, Some(r), Some(response.id));
        }
        let is_ref = |rev: &Revision| matches!(rev, Revision::Named(other) if r.name == other.name);
        if let Some(drag) = &mut self.drag {
            let rect = response.rect.intersect(ui.clip_rect());
            if response.id == drag.origin && rect.is_positive() {
                drag.from = Some(rect);
                visuals::highlight(ui.painter(), response.rect, BLUE, false);
            } else if response.contains_pointer() && r.name != drag.source.name {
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
        } else if response.has_focus() {
            ui.painter()
                .rect_stroke(response.rect, 4, (1.5, TEAL), StrokeKind::Inside);
        }
    }

    pub fn row_target(&mut self, ui: &Ui, response: &Response, id: &str) {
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
                    source: Revision::Named(drag.source),
                    target,
                };
                if pair.supports(Mode::Merge) {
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
                drag.source.short(),
                drag.style,
                from,
                target.as_ref(),
            );
        }
    }

    pub fn overlay(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        // The modal still owns input for one frame after dismissal. Wait
        // until the underlying graph and sidebar have registered again.
        if let Some(origin) = self.restore_focus.take() {
            ctx.memory_mut(|m| m.request_focus(origin));
            ctx.request_repaint();
        }
        self.finish_drag(ctx, repo);
        let Some(menu) = &mut self.menu else { return };
        let id = Id::new(("Branch actions", &repo.root));
        let mut modal = Modal::new(id)
            .backdrop_color(Color32::from_black_alpha(54))
            .frame(visuals::menu_frame());
        if let Some(rect) = menu.at {
            let pos = visuals::place(ctx.content_rect(), rect, vec2(432.0, 322.0));
            modal = modal.area(
                Area::new(id)
                    .kind(UiKind::Modal)
                    .order(Order::Foreground)
                    .sense(Sense::hover())
                    .fixed_pos(pos)
                    .constrain(true),
            );
        }
        let result = modal.show(ctx, |ui| menu.show(ui, repo));
        if result.should_close() || !ctx.input(|i| i.focused) {
            self.restore_focus = menu.origin;
            ctx.request_repaint();
            self.menu = None;
        } else if let Some(mode) = result.inner {
            self.review = Some(ReviewView::new(ctx, repo, menu.pair.clone(), mode));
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
    fn show(&mut self, ui: &mut Ui, repo: &Arc<Repository>) -> Option<Mode> {
        ui.set_width(410.0);
        ui.set_min_height(296.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.add_space(2.0);
            ui.label(RichText::new("Branch actions").strong().size(17.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(Button::new(RichText::new("×").size(19.0)).frame(false))
                    .on_hover_text("Cancel   Esc")
                    .clicked()
                {
                    ui.close();
                }
                ui.label(RichText::new("Preview only").color(MUTED).size(13.0));
            });
        });
        let changed = ui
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
        if same(&self.pair.source, &self.pair.target) {
            ui.colored_label(AMBER, "Choose two different refs.");
            return None;
        }
        if self.checked.show(ui).is_none() {
            if matches!(self.checked, Read::Loading(_)) {
                ui.colored_label(MUTED, "Checking branch tips…");
            }
            return None;
        }
        let mut actions = Vec::new();
        for mode in [Mode::Merge, Mode::Compare, Mode::Rebase] {
            let label = match mode {
                Mode::Compare => "Compare branches".to_owned(),
                _ => format!("{}…", self.pair.title(mode)),
            };
            let enabled = self.pair.supports(mode);
            let response = visuals::action(ui, &label, mode, enabled);
            if enabled {
                actions.push((mode, response));
            }
        }
        let mut focus = self.focus_action.take();
        if !Popup::is_any_open(ui.ctx()) {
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
        for (mode, response) in actions {
            if focus == Some(mode) {
                response.request_focus();
                ui.ctx().request_repaint();
            }
            if response.clicked() {
                chosen = Some(mode);
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.add_space(2.0);
            {
                let (rect, _) = ui.allocate_exact_size(vec2(12.0, 20.0), Sense::hover());
                let c = rect.center();
                let p = ui.painter();
                let stroke = Stroke::new(1.2_f32, MUTED);
                p.circle_stroke(c - vec2(0.0, 2.0), 3.0, stroke);
                p.rect(
                    Rect::from_center_size(c + vec2(0.0, 3.0), vec2(10.0, 7.0)),
                    1,
                    TOOLBAR,
                    stroke,
                    StrokeKind::Inside,
                );
                ui.add_enabled(
                    false,
                    Button::new(RichText::new("Squash merge").size(13.0)).frame(false),
                )
                .on_disabled_hover_text("Unavailable in this read-only build.");
                ui.add_space(6.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(Button::new(RichText::new("Cancel").size(13.0).color(MUTED)).frame(false))
                    .clicked()
                {
                    ui.close();
                }
                ui.label(
                    RichText::new("Esc")
                        .monospace()
                        .size(12.0)
                        .color(TEXT)
                        .background_color(LINE),
                );
            });
        });
        chosen
    }
}
