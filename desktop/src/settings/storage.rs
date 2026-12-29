//! Keep the exact revision alongside the normalized settings. A missing file,
//! unreadable data and a file that happens to decode to defaults are distinct.
use super::{Profile, Settings, profile, sheet};
use crate::{App, history, resume::Closed, theme::*};
use eframe::egui::*;
use std::{
    fs,
    io::{self, Error, Write},
    path::{Path, PathBuf},
};

#[derive(Default, PartialEq)]
enum Source {
    #[default]
    Missing,
    Bytes(Vec<u8>),
    Unavailable,
}

impl Source {
    fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(data) => Ok(Self::Bytes(data)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::Missing),
            Err(e) => Err(e),
        }
    }

    fn profile(&self) -> io::Result<Profile> {
        match self {
            Self::Missing => Ok(Profile::default()),
            Self::Bytes(data) => Profile::decode(data),
            Self::Unavailable => Err(Error::other("Review the desktop profile before saving.")),
        }
    }
}

#[derive(Default)]
pub(super) struct Storage {
    path: Option<PathBuf>,
    source: Source,
    warning: Option<String>,
    review: Option<Box<Review>>,
}

struct Review {
    source: Source,
    profile: io::Result<Profile>,
    differences: Option<String>,
}

// Show the affected settings without exposing account names, paths or saved
// command arguments. Compare normalized values only for this description.
fn differences(local: &Profile, disk: &Profile) -> Option<String> {
    let local = serde_json::to_value(local).ok()?;
    let disk = serde_json::to_value(disk).ok()?;
    let fields = local
        .as_object()?
        .keys()
        .chain(disk.as_object()?.keys())
        .filter(|field| local.get(field) != disk.get(field))
        .map(|field| field.replace('_', " "))
        .collect::<std::collections::BTreeSet<_>>();
    if fields.is_empty() {
        return None;
    }
    Some(format!(
        "Different settings include {}.",
        fields.into_iter().collect::<Vec<_>>().join(", ")
    ))
}

enum Save<'a> {
    Edit,
    Restart,
    Replace(&'a Source),
}

// Lock a stable sibling. Replacing the profile itself changes its file identity.
fn lock(path: &Path) -> io::Result<fs::File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))?;
    file.try_lock()?;
    Ok(file)
}

impl Settings {
    pub fn load() -> Self {
        Self::load_from(profile::path())
    }

    pub(crate) fn load_from(path: Option<PathBuf>) -> Self {
        let mut settings = Self::default();
        let result = path
            .as_deref()
            .ok_or_else(|| Error::other("Couldn't locate your desktop profile."))
            .and_then(Source::read)
            .and_then(|source| Ok((source.profile()?, source)));
        settings.storage.path = path;
        match result {
            Ok((view, source)) => settings.accept(view, source),
            Err(e) => {
                settings.storage.source = Source::Unavailable;
                settings.storage.warning = Some(format!("Couldn't load settings. {e}"));
            }
        }
        settings
    }

    fn accept(&mut self, view: Profile, source: Source) {
        self.storage.source = source;
        self.saved = view.clone();
        self.view = view;
        self.storage.warning = None;
    }

    pub fn profile_error(&self) -> Option<&str> {
        self.storage.warning.as_deref()
    }

    pub fn persist(&mut self, ctx: &Context) {
        #[cfg(any(test, feature = "g4"))]
        if self.transient {
            return;
        }
        // Save once per completed edit, including direct header gestures.
        // Keep failed edits in memory without retrying every paint.
        if self.editing()
            || self.profile_error().is_some()
            || ctx.input(|i| i.pointer.any_down())
            || self.saved == self.view
        {
            return;
        }
        if let Some(path) = self.storage.path.clone()
            && let Err(e) = self.save(&path, Save::Edit)
        {
            self.storage.warning = Some(format!("Couldn't save settings. {e}"));
            ctx.request_repaint();
        }
    }

    pub fn flush_for_restart(&mut self, path: &Path) -> io::Result<()> {
        self.save(path, Save::Restart).inspect_err(|e| {
            if self.storage.source != Source::Unavailable {
                self.storage.warning = Some(e.to_string());
            }
        })
    }

    fn save(&mut self, path: &Path, mode: Save<'_>) -> io::Result<()> {
        let expected = match mode {
            Save::Replace(reviewed) => reviewed,
            _ => &self.storage.source,
        };
        if *expected == Source::Unavailable {
            return Err(Error::other("Review the desktop profile before saving."));
        }
        let _lock = lock(path)?;
        if Source::read(path)? != *expected {
            return Err(Error::other(if matches!(mode, Save::Restart) {
                "Settings changed on disk. Reopen LuXoGit before updating."
            } else {
                "Settings changed on disk. Review both copies."
            }));
        }
        // A restart must also validate a clean window. Recovery can explicitly
        // write defaults even if the user hasn't edited anything yet.
        if self.saved != self.view || matches!(mode, Save::Replace(_)) {
            let dir = path.parent().unwrap();
            let bytes = serde_json::to_vec_pretty(&self.view)?;
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            tmp.write_all(&bytes)?;
            tmp.as_file().sync_all()?;
            if let Save::Replace(Source::Bytes(original)) = mode {
                let mut backup = tempfile::Builder::new()
                    .prefix("graph-backup-")
                    .suffix(".json")
                    .tempfile_in(dir)?;
                backup.write_all(original)?;
                backup.as_file().sync_all()?;
                backup.keep()?;
            }
            if *expected == Source::Missing {
                tmp.persist_noclobber(path)?;
            } else {
                tmp.persist(path)?;
            }
            self.storage.source = Source::Bytes(bytes);
            self.saved = self.view.clone();
        }
        self.storage.warning = None;
        Ok(())
    }
}

impl App {
    pub(crate) fn profile_warning(&mut self, ctx: &Context) {
        #[cfg(any(test, feature = "g4"))]
        if self.settings.transient {
            return;
        }
        let Some(warning) = self.settings.profile_error() else {
            return;
        };
        let enabled = !self.settings.editing()
            && self.operation.is_none()
            && !self.tools.busy()
            && !self.accounts.open
            && !self.clone.busy();
        let path = self.settings.storage.path.as_deref();
        let mut retry = false;
        let mut review = false;
        TopBottomPanel::top("profile warning").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if path.is_some() {
                    review = ui
                        .add_enabled(enabled, Button::new("Review profile…"))
                        .clicked();
                }
                if self.settings.storage.source != Source::Unavailable
                    && self.settings.saved != self.settings.view
                {
                    retry = ui.add_enabled(enabled, Button::new("Retry save")).clicked();
                }
                ui.add(
                    Label::new(RichText::new(format!("Saving paused. {warning}")).color(AMBER))
                        .truncate(),
                )
                .on_hover_text(warning);
            });
        });
        if retry {
            // The regular end-of-frame save still checks the original revision.
            self.settings.storage.warning = None;
        } else if review && let Some(path) = path {
            match Source::read(path) {
                Ok(source) => {
                    let profile = source.profile();
                    let differences = profile
                        .as_ref()
                        .ok()
                        .and_then(|disk| differences(&self.settings.view, disk));
                    self.settings.storage.review = Some(Box::new(Review {
                        profile,
                        source,
                        differences,
                    }));
                }
                Err(e) => {
                    self.settings.storage.warning =
                        Some(format!("Couldn't read {}. {e}", path.display()));
                }
            }
            ctx.request_repaint();
        }
    }

    pub(crate) fn review_profile(&mut self, ctx: &Context) -> bool {
        let Some(review) = self.settings.storage.review.take() else {
            return false;
        };
        let path = self.settings.storage.path.clone().unwrap();
        let mut reload = false;
        let mut replace = false;
        let missing = review.source == Source::Missing;
        let dismissed = sheet::show(
            ctx,
            "profile review",
            "DESKTOP SETTINGS",
            "Choose which profile to keep",
            |ui| {
                sheet::path(ui, &path.display().to_string());
                if missing {
                    ui.label("The file is missing. Create it from this window or discard your unsaved settings and use defaults.");
                } else {
                    if let Err(e) = &review.profile {
                        ui.colored_label(AMBER, format!("Invalid profile. {e}"));
                        ui.label("You can cancel, repair the file, then review it again.");
                    } else {
                        if let Some(fields) = &review.differences {
                            ui.colored_label(AMBER, fields);
                        }
                        ui.label("Loading the disk copy discards unsaved settings in this window.");
                    }
                    ui.label("Replacing the file saves all settings from this window, including accounts and worktree layouts. LuXoGit keeps the previous file beside it as graph-backup-*.json.");
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if review.profile.is_ok() {
                        reload = ui
                            .button(if missing {
                                "Use defaults"
                            } else {
                                "Load disk copy"
                            })
                            .clicked();
                    }
                    let action = if missing {
                        "Create profile"
                    } else {
                        "Back up and replace"
                    };
                    replace = ui.button(RichText::new(action).color(CORAL)).clicked();
                    if ui.button("Cancel").clicked() {
                        ui.close();
                    }
                });
            },
        );
        if reload {
            match Source::read(&path) {
                Ok(current) if current == review.source => {
                    let view = review.profile.unwrap();
                    // Live worktrees copy their preferences back to the profile
                    // each frame. Replace those copies before the next save.
                    for tab in self
                        .tabs
                        .iter_mut()
                        .chain(self.closed.iter_mut().filter_map(|tab| match tab {
                            Closed::Live(tab) => Some(tab.as_mut()),
                            Closed::Saved(_) => None,
                        }))
                    {
                        tab.workspace.prefs = view
                            .workspaces
                            .get(&tab.repo.root)
                            .cloned()
                            .unwrap_or_default();
                        if let Some(review) = &mut tab.branches.review {
                            review.reload_marks();
                        }
                    }
                    self.tools.reset_fetch_timers();
                    history::owners::reset(ctx);
                    self.settings.accept(view, current);
                }
                Ok(_) => {
                    self.settings.storage.warning =
                        Some("Settings changed again. Review the latest copy.".into())
                }
                Err(e) => {
                    self.settings.storage.warning = Some(format!("Couldn't read settings. {e}"))
                }
            }
        } else if replace {
            if let Err(e) = self.settings.save(&path, Save::Replace(&review.source)) {
                self.settings.storage.warning = Some(format!("Couldn't save settings. {e}"));
            }
        } else if !dismissed {
            self.settings.storage.review = Some(review);
            return true;
        }
        ctx.request_repaint();
        true
    }
}
