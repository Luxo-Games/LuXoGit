//! URL and provider cloning share one destination editor and worker. The
//! preference is applied to new drafts only. Each checkout gets its own tab.
use crate::{
    App, Job,
    accounts::{Accounts, Browser, sheet},
    icons,
    theme::*,
};
use eframe::egui::*;
use luxogit_core::{
    Repository,
    clone::{CloneOutcome, Progress, clone_with_verified_hooks, destination, suggested_name},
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
    pub fn transferring(&self) -> bool {
        self.running.is_some()
    }

    pub fn busy(&self) -> bool {
        self.draft.is_some()
    }
}

struct Transfer {
    job: Job<(CloneOutcome, Vec<String>)>,
    hooks: crate::hooks::Dialog,
    remembered: crate::hooks::Policies,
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
    source: usize,
    original_parent: String,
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
    Manage(String, bool),
    Clone(String, Option<String>),
}

pub(super) fn default_parent(saved: Option<&Path>) -> String {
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

    fn name_field(&mut self, ui: &mut Ui, source: &str) {
        ui.colored_label(MUTED, "Local folder name");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let width = ui.available_width() - if self.manual { 54.0 } else { 16.0 };
            if ui
                .add(
                    TextEdit::singleline(&mut self.name)
                        .margin(Margin::symmetric(8, 7))
                        .desired_width(width.max(58.0)),
                )
                .changed()
            {
                self.manual = true;
            }
            if self.manual
                && icons::button(ui, "History", "Use suggested folder name", false).clicked()
            {
                self.manual = false;
                self.suggest(source);
            }
        });
    }

    fn destination(&mut self, ui: &mut Ui, source: &str) {
        self.suggest(source);
        ui.add_space(6.0);
        let width = ui.available_width();
        if width < 365.0 {
            ui.colored_label(MUTED, "Parent folder");
            sheet::parent(ui, &mut self.parent);
            self.name_field(ui, source);
        } else {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let left = (width - 12.0) * 5.0 / 9.0;
                ui.allocate_ui_with_layout(vec2(left, 52.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(left);
                    ui.colored_label(MUTED, "Parent folder");
                    sheet::parent(ui, &mut self.parent);
                });
                ui.allocate_ui_with_layout(
                    vec2(width - left - 12.0, 52.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(width - left - 12.0);
                        self.name_field(ui, source);
                    },
                );
            });
        }
    }

    fn form(&mut self, ui: &mut Ui, accounts: &mut Accounts) -> Option<Action> {
        if let Some(i) = sheet::sections(
            ui,
            self.source,
            &["URL", "GitHub", "GitLab.com", "Self-hosted GitLab"],
        ) && i != self.source
        {
            self.source = i;
            self.error = None;
            self.browser.change_source(accounts, i);
        }
        let project = if self.source == 0 {
            ui.colored_label(MUTED, "Repository URL · HTTPS or SSH");
            if sheet::input(ui, &mut self.url, "git@host:group/project.git").changed() {
                self.error = None;
            }
            Some((self.url.clone(), None))
        } else {
            let selected = self.browser.show(ui, accounts, self.source);
            if let Some((host, add)) = self.browser.manage.take() {
                return Some(Action::Manage(host, add));
            }
            selected.map(|(url, user)| (url, Some(user)))
        };

        let mut submit = None;
        if let Some((source, user)) = project {
            self.destination(ui, &source);
            let target = destination(Path::new(&self.parent), &self.name);
            if let Ok(path) = &target {
                ui.colored_label(TEAL, path.display().to_string());
                if self.collision.as_ref() == Some(path) {
                    ui.colored_label(AMBER, "This folder already exists. Choose another destination or open the existing repository.");
                    if sheet::action(ui, "Open existing…").clicked() {
                        return Some(Action::Open(path.clone()));
                    }
                }
            }
            if !source.is_empty() {
                match suggested_name(&source).and(target) {
                    Ok(path) if self.collision.as_ref() != Some(&path) => {
                        submit = Some(Action::Clone(source, user))
                    }
                    Ok(_) => (),
                    Err(error) => {
                        ui.colored_label(AMBER, error.to_string());
                    }
                }
            }
        }
        ui.add_space(4.0);
        sheet::note(
            ui,
            if self.source == 0 {
                "Absolute local paths also work. Git uses saved credentials or an SSH key. Omit passwords and tokens."
            } else {
                "Git supplies the credentials for cloning. The selected username is the expected login."
            },
        );
        if let Some(error) = &self.error {
            ui.colored_label(AMBER, error);
            crate::setup::for_error(ui, error);
        }
        match sheet::footer(ui, "Clone & open", submit.is_some(), true) {
            sheet::Reply::Accept => submit,
            sheet::Reply::Cancel => Some(Action::Cancel),
            sheet::Reply::Wait => None,
        }
    }
}

impl CloneView {
    pub fn resume(&mut self, added: Option<(String, String)>, default: Option<&Path>) {
        if let Some(draft) = &mut self.draft {
            if let Some((host, user)) = added {
                draft.source = draft.browser.resume(&host, &user);
            }
            if draft.parent == draft.original_parent {
                draft.parent = default_parent(default);
            }
            draft.original_parent = default_parent(default);
        }
    }
}

impl App {
    pub fn start_clone(&mut self) {
        if !self.clone.busy() {
            let parent = default_parent(self.settings.view.clone_parent.as_deref());
            self.clone.draft = Some(Draft {
                original_parent: parent.clone(),
                parent,
                ..Default::default()
            });
        }
    }

    pub fn show_clone(&mut self, ctx: &Context) {
        if self.accounts.open {
            return;
        }
        let Some(draft) = &mut self.clone.draft else {
            return;
        };
        if let Some(result) = self.clone.running.as_ref().and_then(|op| op.job.poll()) {
            let mut op = self.clone.running.take().unwrap();
            match result {
                Ok((cloned, warnings)) => {
                    if let Some(choices) = op.remembered.remove(&op.target) {
                        for (name, policy) in choices {
                            if let crate::hooks::Policy::Allow(id) = policy
                                && let Some(verified) = cloned.verified_hook(&id)
                            {
                                self.settings
                                    .view
                                    .git_hooks
                                    .entry(cloned.path.clone())
                                    .or_default()
                                    .insert(name, crate::hooks::Policy::Allow(verified.clone()));
                            }
                        }
                    }
                    let checkout = cloned.path;
                    if let Some((url, username)) = op.account.take() {
                        self.settings
                            .view
                            .accounts
                            .assign(&checkout, &url, &username);
                    }
                    self.clone.draft = None;
                    self.open(ctx, checkout);
                    if !warnings.is_empty() {
                        self.error = Some(warnings.join("\n"));
                    }
                    return;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    draft.collision = Some(op.target.clone());
                }
                Err(error) => draft.error = Some(error.to_string()),
            }
        }
        let mut action = None;
        let close = sheet::show(
            ctx,
            "clone repository",
            "Remote repository",
            "Clone repository",
            |ui| {
                if let Some(transfer) = &self.clone.running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(transfer.progress.label());
                    });
                    sheet::path(ui, &transfer.target.display().to_string());
                    if ui.button("Cancel clone").clicked() {
                        transfer.progress.cancel();
                    }
                } else {
                    action = draft.form(ui, &mut self.settings.view.accounts);
                }
            },
        );
        if let Some(transfer) = &mut self.clone.running {
            // Staged hook paths must never reach the persistent profile.
            transfer.hooks.show(ctx, &mut transfer.remembered);
        }
        if close {
            if let Some(transfer) = &self.clone.running {
                transfer.progress.cancel();
                return;
            }
            action = Some(Action::Cancel);
        }
        match action {
            Some(Action::Open(path)) => {
                self.clone.draft = None;
                self.open(ctx, path);
            }
            Some(Action::Manage(host, add)) => self.clone_accounts(host, add),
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
                let connection = self
                    .settings
                    .view
                    .accounts
                    .connection(&source, username.as_deref());
                let (hooks, authorize) =
                    crate::hooks::Dialog::new(ctx, &target, &self.settings.view.git_hooks);
                let job = Job::spawn(ctx, move || {
                    let (result, warnings) = luxogit_core::with_hook_permissions(authorize, || {
                        clone_with_verified_hooks(
                            &source,
                            &parent,
                            &name,
                            username.as_deref(),
                            &worker,
                            connection.as_ref(),
                        )
                    });
                    let mut cloned = result?;
                    cloned.path = Repository::open(&cloned.path)?.root;
                    Ok((cloned, warnings))
                });
                self.clone.running = Some(Transfer {
                    hooks,
                    remembered: Default::default(),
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
