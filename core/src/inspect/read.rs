//! Interruptible inspector and history reads. Worker threads own process
//! termination and reaping so the UI never waits on Git.
use crate::git::diagnostic;
use std::{
    io::{BufRead, BufReader, Error, ErrorKind, PipeWriter, Read, Result, pipe},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    sync::mpsc,
    thread,
    time::Duration,
};

const PREVIEW_LIMIT: u64 = 512 * 1024;

#[cfg(windows)]
mod win;
#[cfg(windows)]
use win::{Running, spawn};

#[cfg(not(windows))]
struct Running {
    child: std::process::Child,
}

#[cfg(not(windows))]
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(not(windows))]
fn spawn(cmd: &mut Command, input: Option<std::io::PipeReader>, errors: bool) -> Result<Running> {
    use std::process::Stdio;
    Ok(Running {
        child: cmd
            .stdin(input.map_or_else(Stdio::null, Stdio::from))
            .stdout(Stdio::piped())
            .stderr(if errors {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .spawn()?,
    })
}

pub(crate) fn active(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}

pub(crate) fn run(cmd: &mut Command, cancel: &AtomicBool) -> Result<Vec<u8>> {
    output(cmd, None, cancel)
}

/// Stream an immutable Git command. Some means EOF, so wait for Git's
/// result before publishing the last page. None stops the walk early.
pub(crate) fn stream<T>(
    mut cmd: Command,
    cancel: &AtomicBool,
    read: impl FnOnce(PipeWriter, &mut dyn BufRead) -> Result<Option<T>>,
) -> Result<Option<T>> {
    active(cancel)?;
    let (input, writer) = pipe()?;
    let mut running =
        spawn(&mut cmd, Some(input), true).map_err(crate::dependency::launch_error)?;
    drop(cmd); // Command can retain a copy of the input pipe.
    let stdout = running.child.stdout.take().unwrap();
    let mut stderr = running.child.stderr.take().unwrap();
    thread::scope(|scope| {
        let errors = scope.spawn(move || {
            let mut data = Vec::new();
            stderr.read_to_end(&mut data).map(|_| data)
        });
        // Either writing the tips or reading the first record can block.
        // Dropping Running terminates Git and releases both pipes, including
        // the launcher and its child on Windows.
        let (keep_alive, stop) = mpsc::channel::<()>();
        let waiter = scope.spawn(move || -> Result<_> {
            loop {
                active(cancel)?;
                if let Some(status) = running.child.try_wait()? {
                    return Ok(Some(status));
                }
                if !matches!(
                    stop.recv_timeout(Duration::from_millis(5)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    return Ok(None);
                }
            }
        });
        let result = read(writer, &mut BufReader::new(stdout));
        if !matches!(result, Ok(Some(_))) {
            drop(keep_alive);
        }
        let status = waiter.join().unwrap()?;
        active(cancel)?;
        if status.is_some_and(|s| !s.success()) {
            return Err(diagnostic(&errors.join().unwrap()?));
        }
        result
    })
}

pub(super) fn preview(cmd: &mut Command, kind: &str, cancel: &AtomicBool) -> Result<String> {
    output(cmd, Some(kind), cancel).map(|data| String::from_utf8_lossy(&data).into_owned())
}

fn output(cmd: &mut Command, kind: Option<&str>, cancel: &AtomicBool) -> Result<Vec<u8>> {
    active(cancel)?;
    let child = spawn(cmd, None, kind.is_none()).map_err(crate::dependency::launch_error)?;
    collect(child, kind, cancel)
}

fn collect(mut running: Running, kind: Option<&str>, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let stdout = running.child.stdout.take().unwrap();
    let limit = if kind.is_some() {
        PREVIEW_LIMIT + 1
    } else {
        u64::MAX
    };
    let stop = AtomicBool::new(false);
    let waiter = thread::current();
    thread::scope(|scope| {
        // Drain both pipes concurrently. A hung Git may produce no bytes
        // at all, so cancellation must not depend on a successful read.
        let errors = running.child.stderr.take().map(|mut stderr| {
            scope.spawn(move || {
                let mut data = Vec::new();
                stderr.read_to_end(&mut data).map(|_| data)
            })
        });
        let reader = scope.spawn(|| {
            let mut data = Vec::new();
            let result = stdout.take(limit).read_to_end(&mut data);
            if result.is_err() || data.len() as u64 == limit {
                stop.store(true, Ordering::Relaxed);
            }
            waiter.unpark();
            result.map(|_| data)
        });
        let status = loop {
            active(cancel)?;
            if stop.load(Ordering::Relaxed) {
                break None;
            }
            if let Some(status) = running.child.try_wait()? {
                break Some(status);
            }
            thread::park_timeout(Duration::from_millis(5));
        };
        drop(running);
        active(cancel)?;
        let data = reader.join().unwrap()?;
        if let Some(kind) = kind {
            if data.len() as u64 > PREVIEW_LIMIT {
                return Err(Error::other(format!(
                    "This {kind} exceeds the 512 KiB preview limit."
                )));
            }
            if !status.is_some_and(|s| s.success()) {
                return Err(Error::other(format!(
                    "Git could not read this {kind}. Try refreshing the repository."
                )));
            }
        } else if !status.is_some_and(|s| s.success()) {
            return Err(diagnostic(&errors.unwrap().join().unwrap()?));
        }
        Ok(data)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::git;
    use std::{
        io::Write,
        sync::{Arc, mpsc},
    };

    #[test]
    fn cancelled_before_start_never_launches_the_command() {
        let err = run(
            &mut Command::new("not-a-git-command"),
            &AtomicBool::new(true),
        )
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Interrupted);
    }

    #[test]
    fn cancelling_a_blocked_git_reaps_the_launcher_and_closes_inherited_pipes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(git(root).args(["init", "-q"]).status().unwrap().success());
        let (reader, mut input) = std::io::pipe().unwrap();
        let mut running = spawn(
            git(root).args(["cat-file", "--batch-check"]),
            Some(reader),
            true,
        )
        .unwrap();
        // Wait for a response from Git itself, not just its launcher. Keep
        // stdin open so no normal exit can unblock the collection below.
        input.write_all(b"absent\n").unwrap();
        let mut response = [0; b"absent missing\n".len()];
        running
            .child
            .stdout
            .as_mut()
            .unwrap()
            .read_exact(&mut response)
            .unwrap();
        assert_eq!(&response, b"absent missing\n");
        assert!(running.child.try_wait().unwrap().is_none());
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (send, done) = mpsc::channel();
        let worker = thread::spawn(move || {
            send.send(collect(running, None, &flag)).unwrap();
        });
        cancel.store(true, Ordering::Relaxed);
        let result = done.recv_timeout(Duration::from_secs(8));
        let stopped = input.write_all(b"absent\n").is_err();
        drop(input);
        worker.join().unwrap();
        assert_eq!(result.unwrap().unwrap_err().kind(), ErrorKind::Interrupted);
        assert!(stopped, "a Git process still owns the input pipe");
    }

    #[test]
    fn preview_limit_and_git_diagnostics_survive_concurrent_pipe_reads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let cancel = AtomicBool::new(false);
        assert!(git(root).args(["init", "-q"]).status().unwrap().success());
        std::fs::write(root.join("large"), vec![b'x'; PREVIEW_LIMIT as usize * 2]).unwrap();
        let id = run(git(root).args(["hash-object", "-w", "large"]), &cancel).unwrap();
        let id = std::str::from_utf8(&id).unwrap().trim();
        let err = preview(git(root).args(["cat-file", "blob", id]), "patch", &cancel).unwrap_err();
        assert!(err.to_string().contains("512 KiB"));
        let err = run(git(root).args(["cat-file", "blob", "absent"]), &cancel).unwrap_err();
        assert!(err.to_string().contains("absent"));
    }
}
