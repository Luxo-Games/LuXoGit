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
    workspace::{Preferences, View},
};
use eframe::egui::*;
use luxogit_core::{Diff, Forecast, MergePlan, RebasePlan, Repository, Review, Revision, Side};
use std::sync::Arc;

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
    Request(Request),
}

enum Content {
    Standard(Review),
    Rebase(RebasePlan),
    Transplant(luxogit_core::Transplant, Box<luxogit_core::TransplantPlan>),
}

pub struct ReviewView {
    pair: Pair,
    mode: Mode,
    data: Read<Content>,
    scope: Scope,
    files: Option<(Scope, FileView)>,
    limit: usize,
}

impl ReviewView {
    pub fn interrupted(pair: Pair, error: std::io::Error) -> Self {
        Self {
            pair,
            mode: Mode::Merge,
            data: Read::Ready(Err(error)),
            scope: Scope::Incoming,
            files: None,
            limit: 100,
        }
    }

    pub fn new(ctx: &Context, repo: &Arc<Repository>, pair: Pair, mode: Mode) -> Self {
        let limit = if mode == Mode::Rebase { 32 } else { 100 };
        Self {
            data: Self::load(ctx, repo, &pair, mode, limit),
            pair,
            mode,
            limit,
            scope: if mode == Mode::Merge {
                Scope::Incoming
            } else {
                Scope::Tips
            },
            files: None,
        }
    }

    fn load(
        ctx: &Context,
        repo: &Arc<Repository>,
        pair: &Pair,
        mode: Mode,
        limit: usize,
    ) -> Read<Content> {
        if matches!(mode, Mode::CherryPick | Mode::Squash) {
            let op = if mode == Mode::Squash {
                luxogit_core::Transplant::Squash
            } else {
                luxogit_core::Transplant::CherryPick(None)
            };
            return transplant::load(ctx, repo, pair, op);
        }
        let pair = pair.clone();
        let repo = repo.clone();
        Read::Loading(Job::spawn(ctx, move || {
            if mode == Mode::Rebase {
                repo.rebase_preview(&pair.source, &pair.target, limit)
                    .map(Content::Rebase)
            } else {
                repo.review(&pair.source, &pair.target, mode == Mode::Merge, limit)
                    .map(Content::Standard)
            }
        }))
    }

    pub fn show(&mut self, ui: &mut Ui, repo: &Arc<Repository>, prefs: &mut Preferences) -> Action {
        let mut action = Action::Stay;
        let mut swap = false;
        let mut next = self.mode;
        let mut refresh = false;
        let mut more = false;
        let area = ui.available_rect_before_wrap().shrink2(vec2(16.0, 10.0));
        let mut body = ui.new_child(
            UiBuilder::new()
                .id(("branch review", &repo.root))
                .max_rect(area),
        );
        let ui = &mut body;
        ui.horizontal(|ui| {
            let accent = if self.mode == Mode::Merge { TEAL } else { BLUE };
            let (icon, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
            ui.painter()
                .rect_filled(icon, 8, accent.gamma_multiply(0.13));
            if self.mode == Mode::Compare {
                arrows(ui.painter(), icon.center(), true, accent);
            } else {
                branch_icon(
                    ui.painter(),
                    icon.center(),
                    accent,
                    self.mode == Mode::Merge,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button("Close")
                    .on_hover_text("Back to history   Esc")
                    .clicked()
                {
                    action = Action::Close;
                }
                if !(self.mode == Mode::Merge && matches!(self.data, Read::Ready(Err(_)))) {
                    refresh = ui
                        .button("Recheck")
                        .on_hover_text("Check these tips and worktree again")
                        .clicked();
                }
                if self.mode != Mode::CherryPick {
                    swap = ui.button("Swap sides").clicked();
                }
                let wide = area.width() >= 900.0;
                let shortcut = if self.mode == Mode::Compare {
                    Mode::Merge
                } else {
                    Mode::Compare
                };
                for (mode, label, color) in [
                    (Mode::Rebase, "Rebase preview", BLUE),
                    (Mode::Merge, "Merge preview", TEAL),
                    (Mode::Compare, "Compare", BLUE),
                ] {
                    if mode == self.mode
                        || (!wide && mode != shortcut)
                        || (self.mode == Mode::CherryPick && mode != Mode::Compare)
                    {
                        continue;
                    }
                    if ui
                        .add_enabled(
                            self.pair.supports(mode),
                            Button::new(RichText::new(label).color(color))
                                .corner_radius(5)
                                .fill(color.gamma_multiply(0.12))
                                .stroke((1.0, color.gamma_multiply(0.45))),
                        )
                        .on_disabled_hover_text(if mode == Mode::Rebase {
                            "Choose two local branches."
                        } else {
                            "Choose a named source and a local target."
                        })
                        .clicked()
                    {
                        next = mode;
                    }
                }
                let title = self.pair.title(self.mode);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(&title).size(20.0).strong()).truncate())
                        .on_hover_text(title);
                });
            });
        });
        if swap || next != self.mode || refresh {
            let mut pair = self.pair.clone();
            if swap {
                pair.swap();
            }
            if !pair.supports(next) {
                next = Mode::Compare;
            }
            *self = Self::new(ui.ctx(), repo, pair, next);
        }
        let pair = &self.pair;
        if self.mode == Mode::Merge
            && let Read::Ready(Err(error)) = &self.data
        {
            Frame::new()
                .fill(PANEL)
                .inner_margin(16)
                .corner_radius(8)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.colored_label(AMBER, "Review the branches again");
                    ui.label(error.to_string());
                    ui.add_space(4.0);
                    if primary(ui, "Refresh preview").clicked() {
                        action = Action::Request(Request::Refresh(pair.clone()));
                    }
                });
            return action;
        }
        let data = match self.data.show(ui) {
            None => {
                // A failed job may have just changed from Loading to Ready.
                // Show the recovery action even if the pointer is stationary.
                if self.mode == Mode::Merge && matches!(self.data, Read::Ready(Err(_))) {
                    ui.ctx().request_repaint();
                }
                return action;
            }
            Some(Content::Standard(data)) => data,
            Some(Content::Transplant(op, plan)) => {
                if let Some(next) = transplant::overview(ui, pair, *op, plan, &mut action) {
                    self.files = None;
                    self.data = transplant::load(ui.ctx(), repo, pair, next);
                } else {
                    transplant::comparison(ui, repo, prefs, &mut self.files, plan);
                }
                return action;
            }
            Some(Content::Rebase(plan)) => {
                if rebase::show(ui, pair, plan, &mut action) {
                    self.limit = self.limit.saturating_add(32);
                    self.data = Self::load(ui.ctx(), repo, pair, self.mode, self.limit);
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
        // Multiple best bases need Git's recursive calculation. Never show a
        // per-side file list against an arbitrary ancestor in this case.
        if (base.is_none() && matches!(self.scope, Scope::Incoming | Scope::Current))
            || (self.scope == Scope::Conflicts && conflicts.is_empty())
        {
            self.scope = Scope::Tips;
        }
        if let Some(step) = overview::show(ui, pair, data, self.scope) {
            return Action::Request(Request::Merge(pair.clone(), step));
        }
        tabs(ui, &mut self.scope, base.is_some(), conflicts.len());
        match self.scope {
            Scope::Commits => {
                ui.columns(2, |cols| {
                    for (col, rev, side) in [
                        (0, &pair.source, &data.incoming),
                        (1, &pair.target, &data.current),
                    ] {
                        let ui = &mut cols[col];
                        ui.push_id(col, |ui| {
                            commits(
                                ui,
                                rev,
                                side,
                                if col == 0 { BLUE } else { TEAL },
                                &mut action,
                                &mut more,
                            );
                        });
                    }
                });
            }
            Scope::Conflicts => conflict_list(ui, conflicts),
            scope => {
                if self.files.as_ref().map(|(s, _)| *s) != Some(scope) {
                    let a = pair.source.id();
                    let b = pair.target.id();
                    let range = match scope {
                        Scope::Incoming => Diff::between(base.unwrap(), a),
                        Scope::Current => Diff::between(base.unwrap(), b),
                        _ => Diff::between(b, a),
                    };
                    let mut files = FileView::new(ui.ctx(), repo.clone(), range);
                    files.mark_conflicts(conflicts);
                    self.files = Some((scope, files));
                }
                let (_, files) = self.files.as_mut().unwrap();
                ui.visuals_mut().extreme_bg_color = TOOLBAR;
                files.show(ui, prefs, false, View::Files);
            }
        }
        if more {
            self.limit = self.limit.saturating_mul(2);
            self.data = Self::load(ui.ctx(), repo, pair, self.mode, self.limit);
        }
        action
    }
}

fn tabs(ui: &mut Ui, current: &mut Scope, has_base: bool, conflicts: usize) {
    let area = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().button_padding = vec2(12.0, 7.0);
            ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            let mut tab = |scope, label: &str| {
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
                let response = ui
                    .add(Button::new(RichText::new(label).color(ink)))
                    .on_hover_cursor(CursorIcon::PointingHand);
                if active {
                    let r = response.rect.shrink2(vec2(7.0, 0.0));
                    ui.painter()
                        .hline(r.x_range(), r.bottom() - 1.0, (2.0, accent));
                }
                if response.clicked() {
                    *current = scope;
                }
            };
            tab(Scope::Tips, "Tip diff");
            if has_base {
                tab(Scope::Incoming, "Incoming files");
                tab(Scope::Current, "Target changes");
            }
            tab(Scope::Commits, "Commits");
            if conflicts > 0 {
                tab(Scope::Conflicts, &format!("Conflicts ({conflicts})"));
            }
        })
        .response
        .rect;
    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        area.bottom(),
        (1.0, LINE),
    );
    ui.add_space(2.0);
}

fn commits(
    ui: &mut Ui,
    rev: &Revision,
    side: &Side,
    color: Color32,
    action: &mut Action,
    more: &mut bool,
) {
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
                    if ui.button("Show more commits").clicked() {
                        *more = true;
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
