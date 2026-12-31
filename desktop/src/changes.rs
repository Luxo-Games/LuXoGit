//! The graph, file groups and commit controls all refer to one reviewed
//! worktree snapshot. Never apply an action to a newer snapshot implicitly.
use crate::{
    Job, Session, history,
    inspector::images::Images,
    operation::Request,
    resolve,
    settings::Settings,
    theme::*,
    workspace::{FolderState, Side, pane, split},
};
use eframe::egui::*;
use luxogit_core::{
    ChangeSide::{self, *},
    RebaseAction, ReplayState, Repository, ResolutionSource, ResolutionStatus, StageSelection,
    WorkingChanges, WorkingDiff, WorkingFile,
    sync::Destination,
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

mod abort;
mod composer;
mod conflicts;
mod drafts;
mod edit;
mod panel;
mod patch;
mod rows;
pub(crate) use conflicts::editor_header;
pub(crate) use drafts::DraftStore;
pub use edit::EditReview;

type FileKey = (PathBuf, ChangeSide);
pub(super) type Snapshot = (Arc<WorkingChanges>, ResolutionStatus, Option<ReplayState>);

pub enum Write {
    Edit(edit::Action),
    Group(Arc<WorkingChanges>, ChangeSide),
    Files(Arc<WorkingChanges>, ChangeSide, Vec<PathBuf>),
    Folder(Arc<WorkingChanges>, FileKey),
    File(Arc<WorkingChanges>, FileKey),
    Partial(Arc<WorkingDiff>, StageSelection),
    Commit {
        snapshot: Arc<WorkingChanges>,
        summary: String,
        description: String,
        context: String,
        route: Option<Box<Destination>>,
        created: Option<String>,
        receipt: Option<String>,
    },
    Abort(Arc<WorkingChanges>),
}

impl Write {
    pub fn label(&self) -> String {
        match self {
            Self::Edit(action) => action.label(),
            Self::Abort(_) => "Aborting operation…",
            Self::File(_, (_, side)) => {
                if *side == Staged {
                    "Unstaging file…"
                } else {
                    "Staging file…"
                }
            }
            Self::Folder(_, (_, Staged)) => "Unstaging folder…",
            Self::Folder(_, (_, Unstaged)) => "Staging folder…",
            Self::Files(_, Staged, _) => "Unstaging selected files…",
            Self::Files(_, Unstaged, _) => "Staging selected files…",
            Self::Group(..) | Self::Partial(..) => "Updating index…",
            Self::Commit { route: Some(_), .. } => "Committing and pushing…",
            Self::Commit { .. } => "Committing…",
        }
        .into()
    }
    pub fn perform(&mut self, repo: &Repository) -> io::Result<()> {
        match self {
            Self::Edit(action) => action.perform(repo),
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
            Self::Files(changes, side, paths) => repo.stage_files(changes, *side, paths),
            Self::Folder(changes, (path, side)) => repo.stage_folder(changes, path, *side),
            Self::File(changes, (path, side)) => repo.stage_file(changes, path, *side),
            Self::Partial(diff, selection) => repo.stage_selection(diff, *selection),
            Self::Commit {
                snapshot,
                summary,
                description,
                route,
                created,
                receipt,
                ..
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
    // Match before restoring a fresh session. A later checkout may move the
    // message into recovery, where equal text need not be the same draft.
    pub(super) fn reconcile_commit(&self, changes: &mut Changes) -> Option<&str> {
        let Self::Commit {
            snapshot,
            summary,
            description,
            context,
            created: Some(id),
            ..
        } = self
        else {
            return None;
        };
        if changes
            .snapshot
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, snapshot))
        {
            if changes.message.summary == *summary
                && changes.message.description == *description
                && changes.message.context == *context
            {
                changes.reset_draft();
            } else {
                // The operation finished, but a newer edit must survive the
                // next status read even when the merge markers disappear.
                changes.parents.clear();
                changes.source = None;
                changes.recovery.flush_soon();
            }
        }
        Some(id)
    }

    pub fn apply(self, session: &mut Session, result: io::Result<()>) {
        match self {
            Self::Edit(action) if result.is_ok() => action.apply(session),
            Self::Commit {
                created: Some(id),
                route,
                receipt,
                ..
            } => {
                session.sync.reset_commit();
                session.changes.open = false;
                session.changes.clear_file();
                session.branches.published = None;
                session.branches.after = None;
                if session.unrefreshed_commit.is_some() {
                    // The old index review no longer exists. Leave history
                    // where it was until a read succeeds.
                    session.changes.snapshot = None;
                    session.changes.job = None;
                    session.changes.error =
                        Some("Changes are out of date. Press F5 to refresh.".into());
                } else {
                    session.hide_details();
                }
                let committed = format!("Committed {}", &id[..8]);
                if let (Err(error), Some(route)) = (result, &route) {
                    let local = format!("{committed} locally");
                    let msg = format!("{local}. Check publication to {}.\n{error}", route.label());
                    session.sync.push_failed(route, msg, Some(&id));
                    session.branches.receipt = Some(local);
                } else {
                    if let Some(route) = &route
                        && receipt.is_some()
                    {
                        session.branches.pushed(route);
                    }
                    session.branches.receipt = Some(match receipt {
                        Some(pushed) => format!("{committed}   {pushed}"),
                        None => committed,
                    });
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

#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CommitMessage {
    summary: String,
    description: String,
    context: String,
    #[serde(skip)]
    edited: bool,
    last_description: bool,
    #[serde(skip)]
    refocus: bool,
}

impl CommitMessage {
    // Prefilled messages do not require a quit prompt.
    fn is_draft(&self) -> bool {
        self.edited && !(self.summary.trim().is_empty() && self.description.trim().is_empty())
    }

    fn draft(&self) -> Option<String> {
        self.is_draft().then(|| {
            format!("{}\n\n{}", self.summary, self.description)
                .trim()
                .to_owned()
        })
    }
}

#[derive(Default)]
pub struct Changes {
    pub open: bool,
    pub editor: Option<resolve::Editor>,
    enter_conflict: bool,
    focus_stage: bool,
    snapshot: Option<Arc<WorkingChanges>>,
    focus_row: bool,
    focus_file: Option<FileKey>,
    staged_count: usize,
    partial_count: usize,
    commit_blocker: Option<String>,
    paused: bool,
    saved: Vec<PathBuf>,
    conflicts: conflicts::Progress,
    job: Option<Job<Snapshot>>,
    error: Option<String>,
    selection: Option<FileKey>,
    // The context menu can target several rows without switching the open diff.
    picked: panel::Picked,
    open_viewer: Option<crate::viewer::Mode>,
    diff: Option<Arc<WorkingDiff>>,
    marks: crate::viewer::Marks,
    diff_job: Option<Job<(WorkingDiff, Option<Images>)>>,
    images: Option<Images>,
    image_zoom: Option<f32>,
    diff_error: Option<String>,
    discard_mode: bool,
    message: CommitMessage,
    paused_message: CommitMessage,
    recovery: drafts::Recovery,
    parents: Vec<String>,
    source: Option<String>,
    confirm_abort: bool,
    abort_review: abort::Review,
    replay: Option<ReplayState>,
    confirm_replay: Option<RebaseAction>,
    filter: String,
    folders: FolderState<FileKey>,
    projection: Option<rows::Projection>,
    additions: usize,
    deletions: usize,
    layout: patch::Layout,
    reveal_file: bool,
    split: Option<f32>,
    filter_open: bool,
    width: f32,
    height: f32,
}

/// Only keep a reference to a file. The next status read validates the
/// path and staging side before asking Git for a fresh patch.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct ChangesView {
    open: bool,
    path: Option<PathBuf>,
    staged: bool,
    filter: String,
    width: f32,
    height: f32,
    split: Option<f32>,
}

impl Changes {
    pub(crate) fn search(&mut self) -> &mut crate::document_find::Find {
        &mut self.layout.find
    }

    pub(crate) fn search_shortcuts(&mut self, ctx: &Context, viewer: bool) {
        if self.selection.is_some() && self.images.is_none() {
            let typing = ctx
                .memory(|m| m.focused())
                .is_some_and(|id| TextEdit::load_state(ctx, id).is_some());
            self.layout.find.shortcuts(ctx, viewer || !typing);
        }
    }

    pub(super) fn view(&self) -> ChangesView {
        ChangesView {
            open: self.open,
            path: self.selection.as_ref().map(|(path, _)| path.clone()),
            staged: matches!(self.selection, Some((_, Staged))),
            filter: self.filter.clone(),
            width: self.width,
            height: self.height,
            split: self.split,
        }
    }

    pub(super) fn resume(&mut self, view: ChangesView) {
        self.open = view.open;
        self.filter = view.filter;
        self.filter_open = !self.filter.is_empty();
        self.width = view.width;
        self.height = view.height;
        self.split = view.split;
        self.selection = view
            .path
            .map(|path| (path, if view.staged { Staged } else { Unstaged }));
        self.reveal_file = self.selection.is_some();
    }

    pub fn reset_sizes(&mut self) {
        self.width = 0.;
        self.height = 0.;
        self.split = None;
    }

    pub(super) fn suspend(&mut self) {
        // Keep the composer and its checkout context, but no reviewed
        // snapshot, rendered rows, textures or pending read receivers.
        let view = self.view();
        let old = std::mem::take(self);
        self.resume(view);
        if old.exporting() {
            self.abort_review = old.abort_review;
        }
        self.editor = old
            .editor
            .filter(|editor| editor.dirty() || editor.saving());
        self.message = old.message;
        self.paused_message = old.paused_message;
        self.parents = old.parents;
        self.source = old.source;
        self.recovery = old.recovery;
        self.open_viewer = old.open_viewer;
    }

    pub fn restore(
        &mut self,
        old: &mut Self,
        before: &Repository,
        after: &Repository,
        created: Option<&str>,
    ) {
        *self = std::mem::take(old);
        // Undo moves HEAD on the same branch. Retain the original context
        // even when the draft has not yet been saved.
        self.record_context(before);
        // A commit on detached HEAD moves the tip without switching checkouts.
        // Only the exact commit just written by this operation can explain it.
        let own_commit = created.is_some() && created == after.head.as_deref();
        if before.branch != after.branch
            || (before.branch.is_none() && before.head != after.head && !own_commit)
        {
            self.change_checkout(after);
        }
        self.enter_conflict = false;
        self.confirm_abort = false;
        self.job = None;
        self.replay = None;
        self.confirm_replay = None;
        self.snapshot = None;
        self.diff = None;
        self.images = None;
        self.diff_job = None;
        self.error = None;
    }
    pub fn review_message(&mut self) {
        self.open = true;
        self.message.refocus = true;
    }
    pub fn message_draft(&self) -> Option<String> {
        self.message.draft()
    }
    pub fn paused_draft(&self) -> Option<String> {
        self.paused_message.draft()
    }
    fn reset_draft(&mut self) {
        self.recovery.flush_soon();
        self.source = None;
        self.parents.clear();
        self.message = std::mem::take(&mut self.paused_message);
    }

    fn sync_message(&mut self, status: &WorkingChanges) {
        if self.parents == status.merge_parents && self.source == status.transplant_source {
            return;
        }
        if status.merge_parents.is_empty() && status.transplant_source.is_none() {
            // Confirmed commits and aborts already cleared the operation.
            // If Git ended it without a receipt, preserve any user edits.
            self.recovery.set_aside(&mut self.message);
            self.reset_draft();
            return;
        }

        self.pause_message();
        self.source = status.transplant_source.clone();
        self.parents = status.merge_parents.clone();
        let mut lines = status.merge_message.lines();
        self.message = CommitMessage {
            summary: lines.next().unwrap_or_default().into(),
            description: lines.collect::<Vec<_>>().join("\n").trim().into(),
            ..Default::default()
        };
    }

    fn clear_file(&mut self) {
        self.picked = Default::default();
        self.open_viewer = None;
        self.discard_mode = false;
        self.layout.clear();
        self.focus_file = None;
        self.focus_stage = false;
        self.selection = None;
        self.diff = None;
        self.images = None;
        self.image_zoom = None;
        self.diff_job = None;
        self.diff_error = None;
    }
    pub fn escape(&mut self) {
        if self.exporting() {
            return;
        }
        if self.confirm_replay.take().is_some() {
            return;
        }
        if self.confirm_abort {
            self.confirm_abort = false;
        } else if self.selection.is_some() {
            self.clear_file();
        } else {
            self.open = false;
            self.enter_conflict = false;
            self.focus_row = self.has_row();
        }
    }
    /// Only a newly paused operation requests entry. Back, Save and ordinary
    /// status refreshes must leave the user in control of which file opens.
    pub fn open_conflict(&mut self) {
        self.open = true;
        if self.editor.is_some() {
            return;
        }
        self.clear_file();
        self.filter.clear();
        self.filter_open = false;
        self.snapshot = None;
        self.job = None;
        self.error = None;
        self.enter_conflict = true;
    }

    pub fn saved(&mut self, ctx: &Context, repo: &Arc<Repository>, path: PathBuf) {
        self.open = true;
        self.clear_file();
        self.selection = Some((path, Unstaged));
        self.focus_file = self.selection.clone();
        self.focus_stage = true;
        self.refresh(ctx, repo);
    }
    pub fn refresh(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        self.picked = Default::default();
        self.error = None;
        self.snapshot = None;
        self.diff = None;
        self.images = None;
        self.diff_job = None;
        let repo = repo.clone();
        self.job = Some(Job::spawn(ctx, move || Self::read(&repo, None)));
    }

    pub(super) fn review(&self) -> Option<Arc<WorkingChanges>> {
        self.snapshot.clone()
    }

    pub(super) fn watched_file(&self) -> Option<&FileKey> {
        self.selection.as_ref()
    }

    pub(super) fn read(
        repo: &Repository,
        previous: Option<&WorkingChanges>,
    ) -> io::Result<Snapshot> {
        let status = repo.refresh_working_changes(previous)?;
        let replay = if status.resolution_source == Some(ResolutionSource::Replay) {
            repo.replay_state()?
        } else {
            None
        };
        let saved = repo.reviewed_resolutions(&status)?;
        Ok((Arc::new(status), saved, replay))
    }

    fn install(
        &mut self,
        ctx: &Context,
        repo: &Arc<Repository>,
        (status, resolutions, replay): Snapshot,
    ) {
        let enter = std::mem::take(&mut self.enter_conflict);
        self.error = None;
        // A confirmation to discard work belongs to the reviewed snapshot.
        if self.confirm_replay.is_some()
            && (self.snapshot.as_ref() != Some(&status) || self.replay != replay)
        {
            self.confirm_replay = None;
        }
        self.replay = replay;
        self.sync_message(&status);
        self.staged_count = status
            .files
            .iter()
            .filter(|file| file.staged.is_some())
            .count();
        self.partial_count = status
            .files
            .iter()
            .filter(|file| file.staged.is_some() && file.unstaged.is_some())
            .count();
        self.projection = None;
        self.paused =
            !status.operations.is_empty() || status.files.iter().any(|file| file.unmerged);
        self.snapshot = Some(status.clone());
        self.saved = resolutions.saved;
        self.conflicts
            .update(&status, &self.saved, resolutions.pending);
        self.commit_blocker = status.commit_blocker().map(|message| {
            if !self.conflicts.unresolved.is_empty() {
                "Resolve all conflicts first.".into()
            } else if status.files.iter().any(|f| f.unmerged) {
                "Stage the saved file to continue.".into()
            } else if message == "Stage a change before committing." {
                "Stage a file to commit.".into()
            } else {
                message
            }
        });
        if enter && self.open && self.editor.is_none() {
            let paths = self.conflicts.unresolved.clone();
            self.editor = resolve::Editor::first(ctx, repo, paths);
        }
        if let Some(key) = self.selection.clone() {
            if let Some(key) = after_refresh(&status.files, key) {
                self.load_file(ctx, repo, key);
            } else {
                self.clear_file();
            }
        }
        self.focus_file = self
            .focus_file
            .take()
            .and_then(|key| after_refresh(&status.files, key));
    }

    pub fn poll(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        self.abort_review.poll();
        if self.snapshot.is_none() && self.job.is_none() && self.error.is_none() {
            self.refresh(ctx, repo);
        }
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            match result {
                Err(e) => {
                    self.enter_conflict = false;
                    self.error = Some(e.to_string());
                }
                Ok(update) => self.install(ctx, repo, update),
            }
        }
        if let Some(result) = self.diff_job.as_ref().and_then(Job::poll) {
            self.diff_job = None;
            match result {
                Err(e) => self.diff_error = Some(e.to_string()),
                Ok((d, images)) => {
                    self.images = images;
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
                    self.marks =
                        crate::viewer::Marks::new(d.lines.iter().map(|l| l.text.as_str()), false);
                    self.diff = Some(Arc::new(d));
                }
            }
        }
    }
    fn select(&mut self, ctx: &Context, repo: &Arc<Repository>, key: FileKey) {
        if self.selection.as_ref() != Some(&key) {
            self.clear_file();
        }
        self.load_file(ctx, repo, key);
    }

    pub fn open_file(
        &mut self,
        ctx: &Context,
        repo: &Arc<Repository>,
        key: FileKey,
        mode: crate::viewer::Mode,
    ) {
        self.select(ctx, repo, key);
        self.open_viewer = Some(mode);
        ctx.request_repaint();
    }

    // Saving and staging both refresh the status asynchronously. Use the
    // refreshed side and snapshot even if a switch was requested before it.
    pub fn viewer_target(
        &mut self,
        active: Option<crate::viewer::Mode>,
    ) -> Option<(Arc<WorkingChanges>, FileKey, crate::viewer::Mode)> {
        if !self.open {
            return None;
        }
        let status = self.snapshot.as_ref()?;
        let key = self.selection.as_ref()?;
        let mode = self.open_viewer.take().or(active)?;
        if self.saved.contains(&key.0)
            || working_file(&status.files, &key.0).is_some_and(|f| f.unmerged)
        {
            return None;
        }
        Some((status.clone(), key.clone(), mode))
    }

    pub fn refreshing_file(&self) -> bool {
        self.job.is_some() && self.selection.is_some()
    }

    pub(super) fn reading(&self) -> bool {
        self.job.is_some()
    }

    pub(super) fn needs_status(&self) -> bool {
        self.snapshot.is_none() && self.error.is_none()
    }

    pub(super) fn current(&self, status: &Snapshot) -> bool {
        self.snapshot.as_ref() == Some(&status.0)
            && self.saved == status.1.saved
            && self.conflicts.pending == status.1.pending
            && self.replay == status.2
    }

    pub(super) fn update(
        &mut self,
        ctx: &Context,
        repo: &Arc<Repository>,
        status: Snapshot,
    ) -> bool {
        // A watcher refresh must never silently shrink a reviewed batch or
        // replace it with newer index contents.
        let invalidated = std::mem::take(&mut self.picked).multiple();
        self.install(ctx, repo, status);
        invalidated
    }

    pub fn marks(&self) -> Option<&crate::viewer::Marks> {
        self.diff.as_ref().map(|_| &self.marks)
    }

    fn load_file(&mut self, ctx: &Context, repo: &Arc<Repository>, key: FileKey) {
        self.picked.only(&key.0, key.1);
        self.discard_mode = false;
        self.layout.invalidate();
        self.diff = None;
        self.images = None;
        self.diff_job = None;
        self.diff_error = None;
        // A refresh of the same patch should respect a manually closed folder.
        self.reveal_file |= self.selection.as_ref() != Some(&key);
        self.selection = Some(key.clone());
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let repo = repo.clone();
        let textures = ctx.clone();
        self.diff_job = Some(Job::spawn(ctx, move || {
            let diff = repo.working_diff(&snapshot, &key.0, key.1)?;
            let images = Images::working(&textures, &diff);
            Ok((diff, images))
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
    pub fn row(&mut self, ui: &mut Ui, id: Id, width: f32, height: f32, lane: f32, text_x: f32) {
        let Some((total, staged)) = self.counts() else {
            return;
        };
        if total == 0 && !self.paused() {
            return;
        }
        let (_, r) = ui.allocate_space(vec2(width, height));
        let hit = ui.interact(r, id, Sense::click());
        if std::mem::take(&mut self.focus_row) {
            hit.request_focus();
        }
        history::lock_graph_arrows(&hit);
        let ink = if self.paused() { CORAL } else { AMBER };
        let p = ui.painter();
        if self.open || hit.hovered() || hit.has_focus() {
            p.rect_filled(r, 0, Color32::from_rgb(55, 49, 40));
            p.vline(r.left() + 1., r.y_range(), (2., ink));
        } else {
            p.rect_filled(r, 0, Color32::from_rgb(33, 34, 41));
        }
        let y = r.center().y;
        let center = pos2(lane, y);
        p.circle_stroke(center, 6.3, (1.6, ink));
        crate::icons::draw(p, "Plus", center, 12., ink);
        let counts = format!(
            "{total} file{} · {staged} staged",
            if total == 1 { "" } else { "s" }
        );
        p.text(
            pos2(lane - 20., y),
            Align2::RIGHT_CENTER,
            counts,
            FontId::proportional(12.),
            Color32::from_rgb(220, 204, 182),
        );
        let title = p.text(
            pos2(text_x, y),
            Align2::LEFT_CENTER,
            "Working Changes",
            bold(12.),
            ink,
        );
        crate::icons::draw(p, "File", title.right_center() + vec2(12., 0.), 12., ink);
        hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Working Changes"));
        if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.open = true;
            self.clear_file();
        }
    }
}

fn working_file<'a>(files: &'a [WorkingFile], path: &Path) -> Option<&'a WorkingFile> {
    let i = files
        .binary_search_by(|file| file.path.as_path().cmp(path))
        .ok()?;
    Some(&files[i])
}

// Stay on the reviewed side while it still has changes, then follow that
// same path across the index. Never jump to an unrelated file.
fn after_refresh(files: &[WorkingFile], (path, side): FileKey) -> Option<FileKey> {
    let file = working_file(files, &path)?;
    [side, other(side)]
        .into_iter()
        .find(|&s| status_for(file, s).is_some())
        .map(|s| (path, s))
}

fn reveal_parents(folders: &mut FolderState<FileKey>, path: &Path, side: ChangeSide) -> bool {
    let mut changed = false;
    for parent in path
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
    {
        let key = (parent.to_owned(), side);
        if folders.is_collapsed(&key) {
            folders.set_collapsed(key, false);
            changed = true;
        }
    }
    changed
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

struct DragPath {
    snapshot: Arc<WorkingChanges>,
    key: FileKey,
    folder: bool,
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
    if state.empty_stop && !status.files.iter().any(|f| f.staged.is_some()) {
        ui.colored_label(
            AMBER,
            format!(
                "{} became empty. Review before skipping.",
                &state.patch[..8]
            ),
        );
    } else {
        ui.label(format!("Replaying {}", &state.patch[..8]));
    }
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
        let response = Modal::new(ui.id().with("confirm rebase change")).show(ui.ctx(), |ui| {
            ui.set_width(380.);
            ui.heading(format!("{title}?"));
            ui.label("This discards tracked edits, including staged and saved resolutions.");
            ui.add_space(6.);
            ui.horizontal(|ui| {
                if ui.button("Keep working").clicked() {
                    ui.close();
                }
                if ui.button(RichText::new(title).color(CORAL)).clicked() {
                    next = Some(action);
                    ui.close();
                }
            });
        });
        if response.should_close() {
            session.changes.confirm_replay = None;
        }
    }
    if let Some(action) = next {
        session.branches.request = Some(Request::Resume(Box::new(state.clone()), action, status));
    }
}

pub fn show(ui: &mut Ui, area: Rect, session: &mut Session, settings: &mut Settings) {
    let area = conflicts::header(ui, area, session);
    let reviewing = session.changes.selection.is_some();
    let outer = if reviewing {
        panel::header(ui, session, area, true)
    } else {
        area
    };
    let changes = &mut session.changes;
    // Keep path actions and the composer in view together at short heights.
    // A tall scrolling right pane could move Resolve or Stage offscreen
    // between pointer press and release when returning from an editor.
    let short = area.height() < 395.;
    let (center, right) = if outer.width() > 660. && (!short || session.viewer.is_some()) {
        let automatic = (ui.ctx().content_rect().width() * 0.28)
            .round()
            .clamp(300., 430.);
        let mut width = if changes.width == 0. {
            automatic
        } else {
            changes.width
        };
        let before = width;
        let split = split(
            ui,
            "Changes width",
            outer,
            Side::Right,
            &mut width,
            296.,
            310.,
        );
        if width != before {
            changes.width = width;
        }
        split
    } else {
        if changes.height == 0. {
            changes.height = if short {
                235.
            } else if outer.height() < 430. {
                190.
            } else {
                280.
            };
        }
        split(
            ui,
            "Changes height",
            outer,
            Side::Bottom,
            &mut changes.height,
            if !reviewing && short && area.width() >= 538. {
                220.
            } else {
                170.
            },
            112.,
        )
    };
    ui.painter().rect_filled(right, 0, PANEL);
    let body = if reviewing {
        right
    } else {
        panel::header(ui, session, right, false)
    };
    panel::show(&mut pane(ui, body, "commit panel"), session);
    if session.viewer.is_some() {
        crate::viewer::show(&mut pane(ui, center, "file viewer"), session);
    } else if reviewing {
        patch::show(&mut pane(ui, center, "working patch"), session, true);
    } else {
        history::graph(&mut pane(ui, center, "graph"), session, settings);
    }
}

pub fn show_patch(ui: &mut Ui, session: &mut Session, interactive: bool) {
    patch::show(ui, session, interactive);
}

#[test]
fn closing_releases_image_diffs_and_rejects_late_previews() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let path = PathBuf::from("poster.png");
    ::image::DynamicImage::new_rgb8(256, 256)
        .save(dir.path().join(&path))
        .unwrap();
    let ctx = Context::default();
    let mut tab = Session::open(dir.path().into()).unwrap();
    let status = Changes::read(&tab.repo, None).unwrap();
    tab.changes.update(&ctx, &tab.repo, status);
    let key = (path, Unstaged);
    tab.changes.select(&ctx, &tab.repo, key.clone());
    let (preview, send) = tab.changes.diff_job.as_mut().unwrap().hold_result();
    assert!(preview.1.is_some());
    assert!(send.send(Ok(preview)).is_ok());
    tab.changes.poll(&ctx, &tab.repo);
    let diff = Arc::downgrade(tab.changes.diff.as_ref().unwrap());
    tab.suspend();
    assert!(diff.upgrade().is_none());
    assert!(tab.changes.images.is_none());

    let mut fresh = Session::open(dir.path().into()).unwrap();
    fresh.restore(&ctx, &mut tab);
    assert_eq!(fresh.changes.watched_file(), Some(&key));
    let status = Changes::read(&fresh.repo, None).unwrap();
    fresh.changes.update(&ctx, &fresh.repo, status);
    let (late, send) = fresh.changes.diff_job.as_mut().unwrap().hold_result();
    fresh.suspend();
    assert!(send.send(Ok(late)).is_err());
}
