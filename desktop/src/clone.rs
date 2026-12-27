//! URL and provider cloning share one destination editor and worker. The
//! preference is applied to new drafts only. Each checkout gets its own tab.
use crate::{
    App, Job,
    accounts::{Accounts, Browser},
    theme::*,
};
use eframe::egui::*;
use luxogit_core::{
    Repository,
    clone::{Progress, clone_repository, destination, suggested_name},
};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Default)]
pub struct CloneView {
    draft: Option<Draft>,
    running: Option<Transfer>,
}

impl CloneView {
    pub fn busy(&self) -> bool {
        self.draft.is_some()
    }
}

struct Transfer {
    job: Job<PathBuf>,
    progress: Arc<Progress>,
    account: Option<(String, String)>,
    target: PathBuf,
}

impl Drop for Transfer {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

#[derive(Default)]
struct Draft {
    settings: bool,
    browse: bool,
    browser: Browser,
    url: String,
    parent: String,
    name: String,
    manual: bool,
    error: Option<String>,
    collision: Option<PathBuf>,
}

enum Action {
    Cancel,
    Open(PathBuf),
    SaveDefault(PathBuf),
    Clone(String, Option<String>),
}

fn default_parent(saved: Option<&Path>) -> String {
    saved
        .map(Path::to_owned)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
        })
        .unwrap_or_default()
        .display()
        .to_string()
}

impl Draft {
    fn suggest(&mut self, source: &str) {
        if !self.manual {
            self.name = suggested_name(source).unwrap_or_default().to_owned();
        }
    }

    fn destination(&mut self, ui: &mut Ui) -> Option<Action> {
        ui.label(if self.settings {
            "Default parent folder"
        } else {
            "Parent folder"
        });
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.parent)
                    .desired_width((ui.available_width() - 100.0).max(85.0)),
            );
            if ui.button("Browse…").clicked()
                && let Some(parent) = rfd::FileDialog::new()
                    .set_title("Choose parent folder")
                    .pick_folder()
            {
                self.parent = parent.display().to_string();
            }
        });
        if self.settings {
            let path = Path::new(&self.parent);
            ui.label("Use this location for future clones. Existing repositories stay in place.");
            if !path.is_absolute() {
                ui.colored_label(AMBER, "Choose an absolute parent folder.");
            } else if primary(ui, "Save default").clicked() {
                if path.is_dir() {
                    return Some(Action::SaveDefault(path.to_owned()));
                }
                self.error = Some("Choose an existing folder.".into());
            }
        }
        None
    }

    fn form(&mut self, ui: &mut Ui, accounts: &mut Accounts) -> Option<Action> {
        if self.settings {
            return self.destination(ui);
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.browse, false, "URL");
            ui.selectable_value(&mut self.browse, true, "Browse accounts");
        });
        let (source, username) = if self.browse {
            match self.browser.show(ui, accounts) {
                Some((url, user)) => {
                    ui.label(RichText::new(&url).color(TEAL));
                    ui.label(format!(
                        "Expected @{user} · Git verifies access with your saved credentials."
                    ));
                    (url, Some(user))
                }
                None => (String::new(), None),
            }
        } else {
            ui.label("Repository address");
            ui.add(
                TextEdit::singleline(&mut self.url)
                    .desired_width(f32::INFINITY)
                    .hint_text("https://git.example/studio/Beacon.git"),
            );
            ui.small("HTTPS, SSH or an absolute local path. Leave passwords and tokens out. Git uses this computer’s credentials or SSH key.");
            (self.url.clone(), None)
        };
        self.suggest(&source);
        ui.separator();
        self.destination(ui);
        ui.label("Local folder name");
        ui.horizontal(|ui| {
            if ui
                .add(
                    TextEdit::singleline(&mut self.name)
                        .desired_width((ui.available_width() - 125.0).max(75.0)),
                )
                .changed()
            {
                self.manual = true;
            }
            if self.manual && ui.button("Use suggestion").clicked() {
                self.manual = false;
                self.suggest(&source);
            }
        });
        let target = destination(Path::new(&self.parent), &self.name);
        if let Ok(path) = &target {
            ui.label(RichText::new(path.display().to_string()).color(TEAL));
            if self.collision.as_ref() == Some(path) {
                ui.colored_label(AMBER,"This folder already exists. Choose another destination or open the existing repository.");
                if ui.button("Open existing…").clicked() {
                    return Some(Action::Open(path.clone()));
                }
                return None;
            }
        }
        ui.separator();
        let valid = !source.is_empty()
            && match suggested_name(&source).and(target) {
                Ok(_) => true,
                Err(error) => {
                    ui.colored_label(AMBER, error.to_string());
                    false
                }
            };
        let response = ui
            .add_enabled_ui(valid, |ui| primary(ui, "Clone & open"))
            .inner;
        if response.clicked() {
            return Some(Action::Clone(source, username));
        }
        None
    }
}

impl App {
    pub fn start_clone(&mut self) {
        if !self.clone.busy() {
            self.clone.draft = Some(Draft {
                parent: default_parent(self.settings.view.clone_parent.as_deref()),
                ..Default::default()
            });
        }
    }

    pub fn clone_settings(&mut self) {
        if !self.clone.busy() {
            self.clone.draft = Some(Draft {
                settings: true,
                parent: default_parent(self.settings.view.clone_parent.as_deref()),
                ..Default::default()
            });
        }
    }

    pub fn show_clone(&mut self, ctx: &Context) {
        let Some(draft) = &mut self.clone.draft else {
            return;
        };
        if let Some(result) = self.clone.running.as_ref().and_then(|op| op.job.poll()) {
            let mut op = self.clone.running.take().unwrap();
            match result {
                Ok(checkout) => {
                    if let Some((url, username)) = op.account.take() {
                        self.settings
                            .view
                            .accounts
                            .assign(&checkout, &url, &username);
                    }
                    self.clone.draft = None;
                    self.open(ctx, checkout);
                    return;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    draft.collision = Some(op.target.clone());
                }
                Err(error) => draft.error = Some(error.to_string()),
            }
        }
        let modal = Modal::new(Id::new("clone repository")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 60.0).clamp(240.0, 510.0));
            ui.heading(if draft.settings {
                "Cloning"
            } else {
                "Clone repository"
            });
            ui.separator();
            if let Some(transfer) = &self.clone.running {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(transfer.progress.label());
                });
                ui.label(transfer.target.display().to_string());
                if ui.button("Cancel clone").clicked() {
                    transfer.progress.cancel();
                }
                return None;
            }
            let action = ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 154.0).max(100.0))
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                    let action = draft.form(ui, &mut self.settings.view.accounts);
                    if let Some(error) = &draft.error {
                        ui.colored_label(AMBER, error);
                    }
                    action
                })
                .inner;
            if ui.button("Cancel").clicked() {
                Some(Action::Cancel)
            } else {
                action
            }
        });
        let action = if modal.should_close() {
            if let Some(transfer) = &self.clone.running {
                transfer.progress.cancel();
                return;
            }
            Some(Action::Cancel)
        } else {
            modal.inner
        };
        match action {
            Some(Action::Open(path)) => {
                self.clone.draft = None;
                self.open(ctx, path);
            }
            Some(Action::SaveDefault(parent)) => {
                self.settings.view.clone_parent = Some(parent);
                self.clone.draft = None;
            }
            Some(Action::Cancel) => self.clone.draft = None,
            Some(Action::Clone(source, username)) => {
                let parent = PathBuf::from(&draft.parent);
                let name = draft.name.clone();
                let Ok(target) = destination(&parent, &name) else {
                    return;
                };
                draft.error = None;
                draft.collision = None;
                let progress = Arc::new(Progress::default());
                let worker = progress.clone();
                let account = username.as_ref().map(|user| (source.clone(), user.clone()));
                let job = Job::spawn(ctx, move || {
                    let path =
                        clone_repository(&source, &parent, &name, username.as_deref(), &worker)?;
                    Ok(Repository::open(&path)?.root)
                });
                self.clone.running = Some(Transfer {
                    job,
                    progress,
                    account,
                    target,
                });
            }
            None => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_folder_survives_url_and_provider_changes() {
        let mut draft = Draft::default();
        draft.suggest("git@host:studio/Beacon.git");
        assert_eq!(draft.name, "Beacon");
        draft.manual = true;
        draft.name = "Local project".into();
        draft.suggest("https://other.example/org/other.git");
        assert_eq!(draft.name, "Local project");
    }
}
