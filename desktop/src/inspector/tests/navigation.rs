use super::*;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering::SeqCst},
    mpsc,
};

const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Counts {
    started: AtomicUsize,
    active: AtomicUsize,
    peak: AtomicUsize,
}

struct Gate {
    release: mpsc::Sender<()>,
    cancelled: mpsc::Receiver<bool>,
    counts: Arc<Counts>,
    worker: Latest,
}

impl Gate {
    // Hold the first real selection even after cancellation. A reader that
    // returns a late error must not affect the current inspector.
    fn start(ctx: &Context, tab: &mut Session) -> Self {
        let (entered, started) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        let (done, cancelled) = mpsc::channel();
        let counts = Arc::new(Counts::default());
        let log = counts.clone();
        tab.inspector_reads.reader = Some(Arc::new(move |range, repo, cancel| {
            let active = log.active.fetch_add(1, SeqCst) + 1;
            log.peak.fetch_max(active, SeqCst);
            let result = if log.started.fetch_add(1, SeqCst) == 0 {
                entered.send(()).unwrap();
                wait.lock().unwrap().recv_timeout(TIMEOUT).unwrap();
                done.send(cancel.load(SeqCst)).unwrap();
                Err(io::Error::other("obsolete selection"))
            } else {
                range.changes_cancellable(repo, cancel)
            };
            log.active.fetch_sub(1, SeqCst);
            result
        }));
        tab.select(ctx, 0, true);
        started.recv_timeout(TIMEOUT).unwrap();
        Self {
            release,
            cancelled,
            counts,
            worker: tab.inspector_reads.files.clone(),
        }
    }

    fn finish(self, expected_starts: usize) {
        assert_eq!(self.counts.started.load(SeqCst), 1);
        self.release.send(()).unwrap();
        assert!(self.cancelled.recv_timeout(TIMEOUT).unwrap());
        wait_idle(&self.worker);
        assert_eq!(self.counts.started.load(SeqCst), expected_starts);
        assert_eq!(self.counts.peak.load(SeqCst), 1);
        assert_eq!(self.counts.active.load(SeqCst), 0);
    }
}

fn wait_idle(worker: &Latest) {
    let start = Instant::now();
    while !worker.idle() {
        assert!(start.elapsed() < TIMEOUT);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn burst(ctx: &Context, tab: &mut Session) {
    for row in (1..16).chain([255]) {
        tab.select(ctx, row, true);
    }
}

fn check_merge(tab: &mut Session) {
    wait_idle(&tab.inspector_reads.files);
    let inspector = tab.inspector.as_mut().unwrap();
    assert_eq!(inspector.commit.id, tab.entries[255].commit.id);
    inspector.view.files.poll();
    let Read::Ready(result) = &inspector.view.files else {
        panic!("no file list")
    };
    let paths: Vec<_> = result
        .as_ref()
        .unwrap()
        .iter()
        .map(|f| f.path.to_str().unwrap())
        .collect();
    assert_eq!(paths, ["config/other.toml", "config/toolbar.toml"]);
    assert!(tab.warning.is_none());
}

#[test]
fn navigation_runs_only_the_latest_queued_selection_and_does_not_block_another_tab() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    let mut tab = Session::open(dir.path().into()).unwrap();
    let mut other = Session::open(dir.path().into()).unwrap();
    let gate = Gate::start(&ctx, &mut tab);
    burst(&ctx, &mut tab);
    other.select(&ctx, 255, true);
    check_merge(&mut other);
    gate.finish(2);
    check_merge(&mut tab);
}

#[test]
fn hiding_during_a_burst_discards_pending_work_and_reopens_without_a_stale_error() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    let mut tab = Session::open(dir.path().into()).unwrap();
    let gate = Gate::start(&ctx, &mut tab);
    burst(&ctx, &mut tab);
    tab.hide_details();
    gate.finish(1);
    assert!(!tab.showing_details());
    let files = &mut tab.inspector.as_mut().unwrap().view.files;
    files.poll();
    assert!(matches!(files, Read::Loading(job) if job.cancelled()));
    tab.select(&ctx, 255, true);
    check_merge(&mut tab);
}

#[test]
fn closing_a_tab_cancels_the_active_read_even_when_the_session_is_retained() {
    let dir = tempfile::tempdir().unwrap();
    crate::tests::fixture(dir.path());
    let ctx = Context::default();
    let mut tab = Session::open(dir.path().into()).unwrap();
    let gate = Gate::start(&ctx, &mut tab);
    tab.suspend();
    gate.finish(1);
    let mut fresh = Session::open(dir.path().into()).unwrap();
    fresh.restore(&ctx, &mut tab);
    wait_idle(&fresh.inspector_reads.files);
    let files = &mut fresh.inspector.as_mut().unwrap().view.files;
    files.poll();
    assert!(matches!(files, Read::Ready(Ok(changes)) if changes.is_empty()));
    assert!(fresh.warning.is_none());
}
