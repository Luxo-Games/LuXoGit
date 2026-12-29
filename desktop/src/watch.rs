//! Only the foreground worktree needs a recursive OS watch. Install it off
//! the UI thread, then catch up once to cover registration and inactive tabs.
use crate::{
    App, Job, Session,
    changes::{Changes, Snapshot},
};
use eframe::egui::Context;
use luxogit_core::{Repository, WorkingChanges, sync::Routes};
use notify::{Config, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    fs,
    io::{self, Read},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

const SETTLE: Duration = Duration::from_millis(350);
const RETRY: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Change {
    Status,
    CheckRefs,
    CatchUp,
    Reload,
    Reinstall,
}

fn classify(path: &Path, git: &Path, common: &Path) -> Option<Change> {
    let relative = path
        .strip_prefix(git)
        .or_else(|_| path.strip_prefix(common));
    let Ok(relative) = relative else {
        return Some(Change::Status);
    };
    if relative.extension().is_some_and(|ext| ext == "lock") {
        return None;
    }
    let first = relative.iter().next()?.to_str()?;
    match first {
        "config" | "config.worktree" | "shallow" => Some(Change::Reload),
        "logs" if relative == Path::new("logs/refs/stash") => Some(Change::Reload),
        "refs" | "HEAD" | "packed-refs" | "reftable" => {
            if relative == Path::new("refs/stash") {
                Some(Change::Reload)
            } else {
                Some(Change::CheckRefs)
            }
        }
        "index" | "info" | "MERGE_HEAD" | "MERGE_MSG" | "CHERRY_PICK_HEAD" | "REVERT_HEAD"
        | "SQUASH_MSG" | "sequencer" | "rebase-merge" | "rebase-apply" => Some(Change::Status),
        // Object writes, other logs, temporary indexes and sibling worktree state
        // do not indicate a change to this checkout.
        _ => None,
    }
}

#[derive(Clone, Default)]
struct Pending(Arc<Mutex<Option<(Instant, Change)>>>);

impl Pending {
    fn signal(&self, ctx: &Context, change: Change) {
        let first = {
            let mut slot = self.0.lock().unwrap();
            let combined = slot.map_or(change, |(_, old)| old.max(change));
            slot.replace((Instant::now(), combined)).is_none()
        };
        if first {
            ctx.request_repaint_after(SETTLE);
        }
    }

    fn take(&self, ctx: &Context) -> Option<Change> {
        let mut slot = self.0.lock().unwrap();
        let (since, change) = (*slot)?;
        if let Some(wait) = SETTLE.checked_sub(since.elapsed()) {
            drop(slot);
            ctx.request_repaint_after(wait);
            return None;
        }
        *slot = None;
        Some(change)
    }
}

fn listen(repo: &Repository, ctx: Context, pending: Pending) -> io::Result<RecommendedWatcher> {
    let git = repo.git_directory()?;
    let common = repo.common_directory()?;
    let mut roots = vec![repo.root.clone()];
    let checkout = repo.root.clone();
    for dir in [&common, &git] {
        if !roots.iter().any(|root| dir.starts_with(root)) {
            roots.push(dir.clone());
        }
    }
    let mut watcher = RecommendedWatcher::new(
        move |result: notify::Result<notify::Event>| {
            let change = match result {
                Err(_) => Some(Change::Reinstall),
                Ok(e) if e.need_rescan() => Some(Change::Reload),
                Ok(e) if matches!(e.kind, EventKind::Access(_)) => None,
                Ok(e) => e
                    .paths
                    .iter()
                    .filter_map(|p| {
                        if p == &checkout || p == &git || p == &common {
                            matches!(
                                e.kind,
                                EventKind::Remove(_)
                                    | EventKind::Modify(notify::event::ModifyKind::Name(_))
                            )
                            .then_some(Change::Reinstall)
                        } else if p.starts_with(&checkout)
                            || p.starts_with(&git)
                            || p.starts_with(&common)
                        {
                            classify(p, &git, &common)
                        } else {
                            None
                        }
                    })
                    .max(),
            };
            if let Some(change) = change {
                pending.signal(&ctx, change);
            }
        },
        Config::default().with_follow_symlinks(false),
    )
    .map_err(io::Error::other)?;
    for root in roots {
        watcher
            .watch(&root, RecursiveMode::Recursive)
            .map_err(io::Error::other)?;
    }
    // On Windows a handle inside a checkout may miss a rename of the
    // checkout itself. Ignore all sibling events on the parent watch.
    if let Some(parent) = repo.root.parent() {
        let _ = watcher.watch(parent, RecursiveMode::NonRecursive);
    }
    Ok(watcher)
}

/// The graph needs every stash base before starting its single history walk.
/// A normal files checkout with no possible stash storage can skip listing.
/// Other backends and ambiguous file states stay on Git's normal read path.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct StashVersion {
    ordinary: bool,
    log: Option<(u64, SystemTime)>,
    tip: Option<[u8; 66]>,
    packed: Option<(u64, SystemTime)>,
    tables: Option<(u64, SystemTime)>,
}

impl StashVersion {
    pub(super) fn known_empty(self) -> bool {
        self.ordinary && self.log.is_none() && self.tip.is_none() && self.packed.is_none()
    }

    pub(super) fn read(repo: &Repository) -> io::Result<Self> {
        let mut common = repo.root.join(".git");
        let direct =
            common.symlink_metadata()?.is_dir() && !common.join("commondir").try_exists()?;
        if !direct {
            common = repo.common_directory()?;
        }
        let stamp = |name: &str| match fs::symlink_metadata(common.join(name)) {
            Ok(meta) if meta.is_file() => Ok(Some((meta.len(), meta.modified()?))),
            Ok(_) => Err(io::Error::other("Unexpected Git metadata file type.")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        };
        // The loose object ID catches a replacement even if size and mtime
        // match. Never open a special file or read more than a SHA-256 + CRLF.
        let tip = match stamp("refs/stash")? {
            None => None,
            Some((len @ (40..=42 | 64..=66), _)) => {
                let mut id = [0; 66];
                fs::File::open(common.join("refs/stash"))?.read_exact(&mut id[..len as usize])?;
                Some(id)
            }
            Some(_) => return Err(io::Error::other("Unexpected loose stash reference.")),
        };
        let reftable = common.join("reftable").try_exists()?;
        Ok(Self {
            ordinary: direct && !reftable,
            // Dropping an older stash changes the reflog but leaves the tip alone.
            log: stamp("logs/refs/stash")?,
            tip,
            packed: stamp("packed-refs")?,
            tables: if reftable {
                stamp("reftable/tables.list")?
            } else {
                None
            },
        })
    }
}

struct Update {
    session: Option<Session>,
    routes: Option<io::Result<Routes>>,
    status: Snapshot,
}

impl Update {
    fn read(
        previous: Arc<Repository>,
        stash_version: Option<StashVersion>,
        review: Option<&WorkingChanges>,
        change: Change,
    ) -> io::Result<Self> {
        let mut session = None;
        if change >= Change::CheckRefs {
            let next = Repository::open(&previous.root)?;
            if next.root != previous.root {
                return Err(io::Error::other("The worktree moved."));
            }
            if change == Change::Reload
                || next.branch != previous.branch
                || next.head != previous.head
                || next.refs != previous.refs
                || stash_version.is_none()
                || StashVersion::read(&next).ok() != stash_version
            {
                session = Some(Session::from_repo(next)?);
            }
        }
        let repo = session.as_ref().map_or(&previous, |tab| &tab.repo);
        Ok(Self {
            status: Changes::read(repo, review)?,
            // A config include or global override may live outside every watched root.
            // New sessions already read effective routes in their own background job.
            routes: (change == Change::CatchUp && session.is_none()).then(|| Routes::read(repo)),
            session,
        })
    }

    fn install(self, ctx: &Context, tab: &mut Session) {
        if let Some(mut fresh) = self.session {
            fresh.restore(ctx, tab);
            let old = std::mem::replace(tab, fresh);
            // Releasing an old Git history reader can block on its child.
            std::thread::spawn(move || drop(old));
        } else if let Some(routes) = self.routes {
            tab.sync.catch_up(routes);
        }
        if !tab.changes.current(&self.status) {
            let had_changes = tab.has_changes_row();
            if let Some(viewer) = &mut tab.viewer {
                viewer.check_staged(ctx, &self.status.0);
            }
            if tab.changes.update(ctx, &tab.repo, self.status) {
                tab.warning = Some("The index or working files changed. Select the files again before staging or unstaging.".into());
            }
            if !had_changes && tab.has_changes_row() && tab.top >= 1. {
                tab.top += 1.;
            }
        }
    }
}

pub(super) struct Watch {
    repo: Arc<Repository>,
    pub(super) error: Option<String>,
    pending: Pending,
    installing: Option<Job<RecommendedWatcher>>,
    watcher: Option<RecommendedWatcher>,
    retry: Option<Instant>,
    read: Option<(Change, Job<Update>)>,
}

impl Watch {
    #[cfg(test)]
    pub(super) fn caught_up(&self) -> bool {
        self.watcher.is_some() && self.read.is_none() && self.pending.0.lock().unwrap().is_none()
    }

    fn new(ctx: &Context, repo: &Arc<Repository>) -> Self {
        let pending = Pending::default();
        let signal = pending.clone();
        let root = repo.clone();
        let wake = ctx.clone();
        Self {
            repo: repo.clone(),
            error: None,
            pending,
            installing: Some(Job::spawn(ctx, move || listen(&root, wake, signal))),
            watcher: None,
            retry: None,
            read: None,
        }
    }

    fn restart(&mut self, ctx: &Context, tab: &Session) {
        let error = self.error.take();
        *self = Self::new(ctx, &tab.repo);
        self.error = error;
    }

    fn poll(&mut self, ctx: &Context, tab: &mut Session) {
        if let Some(result) = self.installing.as_ref().and_then(Job::poll) {
            self.installing = None;
            self.watcher = result.ok();
            self.pending.signal(ctx, Change::CatchUp);
            if self.watcher.is_none() {
                self.retry = Some(Instant::now());
            }
        }
        // Retry transient Git failures and watch registration (e.g. a
        // temporarily unavailable volume). Keep the last good view intact.
        if self.read.is_none()
            && let Some(since) = self.retry
        {
            if let Some(wait) = RETRY.checked_sub(since.elapsed()) {
                ctx.request_repaint_after(wait);
            } else {
                self.restart(ctx, tab);
                return;
            }
        }
        if tab.changes.reading() || tab.viewer.as_ref().is_some_and(|v| v.loading_or_saving()) {
            ctx.request_repaint_after(SETTLE);
            return;
        }

        if let Some((change, job)) = &self.read {
            if *change >= Change::CheckRefs
                && (tab.branches.busy()
                    || tab.branches.review.is_some()
                    || tab.sync.busy()
                    || tab.find.busy()
                    || tab.stash.busy()
                    || tab.seeking()
                    || tab.changes.editor.is_some())
            {
                return;
            }
            let Some(result) = job.poll() else { return };
            let (change, _) = self.read.take().unwrap();
            // An older read must never retarget the current diff while
            // another burst is settling. Include its scope in the next read.
            if self.pending.0.lock().unwrap().is_some() {
                self.pending.signal(ctx, change);
            } else {
                match result {
                    Ok(update) => {
                        update.install(ctx, tab);
                        self.repo = tab.repo.clone();
                        self.error = None;
                        if self.watcher.is_some() {
                            self.retry = None;
                        }
                    }
                    Err(error) => {
                        self.retry = Some(Instant::now());
                        self.error = Some(format!(
                            "Automatic refresh failed. Retrying shortly. {error}"
                        ));
                        ctx.request_repaint_after(RETRY);
                    }
                }
            }
        }
        let Some(change) = self.pending.take(ctx) else {
            return;
        };
        if change == Change::Reinstall {
            self.restart(ctx, tab);
            return;
        }
        if let Some(viewer) = &mut tab.viewer {
            viewer.check_disk(ctx);
        }
        let previous = tab.repo.clone();
        let stash_version = tab.stash_version;
        let review = tab.changes.review();
        self.read = Some((
            change,
            Job::spawn(ctx, move || {
                Update::read(previous, stash_version, review.as_deref(), change)
            }),
        ));
    }
}

impl App {
    pub(super) fn watch_active(&mut self, ctx: &Context) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            self.watch = None;
            return;
        };
        if self
            .watch
            .as_ref()
            .is_none_or(|watch| !Arc::ptr_eq(&watch.repo, &tab.repo))
        {
            self.watch = Some(Watch::new(ctx, &tab.repo));
        }
        // Writer results are tied to the exact Repository Arc they started on.
        if self.operation.is_none() && self.opening.is_none() {
            self.watch.as_mut().unwrap().poll(ctx, tab);
        }
    }
}
