//! Application-wide update checks. Never use a repository's remote or account.
mod feed;
mod launcher;
mod package;
mod panel;
mod restart;
mod transfer;
pub(super) use launcher::PROBE;
#[cfg(test)]
pub(crate) mod tests;

use crate::{profile, session::Job};
use chrono::Utc;
use eframe::egui::Context;
use feed::{Feed, Release};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf, time::Duration};

const DAY: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Channel {
    Stable,
    Preview,
}

impl Channel {
    fn name(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Preview => "Preview",
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    disabled: bool,
    channel: Option<Channel>,
    skipped: Option<Version>,
    later: Option<(Version, i64)>,
    last_attempt: Option<i64>,
    last_success: Option<i64>,
    signed_release: Option<String>,
}

#[derive(Default)]
pub(super) struct Updates {
    feed: Option<Feed>,
    file: Option<PathBuf>,
    prefs: Preferences,
    release: Option<Release>,
    pending: Option<Job<String>>,
    error: Option<String>,
    storage_error: Option<String>,
    runtime: Option<launcher::Runtime>,
    transfer: Option<transfer::Transfer>,
    staged: Option<launcher::Staged>,
    restart_requested: bool,
    session_recovery: Option<profile::Source>,
    trial: Option<launcher::Trial>,
    retry: bool,
}

impl Updates {
    pub fn load(probe: bool) -> io::Result<Option<Self>> {
        let path = profile::path().map(|p| p.with_file_name("updates.json"));
        let feed = Feed::configured();
        let runtime = match (&path, &feed) {
            (Some(path), Some(feed)) => {
                match launcher::Runtime::start(path.parent().unwrap(), &feed.installed, probe) {
                    Ok(None) => return Ok(None),
                    Ok(runtime) => runtime,
                    Err(e) if probe || e.kind() == io::ErrorKind::WouldBlock => return Err(e),
                    Err(_) => None, // Read-only profile. Keep the manual download available.
                }
            }
            _ if probe => return Err(io::Error::other("Missing profile or update configuration.")),
            _ => None,
        };
        let mut updates = Self::open(feed, path, Utc::now().timestamp());
        updates.runtime = runtime;
        Ok(Some(updates))
    }

    fn open(feed: Option<Feed>, file: Option<PathBuf>, now: i64) -> Self {
        let mut state = Self {
            feed,
            file,
            ..Default::default()
        };
        let Some(path) = &state.file else {
            return state;
        };
        match fs::read(path) {
            Ok(raw) => match serde_json::from_slice(&raw) {
                Ok(prefs) => state.prefs = prefs,
                Err(_) => state.unreadable(),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(_) => state.unreadable(),
        }
        if let (Some(feed), Some(raw)) = (&state.feed, &state.prefs.signed_release) {
            state.release = feed.verify(raw, state.channel(), now).ok();
            if state.release.is_none() {
                state.prefs.last_attempt = None;
            }
        }
        state
    }

    fn unreadable(&mut self) {
        self.prefs.disabled = true;
        self.storage_error =
            Some("Couldn’t load update preferences. Automatic checks are off.".into());
    }

    fn save(&mut self) {
        if let Some(path) = &self.file {
            self.storage_error = profile::save_json(path, &self.prefs)
                .err()
                .map(|_| "Couldn’t save update preferences.".into());
        }
    }

    fn channel(&self) -> Channel {
        self.prefs
            .channel
            .or_else(|| self.feed.as_ref().map(|f| f.default_channel))
            .unwrap_or(Channel::Stable)
    }

    fn select(&mut self, channel: Channel) {
        // Dropping the receiver also discards late results for the old channel.
        self.pending = None;
        self.transfer = None;
        self.staged = None;
        self.retry = false;
        self.error = None;
        self.release = None;
        self.prefs = Preferences {
            channel: Some(channel),
            disabled: self.prefs.disabled,
            ..Default::default()
        };
        self.save();
    }

    fn available(&self) -> Option<&Release> {
        let feed = self.feed.as_ref()?;
        self.release.as_ref().filter(|r| r.version > feed.installed)
    }

    fn reminder(&self, now: i64) -> bool {
        self.available().is_some_and(|r| {
            self.prefs.skipped.as_ref() != Some(&r.version)
                && !self
                    .prefs
                    .later
                    .as_ref()
                    .is_some_and(|(v, until)| *v == r.version && *until > now)
        })
    }

    pub fn notify(&self) -> bool {
        self.reminder(Utc::now().timestamp())
    }

    fn check(&mut self, ctx: &Context, now: i64) {
        self.start(ctx, now, |feed, channel| feed.check(channel));
    }

    fn start(
        &mut self,
        ctx: &Context,
        now: i64,
        request: impl FnOnce(Feed, Channel) -> io::Result<String> + Send + 'static,
    ) {
        let Some(feed) = self.feed.clone() else {
            return;
        };
        if self.pending.is_some() || self.transfer.is_some() || self.staged.is_some() {
            return;
        }
        let channel = self.channel();
        self.prefs.last_attempt = Some(now);
        self.error = None;
        self.pending = Some(Job::spawn(ctx, move || request(feed, channel)));
        self.save();
    }

    fn finish(&mut self, result: io::Result<String>, now: i64) {
        self.pending = None;
        let result = result.and_then(|raw| {
            let release = self
                .feed
                .as_ref()
                .unwrap()
                .verify(&raw, self.channel(), now)?;
            if self
                .release
                .as_ref()
                .is_some_and(|old| old.version > release.version)
            {
                return Err(io::Error::other(
                    "The update feed returned an older version.",
                ));
            }
            self.prefs.signed_release = Some(raw);
            self.prefs.last_success = Some(now);
            self.release = Some(release);
            Ok(())
        });
        self.error = result.err().map(|e| e.to_string());
        self.save();
    }

    fn delay(&self, now: i64) -> i64 {
        // A clock correction must not suppress checks indefinitely.
        self.prefs
            .last_attempt
            .filter(|&t| t <= now)
            .map_or(0, |t| (DAY - now.saturating_sub(t)).max(0))
    }

    fn download(&mut self, ctx: &Context) {
        if let (Some(runtime), Some(release), Some(feed)) =
            (&self.runtime, self.available(), &self.feed)
            && self.pending.is_none()
            && self.transfer.is_none()
            && self.staged.is_none()
        {
            self.transfer = Some(transfer::Transfer::start(
                ctx,
                feed.clone(),
                self.channel(),
                release.clone(),
                &runtime.root,
            ));
            self.error = None;
            ctx.request_repaint();
        }
    }

    fn poll_download(&mut self, ctx: &Context) {
        let Some(transfer) = &self.transfer else {
            return;
        };
        let Some(result) = transfer.job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        let cancelled = transfer
            .progress
            .cancelled
            .load(std::sync::atomic::Ordering::Relaxed);
        self.transfer = None;
        if !cancelled {
            match result {
                Ok(staged) if self.available() == Some(&staged.release) => {
                    self.staged = Some(staged);
                    self.retry = false;
                }
                Ok(_) => self.error = Some("Update information changed. Check again.".into()),
                Err(e) => {
                    self.error = Some(e.to_string());
                    self.retry = true;
                }
            }
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        if self.feed.is_none() {
            return;
        }
        let now = Utc::now().timestamp();
        self.poll_download(ctx);
        if self.release.as_ref().is_some_and(|r| r.expires <= now) {
            self.transfer = None;
            self.staged = None;
            self.release = None;
            self.error = Some("Update information expired. Check again.".into());
        }
        if let Some(result) = self.pending.as_ref().and_then(Job::poll) {
            self.finish(result, now);
        }
        let wake = |at: i64| {
            if at > now {
                ctx.request_repaint_after(Duration::from_secs(at.saturating_sub(now) as u64));
            }
        };
        if let Some((_, until)) = &self.prefs.later {
            wake(*until);
        }
        if let Some(release) = &self.release {
            wake(release.expires);
        }
        if !self.prefs.disabled
            && self.pending.is_none()
            && self.transfer.is_none()
            && self.staged.is_none()
        {
            let delay = self.delay(now);
            if delay == 0 {
                self.check(ctx, now);
            } else {
                wake(now + delay);
            }
        }
    }
}
