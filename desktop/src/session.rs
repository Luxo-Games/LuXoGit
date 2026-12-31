use eframe::egui::Context;
use luxogit_core::{
    Commit, GraphTips, History, Repository,
    graph::{Layout, Row},
};
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
};

use crate::{
    branches::Branches,
    inspector::{Inspection, Inspector, Reads},
    watch::GraphVersion,
    workspace::{Dock, View, Workspace},
};

const PAGE_SIZE: usize = 256;
mod latest;
pub(crate) use latest::Latest;
mod timeline;
use timeline::{GraphRows, Pending, StashRow};

/// Replacing a job drops its receiver. A late result can only reach the
/// repository, selection or file that requested it.
pub struct Job<T> {
    receiver: mpsc::Receiver<io::Result<T>>,
    // Only opt-in inspector reads are cancelled when their view goes away.
    cancel: Option<latest::Cancel>,
}

impl<T: Send + 'static> Job<T> {
    pub fn spawn(ctx: &Context, read: impl FnOnce() -> io::Result<T> + Send + 'static) -> Self {
        Self::start(Some(ctx.clone()), read)
    }

    pub(crate) fn start(
        ctx: Option<Context>,
        read: impl FnOnce() -> io::Result<T> + Send + 'static,
    ) -> Self {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            if sender.send(read()).is_ok()
                && let Some(ctx) = ctx
            {
                ctx.request_repaint();
            }
        });
        Self {
            receiver,
            cancel: None,
        }
    }

    pub fn poll(&self) -> Option<io::Result<T>> {
        if self.cancelled() {
            return None;
        }
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(io::Error::other("Reader stopped."))),
        }
    }

    // Let a test deliver a real read after a precise sequence of UI events.
    #[cfg(test)]
    pub(super) fn hold_result(&mut self) -> (T, mpsc::Sender<io::Result<T>>) {
        let (send, receiver) = mpsc::channel();
        let read = std::mem::replace(&mut self.receiver, receiver);
        let result = read
            .recv_timeout(std::time::Duration::from_secs(15))
            .unwrap();
        (result.unwrap(), send)
    }
}

struct Reader {
    history: History,
    layout: Layout,
    pending: Pending,
    commits: usize,
    inserted: usize,
    warning: Option<String>,
}

pub struct Entry {
    pub commit: Commit,
    pub timestamp: Option<chrono::DateTime<chrono::FixedOffset>>,
    pub row: Row,
}

/// Keep completed pages in place. A long jump can append hundreds of
/// pages without copying the entire history or allocating a second copy.
#[derive(Default)]
pub struct Entries {
    pub tips: GraphTips,
    chunks: Vec<Box<[Entry]>>,
    stashes: Vec<StashRow>,
    // Each span covers the outgoing edges of one stash, in graph slots
    // before inserting the optional Working Changes row.
    stash_spans: HashMap<usize, Vec<std::ops::Range<usize>>>,
    // Lane and span index of the newest stash based on the checkout.
    head_stash: Option<(usize, usize)>,
    shared_lines: timeline::SharedLines,
}

impl Entries {
    pub fn len(&self) -> usize {
        self.chunks
            .last()
            .map_or(0, |last| (self.chunks.len() - 1) * PAGE_SIZE + last.len())
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&Entry> {
        self.chunks.get(index / PAGE_SIZE)?.get(index % PAGE_SIZE)
    }
}

impl std::ops::Index<usize> for Entries {
    type Output = Entry;

    fn index(&self, index: usize) -> &Entry {
        self.get(index).expect("commit outside loaded pages")
    }
}

struct Page {
    tips: GraphTips,
    chunks: Vec<Box<[Entry]>>,
    stashes: Vec<StashRow>,
    warning: Option<String>,
    more: Option<Reader>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Location {
    pub id: String,
    scope: Option<String>,
    position: Position,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Position {
    rows_above: f32,
    #[serde(skip)]
    keep_top: bool,
    selected: bool,
    view: View,
    inspection: Option<Inspection>,
}

impl Location {
    pub(super) fn valid(&self) -> bool {
        matches!(self.id.len(), 40 | 64)
            && self.id.bytes().all(|b| b.is_ascii_hexdigit())
            && self.position.rows_above.is_finite()
    }
}

enum Jump {
    Tip {
        inspect: bool,
    },
    Restore {
        position: Position,
        // A refresh already has a live inspector and working copy view.
        refresh: bool,
    },
}

impl Reader {
    fn new(
        repo: &Repository,
        scope: Option<&str>,
        version: Option<GraphVersion>,
    ) -> io::Result<Self> {
        let mut warning = None;
        let stashes = if version.is_some_and(GraphVersion::no_stashes) {
            Vec::new()
        } else {
            repo.stashes().unwrap_or_else(|e| {
                warning = Some(format!("Could not show stashes in history. {e}"));
                Vec::new()
            })
        };
        Ok(Self {
            history: repo.graph_history(scope, &stashes)?,
            layout: Layout::with_head(repo.head.clone()),
            pending: Pending::new(stashes, scope.is_some()),
            commits: 0,
            inserted: 0,
            warning,
        })
    }

    fn page(mut self, limit: usize) -> io::Result<Page> {
        debug_assert!(limit.is_multiple_of(PAGE_SIZE));
        let commits = self.history.next_page(limit)?;
        let more = commits.len() == limit;
        let count = commits.len().div_ceil(PAGE_SIZE);
        let mut stashes = Vec::new();
        let mut entries = commits.into_iter().map(|commit| {
            let timestamp = chrono::DateTime::parse_from_rfc3339(&commit.committed).ok();
            let time = timestamp.map_or(i64::MAX, |t| t.timestamp());
            self.pending.before(&commit.id, time, |index, saved| {
                stashes.push(StashRow::new(
                    index,
                    saved,
                    &mut self.layout,
                    self.commits,
                    self.commits + self.inserted,
                ));
                self.inserted += 1;
            });
            let row = self.layout.push(&commit.id, &commit.parents);
            self.commits += 1;
            Entry {
                commit,
                timestamp,
                row,
            }
        });
        let chunks = (0..count)
            .map(|_| entries.by_ref().take(PAGE_SIZE).collect())
            .collect();
        Ok(Page {
            tips: self.history.tips(),
            chunks,
            stashes,
            warning: self.warning.take(),
            more: more.then_some(self),
        })
    }
}

struct ScopeLoad {
    page: Job<Page>,
    branch: Option<String>,
    jump: Option<(String, Jump)>,
}

pub struct Session {
    pub find: crate::find::Find,
    scope_load: Option<ScopeLoad>,
    pub changes: crate::changes::Changes,
    pub viewer: Option<crate::viewer::Viewer>,
    pub sync: crate::sync::SyncView,
    pub stash: crate::stash::StashView,
    pub(super) graph_version: Option<GraphVersion>,
    pub branches: Branches,
    pub repo: Arc<Repository>,
    pub entries: Entries,
    pub head_row: Option<usize>,
    pub tips: HashMap<String, Vec<usize>>,
    pub lane_count: usize,
    pub selected: Option<usize>,
    pub inspector: Option<Inspector>,
    pub(crate) inspector_reads: Reads,
    pub workspace: Workspace,
    pub visible_rows: f32,
    pub scroll_to: Option<usize>,
    /// Fractional row at the top of the viewport, independent of pixel height.
    pub top: f32,
    pub warning: Option<String>,
    // A confirmed write can outlive a failed graph read. Match its full ID
    // when the next manual or watcher refresh eventually succeeds.
    pub(super) unrefreshed_commit: Option<String>,
    pub missing: Option<String>,
    reader: Option<Reader>,
    loading: Option<Job<Page>>,
    seeking: Option<(String, Jump)>,
}

impl Session {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        Self::from_repo(Repository::open(&path)?)
    }

    pub fn from_repo(repo: Repository) -> io::Result<Self> {
        // Sample before listing so a write during the read is visible at registration.
        let graph_version = GraphVersion::read(&repo).ok();
        let reader = Reader::new(&repo, None, graph_version)?;
        let mut tips = HashMap::<_, Vec<usize>>::new();
        for (i, r) in repo.refs.iter().enumerate() {
            tips.entry(r.tip.clone()).or_default().push(i);
        }
        let repo = Arc::new(repo);
        let mut session = Self {
            find: Default::default(),
            scope_load: None,
            changes: Default::default(),
            viewer: None,
            sync: crate::sync::SyncView::new(&repo),
            stash: Default::default(),
            graph_version,
            branches: Branches::default(),
            repo,
            tips,
            entries: Entries::default(),
            head_row: None,
            selected: None,
            lane_count: 1,
            inspector: None,
            inspector_reads: Reads::default(),
            workspace: Workspace::default(),
            visible_rows: 0.0,
            reader: None,
            loading: None,
            seeking: None,
            scroll_to: None,
            top: 0.0,
            warning: None,
            unrefreshed_commit: None,
            missing: None,
        };
        session.append(reader.page(PAGE_SIZE)?);
        Ok(session)
    }

    fn append(&mut self, page: Page) {
        self.entries.tips = page.tips;
        if page.warning.is_some() {
            self.warning = page.warning;
        }
        let mut stashes = page.stashes.iter().peekable();
        let mut slot = self.entries.len() + self.entries.stashes.len();
        for (offset, entry) in page.chunks.iter().flatten().enumerate() {
            while let Some(stash) = stashes.next_if(|s| s.slot == slot) {
                self.entries.shared_lines.stash(slot, stash);
                let lane = stash.entry.row.lane;
                self.lane_count = self.lane_count.max(lane + 1);
                let spans = self.entries.stash_spans.entry(lane).or_default();
                if self.entries.head_stash.is_none()
                    && stash.entry.commit.parents.first() == self.repo.head.as_ref()
                {
                    self.entries.head_stash = Some((lane, spans.len()));
                }
                spans.push(slot..usize::MAX);
                slot += 1;
            }
            if self.repo.head.as_ref() == Some(&entry.commit.id) {
                self.head_row = Some(self.entries.len() + offset);
            }
            let row = &entry.row;
            let last = row.parents.iter().copied().max().unwrap_or(0).max(row.lane);
            self.lane_count = self.lane_count.max(last + 1);
            self.entries
                .shared_lines
                .commit(slot, &entry.commit.id, last);
            // A base can inherit the stash lane or absorb it from the side.
            // Close the span before that lane is reused for a real parent.
            if !self.entries.stash_spans.is_empty() {
                for lane in std::iter::once(&row.lane).chain(&row.joins) {
                    if let Some(span) = self
                        .entries
                        .stash_spans
                        .get_mut(lane)
                        .and_then(|v| v.last_mut())
                        && span.end == usize::MAX
                    {
                        span.end = slot;
                    }
                }
            }
            slot += 1;
        }
        debug_assert!(self.entries.len().is_multiple_of(PAGE_SIZE));
        self.entries.chunks.extend(page.chunks);
        self.entries.stashes.extend(page.stashes);
        self.reader = page.more;
    }

    pub fn has_changes_row(&self) -> bool {
        self.changes.has_row()
            && (self.head_row.is_some()
                || (self.find.scope.is_none() && (self.more() || self.repo.head.is_none())))
    }

    pub fn graph_rows(&self) -> GraphRows<'_> {
        self.entries.graph_rows(self.has_changes_row())
    }

    pub fn top_commit(&self) -> usize {
        self.graph_rows().commit(self.top as usize)
    }

    pub fn more(&self) -> bool {
        self.reader.is_some() || self.loading.is_some()
    }

    pub fn load_more(&mut self, ctx: &Context) {
        if let Some(reader) = self.reader.take() {
            // A distant jump must not wait for a frame per ordinary page.
            // Keep the first continuation small for nearby tips, then batch
            // on the reader thread. A cancelled jump schedules no more work.
            let limit = if self.seeking.is_some() && self.entries.len() > PAGE_SIZE {
                PAGE_SIZE * 8
            } else {
                PAGE_SIZE
            };
            self.loading = Some(Job::spawn(ctx, move || reader.page(limit)));
        }
    }

    pub fn select(&mut self, ctx: &Context, index: usize, inspect: bool) {
        self.scope_load = None;
        self.changes.open = false;
        self.seeking = None;
        if self.selected != Some(index) {
            self.inspector = None;
        }
        self.selected = Some(index);
        self.missing = None;
        if inspect {
            self.inspector
                .get_or_insert_with(|| {
                    Inspector::resume(
                        ctx,
                        self.repo.clone(),
                        &self.entries[index].commit,
                        Inspection::default(),
                        &self.inspector_reads,
                    )
                })
                .reopen(ctx);
        } else if let Some(inspector) = &mut self.inspector {
            inspector.pause();
        }
        self.workspace.view = if inspect {
            View::Details
        } else {
            View::History
        };
    }

    pub fn showing_details(&self) -> bool {
        self.workspace.view != View::History && self.inspector.is_some()
    }

    pub fn dock(&mut self, ctx: &Context, dock: Dock) {
        self.workspace.prefs.dock = dock;
        if let Some(inspector) = &mut self.inspector {
            inspector.reopen(ctx);
            self.workspace.view = View::Details;
        } else if let Some(index) = self.selected {
            self.select(ctx, index, true);
        }
        self.workspace.restore_focus = true;
    }

    pub fn hide_details(&mut self) {
        if let Some(inspector) = &mut self.inspector {
            inspector.pause();
        }
        self.workspace.view = View::History;
        self.workspace.focus_graph = true;
        self.scroll_to = self.selected;
    }

    pub fn row_id(&self, index: usize) -> eframe::egui::Id {
        eframe::egui::Id::new(("commit", &self.repo.root, &self.entries[index].commit.id))
    }

    /// Swap in the new reader only when its first page is ready. Keep the
    /// existing graph usable during the read and on cancellation or failure.
    fn request_scope(
        &mut self,
        ctx: &Context,
        branch: Option<String>,
        jump: Option<(String, Jump)>,
    ) {
        self.seeking = None;
        let repo = self.repo.clone();
        let name = branch.clone();
        let page = Job::spawn(ctx, move || {
            // A branch switch must not reuse a possibly stale empty snapshot.
            Reader::new(&repo, name.as_deref(), None)?.page(PAGE_SIZE)
        });
        self.scope_load = Some(ScopeLoad { page, branch, jump });
    }

    pub fn choose_scope(&mut self, ctx: &Context, branch: Option<String>) {
        let tip = match &branch {
            Some(name) => self
                .repo
                .refs
                .iter()
                .find(|r| &r.name == name)
                .map(|r| r.tip.clone()),
            None => self.repo.head.clone(),
        };
        if branch == self.find.scope {
            if let Some(id) = tip {
                self.seek(ctx, id, false);
            }
        } else {
            self.request_scope(
                ctx,
                branch,
                tip.map(|id| (id, Jump::Tip { inspect: false })),
            );
        }
    }

    pub(super) fn saved_location(&self) -> Option<Location> {
        // At the unfiltered top with no selection, show the latest history.
        // Avoid walking an entire repository for a tip removed while closed.
        if self.selected.is_none()
            && self.top == 0.
            && self.find.scope.is_none()
            && self.scope_load.is_none()
            && self.seeking.is_none()
        {
            return None;
        }
        self.location()
    }

    fn pending_jump(&self) -> Option<(&Option<String>, &str, &Jump)> {
        let (scope, jump) = match &self.scope_load {
            Some(load) => (&load.branch, &load.jump),
            None => (&self.find.scope, &self.seeking),
        };
        let (id, jump) = jump.as_ref()?;
        Some((scope, id, jump))
    }

    pub(super) fn location(&self) -> Option<Location> {
        // An inactive tab may still be waiting for its saved branch or page.
        // Another quit must retain the destination, not the first page.
        if let Some((scope, id, Jump::Restore { position, .. })) = self.pending_jump() {
            return Some(Location {
                id: id.to_owned(),
                scope: scope.clone(),
                position: position.clone(),
            });
        }
        let index = self.selected.unwrap_or_else(|| self.top_commit());
        let entry = self.entries.get(index)?;
        let top = self.top - (self.top as usize - self.top_commit()) as f32;
        Some(Location {
            id: entry.commit.id.clone(),
            scope: self.find.scope.clone(),
            position: Position {
                selected: self.selected.is_some(),
                keep_top: false,
                rows_above: index as f32 - top,
                view: self.workspace.view,
                inspection: self.inspector.as_ref().map(Inspector::inspection),
            },
        })
    }

    // Only explicit jumps enter the trail. Arrow keys, refreshes and Git
    // writes must not create spurious Back stops or keep old walks alive.
    pub fn follow(&mut self, ctx: &Context, id: String) {
        if let Some(location) = self.location()
            && (location.id != id || self.selected.is_none())
        {
            if self.find.trail.len() == 32 {
                self.find.trail.pop_front();
            }
            self.find.trail.push_back(location);
        }
        self.seek(ctx, id, true);
    }

    pub fn back(&mut self, ctx: &Context) {
        let Some(location) = self.find.trail.pop_back() else {
            return;
        };
        self.changes.open = false;
        self.branches.review = None;
        self.resume(ctx, location, false);
    }

    pub(super) fn resume(&mut self, ctx: &Context, location: Location, refresh: bool) {
        self.resume_jump(
            ctx,
            location.scope,
            location.id,
            Jump::Restore {
                position: location.position,
                refresh,
            },
        );
    }

    fn resume_jump(&mut self, ctx: &Context, scope: Option<String>, id: String, jump: Jump) {
        let scope = scope.filter(|name| {
            self.repo
                .refs
                .iter()
                .any(|r| r.kind == luxogit_core::RefKind::Local && r.name == *name)
        });
        let jump = Some((id, jump));
        self.scope_load = None;
        if scope == self.find.scope {
            self.seeking = jump;
            self.resolve_selection(ctx, 0);
        } else {
            self.request_scope(ctx, scope, jump);
        }
        ctx.request_repaint();
    }

    pub fn seek(&mut self, ctx: &Context, id: String, inspect: bool) {
        self.scope_load = None;
        self.seeking = Some((id, Jump::Tip { inspect }));
        self.resolve_selection(ctx, 0);
    }

    pub fn restore(&mut self, ctx: &Context, previous: &mut Self) {
        self.restore_after_write(ctx, previous, None);
    }

    pub(crate) fn reveal_stash(&mut self) {
        self.reveal_changes();
        // The selected commit may still be loading on a later page. Restore
        // that selection without scrolling away from the newly saved stash.
        let jump = match &mut self.scope_load {
            Some(load) => &mut load.jump,
            None => &mut self.seeking,
        };
        if let Some((_, Jump::Restore { position, .. })) = jump {
            position.keep_top = true;
        }
    }

    fn new_tip(&self, previous: &Self) -> Option<usize> {
        // A newly fetched branch can lead the graph, while a new local
        // commit can sit below another branch with a later timestamp.
        let index = if self.repo.head != previous.repo.head {
            self.head_row?
        } else {
            0
        };
        let candidate = &self.entries.get(index)?.commit.id;
        let known = previous
            .entries
            .chunks
            .first()?
            .iter()
            .any(|entry| &entry.commit.id == candidate);
        (!known).then_some(index)
    }

    pub(crate) fn restore_after_write(
        &mut self,
        ctx: &Context,
        previous: &mut Self,
        created: Option<&str>,
    ) {
        // Follow arrivals in the live history list. Keep a user's open
        // patch, draft, branch filter or in-progress navigation anchored.
        let follow = previous.repo.branch == self.repo.branch
            && previous.workspace.view == View::History
            && previous.viewer.is_none()
            && !previous.changes.open
            && previous.find.scope.is_none()
            && previous.scope_load.is_none()
            && previous.seeking.is_none()
            && !previous.entries.is_empty();
        self.viewer = previous.viewer.take();
        self.branches.picks = std::mem::take(&mut previous.branches.picks);
        self.find.restore(&mut previous.find);
        let location = previous.location();
        let pending = previous.unrefreshed_commit.take();
        if created.is_none()
            && pending.is_some()
            && pending == self.repo.head
            && previous.repo.branch == self.repo.branch
            && self.branches.receipt.is_none()
        {
            self.branches.receipt = previous.branches.receipt.take();
            self.branches.published = previous.branches.published.take();
        }
        self.changes.restore(
            &mut previous.changes,
            &previous.repo,
            &self.repo,
            created.or(pending.as_deref()),
        );
        self.sync.restore(&previous.sync);
        self.workspace = std::mem::take(&mut previous.workspace);
        self.visible_rows = previous.visible_rows;
        // The displayed patch compares immutable objects in the same checkout.
        self.inspector_reads = std::mem::take(&mut previous.inspector_reads);
        let row_focused = || {
            previous
                .selected
                .is_some_and(|index| ctx.memory(|m| m.has_focus(previous.row_id(index))))
        };
        if let Some(id) = created.or(pending.as_deref())
            && self.repo.head.as_deref() == Some(id)
            && self.repo.branch == previous.repo.branch
        {
            // The new commit can be below another branch or a stash. Use
            // its actual ID even when recovering after a failed graph read.
            self.workspace.focus_graph |= row_focused();
            if previous.find.scope.is_some() && previous.find.scope == self.repo.branch {
                self.choose_scope(ctx, previous.find.scope.clone());
            } else {
                self.seek(ctx, id.to_owned(), false);
            }
            return;
        }
        if follow && let Some(index) = self.new_tip(previous) {
            self.workspace.focus_graph |= row_focused();
            self.select(ctx, index, false);
            return;
        }
        // The visible selection still describes the origin while a parent or
        // branch jump is loading. Keep its destination and the existing trail.
        if let Some((scope, id, Jump::Tip { inspect })) = previous.pending_jump() {
            self.workspace.view = View::History;
            self.resume_jump(
                ctx,
                scope.clone(),
                id.to_owned(),
                Jump::Tip { inspect: *inspect },
            );
            return;
        }
        if let Some(location) = location {
            // While Back waits for another page, the visible inspector still
            // belongs to the origin. Restore the destination's saved file and
            // patch even when revisiting the same commit in another scope.
            let live_view = !previous.seeking()
                && self.workspace.view == location.position.view
                && match &previous.inspector {
                    Some(inspector) => {
                        location.position.selected && inspector.commit_id() == location.id
                    }
                    None => self.workspace.view == View::History,
                };
            if live_view {
                self.inspector = previous.inspector.take();
                if self.workspace.view != View::History
                    && let Some(inspector) = &mut self.inspector
                {
                    inspector.reopen(ctx);
                }
            } else {
                // Keep history usable while loading and after cancellation.
                self.workspace.view = View::History;
            }
            self.resume(ctx, location, live_view);
        }
        if follow
            && self.entries.stashes.iter().any(|row| {
                row.index == 0
                    && !previous
                        .entries
                        .stashes
                        .iter()
                        .any(|old| old.entry.commit.id == row.entry.commit.id)
            })
        {
            self.reveal_stash();
        }
    }

    fn resolve_selection(&mut self, ctx: &Context, start: usize) {
        let Some((id, jump)) = self.seeking.take() else {
            return;
        };
        if let Some(index) = (start..self.entries.len()).find(|&i| self.entries[i].commit.id == id)
        {
            match jump {
                Jump::Tip { inspect } => {
                    self.scroll_to = Some(index);
                    self.select(ctx, index, inspect);
                }
                Jump::Restore { position, refresh } => {
                    if !refresh {
                        let view = if position.selected {
                            position.view
                        } else {
                            View::History
                        };
                        self.missing = None;
                        self.inspector = (view != View::History).then(|| {
                            Inspector::resume(
                                ctx,
                                self.repo.clone(),
                                &self.entries[index].commit,
                                position.inspection.unwrap_or_default(),
                                &self.inspector_reads,
                            )
                        });
                        self.workspace.view = view;
                        self.workspace.focus_graph = view != View::Files && !self.changes.open;
                    }
                    self.selected = position.selected.then_some(index);
                    self.scroll_to = None;
                    if position.keep_top {
                        self.top = 0.;
                        return;
                    }
                    self.top = (index as f32 - position.rows_above).max(0.0);
                    let first = self.top as usize;
                    if first > 0 {
                        self.top += (self.graph_rows().visual(first) - first) as f32;
                    }
                }
            }
        } else if self.more() {
            self.seeking = Some((id, jump));
            self.load_more(ctx);
        } else if self.find.scope.is_some()
            && matches!(
                jump,
                Jump::Tip { .. } | Jump::Restore { refresh: false, .. }
            )
        {
            // A sidebar or toolbar jump may leave the current ancestry.
            self.request_scope(ctx, None, Some((id, jump)));
        } else {
            self.inspector = None;
            self.workspace.view = View::History;
            self.selected = None;
            self.missing = Some(id);
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        let had_changes = self.has_changes_row();
        self.changes.poll(ctx, &self.repo);
        // Status loads independently of history. Keep a scrolled viewport
        // anchored when a newly discovered changes row appears above it.
        if !had_changes && self.has_changes_row() && self.top >= 1. {
            self.top += 1.0;
        }
        if let Some(result) = self.scope_load.as_ref().and_then(|load| load.page.poll()) {
            let load = self.scope_load.take().unwrap();
            match result {
                Ok(page) => {
                    self.loading = None;
                    self.release_history();
                    self.scroll_to = Some(0);
                    if !matches!(load.jump, Some((_, Jump::Restore { .. }))) {
                        self.inspector = None;
                        self.workspace.view = View::History;
                    }
                    self.find.scope = load.branch;
                    self.find.close();
                    self.append(page);
                    self.seeking = load.jump;
                    self.resolve_selection(ctx, 0);
                }
                Err(error) => self.warning = Some(error.to_string()),
            }
        }
        if let Some(result) = self.loading.as_ref().and_then(Job::poll) {
            self.loading = None;
            match result {
                Ok(page) => {
                    let start = self.entries.len();
                    self.append(page);
                    self.resolve_selection(ctx, start);
                }
                Err(e) => {
                    self.seeking = None;
                    self.warning = Some(e.to_string());
                }
            }
        }
    }

    fn release_history(&mut self) {
        // Avoid blocking the UI on a large graph or a Git process exiting.
        let old = std::mem::take(&mut self.entries);
        let reader = self.reader.take();
        if reader.is_some() || old.len() > PAGE_SIZE * 8 {
            thread::spawn(move || drop((old, reader)));
        }
        self.head_row = None;
        self.lane_count = 1;
        self.top = 0.;
        self.selected = None;
    }

    // Bookmark the destination before dropping the graph, file lists,
    // patches and any jobs still delivering previews. Reopen reads them
    // against a fresh repository just like restoring a saved location.
    pub fn suspend(&mut self) {
        self.seeking = self.saved_location().map(|location| {
            self.find.scope = location.scope;
            (
                location.id,
                Jump::Restore {
                    position: location.position,
                    refresh: false,
                },
            )
        });
        self.scope_load = None;
        self.find.close();
        self.loading = None;
        self.release_history();
        self.tips = Default::default();
        self.inspector = None;
        self.branches.review = None;
        self.branches.edit = None;
        self.stash = Default::default();
        self.changes.suspend();
        if let Some(viewer) = &mut self.viewer {
            viewer.suspend();
        }
    }

    pub fn loading(&self) -> bool {
        self.loading.is_some() || self.scope_load.is_some()
    }

    #[cfg(test)]
    pub(super) fn hold_history_page(&mut self) -> impl FnOnce() -> bool + use<> {
        let (page, send) = self.loading.as_mut().unwrap().hold_result();
        move || send.send(Ok(page)).is_ok()
    }

    pub fn seeking(&self) -> bool {
        self.scope_load.is_some()
            || matches!(
                self.seeking,
                Some((_, Jump::Tip { .. } | Jump::Restore { refresh: false, .. }))
            )
    }

    pub fn cancel_jump(&mut self) {
        if self.seeking() {
            self.scope_load = None;
            self.seeking = None;
        }
    }
}
