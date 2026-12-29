//! Commit actions keep their own target. Opening or dismissing the menu
//! must never change the inspector's selection or resolve a branch by row.
use super::{Branches, Mode, Pair, visuals};
use crate::{review::ReviewView, theme::*};
use eframe::egui::*;
use luxogit_core::{Checkout, Commit, Ref, RefKind, Repository, Revision};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    Actions,
    Confirm,
    Create,
}

pub(super) struct Menu {
    at: Revision,
    subject: String,
    locals: Vec<usize>,
    origin: Id,
    anchor: Option<Pos2>,
    page: Page,
    fresh: bool,
    name: String,
    checkout: bool,
    merge: bool,
    queued: usize,
}

enum Action {
    Open(Page),
    Switch(Checkout),
    CreateOnly,
    NewWorktree,
    CherryPick(Ref),
    AddPick,
    EditPicks,
    Revert,
    Reset,
    Compare(String),
    Copy,
}

impl Branches {
    pub fn commit_menu(
        &mut self,
        ctx: &Context,
        commit: &Commit,
        repo: &Repository,
        origin: Id,
        anchor: Option<Pos2>,
    ) {
        self.click = None;
        let mut menu = Menu::new(
            Revision::Commit(commit.id.clone()),
            commit.subject.clone(),
            origin,
            Page::Actions,
        );
        menu.anchor = anchor;
        menu.merge = commit.parents.len() > 1;
        menu.queued = self.picks.len();
        menu.locals = repo
            .refs
            .iter()
            .enumerate()
            .take_while(|(_, r)| r.kind == RefKind::Local)
            .filter_map(|(i, r)| (r.tip == commit.id).then_some(i))
            .collect();
        self.commit = Some(menu);
        ctx.request_repaint();
    }

    pub fn create_here(&mut self, ctx: &Context, id: &str, origin: Id) {
        self.click = None;
        self.commit = Some(Menu::new(
            Revision::Commit(id.into()),
            format!("Starting commit {}", &id[..8]),
            origin,
            Page::Create,
        ));
        ctx.request_repaint();
    }

    pub fn menu_commit(&self) -> Option<&str> {
        self.commit.as_ref().map(|m| m.at.id())
    }

    pub(super) fn commit_overlay(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        let Some(mut menu) = self.commit.take() else {
            return;
        };
        let id = Id::new(("commit actions", &repo.root, menu.at.id(), menu.page));
        let mut modal = Modal::new(id)
            .backdrop_color(Color32::from_black_alpha(if menu.page == Page::Actions {
                40
            } else {
                92
            }))
            .frame(visuals::menu_frame().inner_margin(14));
        if menu.page == Page::Actions
            && let Some(anchor) = menu.anchor
        {
            let pos = visuals::place(
                ctx.content_rect(),
                Rect::from_min_size(anchor, Vec2::ZERO),
                vec2(372.0, 552.0),
            );
            modal = modal.area(
                Area::new(id)
                    .kind(UiKind::Modal)
                    .order(Order::Foreground)
                    .sense(Sense::hover())
                    .fixed_pos(pos)
                    .constrain(true),
            );
        }
        let cancel = ctx.input_mut(|i| !i.focused || i.consume_key(Modifiers::NONE, Key::Escape));
        let result = modal.show(ctx, |ui| menu.show(ui, repo));
        menu.fresh = false;
        if cancel || result.should_close() {
            self.restore_focus = Some(menu.origin);
        } else {
            match result.inner {
                Some(Action::Open(page)) => {
                    menu.page = page;
                    menu.fresh = true;
                    self.commit = Some(menu);
                }
                Some(Action::Switch(request)) => {
                    self.request = Some(super::Request::Checkout(request))
                }
                Some(Action::NewWorktree) => self.worktree_start = Some(menu.at),
                Some(Action::CreateOnly) => {
                    self.request = Some(super::Request::CreateBranch {
                        name: menu.name,
                        at: menu.at,
                    });
                }
                Some(Action::CherryPick(target)) => {
                    let pair = Pair {
                        source: menu.at,
                        target: Revision::Named(target),
                    };
                    self.review = Some(ReviewView::new(ctx, repo, pair, Mode::CherryPick));
                }
                Some(Action::AddPick) => {
                    self.picks.add(repo, menu.at.id(), menu.subject, menu.merge)
                }
                Some(Action::EditPicks) => self.picks.requested = true,
                Some(Action::Revert) => self.review_revert(ctx, repo, menu.at.id()),
                Some(Action::Reset) => {
                    use luxogit_core::{ResetMode, TipEdit};
                    self.edit = Some(crate::changes::EditReview::tip(
                        ctx,
                        repo,
                        TipEdit::Reset(ResetMode::Soft, menu.at.id().to_owned()),
                    ));
                }
                Some(Action::Compare(head)) => {
                    let pair = Pair {
                        source: menu.at,
                        target: Revision::Commit(head),
                    };
                    self.review = Some(ReviewView::new(ctx, repo, pair, Mode::Compare));
                }
                Some(Action::Copy) => {
                    ctx.copy_text(menu.at.id().to_owned());
                    self.restore_focus = Some(menu.origin);
                }
                None => {
                    self.commit = Some(menu);
                    return;
                }
            }
        }
        ctx.request_repaint();
    }
}

impl Menu {
    fn new(at: Revision, subject: String, origin: Id, page: Page) -> Self {
        Self {
            at,
            subject,
            locals: Vec::new(),
            origin,
            anchor: None,
            page,
            fresh: true,
            name: String::new(),
            checkout: true,
            merge: false,
            queued: 0,
        }
    }

    pub(super) fn snapshot(id: String, origin: Id) -> Self {
        Self::new(
            Revision::Commit(id),
            "Commit snapshot".into(),
            origin,
            Page::Confirm,
        )
    }

    pub(super) fn remote(remote: Ref, origin: Id) -> Self {
        let title = format!("Track {}", remote.short());
        let suggested = remote
            .short()
            .split_once('/')
            .map_or("", |(_, name)| name)
            .to_owned();
        let mut menu = Self::new(Revision::Named(remote), title, origin, Page::Create);
        menu.name = suggested;
        menu
    }

    pub(super) fn tag(tag: Ref, origin: Id) -> Self {
        let title = format!("Tag {}", tag.short());
        Self::new(Revision::Named(tag), title, origin, Page::Confirm)
    }

    fn show(&mut self, ui: &mut Ui, repo: &Repository) -> Option<Action> {
        let width: f32 = if self.page == Page::Actions {
            342.0
        } else {
            424.0
        };
        ui.set_width(width.min(ui.ctx().content_rect().width() - 48.0));
        let (title, color) = match self.page {
            Page::Actions => ("Commit actions", BLUE),
            Page::Confirm => ("Check out this snapshot?", AMBER),
            Page::Create if matches!(&self.at, Revision::Named(r) if r.kind == RefKind::Remote) => {
                ("Remote branch", BLUE)
            }
            Page::Create => ("New branch", TEAL),
        };
        ui.horizontal(|ui| {
            node(ui, color);
            ui.label(RichText::new(title).strong().size(18.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(Button::new(RichText::new("×").size(18.0)).frame(false))
                    .on_hover_text("Cancel   Esc")
                    .clicked()
                {
                    ui.close();
                }
                ui.label(RichText::new(&self.at.id()[..8]).monospace().color(color))
                    .on_hover_text(self.at.id());
            });
        });
        ui.add(Label::new(RichText::new(&self.subject).color(MUTED)).truncate())
            .on_hover_text(&self.subject);
        ui.separator();
        match self.page {
            Page::Actions => {
                ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() - 130.).max(96.))
                    .min_scrolled_height((ui.ctx().content_rect().height() - 130.).max(96.))
                    .show(ui, |ui| self.actions(ui, repo))
                    .inner
            }
            Page::Confirm => self.confirm(ui),
            Page::Create => self.create(ui, repo),
        }
    }

    fn actions(&self, ui: &mut Ui, repo: &Repository) -> Option<Action> {
        ui.spacing_mut().item_spacing.y = 3.0;
        let mut choice = None;
        if !self.locals.is_empty() {
            ScrollArea::vertical()
                .max_height(102.0)
                .min_scrolled_height(102.0)
                .show_rows(ui, 32.0, self.locals.len(), |ui, rows| {
                    for i in rows {
                        let branch = &repo.refs[self.locals[i]];
                        let current = repo.branch.as_ref() == Some(&branch.name);
                        let title = if current {
                            format!("On {}", branch.short())
                        } else {
                            format!("Checkout {}", branch.short())
                        };
                        if item(ui, &title, Icon::Branch, !current)
                            .on_hover_text(&branch.name)
                            .clicked()
                            && !current
                        {
                            choice = Some(Action::Switch(Checkout::Branch(branch.clone())));
                        }
                    }
                });
            ui.separator();
        }
        let detach = item(ui, "Checkout commit…", Icon::Commit, true);
        if self.fresh {
            detach.request_focus();
        }
        if detach.clicked() {
            choice = Some(Action::Open(Page::Confirm));
        }
        if item(ui, "New branch here…", Icon::New, true).clicked() {
            choice = Some(Action::Open(Page::Create));
        }
        if item(ui, "New branch in worktree…", Icon::New, true).clicked() {
            choice = Some(Action::NewWorktree);
        }
        ui.separator();
        let current = repo.refs.iter().find(|r| {
            r.kind == RefKind::Local
                && Some(&r.name) == repo.branch.as_ref()
                && r.tip != self.at.id()
        });
        let hint = current.map_or_else(
            || "Choose a different commit and check out a local branch.".to_owned(),
            |r| format!("Review cherry-pick onto {}", r.short()),
        );
        if item(ui, "Cherry-pick…", Icon::Commit, current.is_some())
            .on_hover_text(hint)
            .clicked()
            && let Some(branch) = current
        {
            choice = Some(Action::CherryPick(branch.clone()));
        }
        let local = repo.branch.is_some() && repo.head.is_some();
        if item(ui, "Add to cherry-pick sequence", Icon::Commit, local)
            .on_hover_text("Collect commits for this tab in replay order")
            .clicked()
        {
            choice = Some(Action::AddPick);
        }
        if self.queued > 0
            && item(
                ui,
                &format!("Edit cherry-pick sequence ({})", self.queued),
                Icon::Commit,
                true,
            )
            .clicked()
        {
            choice = Some(Action::EditPicks);
        }
        if item(ui, "Revert commit…", Icon::Commit, local)
            .on_hover_text("Review the inverse patch in a new commit on the current branch")
            .clicked()
        {
            choice = Some(Action::Revert);
        }
        if item(ui, "Reset to commit…", Icon::Branch, local)
            .on_hover_text("Review a soft, mixed or hard reset of the current branch")
            .clicked()
        {
            choice = Some(Action::Reset);
        }
        if let Some(head) = &repo.head
            && item(ui, "Compare with HEAD", Icon::Compare, self.at.id() != head)
                .on_hover_text(format!("Compare with {}", &head[..8]))
                .clicked()
            && self.at.id() != head
        {
            choice = Some(Action::Compare(head.clone()));
        }
        if item(ui, "Copy commit ID", Icon::Copy, true).clicked() {
            choice = Some(Action::Copy);
        }
        choice
    }

    fn confirm(&self, ui: &mut Ui) -> Option<Action> {
        ui.colored_label(AMBER, format!("Detached HEAD at {}", &self.at.id()[..8]));
        ui.label("Your working tree will switch to this snapshot. New commits won’t belong to a branch. Create a branch here if you plan to keep working.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let cancel = ui.button("Cancel");
            if self.fresh {
                cancel.request_focus();
            }
            if cancel.clicked() {
                ui.close();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, "Checkout commit").clicked() {
                    Some(Action::Switch(Checkout::Detached(self.at.clone())))
                } else if ui.button("New branch here…").clicked() {
                    Some(Action::Open(Page::Create))
                } else {
                    None
                }
            })
            .inner
        })
        .inner
    }

    fn create(&mut self, ui: &mut Ui, repo: &Repository) -> Option<Action> {
        if let Revision::Named(remote) = &self.at
            && remote.kind == RefKind::Remote
        {
            let tracking = repo
                .refs
                .iter()
                .filter(|r| r.kind == RefKind::Local && r.upstream.as_ref() == Some(&remote.name))
                .collect::<Vec<_>>();
            if !tracking.is_empty() {
                ui.label("Already tracking this branch");
                let mut checkout = None;
                ScrollArea::vertical().max_height(90.0).show(ui, |ui| {
                    for local in tracking {
                        if repo.branch.as_ref() == Some(&local.name) {
                            ui.colored_label(TEAL, format!("On {}", local.short()));
                        } else if ui.button(format!("Checkout {}", local.short())).clicked() {
                            checkout = Some(Action::Switch(Checkout::Branch(local.clone())));
                        }
                    }
                });
                if checkout.is_some() {
                    return checkout;
                }
                ui.separator();
            }
        }
        let label = ui.label("Local branch name");
        let input = ui
            .add(
                TextEdit::singleline(&mut self.name)
                    .hint_text("feature/share")
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
        if self.fresh {
            input.request_focus();
        }
        ui.checkbox(&mut self.checkout, "Checkout after creation");
        let valid = repo.check_new_branch(&self.name);
        if !self.name.is_empty()
            && let Err(error) = &valid
        {
            ui.colored_label(AMBER, error.to_string());
        } else {
            ui.colored_label(
                MUTED,
                if self.checkout {
                    "Switch to the new branch at this commit."
                } else {
                    "Keep the current checkout and working files."
                },
            );
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                ui.close();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let submit = ui
                    .add_enabled_ui(valid.is_ok(), |ui| {
                        primary(
                            ui,
                            if self.checkout {
                                "Create and switch"
                            } else {
                                "Create branch"
                            },
                        )
                    })
                    .inner;
                let enter = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                (valid.is_ok() && (submit.clicked() || enter)).then(|| {
                    if !self.checkout {
                        return Action::CreateOnly;
                    }
                    Action::Switch(Checkout::Create {
                        name: self.name.clone(),
                        at: self.at.clone(),
                    })
                })
            })
            .inner
        })
        .inner
    }
}

enum Icon {
    Branch,
    Commit,
    New,
    Compare,
    Copy,
}

fn node(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(21.0), Sense::hover());
    commit_icon(ui.painter(), r.center(), color);
}

fn commit_icon(p: &Painter, c: Pos2, color: Color32) {
    p.hline(c.x - 10.0..=c.x - 5.0, c.y, (1.6, color));
    p.hline(c.x + 5.0..=c.x + 10.0, c.y, (1.6, color));
    p.circle_stroke(c, 5.0, (1.6, color));
}

fn item(ui: &mut Ui, title: &str, icon: Icon, enabled: bool) -> Response {
    let (r, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 32.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, title));
    let p = ui.painter();
    let c = r.left_center() + vec2(17.0, 0.0);
    if enabled && (response.has_focus() || response.hovered()) {
        p.rect_filled(r, 5, SELECTED);
        if response.has_focus() {
            p.rect_stroke(r, 5, (1.0, BLUE.gamma_multiply(0.65)), StrokeKind::Inside);
        }
    }
    match icon {
        Icon::Branch => visuals::branch_icon(p, c, GREEN, false),
        Icon::New => {
            p.hline(c.x - 6.0..=c.x + 6.0, c.y, (1.6, TEAL));
            p.vline(c.x, c.y - 6.0..=c.y + 6.0, (1.6, TEAL));
        }
        Icon::Commit => commit_icon(p, c, AMBER),
        Icon::Compare => visuals::arrows(p, c, true, if enabled { BLUE } else { MUTED }),
        Icon::Copy => {
            for offset in [-2.0, 2.0] {
                p.rect(
                    Rect::from_center_size(c + Vec2::splat(offset), vec2(10.0, 12.0)),
                    2,
                    PANEL,
                    (1.2, MUTED),
                    StrokeKind::Middle,
                );
            }
        }
    }
    text(
        p,
        r.left() + 36.0,
        c.y,
        r.width() - 42.0,
        title,
        FontId::proportional(15.0),
        if enabled { TEXT } else { MUTED },
    );
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}
