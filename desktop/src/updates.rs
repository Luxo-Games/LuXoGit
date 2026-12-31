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

use crate::{
    profile::{self, Source},
    session::Job,
};
use chrono::Utc;
use eframe::egui::Context;
use feed::{Feed, Release};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{io, path::PathBuf, time::Duration};

const DAY: i64 = 86_400;
const RETRY_AFTER: i64 = 60;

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
    source: Source,
    prefs: Preferences,
    release: Option<Release>,
    pending: Option<Check>,
    retry_check_at: Option<i64>,
    error: Option<String>,
    storage_error: Option<String>,
    runtime: Option<launcher::Runtime>,
    transfer: Option<transfer::Transfer>,
    staged: Option<launcher::Staged>,
    restart_requested: bool,
    trial: Option<launcher::Trial>,
    retry: bool,
}

struct Check {
    job: Job<String>,
    channel: Channel,
    recorded: Option<i64>,
}

impl Updates {
    pub fn load(probe: bool) -> io::Result<Option<Self>> {
        let path = profile::path().map(|p| p.with_file_name("updates.json"));
        Self::load_with(Feed::configured(), path, probe)
    }

    fn load_with(
        feed: Option<Feed>,
        path: Option<PathBuf>,
        probe: bool,
    ) -> io::Result<Option<Self>> {
        let runtime = match (&path, &feed) {
            (Some(path), Some(feed)) if feed.platform.portable() => {
                match launcher::Runtime::start(path.parent().unwrap(), &feed.installed, probe) {
                    Ok(None) => return Ok(None),
                    Ok(runtime) => runtime,
                    Err(e) if probe || e.kind() == io::ErrorKind::WouldBlock => return Err(e),
                    Err(_) => None, // Read-only profile. Keep the manual download available.
                }
            }
            _ if probe => {
                return Err(io::Error::other(
                    "Portable update installation is unavailable.",
                ));
            }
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
        state.refresh_preferences(now);
        state
    }

    // Reload on an action, never on every repaint. A different window may
    // have opted out or checked a different channel since this one opened.
    fn refresh_preferences(&mut self, now: i64) -> bool {
        let Some(path) = &self.file else { return true };
        let source = Source::read(path).unwrap_or(Source::Unavailable);
        if source != Source::Unavailable && source == self.source {
            return true;
        }
        let prefs = match &source {
            Source::Missing => Some(Preferences::default()),
            Source::Bytes(raw) => serde_json::from_slice(raw).ok(),
            Source::Unavailable => None,
        };
        let Some(prefs) = prefs else {
            self.source = Source::Unavailable;
            self.prefs.disabled = true;
            self.storage_error =
                Some("Couldn’t load update preferences. Automatic checks are off.".into());
            return false;
        };
        let old_channel = self.channel();
        self.source = source;
        self.prefs = prefs;
        self.storage_error = None;
        if old_channel != self.channel() {
            self.clear_channel();
        }
        self.release = None;
        if let (Some(feed), Some(raw)) = (&self.feed, &self.prefs.signed_release) {
            self.release = feed.verify(raw, self.channel(), now).ok();
            if self.release.is_none() {
                // Do not save an invalid cache alongside the next attempt.
                // Another window would discard that new timestamp as well.
                self.prefs.signed_release = None;
                self.prefs.last_attempt = None;
            }
        }
        true
    }

    fn save(&mut self) -> bool {
        let Some(path) = &self.file else { return true };
        if self.source == Source::Unavailable {
            return false;
        }
        // The profile writer checks the exact revision under a lock, so a
        // change between refresh and replacement cannot be lost.
        match self
            .source
            .save(path, Some(&self.prefs), None, "Update preferences changed.")
        {
            Ok(Some(source)) => {
                self.source = source;
                self.storage_error = None;
                true
            }
            _ => {
                self.source = Source::Unavailable;
                self.storage_error = Some("Couldn’t save update preferences. Try again.".into());
                false
            }
        }
    }

    fn channel(&self) -> Channel {
        self.prefs
            .channel
            .or_else(|| self.feed.as_ref().map(|f| f.default_channel))
            .unwrap_or(Channel::Stable)
    }

    fn clear_channel(&mut self) {
        // Dropping the receiver also discards late results for the old channel.
        self.pending = None;
        self.retry_check_at = None;
        self.transfer = None;
        self.staged = None;
        self.retry = false;
        self.error = None;
        self.release = None;
    }

    fn select(&mut self, channel: Channel) {
        if !self.refresh_preferences(Utc::now().timestamp()) || self.channel() == channel {
            return;
        }
        self.clear_channel();
        self.prefs = Preferences {
            channel: Some(channel),
            disabled: self.prefs.disabled,
            ..Default::default()
        };
        self.save();
    }

    fn set_automatic(&mut self, enabled: bool, now: i64) {
        if self.refresh_preferences(now) {
            self.prefs.disabled = !enabled;
            self.save();
        }
    }

    fn edit_reminder(&mut self, now: i64, edit: impl FnOnce(&mut Preferences)) -> bool {
        let channel = self.channel();
        let version = self.available().map(|r| r.version.clone());
        if !self.refresh_preferences(now)
            || self.channel() != channel
            || self.available().map(|r| &r.version) != version.as_ref()
        {
            return false;
        }
        edit(&mut self.prefs);
        self.save()
    }

    fn available(&self) -> Option<&Release> {
        let feed = self.feed.as_ref()?;
        self.release
            .as_ref()
            .filter(|r| r.version > feed.installed && r.archive(feed.platform).is_some())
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

    fn check(&mut self, ctx: &Context, now: i64, automatic: bool) {
        self.start(ctx, now, automatic, |feed, channel| feed.check(channel));
    }

    fn start(
        &mut self,
        ctx: &Context,
        now: i64,
        automatic: bool,
        request: impl FnOnce(Feed, Channel) -> io::Result<String> + Send + 'static,
    ) {
        let Some(feed) = self.feed.clone() else {
            return;
        };
        if self.pending.is_some() || self.transfer.is_some() || self.staged.is_some() {
            return;
        }
        self.refresh_preferences(now);
        if automatic && (self.prefs.disabled || self.delay(now) != 0) {
            return;
        }
        let channel = self.channel();
        let previous = self.prefs.last_attempt.replace(now);
        let recorded = self.save();
        if !recorded && automatic {
            // A competing writer may be changing the opt-out. Recheck later
            // without treating the blocked write as a day's network request.
            self.prefs.last_attempt = previous;
            self.retry_check_at = Some(now.saturating_add(RETRY_AFTER));
            return;
        }
        self.retry_check_at = None;
        self.error = None;
        self.pending = Some(Check {
            job: Job::spawn(ctx, move || request(feed, channel)),
            channel,
            recorded: recorded.then_some(now),
        });
    }

    fn finish(&mut self, result: io::Result<String>, now: i64) {
        let pending = self.pending.take();
        self.refresh_preferences(now);
        if let Some(check) = &pending
            && (check.channel != self.channel()
                || (check.recorded.is_some() && check.recorded != self.prefs.last_attempt))
        {
            return;
        }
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
            if pending.is_none_or(|check| check.recorded.is_some()) {
                self.save();
            }
            Ok(())
        });
        self.error = result.err().map(|e| e.to_string());
    }

    fn delay(&self, now: i64) -> i64 {
        // A clock correction must not suppress checks indefinitely.
        if let Some(retry) = self.retry_check_at
            && (1..=RETRY_AFTER).contains(&retry.saturating_sub(now))
        {
            return retry - now;
        }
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
            self.prefs.signed_release = None;
            self.error = Some("Update information expired. Check again.".into());
        }
        if let Some(result) = self.pending.as_ref().and_then(|check| check.job.poll()) {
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
            if self.delay(now) == 0 {
                self.check(ctx, now, true);
            }
            wake(now + self.delay(now));
        }
    }
}
