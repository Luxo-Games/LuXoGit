use super::*;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering::SeqCst},
    mpsc,
};

#[test]
fn browse_history_cancels_on_back_done_and_tab_close_and_only_runs_the_latest_reopen() {
    enum Close {
        Back,
        Done,
        Tab,
    }

    for close in [Close::Back, Close::Done, Close::Tab] {
        let mut ui = BranchUi::new();
        let tab = &mut ui.app.tabs[0];
        let (entered, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        let (done, cancelled) = mpsc::channel();
        let count = Arc::new(AtomicUsize::new(0));
        let reads = count.clone();
        let fail_live = matches!(close, Close::Done);
        tab.inspector_reads.history_reader = Some(Arc::new(move |repo, id, path, cancel| {
            if reads.fetch_add(1, SeqCst) == 0 {
                entered.send(()).unwrap();
                let gate = gate.lock().unwrap();
                gate.recv_timeout(Duration::from_secs(15)).unwrap();
                done.send(cancel.load(SeqCst)).unwrap();
                gate.recv_timeout(Duration::from_secs(15)).unwrap();
                if fail_live {
                    return Ok(Default::default());
                }
                return Err(std::io::Error::other("obsolete walk"));
            }
            if fail_live {
                return Err(std::io::Error::other("live walk failed"));
            }
            repo.file_history_cancellable(id, path, cancel)
        }));
        tab.select(&ui.ctx, tab.head_row.unwrap(), true);
        ui.wait("+Print");
        ui.click("Browse");
        let open = |ui: &mut BranchUi| {
            ui.click("File history");
            ui.frame(vec![]);
        };
        open(&mut ui);
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        match close {
            Close::Back => ui.click("‹ Back"),
            Close::Done => ui.click("Done"),
            Close::Tab => ui.app.remove_tab(0),
        }
        // Closing alone must cancel the page, before any replacement is opened.
        release.send(()).unwrap();
        assert!(cancelled.recv_timeout(Duration::from_secs(5)).unwrap());
        if matches!(close, Close::Tab) {
            ui.app.reopen(&ui.ctx, 0);
            ui.wait("+Print");
        }
        if !matches!(close, Close::Back) {
            ui.click("Browse");
        }

        // Even while a cancelled reader is still unwinding, reopening must
        // replace queued work without starting another Git process.
        for _ in 0..4 {
            open(&mut ui);
            ui.click("‹ Back");
        }
        open(&mut ui);
        assert_eq!(count.load(SeqCst), 1);
        release.send(()).unwrap();
        if fail_live {
            ui.wait("live walk failed");
        } else {
            ui.wait("2 changes · following renames");
            ui.click("Open");
            ui.wait("Snapshot");
            ui.click("‹ Back");
            ui.wait("2 changes · following renames");
        }
        assert_eq!(count.load(SeqCst), 2);
        assert!(!ui.labels.iter().any(|(text, _)| text == "obsolete walk"));
    }
}

#[test]
#[ignore = "generates 12,000 revisions and measures in-flight cancellation"]
fn browse_history_stops_four_real_walks_and_finishes_the_live_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(
        git(root)
            .args(["init", "-q", "-b", "main"])
            .status()
            .unwrap()
            .success()
    );
    let mut import = git(root)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = std::io::BufWriter::new(import.stdin.take().unwrap());
    for i in 1..=12_000 {
        let subject = format!("Revision {i}");
        writeln!(
            input,
            "commit refs/heads/main\n\
             committer Test <test@example.org> {} +0000\n\
             data {n}\n{subject}\n\
             M 100644 inline file.txt\ndata {n}\n{subject}\n",
            1_700_000_000 + i,
            n = subject.len()
        )
        .unwrap();
    }
    input.flush().unwrap();
    drop(input);
    assert!(import.wait().unwrap().success());

    let mut ui = BranchUi::new();
    let mut tab = Session::open(root.into()).unwrap();
    let (begin, started) = mpsc::channel();
    let (finish, results) = mpsc::channel();
    tab.inspector_reads.history_reader = Some(Arc::new(move |repo, id, path, cancel| {
        begin.send(()).unwrap();
        let result = repo.file_history_cancellable(id, path, cancel);
        finish
            .send(
                result
                    .as_ref()
                    .map(|h| h.revisions.len())
                    .map_err(|e| e.kind()),
            )
            .unwrap();
        result
    }));
    tab.select(&ui.ctx, 0, true);
    ui.app.tabs[0] = tab;
    ui.wait("file.txt");
    let timeout = Duration::from_secs(30);
    for attempt in 1..=5 {
        ui.click("Browse");
        ui.click("File history");
        ui.frame(vec![]);
        started.recv_timeout(timeout).unwrap();
        if attempt <= 4 {
            // Let the reader enter Git, then drop the dialog before a result.
            std::thread::sleep(Duration::from_millis(20));
            assert!(matches!(results.try_recv(), Err(mpsc::TryRecvError::Empty)));
            let closed = Instant::now();
            ui.app.tabs[0].find.close();
            let result = results.recv_timeout(timeout).unwrap();
            eprintln!("walk {attempt}: {result:?} after {:?}", closed.elapsed());
            assert_eq!(result, Err(std::io::ErrorKind::Interrupted));
            ui.frame(vec![]);
        } else {
            assert_eq!(results.recv_timeout(timeout).unwrap(), Ok(12_000));
            ui.wait("12000 changes · following renames");
        }
    }
}
