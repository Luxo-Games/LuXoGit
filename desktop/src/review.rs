use crate::{
    branches::{Pair, name},
    inspector::{FileView, Read},
    session::Job,
    theme::*,
    workspace::{Preferences, View},
};
use eframe::egui::*;
use luxogit_core::{Diff, Forecast, MergeKind, MergePlan, Repository, Review, Revision, Side};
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
}

pub struct ReviewView {
    pair: Pair,
    merge: bool,
    data: Read<Review>,
    scope: Scope,
    files: Option<(Scope, FileView)>,
    limit: usize,
}

impl ReviewView {
    pub fn new(ctx: &Context, repo: &Arc<Repository>, pair: Pair, merge: bool) -> Self {
        let limit = 100;
        Self {
            data: Self::load(ctx, repo, &pair, merge, limit),
            pair,
            merge,
            limit,
            scope: if merge { Scope::Incoming } else { Scope::Tips },
            files: None,
        }
    }

    fn load(
        ctx: &Context,
        repo: &Arc<Repository>,
        pair: &Pair,
        merge: bool,
        limit: usize,
    ) -> Read<Review> {
        let pair = pair.clone();
        let repo = repo.clone();
        Read::Loading(Job::spawn(ctx, move || {
            repo.review(&pair.source, &pair.target, merge, limit)
        }))
    }

    pub fn show(&mut self, ui: &mut Ui, repo: &Arc<Repository>, prefs: &mut Preferences) -> Action {
        let mut action = Action::Stay;
        let mut swap = false;
        let mut toggle = false;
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
            let title = self.pair.title(self.merge);
            ui.add_sized(
                [(ui.available_width() - 375.0).max(100.0), 30.0],
                Label::new(RichText::new(&title).size(20.0).strong())
                    .halign(Align::Min)
                    .truncate(),
            )
            .on_hover_text(title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button("Close")
                    .on_hover_text("Back to history   Esc")
                    .clicked()
                {
                    action = Action::Close;
                }
                refresh = ui
                    .button("Recheck")
                    .on_hover_text("Check these tips and worktree again")
                    .clicked();
                swap = ui.button("Swap sides").clicked();
                toggle = ui
                    .add_enabled(
                        self.merge || self.pair.mergeable(),
                        Button::new(if self.merge {
                            "Compare"
                        } else {
                            "Merge preview"
                        }),
                    )
                    .on_disabled_hover_text("Choose a named source and a local target.")
                    .clicked();
            });
        });
        if swap || toggle || refresh {
            let mut pair = self.pair.clone();
            if swap {
                pair.swap();
            }
            let merge = (self.merge != toggle) && pair.mergeable();
            *self = Self::new(ui.ctx(), repo, pair, merge);
        }
        let pair = &self.pair;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 12.0) / 2.0;
            for (label, rev, color) in [
                ("Source", &pair.source, BLUE),
                ("Target", &pair.target, TEAL),
            ] {
                let text = format!("{label}    {}    {}", &rev.id()[..8], name(rev));
                let full = match rev {
                    Revision::Named(r) => format!("{}\n{}", r.name, r.tip),
                    Revision::Commit(id) => id.clone(),
                };
                ui.add_sized(
                    [width, 20.0],
                    Label::new(RichText::new(text).color(color))
                        .halign(Align::Min)
                        .truncate(),
                )
                .on_hover_text(full);
            }
        });
        let Some(data) = self.data.show(ui) else {
            return action;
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
        summary(ui, pair, data, base);
        // Multiple best bases need Git's recursive calculation. Never show a
        // per-side file list against an arbitrary ancestor in this case.
        if (base.is_none() && matches!(self.scope, Scope::Incoming | Scope::Current))
            || (self.scope == Scope::Conflicts && conflicts.is_empty())
        {
            self.scope = Scope::Tips;
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.scope, Scope::Tips, "Tip diff");
            if base.is_some() {
                ui.selectable_value(&mut self.scope, Scope::Incoming, "Incoming files");
                ui.selectable_value(&mut self.scope, Scope::Current, "Target changes");
            }
            ui.selectable_value(&mut self.scope, Scope::Commits, "Commits");
            if !conflicts.is_empty() {
                ui.selectable_value(
                    &mut self.scope,
                    Scope::Conflicts,
                    RichText::new(format!("Conflicts ({})", conflicts.len())).color(AMBER),
                );
            }
        });
        ui.separator();
        match self.scope {
            Scope::Commits => {
                ui.columns(2, |cols| {
                    for (col, rev, side) in [
                        (0, &pair.source, &data.incoming),
                        (1, &pair.target, &data.current),
                    ] {
                        let ui = &mut cols[col];
                        ui.push_id(col, |ui| {
                            commits(ui, rev, side, &mut action, &mut more);
                        });
                    }
                });
            }
            Scope::Conflicts => {
                ui.colored_label(
                    AMBER,
                    "Git predicts conflicts in these paths. No merge has started.",
                );
                ScrollArea::both().show(ui, |ui| {
                    for path in conflicts {
                        ui.monospace(path.display().to_string());
                    }
                });
            }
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
                files.show(ui, prefs, false, View::Files);
            }
        }
        if more {
            self.limit = self.limit.saturating_mul(2);
            self.data = Self::load(ui.ctx(), repo, pair, self.merge, self.limit);
        }
        action
    }
}

fn commits(ui: &mut Ui, rev: &Revision, side: &Side, action: &mut Action, more: &mut bool) {
    let title = format!("{} only on {}", side.count, name(rev));
    ui.add(Label::new(RichText::new(&title).strong()).truncate())
        .on_hover_text(title);
    let rows = side.commits.len() + usize::from(side.count > side.commits.len());
    ScrollArea::vertical()
        .id_salt(rev.id())
        .show_rows(ui, 30.0, rows, |ui, range| {
            for index in range {
                let Some((id, subject)) = side.commits.get(index) else {
                    if ui.button("Show more commits").clicked() {
                        *more = true;
                    }
                    continue;
                };
                if ui
                    .add(
                        Button::new(format!("{}    {subject}", &id[..8]))
                            .min_size(vec2(0.0, 30.0))
                            .frame(false)
                            .truncate(),
                    )
                    .on_hover_text(format!("{id}\n{subject}\nOpen in history"))
                    .clicked()
                {
                    *action = Action::Inspect(id.clone());
                }
            }
        });
}

fn summary(ui: &mut Ui, pair: &Pair, data: &Review, base: Option<&str>) {
    Frame::new()
        .fill(PANEL)
        .corner_radius(6)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if let Some(plan) = &data.plan {
                    diagram(ui, plan, base, pair.source.id() == pair.target.id());
                }
                ui.vertical(|ui| {
                    let base_text = match base {
                        Some(id) => format!("Base {}", &id[..8]),
                        None if data.bases.is_empty() => "No verified shared history".into(),
                        _ => "Multiple merge bases".into(),
                    };
                    let counts = format!(
                        "{} incoming commit{}   ·   {} only on target   ·   {base_text}",
                        data.incoming.count,
                        if data.incoming.count == 1 { "" } else { "s" },
                        data.current.count
                    );
                    ui.add(Label::new(RichText::new(&counts).strong()).truncate())
                        .on_hover_text(counts);
                    if let Some(plan) = &data.plan {
                        let outcome = match plan.kind {
                            MergeKind::UpToDate => {
                                "Already up to date. Neither branch would move.".into()
                            }
                            MergeKind::FastForward => format!(
                                "Fast-forward {} to {}. No new commit.",
                                name(&pair.target),
                                &pair.source.id()[..8]
                            ),
                            MergeKind::TwoParents => format!(
                                "Two-parent commit on {}. {} stays at {}.",
                                name(&pair.target),
                                name(&pair.source),
                                &pair.source.id()[..8]
                            ),
                            MergeKind::NoSharedBase => {
                                "Compare only. A shared ancestor could not be established.".into()
                            }
                        };
                        ui.add(Label::new(&outcome).truncate())
                            .on_hover_text(outcome);
                        let (color, forecast) = match &plan.forecast {
                            Forecast::Clean => (GREEN, "No conflicts predicted".into()),
                            Forecast::Conflicts(paths) => (
                                AMBER,
                                format!(
                                    "{} predicted conflict{}",
                                    paths.len(),
                                    if paths.len() == 1 { "" } else { "s" }
                                ),
                            ),
                            Forecast::Unavailable(reason) => {
                                (AMBER, format!("Conflict check unavailable. {reason}"))
                            }
                            Forecast::NotNeeded => (MUTED, "Read-only preview".into()),
                        };
                        let status = if plan.blockers.is_empty() {
                            forecast
                        } else {
                            format!("{forecast}  ·  {}", plan.blockers.join("  ·  "))
                        };
                        let color = if plan.blockers.is_empty() {
                            color
                        } else {
                            AMBER
                        };
                        ui.add(Label::new(RichText::new(&status).color(color)).truncate())
                            .on_hover_text(status);
                    } else {
                        ui.colored_label(
                            MUTED,
                            "Tip diff shows the changes from the target snapshot to the source.",
                        );
                    }
                });
            });
        });
}

/// A compact topology sketch. Solid edges are history and dashed edges are
/// the proposed operation. Never draw a shared ancestor for unrelated tips.
fn diagram(ui: &mut Ui, plan: &MergePlan, base: Option<&str>, same_tip: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(198.0, 64.0), Sense::hover());
    let p = ui.painter();
    let point = |x, y| rect.min + vec2(x, y);
    let dot = |pos, ink| {
        p.circle_filled(pos, 4.0, ink);
    };
    let label = |pos, title: &str, ink| {
        p.text(
            pos,
            Align2::CENTER_CENTER,
            title,
            FontId::proportional(12.0),
            ink,
        );
    };
    let target = point(95.0, 20.0);
    let source = point(95.0, 45.0);
    if same_tip {
        dot(point(95.0, 32.0), TEAL);
        label(point(95.0, 14.0), "Same tip", TEXT);
        return;
    }
    if plan.kind == MergeKind::TwoParents {
        if base.is_some() {
            let start = point(20.0, 20.0);
            p.line_segment([start, target], (2.0, TEAL));
            p.add(Shape::line(
                vec![start, point(45.0, 45.0), source],
                (2.0, BLUE),
            ));
            dot(start, MUTED);
            label(point(20.0, 7.0), "Base", MUTED);
        }
        let end = point(171.0, 20.0);
        p.extend(Shape::dashed_line(
            &[target, end, point(146.0, 45.0), source],
            (1.7, GREEN),
            5.0,
            4.0,
        ));
        p.circle_stroke(end, 5.0, (2.0, GREEN));
        label(point(171.0, 7.0), "Merge", GREEN);
    } else if plan.kind != MergeKind::NoSharedBase {
        let forward = plan.kind == MergeKind::FastForward;
        let (start, end) = if forward {
            (target - vec2(52.0, 0.0), source + vec2(52.0, 0.0))
        } else {
            (source - vec2(52.0, 0.0), target + vec2(52.0, 0.0))
        };
        p.line_segment([start, end], (2.0, MUTED));
        dot(start, if forward { TEAL } else { BLUE });
        dot(end, if forward { BLUE } else { TEAL });
        label(
            point(if forward { 43.0 } else { 147.0 }, 7.0),
            "Target",
            TEAL,
        );
        label(
            point(if forward { 147.0 } else { 43.0 }, 58.0),
            "Source",
            BLUE,
        );
        return;
    }
    dot(target, TEAL);
    dot(source, BLUE);
    label(point(95.0, 7.0), "Target", TEAL);
    label(point(95.0, 58.0), "Source", BLUE);
}
