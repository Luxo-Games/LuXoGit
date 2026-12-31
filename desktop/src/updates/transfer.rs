use super::{Channel, Feed, Release, feed, launcher::Staged, package};
use chrono::Utc;
use eframe::egui::Context;
use std::{
    io::{self, Error, Read},
    path::Path,
    process::Child,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

#[derive(Default)]
pub(super) struct Progress {
    pub received: AtomicU64,
    pub cancelled: AtomicBool,
    curl: Mutex<Option<Child>>,
}

impl Progress {
    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
        if let Some(child) = self.curl.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }

    fn check(&self) -> io::Result<()> {
        if self.cancelled.load(Relaxed) {
            return Err(Error::other("Download cancelled."));
        }
        Ok(())
    }

    fn download(&self, url: &str, size: u64) -> io::Result<Vec<u8>> {
        let failed = || Error::other("Download interrupted. Check your connection and retry.");
        let mut child = feed::curl(url, size, 900)?;
        let mut input = child.stdout.take().unwrap();
        *self.curl.lock().unwrap() = Some(child);
        let mut data = Vec::new();
        let mut buf = [0; 65536];
        let result = loop {
            if let Err(e) = self.check() {
                break Err(e);
            }
            match input.read(&mut buf) {
                Ok(0) => break Ok(()),
                Ok(count) if (data.len() + count) as u64 <= size + 3 => {
                    data.extend_from_slice(&buf[..count]);
                    self.received.store((data.len() as u64).min(size), Relaxed);
                }
                _ => break Err(failed()),
            }
        };
        let mut child = self.curl.lock().unwrap().take().unwrap();
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        result?;
        if !status.success() || !data.ends_with(b"200") {
            return Err(failed());
        }
        data.truncate(data.len() - 3);
        Ok(data)
    }
}

pub(super) struct Transfer {
    pub progress: Arc<Progress>,
    pub job: crate::Job<Staged>,
}

impl Drop for Transfer {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

pub(super) fn recheck(
    feed: &Feed,
    channel: Channel,
    raw: &str,
    selected: &Release,
) -> io::Result<()> {
    let checked = feed.verify(raw, channel, Utc::now().timestamp())?;
    if checked != *selected || checked.version <= feed.installed {
        return Err(Error::other(
            "Release information changed. Check for updates again.",
        ));
    }
    Ok(())
}

impl Transfer {
    pub fn start(
        ctx: &Context,
        feed: Feed,
        channel: Channel,
        release: Release,
        root: &Path,
    ) -> Self {
        let progress = Arc::new(Progress::default());
        let worker = progress.clone();
        let root = root.to_owned();
        let job = crate::Job::spawn(ctx, move || {
            if !feed.platform.portable() {
                return Err(Error::other("Use the browser to download this update."));
            }
            let (archive, url) = feed
                .download(&release)
                .ok_or_else(|| Error::other("No compatible package."))?;
            if archive.bytes > package::MAX_DOWNLOAD {
                return Err(Error::other("Package too large. Use the browser download."));
            }
            let dir = super::launcher::stage(&root, &release.version)?;
            package::check_space(fs2::available_space(dir.path())?, archive.bytes)?;
            let raw = feed.check(channel)?;
            recheck(&feed, channel, &raw, &release)?;
            worker.check()?;
            let data = worker.download(&url, archive.bytes)?;
            worker.check()?;
            package::verify(&data, archive)?;
            recheck(&feed, channel, &raw, &release)?;
            let hashes = package::extract(
                &data,
                feed.platform == feed::Platform::WindowsX64,
                &release.version,
                dir.path(),
                &worker.cancelled,
            )?;
            worker.check()?;
            Ok(Staged {
                dir,
                hashes,
                release,
            })
        });
        Self { progress, job }
    }
}
