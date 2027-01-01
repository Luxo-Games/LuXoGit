//! Only the foreground worktree needs a recursive OS watch. Install it off
//! the UI thread, catching up when registration missed part of the snapshot.
use crate::{
    App, Job, Session,
    changes::{Changes, Snapshot},
};
use eframe::egui::Context;
use luxogit_core::{ChangeSide, Repository, WorkingChanges, sync::Routes};
use notify::{Config, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime},
};

const SETTLE: Duration = Duration::from_millis(350);
const MAX_WAIT: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Change {
    Status,
    CheckRefs,
    CatchUp,
    Reload,
    Reinstall,
}

fn classify(path: &Path, git: &Path, common: &Path, kind: EventKind) -> Option<Change> {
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
        // Windows may report a directory metadata change on the first Git
        // status. Keep events for the files inside info and for directory moves.
        "info"
            if relative == Path::new("info")
                && matches!(kind, EventKind::Modify(notify::event::ModifyKind::Any)) =>
        {
            None
        }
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
struct Pending {
    events: Arc<Mutex<Option<Burst>>>,
    context: Arc<OnceLock<Context>>,
}

struct Burst {
    deadline: Instant,
    ready: Instant,
    change: Change,
}

impl Pending {
    fn signal(&self, change: Change) {
        self.signal_at(change, Instant::now());
    }

    fn signal_at(&self, change: Change, now: Instant) {
        let first = {
            let mut slot = self.events.lock().unwrap();
            let first = slot.is_none();
            let burst = slot.get_or_insert(Burst {
                deadline: now + MAX_WAIT,
                ready: now + SETTLE,
                change,
            });
            // Debounce ordinary bursts, but don't wait for continuous writes
            // (including ignored files) to stop before refreshing the graph.
            burst.ready = (now + SETTLE).min(burst.deadline);
            burst.change = burst.change.max(change);
            first
        };
        // Startup can register before the renderer has a Context. The first
        // poll always drains events buffered before it attaches.
        if first && let Some(ctx) = self.context.get() {
            ctx.request_repaint_after(SETTLE);
        }
    }

    fn take(&self, ctx: &Context, now: Instant) -> Option<Change> {
        let mut slot = self.events.lock().unwrap();
        let burst = slot.as_ref()?;
        if burst.ready > now {
            let wait = burst.ready - now;
            drop(slot);
            ctx.request_repaint_after(wait);
            return None;
        }
        slot.take().map(|burst| burst.change)
    }
}

fn listen(
    checkout: PathBuf,
    git: PathBuf,
    common: PathBuf,
    pending: Pending,
) -> io::Result<RecommendedWatcher> {
    let mut roots = vec![checkout.clone()];
    let parent = checkout.parent().map(Path::to_owned);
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
                            classify(p, &git, &common, e.kind)
                        } else {
                            None
                        }
                    })
                    .max(),
            };
            if let Some(change) = change {
                pending.signal(change);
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
    if let Some(parent) = parent {
        let _ = watcher.watch(&parent, RecursiveMode::NonRecursive);
    }
    Ok(watcher)
}

/// Graph inputs that can change without moving HEAD or a branch or tag.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct GraphVersion {
    shallow: Option<[u8; 32]>,
    ordinary: bool,
    log: Option<(u64, SystemTime)>,
    tip: Option<[u8; 66]>,
    packed: Option<(u64, SystemTime)>,
    tables: Option<(u64, SystemTime)>,
}

impl GraphVersion {
    /// Only skip Git's stash listing when a files checkout has no possible stash storage.
    pub(super) fn no_stashes(self) -> bool {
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
        // A fetch can deepen history without changing the boundary file's
        // length or mtime. All linked worktrees share these object IDs.
        let shallow = if stamp("shallow")?.is_some() {
            let mut hash = Sha256::new();
            io::copy(&mut fs::File::open(common.join("shallow"))?, &mut hash)?;
            Some(hash.finalize().into())
        } else {
            None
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
            shallow,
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
    review: Option<Arc<WorkingChanges>>,
    file: Option<(PathBuf, ChangeSide)>,
    session: Option<Session>,
    routes: Option<io::Result<Routes>>,
    status: Snapshot,
}

impl Update {
    fn read(
        previous: Arc<Repository>,
        graph_version: Option<GraphVersion>,
        review: Option<Arc<WorkingChanges>>,
        file: Option<(PathBuf, ChangeSide)>,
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
                || graph_version.is_none()
                || GraphVersion::read(&next).ok() != graph_version
            {
                session = Some(Session::from_repo(next)?);
            }
        }
        let repo = session.as_ref().map_or(&previous, |tab| &tab.repo);
        Ok(Self {
            status: Changes::read(repo, review.as_deref())?,
            review,
            file,
            // A config include or global override may live outside every watched root.
            // New sessions already read effective routes in their own background job.
            routes: (change == Change::CatchUp && session.is_none()).then(|| Routes::read(repo)),
            session,
        })
    }

    fn still_current(&self, changes: &Changes) -> bool {
        self.file.as_ref() == changes.watched_file()
            && match (&self.review, changes.review()) {
                (Some(before), Some(now)) => Arc::ptr_eq(before, &now),
                (None, None) => true,
                _ => false,
            }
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

/// Start only for a foreground open. The Opening owns the receiver so cancelling
/// it releases even a completed watch without waiting for Git to finish.
pub(super) struct Initial {
    installing: Job<RecommendedWatcher>,
    pending: Pending,
    root: PathBuf,
    ready: Arc<OnceLock<()>>,
    covered: Arc<OnceLock<bool>>,
}

impl Initial {
    pub(super) fn start(path: &Path) -> Self {
        Self::register(path, || Ok(()))
    }

    fn register(path: &Path, begin: impl FnOnce() -> io::Result<()> + Send + 'static) -> Self {
        let root = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let checkout = root.clone();
        let ready = Arc::new(OnceLock::new());
        let installed = ready.clone();
        let pending = Pending::default();
        let events = pending.clone();
        let installing = Job::start(None, move || {
            begin()?;
            // Linked and redirected checkouts also need the common Git
            // directory. Let the usual registration resolve those via Git.
            let git = checkout.join(".git");
            if !git.symlink_metadata()?.is_dir() || git.join("commondir").try_exists()? {
                return Err(io::Error::other("Git directory discovery required."));
            }
            let watcher = listen(checkout, git.clone(), git, events)?;
            let _ = installed.set(());
            Ok(watcher)
        });
        Self {
            installing,
            pending,
            root,
            ready,
            covered: Default::default(),
        }
    }

    pub(super) fn before_refs(&self) -> impl FnOnce(&Path) + Send + 'static {
        let ready = self.ready.clone();
        let covered = self.covered.clone();
        let expected = self.root.clone();
        move |root| {
            let _ = covered.set(root == expected && ready.get().is_some());
        }
    }

    pub(super) fn attach(self, ctx: &Context, repo: &Arc<Repository>) -> Option<Watch> {
        if self.root != repo.root {
            return None;
        }
        let Some(result) = self.installing.poll() else {
            // Recursive registration can outlast the first page. Keep the
            // original job and buffer instead of starting another tree walk.
            self.pending.signal(Change::CatchUp);
            let mut watch = Watch::start(ctx, repo, self.pending, None, Some(self.installing));
            watch.provisional = true;
            watch.retry = Some(Instant::now());
            return Some(watch);
        };
        let watcher = result.ok()?;
        if self.covered.get() != Some(&true) {
            self.pending.signal(Change::CatchUp);
        }
        Some(Watch::start(ctx, repo, self.pending, Some(watcher), None))
    }

    #[cfg(test)]
    pub(super) fn paused(path: &Path) -> (Self, std::sync::mpsc::Sender<()>) {
        let (send, receive) = std::sync::mpsc::channel();
        let initial = Self::register(path, move || {
            receive.recv_timeout(RETRY).map_err(io::Error::other)
        });
        (initial, send)
    }

    #[cfg(test)]
    pub(super) fn finish(&mut self, fail: bool) -> std::sync::Weak<OnceLock<Context>> {
        let (watcher, send) = self.installing.hold_result();
        let result = if fail {
            Err(io::Error::other("Simulated watcher failure"))
        } else {
            Ok(watcher)
        };
        assert!(send.send(result).is_ok());
        Arc::downgrade(&self.pending.context)
    }
}

pub(super) struct Watch {
    repo: Arc<Repository>,
    pub(super) error: Option<String>,
    pending: Pending,
    installing: Option<Job<RecommendedWatcher>>,
    provisional: bool,
    watcher: Option<RecommendedWatcher>,
    retry: Option<Instant>,
    read: Option<(Change, Job<Update>)>,
    #[cfg(test)]
    pub(super) scans: usize,
}

impl Watch {
    #[cfg(test)]
    pub(super) fn caught_up(&self) -> bool {
        self.watcher.is_some()
            && self.read.is_none()
            && self.pending.events.lock().unwrap().is_none()
    }

    fn new(ctx: &Context, repo: &Arc<Repository>) -> Self {
        let pending = Pending::default();
        let signal = pending.clone();
        let snapshot = repo.clone();
        let installing = Job::spawn(ctx, move || {
            listen(
                snapshot.root.clone(),
                snapshot.git_directory()?,
                snapshot.common_directory()?,
                signal,
            )
        });
        Self::start(ctx, repo, pending, None, Some(installing))
    }

    fn start(
        ctx: &Context,
        repo: &Arc<Repository>,
        pending: Pending,
        watcher: Option<RecommendedWatcher>,
        installing: Option<Job<RecommendedWatcher>>,
    ) -> Self {
        let _ = pending.context.set(ctx.clone());
        Self {
            repo: repo.clone(),
            error: None,
            pending,
            installing,
            provisional: false,
            watcher,
            retry: None,
            read: None,
            #[cfg(test)]
            scans: 0,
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
            if std::mem::take(&mut self.provisional) {
                self.retry = None;
                if result.is_err() {
                    // Redirected and linked worktrees require Git discovery.
                    self.restart(ctx, tab);
                    return;
                }
            }
            self.watcher = match result {
                Ok(watcher) => Some(watcher),
                Err(error) => {
                    self.error = Some(format!(
                        "Could not watch this worktree. Retrying shortly. {error}"
                    ));
                    self.retry = Some(Instant::now());
                    None
                }
            };
            self.pending.signal(Change::CatchUp);
        } else if self.provisional {
            // The foreground job started before a repaint context was available.
            ctx.request_repaint_after(SETTLE);
        }
        // Retry transient Git failures and watch registration (e.g. a
        // temporarily unavailable volume). Keep the last good view intact.
        if self.read.is_none()
            && let Some(since) = self.retry
        {
            if let Some(wait) = RETRY.checked_sub(since.elapsed()) {
                ctx.request_repaint_after(wait);
            } else if self.provisional {
                // Keep checking Git during a slow install without replacing it.
                self.retry = Some(Instant::now());
                self.pending.signal(Change::CatchUp);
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
            // A second burst gets its own read. It must not starve the
            // completed one, or let it retarget a newer review/selection.
            let retry = match &result {
                Ok(update) => !update.still_current(&tab.changes),
                Err(_) => self.pending.events.lock().unwrap().is_some(),
            };
            if retry {
                self.pending.signal(change);
            } else {
                match result {
                    Ok(update) => {
                        update.install(ctx, tab);
                        self.repo = tab.repo.clone();
                        if self.watcher.is_some() {
                            self.error = None;
                            self.retry = None;
                        } else if let Some(since) = self.retry {
                            // A Git read can succeed without a listener and may
                            // have outlasted the repaint scheduled at failure.
                            ctx.request_repaint_after(RETRY.saturating_sub(since.elapsed()));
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
        let Some(change) = self.pending.take(ctx, Instant::now()) else {
            return;
        };
        if change == Change::Reinstall {
            if self.provisional {
                self.pending.signal(change);
            } else {
                self.restart(ctx, tab);
            }
            return;
        }
        if let Some(viewer) = &mut tab.viewer {
            viewer.check_disk(ctx);
        }
        let previous = tab.repo.clone();
        let graph_version = tab.graph_version;
        let review = tab.changes.review();
        let file = tab.changes.watched_file().cloned();
        #[cfg(test)]
        {
            self.scans += 1;
        }
        self.read = Some((
            change,
            Job::spawn(ctx, move || {
                Update::read(previous, graph_version, review, file, change)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn checkout() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            crate::tests::git(dir.path())
                .args(["init", "-q", "-b", "main"])
                .status()
                .unwrap()
                .success()
        );
        dir
    }

    fn finish_registration(watch: &mut Watch, fail: bool) {
        let (listener, send) = watch.installing.as_mut().unwrap().hold_result();
        let result = if fail {
            Err(io::Error::other("OS watch limit reached"))
        } else {
            Ok(listener)
        };
        assert!(send.send(result).is_ok());
    }

    fn finish_catch_up(watch: &mut Watch, ctx: &Context, tab: &mut Session) {
        // Advance the debounce and deliver the real Git result deterministically.
        watch.pending.events.lock().unwrap().as_mut().unwrap().ready -= SETTLE;
        watch.poll(ctx, tab);
        let (change, job) = watch.read.as_mut().unwrap();
        assert!(*change == Change::CatchUp);
        let (update, send) = job.hold_result();
        assert!(send.send(Ok(update)).is_ok());
        watch.poll(ctx, tab);
    }

    #[test]
    fn config_only_catch_up_refreshes_routes_without_rebuilding_history() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let ctx = Context::default();
        let mut tab = Session::open(dir.path().to_owned()).unwrap();
        let original = tab.repo.clone();
        // Exercise registration's catch-up independently of live config events
        // (Reload) and of any packed-refs writes by git remote remove.
        let mut watch = Watch::start(&ctx, &original, Pending::default(), None, None);
        let a = "https://example.invalid/a.git";
        let b = "https://example.invalid/b.git";
        for (command, expected) in [
            (vec!["remote", "add", "origin", a], Some(a)),
            (vec!["remote", "set-url", "origin", b], Some(b)),
            (vec!["config", "remote.origin.pushurl", a], None),
            (vec!["config", "--unset", "remote.origin.pushurl"], Some(b)),
            (vec!["config", "--remove-section", "remote.origin"], None),
        ] {
            assert!(
                crate::tests::git(dir.path())
                    .args(&command)
                    .status()
                    .unwrap()
                    .success(),
                "{command:?}"
            );
            watch.pending.signal(Change::CatchUp);
            finish_catch_up(&mut watch, &ctx, &mut tab);
            assert!(Arc::ptr_eq(&original, &tab.repo), "{command:?}");
            let start = Instant::now();
            while tab.sync.loading_routes() {
                assert!(start.elapsed() < RETRY, "{command:?}");
                tab.sync.poll(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(tab.sync.remote_endpoint("origin"), expected, "{command:?}");
        }
    }

    #[test]
    fn ordinary_bursts_wait_until_quiet_and_keep_the_strongest_event() {
        let pending = Pending::default();
        let ctx = Context::default();
        let start = Instant::now();
        pending.signal_at(Change::Status, start);
        pending.signal_at(Change::CheckRefs, start + Duration::from_millis(100));
        let last = start + Duration::from_millis(200);
        pending.signal_at(Change::Status, last);
        assert!(pending.take(&ctx, start + SETTLE).is_none());
        assert!(pending.take(&ctx, last + SETTLE) == Some(Change::CheckRefs));
        assert!(pending.take(&ctx, start + MAX_WAIT).is_none());
    }

    #[test]
    fn worktree_noise_during_git_reads_does_not_hide_external_commits() {
        let dir = checkout();
        let root = dir.path();
        let ctx = Context::default();
        let mut tab = Session::open(root.to_owned()).unwrap();
        // Control events independently of platform watcher timing.
        let mut watch = Watch::start(&ctx, &tab.repo, Pending::default(), None, None);
        assert!(
            crate::tests::git(root)
                .args(["commit", "-q", "--allow-empty", "-m", "External commit"])
                .status()
                .unwrap()
                .success()
        );
        let start = Instant::now() - MAX_WAIT;
        watch.pending.signal_at(Change::CheckRefs, start);
        for i in 1..=10 {
            watch
                .pending
                .signal_at(Change::Status, start + Duration::from_millis(i * 100));
        }
        watch.poll(&ctx, &mut tab);
        let (update, send) = watch.read.as_mut().unwrap().1.hold_result();
        // More than a full deadline passes with this Git result held back.
        // Keep only one follow-up, including the later, stronger reload.
        let traffic = Instant::now() - 2 * MAX_WAIT;
        for i in 0..=20 {
            let change = if i == 5 {
                Change::Reload
            } else {
                Change::Status
            };
            watch
                .pending
                .signal_at(change, traffic + Duration::from_millis(i * 100));
            watch.poll(&ctx, &mut tab);
        }
        assert_eq!(watch.scans, 1);
        assert!(send.send(Ok(update)).is_ok());
        watch.pending.signal(Change::Status);
        watch.poll(&ctx, &mut tab);
        assert_eq!(tab.entries.len(), 1);
        assert_eq!(tab.entries[0].commit.subject, "External commit");
        assert_eq!(watch.scans, 2);
        let (change, job) = watch.read.as_mut().unwrap();
        assert!(*change == Change::Reload);
        let (update, send) = job.hold_result();
        assert!(send.send(Ok(update)).is_ok());
        watch.poll(&ctx, &mut tab);
        assert!(watch.read.is_none() && watch.pending.events.lock().unwrap().is_none());
    }

    #[test]
    fn held_index_result_cannot_switch_a_newer_unstaged_diff_to_staged() {
        for select_later in [true, false] {
            let dir = checkout();
            let root = dir.path();
            let ctx = Context::default();
            let mut tab = Session::open(root.to_owned()).unwrap();
            fs::write(root.join("one"), "first").unwrap();
            let refresh = |tab: &mut Session| {
                let status = Changes::read(&tab.repo, None).unwrap();
                tab.changes.update(&ctx, &tab.repo, status);
            };
            let key = (PathBuf::from("one"), ChangeSide::Unstaged);
            let open = |tab: &mut Session| {
                tab.changes.open = true;
                tab.changes
                    .open_file(&ctx, &tab.repo, key.clone(), crate::viewer::Mode::Diff);
            };
            refresh(&mut tab);
            if !select_later {
                open(&mut tab);
            }
            let mut watch = Watch::start(&ctx, &tab.repo, Pending::default(), None, None);
            assert!(
                crate::tests::git(root)
                    .args(["add", "one"])
                    .status()
                    .unwrap()
                    .success()
            );
            watch
                .pending
                .signal_at(Change::Status, Instant::now() - SETTLE);
            watch.poll(&ctx, &mut tab);
            let (update, send) = watch.read.as_mut().unwrap().1.hold_result();
            assert!(
                crate::tests::git(root)
                    .args(["rm", "-q", "--cached", "one"])
                    .status()
                    .unwrap()
                    .success()
            );
            if select_later {
                open(&mut tab); // New selection, same review.
            } else {
                refresh(&mut tab); // Same selection, fresh but byte-identical review.
            }
            watch.pending.signal(Change::CheckRefs);
            assert!(send.send(Ok(update)).is_ok());
            watch.poll(&ctx, &mut tab);
            assert_eq!(tab.changes.counts(), Some((1, 0)));
            assert_eq!(tab.changes.watched_file(), Some(&key));
            assert!(watch.pending.take(&ctx, Instant::now() + MAX_WAIT) == Some(Change::CheckRefs));
        }
    }

    #[test]
    fn successful_git_read_keeps_registration_warning_until_the_watch_recovers() {
        let dir = checkout();
        let root = dir.path();
        let ctx = Context::default();
        let mut tab = Session::open(root.to_owned()).unwrap();
        fs::write(root.join("one"), "first").unwrap();
        let mut watch = Watch::new(&ctx, &tab.repo);
        finish_registration(&mut watch, true);
        watch.poll(&ctx, &mut tab);
        let warning = watch.error.clone().unwrap();
        assert!(warning.contains("OS watch limit reached"));
        let since = watch.retry.unwrap();
        finish_catch_up(&mut watch, &ctx, &mut tab);
        assert_eq!(tab.changes.counts(), Some((1, 0)));
        assert!(watch.watcher.is_none());
        assert_eq!(watch.retry, Some(since));
        assert_eq!(watch.error.as_ref(), Some(&warning));

        fs::write(root.join("two"), "second").unwrap();
        watch.retry = Some(since - RETRY);
        watch.poll(&ctx, &mut tab);
        finish_registration(&mut watch, false);
        watch.poll(&ctx, &mut tab);
        assert!(watch.watcher.is_some());
        assert_eq!(watch.error.as_ref(), Some(&warning));
        finish_catch_up(&mut watch, &ctx, &mut tab);
        assert_eq!(tab.changes.counts(), Some((2, 0)));
        assert!(watch.error.is_none() && watch.retry.is_none());
    }

    #[test]
    fn unfinished_foreground_registration_is_adopted_until_it_succeeds_or_fails() {
        for fail in [false, true] {
            let dir = checkout();
            let root = dir.path();
            assert!(
                crate::tests::git(root)
                    .args(["commit", "-q", "--allow-empty", "-m", "Initial"])
                    .status()
                    .unwrap()
                    .success()
            );
            let ctx = Context::default();
            let (initial, register) = Initial::paused(root);
            let events = initial.pending.events.clone();
            let mut opening = crate::Opening::foreground(None, root.to_owned(), initial);
            // The first page must arrive while listener creation is still paused.
            let (mut tab, _) = opening.job.hold_result();
            assert_eq!(tab.entries.len(), 1);
            let mut watch = opening
                .initial
                .take()
                .unwrap()
                .attach(&ctx, &tab.repo)
                .unwrap();
            assert!(Arc::ptr_eq(&events, &watch.pending.events));
            fs::write(root.join("one"), "first").unwrap();
            finish_catch_up(&mut watch, &ctx, &mut tab);
            assert_eq!(tab.changes.counts(), Some((1, 0)));

            // A slow install uses the retry interval for Git reads, without
            // replacing the original listener.
            watch.retry = Some(Instant::now() - RETRY);
            watch.poll(&ctx, &mut tab);
            assert!(Arc::ptr_eq(&events, &watch.pending.events));
            fs::write(root.join("two"), "second").unwrap();
            finish_catch_up(&mut watch, &ctx, &mut tab);
            assert_eq!(tab.changes.counts(), Some((2, 0)));

            fs::write(root.join("three"), "third").unwrap();
            register.send(()).unwrap();
            finish_registration(&mut watch, fail);
            watch.poll(&ctx, &mut tab);
            assert_eq!(Arc::ptr_eq(&events, &watch.pending.events), !fail);
            if fail {
                // A failed probe must immediately use ordinary Git directory discovery.
                finish_registration(&mut watch, false);
                watch.poll(&ctx, &mut tab);
            }
            assert!(watch.watcher.is_some());
            finish_catch_up(&mut watch, &ctx, &mut tab);
            assert_eq!(tab.changes.counts(), Some((3, 0)));
            assert!(watch.error.is_none() && watch.retry.is_none());
        }
    }
}
