//! Public account names and project paths only. Login remains with Git and
//! the provider CLI. A default for new clones never selects a push account.
mod browser;
pub(super) mod sheet;
use crate::{App, theme::*};
pub use browser::Browser;
use eframe::egui::*;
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
    checkouts: BTreeMap<PathBuf, BTreeMap<String, String>>,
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
        for accounts in self.checkouts.values_mut() {
            if accounts.get(host).is_some_and(|u| u == user) {
                accounts.remove(host);
            }
        }
        self.projects.remove(&format!("{host}@{user}"));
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
    repository: bool,
    error: String,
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
        sheet::heading(ui, "Account details");
        ui.colored_label(MUTED, "Provider");
        let host = ui
            .add_enabled_ui(!self.repository, |ui| {
                dropdown(ui, "provider", PROVIDERS[self.provider], |ui| {
                    for (i, p) in PROVIDERS.iter().enumerate() {
                        if ui.selectable_value(&mut self.provider, i, *p).clicked() {
                            self.error.clear();
                            ui.close();
                        }
                    }
                });
                host_field(ui, store, self.provider, &mut self.custom)
            })
            .inner;
        ui.colored_label(MUTED, "Username");
        if sheet::input(ui, &mut self.user, "alex").changed() {
            self.error.clear();
        }
        sheet::note(
            ui,
            "This saves the expected username on this computer. Git uses its existing credentials or SSH key. Never enter a password or token.",
        );
        if !self.error.is_empty() {
            ui.colored_label(AMBER, &self.error);
        }
        let name = self.user.trim().trim_start_matches('@');
        match sheet::footer(ui, "Add account", host.is_some() && !name.is_empty(), true) {
            Reply::Accept => {
                let Some(host) = host else {
                    return AddReply::Wait;
                };
                if !valid(name) {
                    self.error = "Enter a valid username.".into();
                } else if store.add(&host, name) {
                    return AddReply::Added(host, name.into());
                } else {
                    self.error = "This username is already linked on this host.".into();
                }
            }
            Reply::Cancel => return AddReply::Cancel,
            Reply::Wait => (),
        }
        AddReply::Wait
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Section {
    #[default]
    Accounts,
    Repository,
    Cloning,
    Merges,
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
}

fn badge(ui: &mut Ui, user: &str, index: usize) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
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
    ui.painter().circle_filled(rect.center(), 12.0, fill);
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
    fn profiles(&mut self, ui: &mut Ui, store: &mut Accounts) -> bool {
        ui.horizontal(|ui| {
            sheet::heading(ui, "Linked accounts");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if sheet::action(ui, "+ Add account").clicked() {
                    self.add = Some(Add::new(
                        self.clone_host.as_deref().unwrap_or(GITHUB),
                        false,
                    ));
                }
            });
        });
        let mut hosts: Vec<_> = store
            .hosts
            .iter()
            .filter(|(_, users)| !users.is_empty())
            .map(|(h, _)| h.clone())
            .collect();
        hosts.sort_by_key(|h| provider(h));
        if hosts.is_empty() {
            ui.add_space(6.0);
            sheet::note(
                ui,
                "Add a GitHub, GitLab.com or self-hosted GitLab username to browse projects and choose a push account.",
            );
        }
        for host in hosts {
            ui.add_space(3.0);
            ui.separator();
            ui.add_space(2.0);
            sheet::heading(ui, PROVIDERS[provider(&host)]);
            if provider(&host) == 2 {
                sheet::path(ui, &host);
            }
            let users = store.hosts.get_mut(&host).unwrap();
            let mut preferred = None;
            for (i, user) in users.iter().enumerate() {
                ui.push_id((&host, user), |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(32.0);
                        badge(ui, user, i);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().button_padding = vec2(7.0, 5.0);
                            if ui
                                .add(
                                    Button::new(RichText::new("Unlink").size(12.0).color(MUTED))
                                        .frame(false),
                                )
                                .clicked()
                            {
                                self.remove = Some((host.clone(), user.clone()));
                            }
                            if i == 0 {
                                ui.label(RichText::new("Default").size(12.0).color(TEAL));
                            } else if ui
                                .add(
                                    Button::new(RichText::new("Make default").size(12.0))
                                        .fill(Color32::from_rgb(44, 52, 64))
                                        .stroke(Stroke::NONE),
                                )
                                .clicked()
                            {
                                preferred = Some(i);
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                let label = format!("@{user}");
                                ui.add(
                                    Label::new(RichText::new(&label).font(bold(13.0))).truncate(),
                                )
                                .on_hover_text(label);
                            });
                        });
                    });
                });
            }
            if let Some(i) = preferred {
                let entry = users.remove(i);
                users.insert(0, entry);
            }
        }
        ui.add_space(7.0);
        sheet::note(
            ui,
            "Each host has its own default for new clones. Git handles sign-in on this computer.",
        );
        sheet::footer(
            ui,
            if self.clone_host.is_some() {
                "Back to clone"
            } else {
                "Done"
            },
            true,
            false,
        ) == Reply::Accept
    }

    fn repository(&mut self, ui: &mut Ui, store: &mut Accounts, session: &crate::Session) -> bool {
        let root = &session.repo.root;
        sheet::heading(ui, &root.file_name().unwrap_or_default().to_string_lossy());
        sheet::path(ui, &root.display().to_string());
        ui.add_space(8.0);
        let remote = session.sync.account_endpoint();
        if let Some(url) = remote {
            let remote_name = session.sync.account_remote_name().unwrap_or("Remote");
            if store
                .host_for(url)
                .is_none_or(|h| provider(&h) == 2 && !store.hosts.contains_key(&h))
            {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    crate::icons::paint(ui, "Remote", rect.center(), 16.0, MUTED);
                    sheet::heading(ui, remote_name);
                });
            } else {
                sheet::heading(ui, remote_name);
            }
            sheet::path(ui, url);
        }
        let Some((url, host)) = remote
            .filter(|_| session.sync.account_host().is_some())
            .and_then(|url| Some((url, store.host_for(url)?)))
        else {
            sheet::note(
                ui,
                "Choose an HTTPS or SSH remote in this repository to set a push account.",
            );
            return sheet::footer(ui, "Close", true, false) == Reply::Accept;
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
        ui.add_space(7.0);
        if !users.is_empty() {
            ui.colored_label(MUTED, "Push account");
            account_select(ui, users, selected, false);
        }
        if sheet::action(ui, "Add account…").clicked() {
            self.add = Some(Add::new(&host, true));
        }
        ui.add_space(5.0);
        sheet::note(
            ui,
            "This choice applies to Push and Commit & Push here. Your commit author and the default for new clones stay the same.",
        );
        sheet::note(
            ui,
            if url.starts_with("https://") {
                "Git supplies the credentials. Verify the expected login when you push."
            } else {
                "The account is the expected identity. Your SSH key determines the actual login."
            },
        );
        if users.is_empty() {
            return sheet::footer(ui, "Close", true, false) == Reply::Accept;
        }
        match sheet::footer(ui, "Save account", !selected.is_empty(), true) {
            Reply::Accept => {
                store.assign(root, url, selected);
                true
            }
            Reply::Cancel => true,
            Reply::Wait => false,
        }
    }

    fn cloning(&mut self, ui: &mut Ui, default: &mut Option<PathBuf>) -> bool {
        ui.colored_label(MUTED, "Default parent folder");
        if sheet::parent(ui, &mut self.parent) {
            self.parent_error = false;
        }
        sheet::note(
            ui,
            "New clones start here. You can choose a different location for each clone. Existing checkouts stay where they are.",
        );
        let parent = Path::new(&self.parent);
        if !parent.is_absolute() || self.parent_error {
            ui.colored_label(AMBER, "Choose an existing folder with an absolute path.");
        }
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
        let dismissed = sheet::show(
            ctx,
            "account preferences",
            "LuXoGit · Preferences",
            &title,
            |ui| {
                if let Some((host, user)) = &picker.remove {
                    sheet::path(ui, host);
                    sheet::note(
                        ui,
                        "This removes the saved account and its project list from LuXoGit. Your local repositories, remotes and Git credentials stay in place.",
                    );
                    match sheet::footer(ui, "Unlink", true, true) {
                        Reply::Accept => {
                            store.unlink(host, user);
                            picker.remove = None;
                        }
                        Reply::Cancel => picker.remove = None,
                        Reply::Wait => (),
                    }
                    return;
                }
                let pages = if repository.is_some() {
                    &[
                        Section::Accounts,
                        Section::Repository,
                        Section::Cloning,
                        Section::Merges,
                        Section::Layout,
                    ][..]
                } else {
                    &[Section::Accounts, Section::Cloning, Section::Merges][..]
                };
                let titles = if repository.is_some() {
                    &["Accounts", "Repository", "Cloning", "Merges", "Layout ↗"][..]
                } else {
                    &["Accounts", "Cloning", "Merges"][..]
                };
                let selected = pages
                    .iter()
                    .position(|p| *p == picker.section)
                    .unwrap_or_default();
                if let Some(i) = sheet::sections(ui, selected, titles) {
                    picker.section = pages[i];
                    picker.add = None;
                }
                if let Some(add) = &mut picker.add {
                    match add.show(ui, store) {
                        AddReply::Wait => return,
                        AddReply::Cancel => (),
                        AddReply::Added(host, user) => {
                            if add.repository {
                                picker.chosen = Some((host, user));
                            } else if picker.clone_host.is_some() {
                                picker.added = Some((host, user));
                                done = true;
                            }
                        }
                    }
                    picker.add = None;
                    return;
                }
                done = match picker.section {
                    Section::Accounts => picker.profiles(ui, store),
                    Section::Repository => {
                        repository.is_none_or(|session| picker.repository(ui, store, session))
                    }
                    Section::Cloning => picker.cloning(ui, default),
                    Section::Merges => {
                        sheet::heading(ui, "Merge behavior");
                        ui.checkbox(
                            &mut self.settings.view.always_preview_merges,
                            "Always preview merges",
                        );
                        sheet::note(
                            ui,
                            "When off, choosing Merge immediately applies a clean merge or fast-forward into the checked-out branch. Hold Shift while choosing Merge to preview it once.",
                        );
                        ui.add_space(6.);
                        sheet::note(
                            ui,
                            "Conflicts and other blocked merges always open for review. Switching branches still requires a separate action.",
                        );
                        sheet::footer(ui, "Done", true, false) == Reply::Accept
                    }
                    Section::Layout => {
                        layout = true;
                        true
                    }
                };
            },
        );
        if dismissed || done {
            picker.open = false;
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
