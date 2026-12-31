//! Persist navigation only. Re-read Git state and file contents on each launch.
use crate::{App, Job, Session, changes::ChangesView, profile::Source, session::Location};
use eframe::egui::{Context, ViewportBuilder};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Tab {
    root: PathBuf,
    #[serde(skip)]
    retained_message: bool,
    location: Option<Location>,
    #[serde(default)]
    changes: ChangesView,
    #[serde(default)]
    trail: VecDeque<Location>,
    #[serde(default)]
    toggled: std::collections::BTreeSet<String>,
}

impl Tab {
    fn capture(session: &Session) -> Self {
        Self {
            root: session.repo.root.clone(),
            retained_message: session.changes.has_commit_draft(),
            location: session.saved_location(),
            changes: session.changes.view(),
            trail: session.find.trail.clone(),
            toggled: session.workspace.toggled.clone(),
        }
    }

    fn apply(self, ctx: &Context, session: &mut Session) {
        session.changes.resume(self.changes);
        session.workspace.toggled = self.toggled;
        session.find.trail = self
            .trail
            .into_iter()
            .filter(Location::valid)
            .take(32)
            .collect();
        if let Some(location) = self.location.filter(Location::valid) {
            session.resume(ctx, location, false);
        }
    }
}

pub(super) const RECENT: usize = 5;

// Closed tabs from this run can also have unsaved drafts. Only the lightweight
// snapshot crosses a restart, without opening Git processes for closed tabs.
pub(super) enum Closed {
    Live(Box<Session>),
    Saved(Box<Tab>),
}

impl Closed {
    pub(super) fn must_keep(&self) -> bool {
        match self {
            Self::Saved(tab) => tab.retained_message,
            Self::Live(tab) => {
                tab.changes.has_commit_draft()
                    || tab.changes.pending_draft_write()
                    || tab.changes.editor.is_some()
                    || tab.changes.exporting()
                    || tab.viewer.as_ref().is_some_and(|v| v.dirty() || v.saving())
            }
        }
    }

    pub fn has_commit_draft(&self) -> bool {
        match self {
            Self::Live(session) => session.changes.has_commit_draft(),
            Self::Saved(tab) => tab.retained_message,
        }
    }

    pub fn root(&self) -> &Path {
        match self {
            Self::Live(session) => &session.repo.root,
            Self::Saved(tab) => &tab.root,
        }
    }

    fn capture(&self) -> Tab {
        match self {
            Self::Live(session) => Tab::capture(session),
            Self::Saved(tab) => tab.as_ref().clone(),
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Window {
    size: Option<[f32; 2]>,
    maximized: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Snapshot {
    window: Window,
    tabs: Vec<Tab>,
    active: usize,
    recent: Vec<Tab>,
}

#[derive(Default)]
pub(super) struct Resume {
    file: Option<PathBuf>,
    source: Source,
    pub(super) drafts: crate::changes::DraftStore,
    incomplete: bool,
    window: Window,
    // Load the active worktree first, then prepend its left neighbors and
    // append its right neighbors. Keep pending paths until each read finishes
    // so quitting during startup doesn't truncate the saved session.
    left: Vec<Tab>,
    right: VecDeque<Tab>,
    reading: Option<Job<Session>>,
}

impl Resume {
    pub(super) fn draft_dir(&self) -> Option<PathBuf> {
        self.file
            .as_ref()
            .map(|file| file.with_file_name("commit-drafts"))
    }

    pub fn load(file: Option<PathBuf>) -> (Self, Vec<Closed>, Option<String>) {
        let mut resume = Self {
            file,
            ..Self::default()
        };
        let Some(path) = &resume.file else {
            return (resume, vec![], None);
        };
        let data = Source::read(path).and_then(|source| {
            let saved = match &source {
                Source::Bytes(bytes) => serde_json::from_slice::<Snapshot>(bytes)?,
                _ => Snapshot::default(),
            };
            resume.source = source;
            Ok(saved)
        });
        let mut saved = match data {
            Ok(saved) => saved,
            Err(e) => {
                resume.source = Source::Unavailable;
                resume.incomplete = true;
                return (
                    resume,
                    vec![],
                    Some(format!("Couldn't read the last session. {e}")),
                );
            }
        };
        resume.window = saved.window;
        let active = saved.tabs.get(saved.active).map(|tab| tab.root.clone());
        let mut roots = HashSet::new();
        let mut valid = |tab: &Tab| tab.root.is_absolute() && roots.insert(tab.root.clone());
        saved.tabs.retain(&mut valid);
        saved.recent.retain(valid);
        resume.left = saved.tabs;
        let index = resume
            .left
            .iter()
            .position(|tab| Some(&tab.root) == active.as_ref())
            .unwrap_or(0);
        resume.split_at(index);
        let drafts = resume.draft_dir();
        let closed = saved
            .recent
            .into_iter()
            .map(|mut tab| {
                tab.retained_message = drafts
                    .as_ref()
                    .is_some_and(|dir| crate::changes::DraftStore::has_saved(dir, &tab.root));
                Closed::Saved(Box::new(tab))
            })
            .collect();
        (resume, closed, None)
    }

    fn split_at(&mut self, index: usize) {
        if index < self.left.len() {
            self.right = self.left.split_off(index + 1).into();
        }
    }

    pub fn viewport(&self, builder: ViewportBuilder) -> ViewportBuilder {
        let size = self
            .window
            .size
            .filter(|[w, h]| (760.0..=16384.0).contains(w) && (480.0..=16384.0).contains(h));
        builder
            .with_inner_size(size.unwrap_or([1280., 760.]))
            .with_maximized(self.window.maximized)
    }

    pub fn observe_window(&mut self, ctx: &Context) {
        let zoom = ctx.zoom_factor();
        ctx.input(|i| {
            let viewport = i.viewport();
            if viewport.minimized == Some(true) || viewport.fullscreen == Some(true) {
                return;
            }
            if let Some(maximized) = viewport.maximized {
                self.window.maximized = maximized;
            }
            if !self.window.maximized
                && let Some(rect) = viewport.inner_rect
            {
                self.window.size = Some((rect.size() * zoom).into());
            }
        });
    }

    fn next(&self) -> Option<&Tab> {
        self.left.last().or_else(|| self.right.front())
    }

    pub fn restoring(&self) -> bool {
        self.next().is_some()
    }

    #[cfg(test)]
    pub(super) fn hold_restore(
        &mut self,
    ) -> (Session, std::sync::mpsc::Sender<io::Result<Session>>) {
        self.reading.as_mut().unwrap().hold_result()
    }

    pub fn can_restart(&self) -> bool {
        self.file.is_some() && !self.incomplete && !self.restoring()
    }

    // Only offer replacement for a recoverable conflict. Ordinary write
    // failures and a file we still cannot read must not enable an overwrite.
    pub(super) fn recovery_source(&self) -> Option<Source> {
        let disk = Source::read(self.file.as_deref()?).ok()?;
        (self.incomplete || disk != self.source).then_some(disk)
    }

    pub fn cancel(&mut self) {
        // Once the queues are cleared, saving would forget every unread tab.
        // Use the same explicit replacement path as a failed restore.
        self.incomplete |= self.restoring();
        self.reading = None;
        self.left.clear();
        self.right.clear();
    }

    // An explicit launch path takes focus, keeping its place if already saved.
    // A folder opened by hand during restore must also appear just once.
    fn requested(&mut self, root: &Path, first: bool) -> Option<Tab> {
        if first {
            self.left.extend(self.right.drain(..));
            self.reading = None;
            let index = self.left.iter().position(|tab| tab.root == root)?;
            self.split_at(index);
            return self.left.pop();
        }
        if self.next().is_some_and(|tab| tab.root == root) {
            self.reading = None;
        }
        if let Some(index) = self.left.iter().position(|tab| tab.root == root) {
            return Some(self.left.remove(index));
        }
        let index = self.right.iter().position(|tab| tab.root == root)?;
        self.right.remove(index)
    }
}

pub(super) fn open_saved(root: PathBuf) -> io::Result<Session> {
    let repo = luxogit_core::Repository::open(&root)?;
    // Git discovers enclosing repositories when a nested checkout disappears.
    if repo.root != root {
        return Err(io::Error::other(
            "This folder is no longer the worktree root.",
        ));
    }
    Session::from_repo(repo)
}

impl App {
    // A terminal hangup, SIGTERM or desktop logout can bypass the window's
    // close handler. Save completed tab actions while the app is still alive.
    // Background restores alone must never replace a saved set with a partial one.
    pub(super) fn save_tab_change(&mut self) {
        if let Err(error) = self.save_session() {
            self.error = Some(format!("Couldn't save the session. {error}"));
        }
    }

    pub(super) fn save_session(&mut self) -> io::Result<()> {
        if self.resume.incomplete {
            return Err(io::Error::other(
                "The previous session could not be fully restored. Its saved copy is unchanged.",
            ));
        }
        self.write_session(None)
    }

    pub(super) fn write_session(&mut self, reviewed: Option<&Source>) -> io::Result<()> {
        let Some(file) = &self.resume.file else {
            return Ok(());
        };
        let mut tabs = self.resume.left.clone();
        let active = if self.tabs.is_empty() {
            tabs.len().saturating_sub(1)
        } else {
            tabs.len() + self.active
        };
        tabs.extend(self.tabs.iter().map(Tab::capture));
        tabs.extend(self.resume.right.iter().cloned());
        let recent = self
            .closed
            .iter()
            .rev()
            .take(RECENT)
            .rev()
            .map(Closed::capture)
            .collect();
        let expected = reviewed.unwrap_or(&self.resume.source);
        if let Some(source) = expected.save(
            file,
            Some(&Snapshot {
                window: self.resume.window.clone(),
                tabs,
                active,
                recent,
            }),
            reviewed.map(|_| "session-backup-"),
            "The saved session changed on disk. This window's tabs have not been saved.",
        )? {
            self.resume.source = source;
            self.resume.incomplete = false;
        }
        Ok(())
    }

    pub(super) fn prepare_tab(&mut self, ctx: &Context, session: &mut Session) {
        let root = &session.repo.root;
        if let Some(prefs) = self.settings.view.workspaces.get(root) {
            session.workspace.prefs = prefs.clone();
        }
        if let Some(tab) = self.resume.requested(root, self.tabs.is_empty()) {
            tab.apply(ctx, session);
        } else if let Some(index) = self.closed.iter().position(|old| old.root() == root) {
            match self.closed.remove(index) {
                Closed::Live(mut old) => session.restore(ctx, &mut old),
                Closed::Saved(tab) => tab.apply(ctx, session),
            }
        }
    }

    pub(super) fn poll_restore(&mut self, ctx: &Context) {
        if self.opening.is_some() {
            return;
        }
        if let Some(result) = self.resume.reading.as_ref().and_then(Job::poll) {
            self.resume.reading = None;
            let prepend = !self.resume.left.is_empty();
            let saved = self
                .resume
                .left
                .pop()
                .or_else(|| self.resume.right.pop_front())
                .unwrap();
            match result {
                Ok(mut session) => {
                    if let Some(prefs) = self.settings.view.workspaces.get(&saved.root) {
                        session.workspace.prefs = prefs.clone();
                    }
                    saved.apply(ctx, &mut session);
                    if prepend && !self.tabs.is_empty() {
                        self.tabs.insert(0, session);
                        self.active += 1;
                    } else {
                        self.tabs.push(session);
                    }
                }
                Err(error) => {
                    self.resume.incomplete = true;
                    let message = self
                        .error
                        .get_or_insert_with(|| "Couldn't restore every tab.".into());
                    message.push_str(&format!("\n{} — {error}", saved.root.display()));
                }
            }
        }
        if self.resume.reading.is_none()
            && let Some(next) = self.resume.next()
        {
            let root = next.root.clone();
            self.resume.reading = Some(Job::spawn(ctx, move || open_saved(root)));
        }
    }
}
