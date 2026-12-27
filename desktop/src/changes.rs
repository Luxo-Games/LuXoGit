//! The graph, file groups and commit controls all refer to one reviewed
//! worktree snapshot. Never apply an action to a newer snapshot implicitly.
use crate::{
    Job, Session, history,
    operation::Request,
    resolve,
    settings::Settings,
    theme::*,
    workspace::{Side, pane, split},
};
use eframe::egui::*;
use luxogit_core::{
    ChangeSide::{self, *},
    RebaseAction, ReplayState, Repository, StageSelection, WorkingChanges, WorkingDiff,
    WorkingFile,
    sync::Destination,
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

type FileKey = (PathBuf, ChangeSide);
type Snapshot = (Arc<WorkingChanges>, Vec<PathBuf>, Option<ReplayState>);

pub enum Write {
    Group(Arc<WorkingChanges>, ChangeSide),
    File(Arc<WorkingChanges>, FileKey),
    Partial(Arc<WorkingDiff>, StageSelection),
    Commit {
        snapshot: Arc<WorkingChanges>,
        summary: String,
        description: String,
        route: Option<Box<Destination>>,
        created: Option<String>,
        receipt: Option<String>,
    },
    Abort(Arc<WorkingChanges>),
}

impl Write {
    pub fn label(&self) -> String {
        match self {
            Self::Abort(_) => "Aborting operation…",
            Self::File(_, (_, side)) => {
                if *side == Staged {
                    "Unstaging file…"
                } else {
                    "Staging file…"
                }
            }
            Self::Group(..) | Self::Partial(..) => "Updating index…",
            Self::Commit { route: Some(_), .. } => "Committing and pushing…",
            Self::Commit { .. } => "Committing…",
        }
        .into()
    }
    pub fn perform(&mut self, repo: &Repository) -> io::Result<()> {
        match self {
            Self::Abort(snapshot) => {
                if repo.working_changes()? != **snapshot {
                    return Err(io::Error::other(
                        "The files or index changed. Review Changes again before aborting.",
                    ));
                }
                if snapshot.transplant.is_some() {
                    repo.abort_transplant(snapshot)
                } else {
                    repo.abort_merge(&snapshot.merge_parents[1])
                }
            }
            Self::Group(changes, side) => repo.stage_group(changes, *side),
            Self::File(changes, (path, side)) => repo.stage_file(changes, path, *side),
            Self::Partial(diff, selection) => repo.stage_selection(diff, *selection),
            Self::Commit {
                snapshot,
                summary,
                description,
                route,
                created,
                receipt,
            } => {
                if let Some(route) = route {
                    route.validate(repo)?;
                }
                let id = repo.commit_staged(snapshot, summary, description)?;
                *created = Some(id.clone());
                if let Some(route) = route {
                    let updated = Repository::open(&repo.root)?;
                    *receipt = Some(route.push_commit(&updated, &id)?);
                }
                Ok(())
            }
        }
    }
    pub fn apply(self, session: &mut Session, result: io::Result<()>) {
        match self {
            Self::Commit {
                created: Some(id),
                route,
                receipt,
                ..
            } => {
                session.changes.reset_draft();
                session.sync.reset_commit();
                session.changes.open = false;
                session.changes.clear_file();
                session.hide_details();
                session.scroll_to = Some(0);
                if let (Err(error), Some(route)) = (result, route) {
                    let msg = format!(
                        "Committed {} locally. Push to {} failed.\n{error}",
                        &id[..8],
                        route.label()
                    );
                    session.sync.push_failed(&route, msg);
                } else {
                    session.branches.receipt = Some(format!(
                        "Committed {}   {}",
                        &id[..8],
                        receipt.unwrap_or_default()
                    ));
                }
            }
            Self::Abort(_) if result.is_ok() => {
                session.changes.reset_draft();
                session.changes.open = false;
                session.changes.clear_file();
                session.branches.receipt = Some("Operation aborted".into());
            }
            _ => {
                if let Err(e) = result {
                    session.warning = Some(e.to_string());
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Changes {
    pub open: bool,
    pub editor: Option<resolve::Editor>,
    snapshot: Option<Arc<WorkingChanges>>,
    focus_row: bool,
    staged_count: usize,
    paused: bool,
    saved: Vec<PathBuf>,
    job: Option<Job<Snapshot>>,
    error: Option<String>,
    selection: Option<FileKey>,
    diff: Option<Arc<WorkingDiff>>,
    diff_job: Option<Job<WorkingDiff>>,
    diff_error: Option<String>,
    summary: String,
    description: String,
    parents: Vec<String>,
    source: Option<String>,
    confirm_abort: bool,
    replay: Option<ReplayState>,
    confirm_replay: Option<RebaseAction>,
    filter: String,
    folded: std::collections::HashSet<FileKey>,
    additions: usize,
    deletions: usize,
    width: f32,
    height: f32,
}

impl Changes {
    pub fn restore(&mut self, old: &mut Self) {
        *self = std::mem::take(old);
        self.confirm_abort = false;
        self.job = None;
        self.replay = None;
        self.confirm_replay = None;
        self.snapshot = None;
        self.diff = None;
        self.diff_job = None;
        self.error = None;
    }
    fn reset_draft(&mut self) {
        self.source = None;
        self.parents.clear();
        self.summary.clear();
        self.description.clear();
    }
    fn clear_file(&mut self) {
        self.selection = None;
        self.diff = None;
        self.diff_job = None;
        self.diff_error = None;
    }
    pub fn escape(&mut self) {
        if self.confirm_replay.take().is_some() {
            return;
        }
        if self.confirm_abort {
            self.confirm_abort = false;
        } else if self.selection.is_some() {
            self.clear_file();
        } else {
            self.open = false;
            self.focus_row = self.has_row();
        }
    }
    pub fn saved(&mut self, ctx: &Context, repo: &Arc<Repository>, path: PathBuf) {
        self.open = true;
        self.selection = Some((path, Unstaged));
        self.refresh(ctx, repo);
    }
    pub fn refresh(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        self.error = None;
        self.snapshot = None;
        self.diff = None;
        self.diff_job = None;
        let repo = repo.clone();
        self.job = Some(Job::spawn(ctx, move || {
            let status = repo.working_changes()?;
            let replay = if status
                .operations
                .iter()
                .any(|op| op == "Rebase in progress")
            {
                repo.replay_state()?
            } else {
                None
            };
            let saved = if replay.is_some()
                || status.transplant.is_some()
                || !status.merge_parents.is_empty()
                || status.files.iter().any(|f| f.unmerged)
            {
                repo.saved_resolutions()?
            } else {
                vec![]
            };
            Ok((Arc::new(status), saved, replay))
        }));
    }
    pub fn poll(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        if self.snapshot.is_none() && self.job.is_none() && self.error.is_none() {
            self.refresh(ctx, repo);
        }
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            match result {
                Err(e) => self.error = Some(e.to_string()),
                Ok((status, saved, replay)) => {
                    self.replay = replay;
                    if self.parents != status.merge_parents
                        || self.source != status.transplant_source
                    {
                        self.reset_draft();
                        self.source = status.transplant_source.clone();
                        self.parents = status.merge_parents.clone();
                        let mut lines = status.merge_message.lines();
                        self.summary = lines.next().unwrap_or_default().into();
                        self.description = lines.collect::<Vec<_>>().join("\n").trim().into();
                    }
                    self.staged_count = status
                        .files
                        .iter()
                        .filter(|file| file.staged.is_some())
                        .count();
                    self.paused = !status.operations.is_empty()
                        || status.files.iter().any(|file| file.unmerged);
                    self.snapshot = Some(status.clone());
                    self.saved = saved;
                    if let Some((path, side)) = self.selection.take()
                        && let Some(file) = status.files.iter().find(|f| f.path == path)
                    {
                        let group = if status_for(file, side).is_some() {
                            side
                        } else {
                            other(side)
                        };
                        self.select(ctx, repo, (path, group));
                    }
                }
            }
        }
        if let Some(result) = self.diff_job.as_ref().and_then(Job::poll) {
            self.diff_job = None;
            match result {
                Err(e) => self.diff_error = Some(e.to_string()),
                Ok(d) => {
                    self.additions = 0;
                    self.deletions = 0;
                    for line in &d.lines {
                        if matches!(line.selection, Some(StageSelection::Line(_))) {
                            match line.text.as_bytes().first() {
                                Some(b'+') => self.additions += 1,
                                Some(b'-') => self.deletions += 1,
                                _ => {}
                            }
                        }
                    }
                    self.diff = Some(Arc::new(d));
                }
            }
        }
    }
    fn select(&mut self, ctx: &Context, repo: &Arc<Repository>, key: FileKey) {
        self.clear_file();
        self.selection = Some(key.clone());
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let repo = repo.clone();
        self.diff_job = Some(Job::spawn(ctx, move || {
            repo.working_diff(&snapshot, &key.0, key.1)
        }));
    }
    pub fn counts(&self) -> Option<(usize, usize)> {
        self.snapshot
            .as_ref()
            .map(|s| (s.files.len(), self.staged_count))
    }
    pub fn paused(&self) -> bool {
        self.snapshot.is_some() && self.paused
    }
    pub fn has_row(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|s| !s.files.is_empty() || self.paused)
    }
    pub fn row(&mut self, ui: &mut Ui, width: f32, height: f32, text_x: f32) {
        let Some((total, staged)) = self.counts() else {
            return;
        };
        if total == 0 && !self.paused() {
            return;
        }
        let (_, r) = ui.allocate_space(vec2(width, height));
        let hit = ui.interact(r, ui.id().with("working changes"), Sense::click());
        if std::mem::take(&mut self.focus_row) {
            hit.request_focus();
        }
        let ink = if self.paused() { CORAL } else { AMBER };
        if hit.hovered() || hit.has_focus() || self.open {
            ui.painter().rect_filled(r, 0, SELECTED);
        }
        ui.painter()
            .circle_stroke(r.left_center() + vec2(18.0, 0.0), 5.0, (2.0, ink));
        text(
            ui.painter(),
            text_x,
            r.center().y,
            r.right() - text_x - 5.0,
            &format!(
                "Working Changes     {total} file{} · {staged} staged",
                if total == 1 { "" } else { "s" }
            ),
            FontId::proportional(14.0),
            ink,
        );
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Working Changes"));
        if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.open = true;
            self.clear_file();
        }
    }
}

fn other(side: ChangeSide) -> ChangeSide {
    if side == Staged { Unstaged } else { Staged }
}
fn status_for(file: &WorkingFile, side: ChangeSide) -> Option<char> {
    if side == Staged {
        file.staged
    } else {
        file.unstaged
    }
}
fn verb(side: ChangeSide) -> &'static str {
    if side == Staged { "Unstage" } else { "Stage" }
}

#[derive(Clone)]
struct DragFile(PathBuf, FileKey);
fn group(ui: &mut Ui, session: &mut Session, snapshot: &Arc<WorkingChanges>, side: ChangeSide) {
    let changes = &mut session.changes;
    let tree = session.workspace.prefs.tree;
    let title = if side == Staged { "Staged" } else { "Unstaged" };
    let filter = changes.filter.to_lowercase();
    let mut files = snapshot
        .files
        .iter()
        .filter(|f| {
            status_for(f, side).is_some()
                && f.path.to_string_lossy().to_lowercase().contains(&filter)
        })
        .collect::<Vec<_>>();
    if tree {
        // Keep all direct children together even when another folder's
        // path would otherwise split them into two groups.
        files.sort_by_key(|file| file.path.parent());
    } else {
        let order = session.workspace.prefs.file_order;
        files.sort_by(|a, b| {
            order.compare(
                (&a.path, status_for(a, side).unwrap()),
                (&b.path, status_for(b, side).unwrap()),
            )
        });
    }
    let mut previous = None;
    let mut collapsed = false;
    let area = Frame::new()
        .fill(CANVAS)
        .corner_radius(5)
        .inner_margin(7)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(52.0);
            ui.horizontal(|ui| {
                ui.colored_label(
                    if side == Staged { GREEN } else { MUTED },
                    format!("{title}   {}", files.len()),
                );
                if !files.is_empty()
                    && filter.is_empty()
                    && files
                        .iter()
                        .all(|f| !f.unmerged || changes.saved.contains(&f.path))
                {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(format!("{} all", verb(side))).clicked() {
                            session.branches.request = Some(Request::Changes(Box::new(
                                Write::Group(snapshot.clone(), side),
                            )));
                        }
                    });
                }
            });
            if files.is_empty() {
                ui.small(format!(
                    "Drop files here to {}",
                    verb(other(side)).to_lowercase()
                ));
            }
            for f in files {
                let path = &f.path;
                let name = path.display().to_string();
                let parent = path.parent().unwrap_or(Path::new(""));
                if tree && previous != Some(parent) && !parent.as_os_str().is_empty() {
                    let folder = (parent.to_owned(), side);
                    collapsed = changes.folded.contains(&folder) && filter.is_empty();
                    let icon = if collapsed { "▸" } else { "▾" };
                    let title = format!("{icon}  {}", parent.display());
                    if ui
                        .add_enabled(filter.is_empty(), Button::new(title).frame(false))
                        .clicked()
                    {
                        if collapsed {
                            changes.folded.remove(&folder);
                        } else {
                            changes.folded.insert(folder);
                        }
                        collapsed = !collapsed;
                    }
                }
                previous = Some(parent);
                if collapsed {
                    continue;
                }
                let key = (path.clone(), side);
                let saved = changes.saved.contains(path);
                let selected = changes.selection.as_ref() == Some(&key);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let state = status_for(f, side).unwrap();
                    let color = match state {
                        'D' | 'U' => CORAL,
                        'A' | '?' => GREEN,
                        _ => AMBER,
                    };
                    ui.colored_label(color, state.to_string());
                    let base = if tree {
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    } else {
                        name.clone()
                    };
                    let label = if saved && f.unmerged {
                        format!("✓ Saved  {base}")
                    } else if f.staged.is_some() && f.unstaged.is_some() {
                        format!("Partial  {base}")
                    } else {
                        base
                    };
                    let resolve = f.unmerged || saved;
                    let width =
                        (ui.available_width() - if resolve { 154.0 } else { 76.0 }).max(60.0);
                    let hit = ui
                        .add_sized(
                            [width, 25.0],
                            Button::new(label)
                                .selected(selected)
                                .frame(selected)
                                .truncate()
                                .sense(Sense::click_and_drag()),
                        )
                        .on_hover_text(name);
                    if !f.unmerged || saved {
                        hit.dnd_set_drag_payload(DragFile(session.repo.root.clone(), key.clone()));
                    }
                    if file_double_click(&hit)
                        || (hit.has_focus() && ui.input(|k| k.key_pressed(Key::Enter)))
                    {
                        if resolve {
                            changes.editor =
                                Some(resolve::Editor::new(ui.ctx(), &session.repo, path.clone()));
                        } else {
                            session.viewer = Some(crate::viewer::Viewer::changes(
                                ui.ctx(),
                                &session.repo,
                                snapshot.clone(),
                                path.clone(),
                                side,
                            ));
                        }
                    } else if hit.clicked() {
                        changes.select(ui.ctx(), &session.repo, key.clone());
                    }
                    if resolve
                        && ui
                            .small_button(if saved { "Edit result" } else { "Resolve" })
                            .clicked()
                    {
                        changes.editor =
                            Some(resolve::Editor::new(ui.ctx(), &session.repo, path.clone()));
                    }
                    if ui
                        .add_enabled(!f.unmerged || saved, Button::new(verb(side)).small())
                        .on_disabled_hover_text("Resolve and save this file first.")
                        .clicked()
                    {
                        session.branches.request = Some(Request::Changes(Box::new(Write::File(
                            snapshot.clone(),
                            key,
                        ))));
                    }
                });
            }
        })
        .response;
    if let Some(file) = area.dnd_hover_payload::<DragFile>()
        && file.0 == session.repo.root
        && file.1.1 != side
    {
        ui.painter()
            .rect_stroke(area.rect, 5, (1.5, TEAL), StrokeKind::Inside);
        if area.dnd_release_payload::<DragFile>().is_some() {
            session.branches.request = Some(Request::Changes(Box::new(Write::File(
                snapshot.clone(),
                file.1.clone(),
            ))));
        }
    }
}

fn replay_controls(ui: &mut Ui, session: &mut Session, status: Arc<WorkingChanges>) {
    let Some(state) = &session.changes.replay else {
        return;
    };
    ui.colored_label(
        TEAL,
        format!(
            "Rebase {} onto {}  ·  Step {} of {}",
            state.branch.trim_start_matches("refs/heads/"),
            &state.onto[..8],
            state.current,
            state.total,
        ),
    );
    ui.label(format!("Replaying {}", &state.patch[..8]));
    let ready = status
        .files
        .iter()
        .all(|f| !f.unmerged && f.unstaged.is_none())
        && status.files.iter().any(|f| f.staged.is_some());
    let mut next = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(ready, Button::new("Continue rebase"))
            .on_disabled_hover_text(
                "Resolve and stage all changes or review an empty patch before skipping.",
            )
            .clicked()
        {
            next = Some(RebaseAction::Continue);
        }
        if ui.button("Skip commit…").clicked() {
            session.changes.confirm_replay = Some(RebaseAction::Skip);
        }
        if ui.button("Abort rebase…").clicked() {
            session.changes.confirm_replay = Some(RebaseAction::Abort);
        }
    });
    if let Some(action) = session.changes.confirm_replay {
        let title = if action == RebaseAction::Skip {
            "Skip this commit"
        } else {
            "Restore original branch"
        };
        ui.colored_label(
            CORAL,
            format!("{title} and discard tracked edits, including staged and saved resolutions?"),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Keep working").clicked() {
                session.changes.confirm_replay = None;
            }
            if ui.button(title).clicked() {
                next = Some(action);
            }
        });
    }
    if let Some(action) = next {
        session.branches.request = Some(Request::Resume(Box::new(state.clone()), action, status));
    }
}

fn panel(ui: &mut Ui, session: &mut Session) {
    ui.horizontal(|ui| {
        ui.heading("Changes");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("×").on_hover_text("Back to history").clicked() {
                session.changes.open = false;
            }
            ui.selectable_value(&mut session.workspace.prefs.tree, false, "List");
            ui.selectable_value(&mut session.workspace.prefs.tree, true, "Tree");
        });
    });
    let Some(status) = session.changes.snapshot.clone() else {
        if let Some(e) = &session.changes.error {
            ui.colored_label(AMBER, e);
        } else {
            ui.spinner();
        }
        return;
    };
    let merging = status.merge_parents.len() >= 2 || status.transplant.is_some();
    let action = match status.transplant {
        Some(luxogit_core::Transplant::Squash) => "squash merge",
        Some(luxogit_core::Transplant::CherryPick(_)) => "cherry-pick",
        None => "merge",
    };
    ScrollArea::vertical()
        .id_salt("changes")
        .auto_shrink(false)
        .show(ui, |ui| {
            if !status.operations.is_empty() {
                ui.colored_label(AMBER, status.operations.join(" · "));
            }
            if merging {
                if let Some(id) = &status.transplant_source {
                    ui.label(format!("Source   {}", &id[..8]));
                } else {
                    let parents = status.merge_parents.iter()
                        .map(|id| &id[..8])
                        .collect::<Vec<_>>().join("  +  ");
                    ui.label(format!("Parents   {parents}"));
                }
                if ui.small_button(format!("Abort {action}…")).clicked() {
                    session.changes.confirm_abort = true;
                }
                if session.changes.confirm_abort {
                    ui.colored_label(
                        CORAL,
                        format!("Abort this {action} and discard all resolution work, including saved files?"),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Keep working").clicked() {
                            session.changes.confirm_abort = false;
                        }
                        if ui.button("Discard and abort").clicked() {
                            session.branches.request =
                                Some(Request::Changes(Box::new(Write::Abort(status.clone()))));
                        }
                    });
                }
            }
            if status.files.is_empty() && !merging {
                ui.colored_label(MUTED, "Working tree clean");
            }
            if status.files.len() > 6 || !session.changes.filter.is_empty() {
                ui.add(
                    TextEdit::singleline(&mut session.changes.filter)
                        .hint_text("Filter paths")
                        .desired_width(f32::INFINITY),
                );
            }
            if !session.workspace.prefs.tree {
                session.workspace.prefs.file_order.headings(ui);
            }
            for side in [Staged, Unstaged] {
                ui.push_id(side, |ui| group(ui, session, &status, side));
            }
            for path in &session.changes.saved {
                if !status.files.iter().any(|f| f.path == *path)
                    && ui
                        .button(format!("Edit result   {}", path.display()))
                        .clicked()
                {
                    session.changes.editor =
                        Some(resolve::Editor::new(ui.ctx(), &session.repo, path.clone()));
                }
            }
            ui.separator();
            if session.changes.replay.is_some() {
                replay_controls(ui, session, status);
                return;
            }
            let branch = session
                .repo
                .branch
                .as_deref()
                .map_or("Detached HEAD", |s| s.trim_start_matches("refs/heads/"));
            ui.colored_label(TEAL, format!("Commit to   {branch}"));
            let changes = &mut session.changes;
            ui.add(
                TextEdit::singleline(&mut changes.summary)
                    .hint_text("Summary")
                    .desired_width(f32::INFINITY),
            );
            ui.add(
                TextEdit::multiline(&mut changes.description)
                    .hint_text("Description (optional)")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            let blocked = status.commit_blocker().or_else(|| {
                changes
                    .summary
                    .trim()
                    .is_empty()
                    .then(|| "Enter a summary.".into())
            });
            let mut submit = false;
            ui.horizontal(|ui| {
                let label = if merging {
                    match status.transplant {
                        Some(luxogit_core::Transplant::Squash) => "Create squash commit",
                        Some(luxogit_core::Transplant::CherryPick(_)) => "Continue cherry-pick",
                        None => "Finish merge",
                    }.into()
                } else {
                    session.sync.commit_label()
                };
                let width = (ui.available_width() - if merging { 0.0 } else { 50.0 }).max(100.0);
                submit = ui
                    .add_enabled(
                        blocked.is_none(),
                        Button::new(RichText::new(label).color(CANVAS).strong())
                            .fill(TEAL)
                            .wrap()
                            .min_size(vec2(width, 34.0)),
                    )
                    .clicked();
                if !merging {
                    ui.menu_button("▾", |ui| {
                        ui.set_max_width(380.0);
                        if ui
                            .selectable_label(!session.sync.is_commit_push(), "Commit")
                            .clicked()
                        {
                            session.sync.reset_commit();
                            ui.close();
                        }
                        let disabled = session.sync.commit_disabled();
                        if ui
                            .add_enabled(
                                disabled.is_none(),
                                Button::new(session.sync.commit_option())
                                    .wrap()
                                    .selected(session.sync.is_commit_push()),
                            )
                            .clicked()
                        {
                            session.sync.choose_commit_push();
                            ui.close();
                        }
                        if let Some(reason) = disabled {
                            ui.colored_label(MUTED, reason);
                        }
                    });
                }
            });
            if let Some(reason) = blocked {
                ui.colored_label(MUTED, reason);
            }
            if submit {
                let route = if !merging && session.sync.is_commit_push() {
                    let Some(route) = session.sync.commit_route() else {
                        session.warning =
                            Some("Review the push destination before committing.".into());
                        return;
                    };
                    Some(Box::new(route))
                } else {
                    None
                };
                session.branches.request = Some(Request::Changes(Box::new(Write::Commit {
                    snapshot: status,
                    summary: changes.summary.clone(),
                    description: changes.description.clone(),
                    route,
                    created: None,
                    receipt: None,
                })));
            }
        });
}

fn patch(ui: &mut Ui, session: &mut Session) {
    let changes = &mut session.changes;
    let (path, side) = changes.selection.clone().unwrap();
    let mut back = false;
    ui.horizontal(|ui| {
        back = ui.button("← Graph").on_hover_text("Esc").clicked();
        if changes.diff.is_some() && changes.additions + changes.deletions > 0 {
            ui.colored_label(GREEN, format!("+{}", changes.additions));
            ui.colored_label(CORAL, format!("−{}", changes.deletions));
        }
        ui.add(Label::new(format!("{side:?}   {}", path.display())).truncate());
    });
    if back {
        changes.clear_file();
        return;
    }
    if let Some(e) = &changes.diff_error {
        ui.colored_label(AMBER, e);
        return;
    }
    let Some(diff) = &changes.diff else {
        ui.spinner();
        return;
    };
    if let Some(note) = &diff.notice {
        ui.colored_label(AMBER, note);
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::both()
        .id_salt(("working patch", path))
        .auto_shrink(false)
        .show_rows(ui, 24.0, diff.lines.len(), |ui, range| {
            for i in range {
                let line = &diff.lines[i];
                let ink = match line.text.as_bytes().first() {
                    Some(b'+') => GREEN,
                    Some(b'-') => CORAL,
                    Some(b'@') => BLUE,
                    _ => TEXT,
                };
                let caption = if matches!(line.selection, Some(StageSelection::Hunk(_))) {
                    format!("{} hunk    {}", verb(side), line.text)
                } else {
                    line.text.clone()
                };
                let text = RichText::new(caption).monospace().color(ink);
                let response = ui.add(
                    Button::new(text)
                        .frame(false)
                        .sense(if line.selection.is_some() {
                            Sense::click()
                        } else {
                            Sense::hover()
                        })
                        .min_size(vec2(0.0, 24.0))
                        .wrap_mode(TextWrapMode::Extend),
                );
                if let Some(choice) = line.selection
                    && response
                        .on_hover_text(format!("{} this change", verb(side)))
                        .clicked()
                {
                    session.branches.request = Some(Request::Changes(Box::new(Write::Partial(
                        diff.clone(),
                        choice,
                    ))));
                }
            }
        });
}

pub fn show(ui: &mut Ui, area: Rect, session: &mut Session, settings: &mut Settings) {
    let changes = &mut session.changes;
    let (center, right) = if area.width() >= 800.0 {
        if changes.width == 0.0 {
            changes.width = 395.0;
        }
        split(
            ui,
            "Changes width",
            area,
            Side::Right,
            &mut changes.width,
            330.0,
            365.0,
        )
    } else {
        if changes.height == 0.0 {
            changes.height = 280.0;
        }
        split(
            ui,
            "Changes height",
            area,
            Side::Bottom,
            &mut changes.height,
            170.0,
            112.0,
        )
    };
    ui.painter().rect_filled(right, 0, PANEL);
    panel(&mut pane(ui, right.shrink(10.0), "commit panel"), session);
    if session.changes.selection.is_some() {
        patch(&mut pane(ui, center.shrink(9.0), "working patch"), session);
    } else {
        history::graph(&mut pane(ui, center, "graph"), session, settings);
    }
}
