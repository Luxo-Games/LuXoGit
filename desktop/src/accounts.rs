//! Only public account metadata, application IDs and project paths go in the profile.
//! A default for new clones never selects a push account.
use luxogit_core::hosting::Connection;
mod browser;
mod gitlab_guide;
pub(super) mod sheet;
use crate::{App, theme::*};
pub use browser::Browser;
use eframe::egui::*;
use gitlab_guide::GitLabMethod;
use serde::{Deserialize, Serialize};
use sheet::Reply;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const GITHUB: &str = "https://github.com";
const GITLAB: &str = "https://gitlab.com";
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Accounts {
    hosts: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    connected: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    gitlab_apps: BTreeMap<String, String>,
    checkouts: BTreeMap<PathBuf, BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    approved: BTreeMap<PathBuf, BTreeMap<String, String>>,
    projects: BTreeMap<String, BTreeSet<String>>,
}

fn valid(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.starts_with(['.', '-'])
        && !value.ends_with('.')
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn instance(input: &str) -> Option<String> {
    let raw = input.trim().strip_prefix("https://")?.trim_end_matches('/');
    let (authority, prefix) = raw.split_once('/').unwrap_or((raw, ""));
    let host = if let Some((host, port)) = authority.split_once(':') {
        if port.parse::<u16>().ok()? == 0 {
            return None;
        }
        host
    } else {
        authority
    };
    if !host.split('.').all(valid) || (!prefix.is_empty() && !prefix.split('/').all(valid)) {
        return None;
    }
    let mut url = format!("https://{}", authority.to_ascii_lowercase());
    if !prefix.is_empty() {
        url.push('/');
        url.push_str(prefix);
    }
    Some(url)
}

fn endpoint(remote: &str) -> Option<(String, String)> {
    let (authority, project) = if let Some(rest) = remote.strip_prefix("https://") {
        rest.split_once('/')?
    } else if let Some(rest) = remote.strip_prefix("ssh://") {
        let (auth, path) = rest.split_once('/')?;
        (auth.rsplit('@').next()?, path)
    } else if !remote.contains("://") {
        let (auth, path) = remote.split_once(':')?;
        (auth.rsplit('@').next()?, path)
    } else {
        return None;
    };
    let root = instance(&format!("https://{authority}"))?;
    Some((
        root.clone(),
        format!(
            "{root}/{}",
            project.trim_end_matches('/').trim_end_matches(".git")
        ),
    ))
}

fn project_name(path: &str) -> bool {
    path.contains('/') && path.split('/').all(valid)
}

impl Accounts {
    fn identity(&self, host: &str, user: &str) -> Option<Connection> {
        let id = self.connected.get(&format!("{host}@{user}"))?;
        self.hosts
            .get(host)?
            .iter()
            .any(|u| u == user)
            .then_some(())?;
        let account = Connection::from_profile(host, user, *id).ok()?;
        match self.gitlab_apps.get(&format!("{host}@{user}")) {
            Some(client) => account.with_gitlab_application(client).ok(),
            None => Some(account),
        }
    }

    fn link(&mut self, host: &str, account: &Connection) {
        let user = account.login();
        self.add(host, user);
        let key = format!("{host}@{user}");
        self.connected.insert(key.clone(), account.id());
        if let Some(client) = account.application_id() {
            self.gitlab_apps.insert(key, client.to_owned());
        } else {
            self.gitlab_apps.remove(&key);
        }
    }
    pub fn connection(&self, url: &str, user: Option<&str>) -> Option<Connection> {
        url.strip_prefix("https://")?;
        self.identity(&self.host_for(url)?, user?)
    }

    fn host_for(&self, remote: &str) -> Option<String> {
        let (root, url) = endpoint(remote)?;
        self.hosts
            .keys()
            .filter(|h| {
                url.strip_prefix(h.as_str())
                    .is_some_and(|s| s.starts_with('/'))
            })
            .max_by_key(|h| h.len())
            .cloned()
            .or(Some(root))
    }
    fn add(&mut self, host: &str, user: &str) -> bool {
        if instance(host).as_deref() != Some(host) || !valid(user) {
            return false;
        }
        let users = self.hosts.entry(host.to_owned()).or_default();
        if users.iter().any(|u| u.eq_ignore_ascii_case(user)) {
            return false;
        }
        users.push(user.to_owned());
        true
    }
    fn unlink(&mut self, host: &str, user: &str) {
        // Keep the host record, even when empty, so unlink cannot silently
        // switch a known server to an implicit credential.
        if let Some(users) = self.hosts.get_mut(host) {
            users.retain(|u| u != user);
        }
        for (root, accounts) in &mut self.checkouts {
            if accounts.get(host).is_some_and(|u| u == user) {
                accounts.remove(host);
                if let Some(destinations) = self.approved.get_mut(root) {
                    destinations.remove(host);
                }
            }
        }
        self.projects.remove(&format!("{host}@{user}"));
        self.connected.remove(&format!("{host}@{user}"));
        self.gitlab_apps.remove(&format!("{host}@{user}"));
    }
    pub fn selection(&self, root: &Path, remote: &str) -> (Option<String>, bool) {
        let Some(host) = self.host_for(remote) else {
            return (None, false);
        };
        let known = matches!(host.as_str(), GITHUB | GITLAB) || self.hosts.contains_key(&host);
        let user = self
            .checkouts
            .get(root)
            .and_then(|a| a.get(&host))
            .filter(|u| self.hosts.get(&host).is_some_and(|list| list.contains(u)));
        // A different project can have exactly the same origin/main label.
        // Require an explicit selection again before allowing connected HTTPS.
        if remote.starts_with("https://")
            && user.is_some_and(|u| self.identity(&host, u).is_some())
            && self
                .approved
                .get(root)
                .and_then(|map| map.get(&host))
                .map(String::as_str)
                != Some(remote)
        {
            return (None, true);
        }
        (user.cloned(), known)
    }
    pub fn assign(&mut self, root: &Path, remote: &str, user: &str) {
        let Some(host) = self.host_for(remote) else {
            return;
        };
        if !self
            .hosts
            .get(&host)
            .is_some_and(|users| users.iter().any(|u| u == user))
        {
            return;
        }
        if remote.starts_with("https://") {
            self.approved
                .entry(root.into())
                .or_default()
                .insert(host.clone(), remote.into());
        } else if let Some(destinations) = self.approved.get_mut(root) {
            destinations.remove(&host);
        }
        self.checkouts
            .entry(root.into())
            .or_default()
            .insert(host.clone(), user.into());
        if let Some((_, url)) = endpoint(remote)
            && let Some(path) = url.strip_prefix(&format!("{host}/"))
            && project_name(path)
        {
            self.projects
                .entry(format!("{host}@{user}"))
                .or_default()
                .insert(path.to_owned());
        }
    }
}

const PROVIDERS: [&str; 3] = ["GitHub", "GitLab.com", "Self-hosted GitLab"];

fn provider(host: &str) -> usize {
    match host {
        GITHUB => 0,
        GITLAB => 1,
        _ => 2,
    }
}

fn host_field(ui: &mut Ui, store: &Accounts, index: usize, custom: &mut String) -> Option<String> {
    match index {
        0 => Some(GITHUB.to_owned()),
        1 => Some(GITLAB.to_owned()),
        _ => {
            ui.horizontal(|ui| {
                ui.colored_label(MUTED, "GitLab instance URL");
                if store.hosts.keys().any(|h| provider(h) == 2) {
                    ui.menu_button("Saved ▾", |ui| {
                        for known in store.hosts.keys().filter(|h| provider(h) == 2) {
                            if ui.selectable_label(known == custom, known).clicked() {
                                custom.clone_from(known);
                                ui.close();
                            }
                        }
                    });
                }
            });
            sheet::input(ui, custom, "https://git.team.example");
            let host = instance(custom);
            if host.is_none() {
                sheet::note(
                    ui,
                    "Use the HTTPS address of the GitLab installation, including its port or path.",
                );
            }
            host
        }
    }
}

fn dropdown(ui: &mut Ui, id: &str, label: &str, show: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 34.0;
        ui.style_mut().visuals.widgets.inactive.weak_bg_fill = CANVAS;
        ComboBox::from_id_salt(id)
            .selected_text(RichText::new(label).color(INK))
            .width(ui.available_width())
            .truncate()
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.spacing_mut().interact_size.y = 26.0;
                show(ui);
            })
            .response
            .on_hover_text(label);
    });
}

fn account_select(ui: &mut Ui, users: &[String], selected: &mut String, show_default: bool) {
    let label = |user: &str| {
        if user.is_empty() {
            "Choose account…".into()
        } else if show_default && users.first().is_some_and(|s| s == user) {
            format!("@{user} · Default")
        } else {
            format!("@{user}")
        }
    };
    dropdown(ui, "account", &label(selected), |ui| {
        for user in users {
            if ui
                .selectable_value(selected, user.clone(), label(user))
                .clicked()
            {
                ui.close();
            }
        }
    });
}

#[derive(Default)]
struct Add {
    provider: usize,
    custom: String,
    user: String,
    method: GitLabMethod,
    guide_open: bool,
    application_host: Option<String>,
    application_id: String,
    // Closing or switching sheets drops the sole owner and cancels the listener.
    lifetime: std::sync::Arc<()>,
    repository: bool,
    error: String,
    signing_in: Option<crate::Job<luxogit_core::hosting::SignIn>>,
    saving: Option<crate::Job<Connection>>,
}

enum AddReply {
    Wait,
    Cancel,
    Added(String, String),
}

impl Add {
    fn new(host: &str, repository: bool) -> Self {
        Self {
            provider: provider(host),
            custom: if provider(host) == 2 {
                host.into()
            } else {
                String::new()
            },
            repository,
            ..Default::default()
        }
    }

    fn show(&mut self, ui: &mut Ui, store: &mut Accounts) -> AddReply {
        if let Some(job) = &self.signing_in
            && let Some(result) = job.poll()
        {
            self.signing_in = None;
            match result {
                Ok(pending) => {
                    self.saving = Some(crate::Job::spawn(ui.ctx(), move || pending.save()))
                }
                Err(error) => self.error = error.to_string(),
            }
        }
        if self.signing_in.is_some() || self.saving.is_some() {
            let host = match self.provider {
                0 => GITHUB.into(),
                1 => GITLAB.into(),
                _ => self.custom.clone(),
            };
            let host = instance(&host).unwrap_or_default();
            if let Some(result) = self.saving.as_ref().and_then(crate::Job::poll) {
                self.saving = None;
                match result {
                    Ok(account) => {
                        let user = account.login().to_owned();
                        store.link(&host, &account);
                        return AddReply::Added(host, user);
                    }
                    Err(e) => self.error = e.to_string(),
                }
            } else if self.saving.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Saving connected account…");
                });
                return AddReply::Wait;
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Waiting for sign-in…");
                });
                sheet::path(ui, &host);
                ui.label(match self.gitlab_method() {
                    Some(GitLabMethod::Browser) => {
                        "Approve access in your browser, then return to LuXoGit."
                    }
                    Some(GitLabMethod::Token) => "Enter your token in Git Credential Manager.",
                    None => "Follow the prompts in your browser or Git Credential Manager.",
                });
                sheet::note(ui, "Closing this window discards the sign-in result.");
                if ui.button("Cancel").clicked() {
                    return AddReply::Cancel;
                }
                return AddReply::Wait;
            }
        }
        let (host, login, add_only) = sheet::body(ui, "account form", |ui| {
            let host = sheet::step(ui, 1, 2, |ui| self.details(ui, store));
            let name = self.user.trim().trim_start_matches('@');
            let existing = host.as_ref().and_then(|h| {
                store
                    .hosts
                    .get(h)?
                    .iter()
                    .find(|user| user.eq_ignore_ascii_case(name))
            });
            let login = existing.map_or(name, String::as_str).to_owned();
            self.sync_application(store, host.as_deref(), &login);
            sheet::step(ui, 2, 2, |ui| self.method_fields(ui));
            if !self.error.is_empty() {
                ui.colored_label(AMBER, &self.error);
                crate::setup::for_error(ui, &self.error);
            }
            let add_only = existing.is_none() && username_only(ui, host.is_some() && valid(&login));
            (host, login, add_only)
        });
        if add_only && let Some(host) = host {
            if store.add(&host, &login) {
                return AddReply::Added(host, login);
            }
            self.error = "This username is already linked on this host.".into();
            return AddReply::Wait;
        }
        let previous = host
            .as_ref()
            .and_then(|h| store.identity(h, &login))
            .map(|c| c.id());
        let method = self.gitlab_method();
        let browser = method == Some(GitLabMethod::Browser);
        let label = match (method, previous.is_some()) {
            (Some(GitLabMethod::Browser), _) => "Continue in browser…",
            (Some(GitLabMethod::Token), false) => "Sign in with token…",
            (Some(GitLabMethod::Token), true) => "Reconnect with token…",
            (None, false) => "Sign in…",
            (None, true) => "Reconnect…",
        };
        let enabled =
            host.is_some() && valid(&login) && (!browser || !self.application_id.trim().is_empty());
        match sheet::footer(ui, label, enabled, true) {
            Reply::Cancel => return AddReply::Cancel,
            Reply::Wait => return AddReply::Wait,
            Reply::Accept => (),
        }
        if let Some(host) = host {
            self.error.clear();
            let client = self.application_id.trim().to_owned();
            let lifetime = std::sync::Arc::downgrade(&self.lifetime);
            self.signing_in = Some(crate::Job::spawn(ui.ctx(), move || {
                if browser {
                    Connection::sign_in_gitlab(&host, &login, previous, &client, || {
                        lifetime.upgrade().is_none()
                    })
                } else {
                    Connection::sign_in(&host, &login, previous)
                }
            }));
        }
        AddReply::Wait
    }

    fn details(&mut self, ui: &mut Ui, store: &Accounts) -> Option<String> {
        sheet::step_heading(ui, "Account details");
        let host = ui
            .add_enabled_ui(!self.repository, |ui| {
                if ui.available_width() >= 365.0 {
                    if let Some(index) = sheet::sections(ui, self.provider, &PROVIDERS) {
                        self.provider = index;
                        self.error.clear();
                    }
                } else {
                    dropdown(ui, "provider", PROVIDERS[self.provider], |ui| {
                        for (i, p) in PROVIDERS.iter().enumerate() {
                            if ui.selectable_value(&mut self.provider, i, *p).clicked() {
                                self.error.clear();
                                ui.close();
                            }
                        }
                    });
                }
                host_field(ui, store, self.provider, &mut self.custom)
            })
            .inner;
        ui.colored_label(MUTED, "Username");
        if sheet::input(ui, &mut self.user, "alex").changed() {
            self.error.clear();
        }
        if !self.user.trim().is_empty() && !valid(self.user.trim().trim_start_matches('@')) {
            ui.colored_label(AMBER, "Enter a valid username.");
        }
        host
    }

    fn sync_application(&mut self, store: &Accounts, host: Option<&str>, name: &str) {
        if self.application_host.as_deref() != host {
            self.application_id = host
                .and_then(|h| {
                    store.gitlab_apps.get(&format!("{h}@{name}")).or_else(|| {
                        store
                            .hosts
                            .get(h)?
                            .iter()
                            .find_map(|user| store.gitlab_apps.get(&format!("{h}@{user}")))
                    })
                })
                .cloned()
                .unwrap_or_default();
            self.application_host = host.map(str::to_owned);
            self.error.clear();
        }
    }

    fn gitlab_method(&self) -> Option<GitLabMethod> {
        let index = self
            .application_host
            .as_deref()
            .map_or(self.provider, provider);
        (index == 2).then_some(self.method)
    }

    fn method_fields(&mut self, ui: &mut Ui) {
        let Some(method) = self.gitlab_method() else {
            let host = self.application_host.as_deref().unwrap_or(GITHUB);
            sheet::step_heading(ui, &format!("Sign in to {}", PROVIDERS[provider(host)]));
            ui.label("Follow the prompts in Git Credential Manager to verify this account.");
            sheet::note(
                ui,
                "Enter credentials only in your provider’s window or Git Credential Manager.",
            );
            return;
        };
        sheet::step_heading(ui, "Sign-in method");
        if let Some(selected) = method.tabs(ui) {
            self.method = selected;
            self.error.clear();
        }
        let (field, guide) = match self.method {
            GitLabMethod::Browser => ("Application ID", "Setup guide"),
            GitLabMethod::Token => ("No Application ID needed", "Token guide"),
        };
        sheet::pair(
            ui,
            276.0,
            |ui| {
                ui.colored_label(MUTED, field);
            },
            |ui| {
                if sheet::action(ui, guide).clicked() {
                    self.guide_open = true;
                }
            },
        );
        if self.method == GitLabMethod::Browser {
            if sheet::input(ui, &mut self.application_id, "Public GitLab Application ID").changed()
            {
                self.error.clear();
            }
            sheet::note(
                ui,
                "Use only the public ID. Keep the application secret private.",
            );
        } else {
            ui.label("Paste your token only in Git Credential Manager when it opens.");
        }
    }
}

fn username_only(ui: &mut Ui, enabled: bool) -> bool {
    let mut add = false;
    ui.add_space(10.0);
    Frame::new()
        .fill(PANEL)
        .corner_radius(7)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            sheet::pair(
                ui,
                434.0,
                |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        sheet::heading(ui, "Use Git’s existing credentials");
                        sheet::note(ui, "Save just the username without signing in.");
                    });
                },
                |ui| {
                    add = ui
                        .add_enabled_ui(enabled, |ui| sheet::action(ui, "Add account"))
                        .inner
                        .clicked();
                },
            );
        });
    add
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Section {
    #[default]
    Accounts,
    Repository,
    Cloning,
    Git,
    Merges,
    Updates,
    Layout,
}

#[derive(Default)]
pub struct Picker {
    pub open: bool,
    section: Section,
    parent: String,
    parent_error: bool,
    chosen: Option<(String, String)>,
    add: Option<Add>,
    remove: Option<(String, String)>,
    clone_host: Option<String>,
    added: Option<(String, String)>,
    picture: Option<Picture>,
    picture_status: String,
}

struct Picture {
    account: Connection,
    source: String,
    root: PathBuf,
    remote: String,
    job: Option<crate::Job<(String, Vec<u8>)>>,
}

#[cfg(test)]
impl Picker {
    pub(crate) fn failed_sign_in(&mut self, message: &'static str) {
        self.add.as_mut().unwrap().signing_in = Some(crate::Job::start(None, move || {
            Err(std::io::Error::other(message))
        }));
    }
}

fn badge(ui: &mut Ui, user: &str, index: usize) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
    let (fill, ink) = if index.is_multiple_of(2) {
        (
            Color32::from_rgb(32, 73, 92),
            Color32::from_rgb(166, 226, 252),
        )
    } else {
        (
            Color32::from_rgb(38, 67, 63),
            Color32::from_rgb(144, 234, 211),
        )
    };
    ui.painter().circle_filled(rect.center(), 15.0, fill);
    let initial = user.chars().next().unwrap_or('?').to_ascii_uppercase();
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        initial,
        bold(12.0),
        ink,
    );
}

impl Picker {
    fn profile_row(
        &mut self,
        ui: &mut Ui,
        host: &str,
        user: &str,
        i: usize,
        verified: bool,
        application: bool,
    ) -> bool {
        let mut preferred = false;
        let identity = |ui: &mut Ui| {
            badge(ui, user, i);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let name = format!("@{user}");
                ui.add(Label::new(RichText::new(&name).font(bold(14.0)).color(INK)).truncate())
                    .on_hover_text(name);
                if verified {
                    ui.label(RichText::new("✓ Verified").size(12.0).color(TEAL))
                        .on_hover_text("LuXoGit checks this login before HTTPS transfers.");
                } else {
                    sheet::note(ui, "Username only");
                }
            });
        };
        let mut actions = |ui: &mut Ui| {
            ui.spacing_mut().button_padding = vec2(7.0, 5.0);
            if ui
                .add(Button::new(RichText::new("Unlink").size(12.0).color(MUTED)).frame(false))
                .clicked()
            {
                self.remove = Some((host.to_owned(), user.to_owned()));
            }
            if sheet::action(
                ui,
                if verified {
                    "Reconnect…"
                } else {
                    "Sign in…"
                },
            )
            .clicked()
            {
                let mut add = Add::new(host, false);
                add.user = user.to_owned();
                if verified && provider(host) == 2 && !application {
                    add.method = GitLabMethod::Token;
                }
                self.add = Some(add);
            }
            if i == 0 {
                ui.label(RichText::new("Default").font(bold(12.0)).color(TEAL));
            } else if ui
                .add(
                    Button::new(RichText::new("Make default").size(12.0))
                        .fill(MENU)
                        .stroke(Stroke::NONE),
                )
                .clicked()
            {
                preferred = true;
            }
        };
        if ui.available_width() >= 410.0 {
            ui.horizontal(|ui| {
                ui.set_height(38.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    actions(ui);
                    ui.with_layout(Layout::left_to_right(Align::Center), identity);
                });
            });
        } else {
            ui.horizontal(identity);
            ui.with_layout(
                Layout::right_to_left(Align::Center).with_main_wrap(true),
                actions,
            );
        }

        preferred
    }

    fn profiles(&mut self, ui: &mut Ui, store: &mut Accounts) -> bool {
        sheet::body(ui, "linked accounts", |ui| {
            sheet::pair(
                ui,
                260.0,
                |ui| sheet::step_heading(ui, "Linked accounts"),
                |ui| {
                    if sheet::action(ui, "+ Add account").clicked() {
                        self.add = Some(Add::new(
                            self.clone_host.as_deref().unwrap_or(GITHUB),
                            false,
                        ));
                    }
                },
            );
            let mut hosts: Vec<_> = store
                .hosts
                .iter()
                .filter(|(_, users)| !users.is_empty())
                .map(|(h, _)| h.clone())
                .collect();
            hosts.sort_by_key(|h| provider(h));
            if hosts.is_empty() {
                sheet::panel(ui, |ui| {
                    sheet::heading(ui, "Connect your first account");
                    ui.label("Add a GitHub or GitLab account to browse projects and choose a push account.");
                });
                return;
            }
            sheet::note(
                ui,
                "Each server has its own default account for new clones.",
            );
            for host in hosts {
                ui.add_space(3.0);
                sheet::panel(ui, |ui| {
                    let users = store.hosts.get_mut(&host).unwrap();
                    let mut preferred = None;
                    ui.horizontal_wrapped(|ui| {
                        sheet::heading(ui, PROVIDERS[provider(&host)]);
                        if provider(&host) == 2 {
                            sheet::note(ui, &host);
                        }
                    });
                    for (i, user) in users.iter().enumerate() {
                        let key = format!("{host}@{user}");
                        ui.separator();
                        let selected = ui
                            .push_id((&host, user), |ui| {
                                self.profile_row(
                                    ui,
                                    &host,
                                    user,
                                    i,
                                    store.connected.contains_key(&key),
                                    store.gitlab_apps.contains_key(&key),
                                )
                            })
                            .inner;
                        if selected {
                            preferred = Some(i);
                        }
                    }
                    if let Some(i) = preferred {
                        let entry = users.remove(i);
                        users.insert(0, entry);
                    }
                });
            }
        });
        let done = if self.clone_host.is_some() {
            "Back to clone"
        } else {
            "Done"
        };
        sheet::footer(ui, done, true, false) == Reply::Accept
    }

    fn repository(
        &mut self,
        ui: &mut Ui,
        store: &mut Accounts,
        session: &crate::Session,
        hooks: &mut crate::hooks::Policies,
        pulls: &mut BTreeMap<PathBuf, crate::profile::PullPreference>,
        fast_forward_on_fetch: &mut BTreeSet<PathBuf>,
    ) -> bool {
        let result = sheet::body(ui, "repository account", |ui| {
            let enabled = self.repository_fields(ui, store, session);
            sheet::panel(ui, |ui| {
                use crate::profile::PullPreference::{Ask, Merge, Rebase};
                sheet::heading(ui, "When branches diverge on pull");
                let root = &session.repo.root;
                let selected = match pulls.get(root).copied().unwrap_or_default() {
                    Ask => 0,
                    Merge => 1,
                    Rebase => 2,
                };
                if let Some(index) =
                    sheet::sections(ui, selected, &["Ask every time", "Merge", "Rebase"])
                {
                    if index == 0 {
                        pulls.remove(root);
                    } else {
                        pulls.insert(root.clone(), if index == 1 { Merge } else { Rebase });
                    }
                }
                sheet::note(
                    ui,
                    "Saved for this repository. You can switch reviews before confirming. Fast-forwards follow your Git and Merges settings.",
                );
            });
            sheet::panel(ui, |ui| {
                let root = &session.repo.root;
                let mut enabled = fast_forward_on_fetch.contains(root);
                if sheet::toggle(ui, "Fast-forward branches on manual fetch", &mut enabled)
                    .changed()
                {
                    if enabled {
                        fast_forward_on_fetch.insert(root.clone());
                    } else {
                        fast_forward_on_fetch.remove(root);
                    }
                }
                sheet::note(
                    ui,
                    "Update branches strictly behind their upstream. Fetch can update files in a clean checkout when Pull immediately is on and Always preview merges is off. Other worktrees and scheduled fetches stay unchanged.",
                );
            });
            crate::hooks::settings(ui, &session.repo.root, hooks);
            enabled
        });
        let Some(enabled) = result else {
            return sheet::footer(ui, "Close", true, false) == Reply::Accept;
        };
        match sheet::footer(ui, "Save account", enabled, true) {
            Reply::Accept => {
                if let Some((_, selected)) = &self.chosen
                    && let Some(url) = session.sync.account_endpoint()
                {
                    store.assign(&session.repo.root, url, selected);
                }
                true
            }
            Reply::Cancel => true,
            Reply::Wait => false,
        }
    }

    fn repository_fields(
        &mut self,
        ui: &mut Ui,
        store: &Accounts,
        session: &crate::Session,
    ) -> Option<bool> {
        let root = &session.repo.root;
        let remote = session.sync.account_endpoint();
        sheet::panel(ui, |ui| {
            let item = |ui: &mut Ui, icon: &str, title: &str, path: &str| {
                ui.horizontal(|ui| {
                    let (tile, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                    crate::icons::paint(ui, icon, tile.center(), 20.0, TEAL);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        sheet::heading(ui, title);
                        sheet::path(ui, path);
                    });
                });
            };
            item(
                ui,
                "Folder",
                &root.file_name().unwrap_or_default().to_string_lossy(),
                &root.display().to_string(),
            );
            if let Some(url) = remote {
                ui.separator();
                item(
                    ui,
                    "Remote",
                    session.sync.account_remote_name().unwrap_or("Remote"),
                    url,
                );
            }
        });
        let Some((url, host)) = remote
            .filter(|_| session.sync.account_host().is_some())
            .and_then(|url| Some((url, store.host_for(url)?)))
        else {
            ui.add_space(6.0);
            sheet::step_heading(ui, "Push account");
            ui.label("Choose an HTTPS or SSH remote in this repository to set a push account.");
            return None;
        };
        let users = store.hosts.get(&host).map_or(&[][..], Vec::as_slice);
        if self.chosen.as_ref().is_none_or(|(h, _)| h != &host) {
            self.chosen = Some((
                host.clone(),
                store.selection(root, url).0.unwrap_or_default(),
            ));
        }
        let selected = &mut self.chosen.as_mut().unwrap().1;
        if !users.contains(selected) {
            selected.clear();
        }
        ui.add_space(6.0);
        sheet::pair(
            ui,
            260.0,
            |ui| sheet::step_heading(ui, "Push account"),
            |ui| {
                if sheet::action(ui, "Add account…").clicked() {
                    self.add = Some(Add::new(&host, true));
                }
            },
        );
        if !users.is_empty() {
            account_select(ui, users, selected, false);
        } else {
            sheet::note(
                ui,
                "Add an account on this server to choose a push account.",
            );
            return None;
        }
        sheet::note(
            ui,
            "Used for Push and Commit & Push in this repository. Your commit author and clone defaults stay the same.",
        );
        let connected = store.connection(url, Some(selected));
        let invalid = connected
            .as_ref()
            .is_some_and(|c| !c.matches(url, Some(selected)));
        if invalid {
            self.picture = None;
            self.picture_status.clear();
            ui.colored_label(AMBER,"The HTTPS address does not match this account’s instance and project format. Check the remote URL.");
        } else if let Some(connection) = connected {
            let remote = session.sync.account_remote_name().unwrap_or("origin");
            ui.colored_label(TEAL, "✓ Verified for HTTPS transfers");
            if self.picture.as_ref().is_some_and(|p| {
                p.source != url || p.remote != remote || p.account != connection || p.root != *root
            }) {
                self.picture = None;
                self.picture_status.clear();
            }
            if let Some(picture) = &mut self.picture
                && let Some(result) = picture.job.as_ref().and_then(crate::Job::poll)
            {
                self.picture_status = match result {
                    Ok((owner, bytes)) => match crate::history::owners::import(
                        ui.ctx(),
                        root,
                        remote,
                        url,
                        &owner,
                        bytes,
                    ) {
                        Ok(()) => format!("Owner · {owner}"),
                        Err(e) => e,
                    },
                    Err(error) => error.to_string(),
                };
                picture.job = None;
            }
            ui.horizontal_wrapped(|ui| {
                if self.picture.as_ref().is_some_and(|p| p.job.is_some()) {
                    ui.spinner();
                    ui.label("Looking up repository owner…");
                } else if sheet::action(ui, "Load owner picture")
                    .on_hover_text("Check the project owner and download its public image")
                    .clicked()
                {
                    let endpoint = url.to_owned();
                    let login = connection.clone();
                    self.picture_status.clear();
                    self.picture = Some(Picture {
                        account: connection,
                        source: url.to_owned(),
                        root: root.clone(),
                        remote: remote.into(),
                        job: Some(crate::Job::spawn(ui.ctx(), move || {
                            login.owner_image(&endpoint)
                        })),
                    });
                }
                if !self.picture_status.is_empty() {
                    ui.colored_label(MUTED, &self.picture_status);
                }
            });
        } else {
            self.picture = None;
            self.picture_status.clear();
            if selected.is_empty() {
                return Some(false);
            }
            sheet::note(
                ui,
                if url.starts_with("https://") {
                    "Git supplies the credentials. Verify the expected login when you push."
                } else {
                    "The account is the expected identity. Your SSH key determines the actual login."
                },
            );
        }

        Some(!selected.is_empty() && !invalid)
    }

    fn cloning(&mut self, ui: &mut Ui, default: &mut Option<PathBuf>) -> bool {
        sheet::body(ui, "clone folder", |ui| {
            sheet::step_heading(ui, "Default parent folder");
            ui.label("Choose where LuXoGit puts new repositories.");
            sheet::panel(ui, |ui| {
                if sheet::parent(ui, &mut self.parent) {
                    self.parent_error = false;
                }
                if !Path::new(&self.parent).is_absolute() || self.parent_error {
                    ui.colored_label(AMBER, "Choose an existing folder with an absolute path.");
                } else {
                    sheet::note(ui, "You can pick a different folder each time you clone.");
                }
            });
            sheet::note(ui, "Existing repositories stay where they are.");
        });
        let parent = Path::new(&self.parent);
        match sheet::footer(ui, "Save default", parent.is_absolute(), true) {
            Reply::Accept if parent.is_dir() => {
                *default = Some(parent.to_owned());
                true
            }
            Reply::Accept => {
                self.parent_error = true;
                false
            }
            Reply::Cancel => true,
            Reply::Wait => false,
        }
    }

    fn confirmations(ui: &mut Ui, fetch: &mut bool, pull: &mut bool, push: &mut bool) -> bool {
        sheet::body(ui, "git confirmations", |ui| {
            sheet::step_heading(ui, "Confirmations");
            sheet::panel(ui, |ui| {
                sheet::toggle(ui, "Fetch immediately", fetch);
                sheet::note(
                    ui,
                    "Skip review when there is one remote and the account is known.",
                );
            });
            sheet::panel(ui, |ui| {
                sheet::toggle(ui, "Pull immediately", pull);
                sheet::note(
                    ui,
                    "Fast-forward the tracked branch when safe. Diverged branches and blocked updates still open for review. Always preview merges takes precedence.",
                );
            });
            sheet::panel(ui, |ui| {
                sheet::toggle(ui, "Push immediately", push);
                sheet::note(
                    ui,
                    "Skip review for a fully visible tracked branch on a local remote or with a verified HTTPS account.",
                );
            });
            sheet::shortcut(
                ui,
                "Shift",
                "Hold while clicking Pull or Push to review once.",
            );
        });
        sheet::footer(ui, "Done", true, false) == Reply::Accept
    }

    fn merges(ui: &mut Ui, preview: &mut bool) -> bool {
        sheet::body(ui, "merge behavior", |ui| {
            sheet::step_heading(ui, "Merge behavior");
            sheet::panel(ui, |ui| {
                sheet::toggle(ui, "Always preview merges", preview);
                ui.label(if *preview {
                    "Review each merge before applying it to the checked-out branch."
                } else {
                    "Clean merges and fast-forwards apply immediately to the checked-out branch."
                });
            });
            if !*preview {
                sheet::shortcut(ui, "Shift", "Hold while choosing Merge to preview it once.");
            }
            sheet::note(
                ui,
                "Conflicts and blocked merges always open for review. Switching branches is a separate action.",
            );
        });
        sheet::footer(ui, "Done", true, false) == Reply::Accept
    }
}

impl App {
    pub fn manage_accounts(&mut self, repository: bool) {
        self.accounts = Picker {
            open: true,
            section: if repository && !self.tabs.is_empty() {
                Section::Repository
            } else {
                Section::Accounts
            },
            parent: crate::clone::default_parent(self.settings.view.clone_parent.as_deref()),
            ..Default::default()
        };
    }

    pub fn clone_settings(&mut self) {
        self.manage_accounts(false);
        self.accounts.section = Section::Cloning;
    }

    pub fn update_button(&mut self, ui: &mut Ui) {
        let label = if self.updates.notify() {
            RichText::new("Update available").color(TEAL).strong()
        } else {
            RichText::new("Updates…").color(MUTED)
        };
        if ui.button(label).clicked() {
            self.manage_accounts(false);
            self.accounts.section = Section::Updates;
        }
    }

    pub fn clone_accounts(&mut self, host: String, add: bool) {
        self.manage_accounts(false);
        self.accounts.add = add.then(|| Add::new(&host, false));
        self.accounts.clone_host = Some(host);
    }

    pub fn account_dialog(&mut self, ctx: &Context) {
        let picker = &mut self.accounts;
        if !picker.open {
            return;
        }
        if let Some(add) = &mut picker.add
            && add.guide_open
        {
            add.guide_open = add.method.guide(ctx, add.application_host.as_deref());
            return;
        }
        let store = &mut self.settings.view.accounts;
        let default = &mut self.settings.view.clone_parent;
        let repository = self
            .tabs
            .get(self.active)
            .filter(|_| picker.clone_host.is_none());
        let mut done = false;
        let mut layout = false;
        let title = picker
            .remove
            .as_ref()
            .map(|(_, user)| format!("Unlink @{user}?"))
            .unwrap_or_else(|| "Settings".into());
        let dismissed = if let Some(add) = &mut picker.add {
            let modal = sheet::modal(ctx, Id::new("sign in")).show(ctx, |ui| {
                let close = sheet::account_header(
                    ui,
                    "Connect an account",
                    "Browse projects and verify your login.",
                );
                ui.add_space(12.0);
                (close, add.show(ui, store))
            });
            let dismissed = modal.should_close() || modal.inner.0;
            match modal.inner.1 {
                AddReply::Wait => (),
                AddReply::Cancel => picker.add = None,
                AddReply::Added(host, user) => {
                    if add.repository {
                        picker.chosen = Some((host, user));
                    } else if picker.clone_host.is_some() {
                        picker.added = Some((host, user));
                        done = true;
                    }
                    picker.add = None;
                }
            }
            dismissed
        } else {
            let modal = sheet::modal(ctx, Id::new("account preferences")).show(ctx, |ui| {
                if let Some((host, user)) = &picker.remove {
                    let close = sheet::settings_header(ui, "Remote", &title, host);
                    ui.add_space(8.0);
                    sheet::body(ui, "unlink", |ui| {
                        sheet::panel(ui, |ui| {
                            sheet::heading(ui, "What LuXoGit will remove");
                            ui.label("The linked username and its cached project list.");
                            ui.separator();
                            sheet::heading(ui, "What stays on this computer");
                            ui.label("Repositories, remotes and saved Git credentials.");
                        });
                        sheet::note(
                            ui,
                            "To revoke access, remove LuXoGit in your provider’s settings.",
                        );
                    });
                    let reply = sheet::footer(ui, "Unlink", true, true);
                    if reply == Reply::Accept {
                        store.unlink(host, user);
                    }
                    if reply != Reply::Wait {
                        picker.remove = None;
                    }
                    return close;
                }
                let close = sheet::settings_header(
                    ui,
                    "Tools",
                    "Settings",
                    "Manage accounts, repositories and application settings.",
                );
                ui.add_space(8.0);
                let pages = if repository.is_some() {
                    &[
                        Section::Accounts,
                        Section::Repository,
                        Section::Cloning,
                        Section::Git,
                        Section::Merges,
                        Section::Updates,
                        Section::Layout,
                    ][..]
                } else {
                    &[
                        Section::Accounts,
                        Section::Cloning,
                        Section::Git,
                        Section::Merges,
                        Section::Updates,
                    ][..]
                };
                let titles = if repository.is_some() {
                    &[
                        "Accounts",
                        "Repository",
                        "Cloning",
                        "Git",
                        "Merges",
                        "Updates",
                        "Layout ↗",
                    ][..]
                } else {
                    &["Accounts", "Cloning", "Git", "Merges", "Updates"][..]
                };
                let selected = pages
                    .iter()
                    .position(|p| *p == picker.section)
                    .unwrap_or_default();
                if let Some(i) = sheet::sections(ui, selected, titles) {
                    picker.section = pages[i];
                    picker.add = None;
                }

                done = match picker.section {
                    Section::Accounts => picker.profiles(ui, store),
                    Section::Repository => repository.is_none_or(|session| {
                        picker.repository(
                            ui,
                            store,
                            session,
                            &mut self.settings.view.git_hooks,
                            &mut self.settings.view.pull_preferences,
                            &mut self.settings.view.fast_forward_on_fetch,
                        )
                    }),
                    Section::Cloning => picker.cloning(ui, default),
                    Section::Git => Picker::confirmations(
                        ui,
                        &mut self.settings.view.fetch_immediately,
                        &mut self.settings.view.pull_immediately,
                        &mut self.settings.view.push_immediately,
                    ),
                    Section::Merges => {
                        Picker::merges(ui, &mut self.settings.view.always_preview_merges)
                    }
                    Section::Updates => self.updates.panel(ui),
                    Section::Layout => {
                        layout = true;
                        true
                    }
                };
                close
            });
            modal.inner || modal.should_close()
        };
        if dismissed || done {
            picker.open = false;
            picker.add = None;
            picker.picture = None;
            if picker.clone_host.is_some() {
                self.clone.resume(picker.added.take(), default.as_deref());
            }
            if layout {
                self.settings.open_columns();
            }
            ctx.request_repaint();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gitlab_registration_is_remembered_per_account_without_storing_tokens() {
        let host = "https://git.example/work";
        let url = "https://git.example/work/a/b.git";
        let login = Connection::from_profile(host, "sam", 12).unwrap();
        let mut store = Accounts::default();
        store.link(
            host,
            &login.clone().with_gitlab_application("public-id").unwrap(),
        );
        let json = serde_json::to_string(&store).unwrap();
        assert!(json.contains("public-id"));
        for secret in ["access_token", "refresh_token", "password", "client_secret"] {
            assert!(!json.contains(secret));
        }
        let mut restored: Accounts = serde_json::from_str(&json).unwrap();
        assert_eq!(
            restored
                .connection(url, Some("sam"))
                .unwrap()
                .application_id(),
            Some("public-id")
        );
        assert!(
            restored
                .connection("https://git.example/other/a/b.git", Some("sam"))
                .is_none()
        );
        restored.link(host, &login);
        assert!(
            restored
                .connection(url, Some("sam"))
                .unwrap()
                .application_id()
                .is_none()
        );
        assert!(
            !serde_json::to_string(&restored)
                .unwrap()
                .contains("public-id")
        );
        store.unlink(host, "sam");
        assert!(store.gitlab_apps.is_empty());
    }

    #[test]
    fn stable_provider_ids_are_bound_to_instances_and_clear_on_unlink() {
        let mut store = Accounts::default();
        let host = "https://git.example:8443/work";
        let url = "https://git.example:8443/work/engineering/tools/Compass.git";
        let dir = Path::new("one");
        assert!(store.add(host, "alex"));
        store.assign(dir, url, "alex");
        assert!(store.connection(url, Some("alex")).is_none());
        store.connected.insert(format!("{host}@alex"), 79);
        let write = serde_json::to_string(&store).unwrap();
        assert!(!write.contains("password"));
        let mut store: Accounts = serde_json::from_str(&write).unwrap();
        let account = store.connection(url, Some("alex")).unwrap();
        assert_eq!(account.id(), 79);
        assert!(account.matches(
            "https://Git.Example:8443/work/engineering/tools/Compass.git",
            Some("alex")
        ));
        assert!(!account.matches(
            "https://git.example:8443/WORK/engineering/tools/Compass.git",
            Some("alex")
        ));
        assert_eq!(store.selection(dir, url), (Some("alex".into()), true));
        let other = "https://git.example:8443/work/another/Compass.git";
        assert_eq!(store.selection(dir, other), (None, true));
        store.assign(dir, other, "alex");
        assert_eq!(store.selection(dir, url), (None, true));
        assert_eq!(store.selection(dir, other), (Some("alex".into()), true));
        assert!(account.matches(url, Some("alex")));
        assert!(
            store
                .connection(
                    "https://git.example:8443/other/engineering/Compass",
                    Some("alex")
                )
                .is_none()
        );
        assert!(
            store
                .connection(
                    "ssh://git@git.example:8443/work/engineering/Compass",
                    Some("alex")
                )
                .is_none()
        );
        assert!(store.connection(url, Some("sam")).is_none());
        assert!(store.connection(url, None).is_none());
        store.unlink(host, "alex");
        assert!(store.connection(url, Some("alex")).is_none());
        assert_eq!(store.selection(dir, url), (None, true));
        assert!(store.projects.is_empty() && store.connected.is_empty());
    }

    #[test]
    fn exact_instance_and_checkout_control_identity() {
        let mut accounts = Accounts::default();
        let host = "https://git.example:8443/work";
        let url = "https://git.example:8443/work/team/nested/project.git";
        let p = Path::new("first");
        assert!(accounts.add(host, "alex"));
        assert!(!accounts.add(host, "Alex"));
        assert!(accounts.add(host, "lee"));
        assert_eq!(accounts.selection(p, url), (None, true));
        accounts.assign(p, url, "lee");
        assert_eq!(accounts.selection(p, url), (Some("lee".into()), true));
        assert_eq!(accounts.selection(Path::new("other"), url), (None, true));
        assert_eq!(
            accounts.selection(p, "https://git.example:8443/workshop/user/p.git"),
            (None, false)
        );
        assert_eq!(
            accounts.selection(p, "https://git.example/work/user/p.git"),
            (None, false)
        );
        assert!(accounts.projects[&format!("{host}@lee")].contains("team/nested/project"));
        let mut accounts: Accounts =
            serde_json::from_str(&serde_json::to_string(&accounts).unwrap()).unwrap();
        accounts.unlink(host, "lee");
        assert_eq!(accounts.selection(p, url), (None, true));
        assert_eq!(accounts.hosts[host], ["alex"]);
        accounts.unlink(host, "alex");
        assert_eq!(accounts.selection(p, url), (None, true));
    }
    #[test]
    fn ssh_address_and_hosted_account_match_without_implicit_default() {
        let mut accounts = Accounts::default();
        let root = Path::new("checkout");
        let remote = "git@github.com:org/project.git";
        accounts.add(GITHUB, "test-user");
        assert_eq!(accounts.selection(root, remote), (None, true));
        accounts.assign(root, remote, "test-user");
        assert_eq!(
            accounts.selection(root, "https://github.com/org/project.git"),
            (Some("test-user".into()), true)
        );
        for value in [
            "https://user:password@git.example",
            "http://git.example",
            "https://host/../group",
            "https://host:99999",
            "https://host?token=bad",
        ] {
            assert!(instance(value).is_none());
        }
    }
}
