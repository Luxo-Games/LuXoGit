//! Per-worktree branch interactions. A drop can only open a menu or comparison.
use crate::{inspector::Read, review::ReviewView, session::Job, theme::*};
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

#[derive(Clone)]
pub struct Pair {
    pub source: Revision,
    pub target: Revision,
}

impl Pair {
    pub fn swap(&mut self) {
        std::mem::swap(&mut self.source, &mut self.target);
    }

    pub fn mergeable(&self) -> bool {
        matches!(self.source, Revision::Named(_)) && self.target.local()
    }

    pub fn title(&self, merge: bool) -> String {
        let a = name(&self.source);
        let b = name(&self.target);
        if merge {
            format!("Merge {a} into {b}")
        } else {
            format!("Compare {b} → {a}")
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
    origin: Id,
    target: Option<Revision>,
}

struct Menu {
    pair: Pair,
    origin: Option<Id>,
    at: Option<Pos2>,
    checked: Read<()>,
    focus_action: Option<bool>,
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
        at: Option<Pos2>,
    ) {
        self.menu = Some(Menu {
            checked: pair.validate(ctx, repo),
            focus_action: Some(pair.mergeable()),
            pair,
            origin,
            at,
        });
        ctx.request_repaint();
    }

    /// The same painted rect is used for picking and targeting a label in
    /// either pane. A name, not just its commit, identifies the branch.
    pub fn reference(&mut self, ui: &Ui, repo: &Arc<Repository>, r: &Ref, response: &Response) {
        let ctx = ui.ctx();
        if response.drag_started_by(PointerButton::Primary) {
            self.drag = Some(Drag {
                source: Revision::Named(r.clone()),
                origin: response.id,
                target: None,
            });
        }
        if response.secondary_clicked()
            || (response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F10)))
        {
            self.picker(ctx, repo, Some(r), Some(response.id));
        }
        let is_ref = |rev: &Revision| matches!(rev, Revision::Named(other) if r.name == other.name);
        let mut highlight = response.has_focus();
        if let Some(drag) = &mut self.drag {
            highlight |= is_ref(&drag.source);
            if response.contains_pointer() && !is_ref(&drag.source) {
                drag.target = Some(Revision::Named(r.clone()));
                highlight = true;
            }
        }
        if let Some(menu) = &self.menu {
            highlight |= is_ref(&menu.pair.source) || is_ref(&menu.pair.target);
        }
        if highlight {
            ui.painter()
                .rect_stroke(response.rect, 4, (1.5, TEAL), StrokeKind::Inside);
        }
    }

    pub fn row_target(&mut self, ui: &Ui, response: &Response, id: &str) {
        if let Some(drag) = &mut self.drag
            && response.contains_pointer()
        {
            drag.target = Some(Revision::Commit(id.into()));
            ui.painter()
                .rect_stroke(response.rect, 2, (1.0, BLUE), StrokeKind::Inside);
        }
    }

    fn finish_drag(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        let Some(drag) = &mut self.drag else { return };
        let target = drag.target.take();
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
                && let Some(target) = target
            {
                let pair = Pair {
                    source: drag.source,
                    target,
                };
                if pair.mergeable() {
                    self.open(ctx, repo, pair, Some(drag.origin), pointer);
                } else {
                    self.review = Some(ReviewView::new(ctx, repo, pair, false));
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
            let label = match target {
                Some(to) => format!("{}  →  {}", name(&drag.source), name(&to)),
                None => format!("Branch · {}", name(&drag.source)),
            };
            Area::new(Id::new("branch drag"))
                .order(Order::Tooltip)
                .interactable(false)
                .fixed_pos(pos + vec2(14.0, 14.0))
                .show(ctx, |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(360.0);
                        ui.colored_label(TEAL, label);
                    });
                });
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
        let mut modal = Modal::new(id);
        if let Some(pos) = menu.at {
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
        } else if let Some(merge) = result.inner {
            self.review = Some(ReviewView::new(ctx, repo, menu.pair.clone(), merge));
            self.menu = None;
        }
    }
}

fn picker(ui: &mut Ui, repo: &Repository, label: &str, rev: &mut Revision) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_sized([55.0, 25.0], Label::new(label));
        ComboBox::from_id_salt(label)
            .width(260.0)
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
            });
        ui.monospace(&rev.id()[..8]).on_hover_text(rev.id());
    });
    changed
}

impl Menu {
    fn show(&mut self, ui: &mut Ui, repo: &Arc<Repository>) -> Option<bool> {
        ui.set_width(425.0);
        ui.horizontal(|ui| {
            ui.heading("Branch actions");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Cancel").clicked() {
                    ui.close();
                }
            });
        });
        ui.separator();
        let mut changed = picker(ui, repo, "Source", &mut self.pair.source);
        changed |= picker(ui, repo, "Target", &mut self.pair.target);
        if changed {
            self.checked = self.pair.validate(ui.ctx(), repo);
        }
        ui.separator();
        if same(&self.pair.source, &self.pair.target) {
            ui.colored_label(AMBER, "Choose two different refs.");
            return None;
        }
        self.checked.show(ui)?;
        let mergeable = self.pair.mergeable();
        let mut chosen = None;
        let mut focus = self.focus_action.take();
        let cycle = !Popup::is_any_open(ui.ctx())
            && ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::ArrowUp)
                    || i.consume_key(Modifiers::NONE, Key::ArrowDown)
            });
        for merge in [true, false] {
            let label = if merge {
                format!("{}…", self.pair.title(true))
            } else {
                "Compare branches".into()
            };
            let enabled = !merge || mergeable;
            let response = ui.add_enabled(
                enabled,
                Button::new(label)
                    .wrap()
                    .min_size(vec2(ui.available_width(), 32.0)),
            );
            if cycle && merge {
                focus = Some(mergeable && !response.has_focus());
            }
            if focus == Some(merge) && enabled {
                response.request_focus();
            }
            if response.has_focus() {
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        response.id,
                        EventFilter {
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    )
                });
            }
            if response.clicked() {
                chosen = Some(merge);
            }
        }
        if !mergeable {
            ui.colored_label(AMBER, "Merge preview requires a local target.");
        }
        ui.horizontal(|ui| {
            for title in ["Rebase", "Squash merge"] {
                ui.add_enabled(false, Button::new(title))
                    .on_disabled_hover_text("Unavailable in this read-only build.");
            }
            ui.colored_label(MUTED, "Preview only");
        });
        chosen
    }
}
