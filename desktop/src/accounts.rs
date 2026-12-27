//! Public account names and project paths only. Login remains with Git and
//! the provider CLI. A default for new clones never selects a push account.
use crate::{App, Job, theme::*};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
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

#[derive(Default)]
pub struct Browser {
    provider: usize,
    custom: String,
    host: String,
    user: String,
    new_user: String,
    remove: Option<String>,
    message: String,
    selected: String,
    path: String,
    filter: String,
    fetch: Option<Job<Vec<String>>>,
}

impl Browser {
    fn change(&mut self, host: &str, user: &str) {
        if self.host != host || self.user != user {
            self.host = host.to_owned();
            self.user = user.to_owned();
            self.selected.clear();
            self.fetch = None;
            self.path.clear();
            self.filter.clear();
            self.remove = None;
            self.message.clear();
        }
    }
    fn profiles(
        &mut self,
        ui: &mut Ui,
        store: &mut Accounts,
        fixed: Option<&str>,
    ) -> Option<String> {
        let host = if let Some(host) = fixed {
            ui.label(RichText::new(host).color(TEAL));
            host.to_owned()
        } else {
            ui.horizontal_wrapped(|ui| {
                for (i, title) in ["GitHub", "GitLab.com", "Self-hosted GitLab"]
                    .iter()
                    .enumerate()
                {
                    ui.selectable_value(&mut self.provider, i, *title);
                }
            });
            match self.provider {
                0 => GITHUB.into(),
                1 => GITLAB.into(),
                _ => {
                    ui.add(
                        TextEdit::singleline(&mut self.custom)
                            .hint_text("https://git.team.example:8443/gitlab")
                            .desired_width(f32::INFINITY),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for known in store
                            .hosts
                            .keys()
                            .filter(|s| !matches!(s.as_str(), GITHUB | GITLAB))
                        {
                            if ui.small_button(known).clicked() {
                                self.custom = known.clone();
                            }
                        }
                    });
                    let Some(url) = instance(&self.custom) else {
                        ui.colored_label(
                            AMBER,
                            "Enter the HTTPS instance address, including any installation path.",
                        );
                        self.change("", "");
                        return None;
                    };
                    url
                }
            }
        };
        let users = store.hosts.get(&host).cloned().unwrap_or_default();
        if self.host != host || !users.contains(&self.user) {
            self.change(&host, users.first().map_or("", String::as_str));
        }
        for (index, user) in users.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                let label = format!("@{user}{}", if index == 0 { "   ·   Default" } else { "" });
                if ui.selectable_label(self.user == *user, label).clicked() {
                    self.change(&host, user);
                }
                if index != 0 && ui.small_button("Make default").clicked() {
                    let list = store.hosts.get_mut(&host).unwrap();
                    let entry = list.remove(index);
                    list.insert(0, entry);
                }
                if ui.small_button("Unlink…").clicked() {
                    self.remove = Some(user.clone());
                }
            });
        }
        if let Some(user) = self.remove.clone() {
            ui.colored_label(
                AMBER,
                format!(
                    "Unlink @{user} here? Existing remotes and saved Git credentials stay in place."
                ),
            );
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    self.remove = None;
                }
                if ui.button("Unlink").clicked() {
                    store.unlink(&host, &user);
                    self.change("", "");
                    self.remove = None;
                }
            });
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.new_user)
                    .hint_text("Account username")
                    .desired_width(200.0),
            );
            if ui.button("Add account").clicked() {
                let name = self.new_user.trim().trim_start_matches('@').to_owned();
                if store.add(&host, &name) {
                    self.change(&host, &name);
                    self.new_user.clear();
                } else {
                    self.message = "Use a valid username that isn’t listed on this host.".into();
                }
            }
        });
        if !self.message.is_empty() {
            ui.colored_label(AMBER, &self.message);
        }
        ui.small("A profile records your expected login. Git still uses your computer’s credentials or SSH key. Never enter a password or token here.");
        (!self.user.is_empty()).then(|| self.user.clone())
    }
    pub fn show(&mut self, ui: &mut Ui, store: &mut Accounts) -> Option<(String, String)> {
        let user = self.profiles(ui, store, None)?;
        let host = self.host.clone();
        let key = format!("{host}@{user}");
        let projects = store.projects.entry(key).or_default();
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.fetch.is_none(), Button::new("Load projects"))
                .on_hover_text("Use the matching signed-in gh or glab account")
                .clicked()
            {
                let (h, u) = (host.clone(), user.clone());
                self.message.clear();
                self.fetch = Some(Job::spawn(ui.ctx(), move || {
                    crate::projects::discover(&h, &u)
                }));
            }
            if self.fetch.is_some() {
                ui.spinner();
            }
            ui.add(
                TextEdit::singleline(&mut self.filter)
                    .hint_text("Find project")
                    .desired_width(180.0),
            );
        });
        if let Some(result) = self.fetch.as_ref().and_then(Job::poll) {
            self.fetch = None;
            match result {
                Ok(paths) => projects.extend(paths.into_iter().filter(|p| project_name(p))),
                Err(e) => self.message = e.to_string(),
            }
            ui.ctx().request_repaint();
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.path)
                    .desired_width(220.0)
                    .hint_text("group/subgroup/project"),
            );
            if ui.button("Add project").clicked() {
                let path = self.path.trim().trim_end_matches(".git");
                if project_name(path) {
                    self.selected = path.to_owned();
                    projects.insert(self.selected.clone());
                    self.path.clear();
                    self.message.clear();
                } else {
                    self.message = "Enter a project with its full namespace.".into();
                }
            }
        });
        let filter = self.filter.to_lowercase();
        ScrollArea::vertical()
            .id_salt("projects")
            .max_height(105.0)
            .show(ui, |ui| {
                for project in projects
                    .iter()
                    .filter(|p| p.to_lowercase().contains(&filter))
                {
                    ui.selectable_value(&mut self.selected, project.clone(), project);
                }
            });
        (project_name(&self.selected) && projects.contains(&self.selected))
            .then(|| (format!("{host}/{}.git", self.selected), user))
    }
}
#[derive(Default)]
pub struct Picker {
    pub open: bool,
    browser: Browser,
    target: Option<(PathBuf, String)>,
}

impl App {
    pub fn manage_accounts(&mut self, repository: bool) {
        let target = self
            .tabs
            .get(self.active)
            .filter(|_| repository)
            .and_then(|tab| {
                let endpoint = tab.sync.account_endpoint()?;
                tab.sync.account_host()?;
                Some((tab.repo.root.clone(), endpoint.to_owned()))
            });
        if repository && target.is_none() {
            self.error = Some("Choose an HTTPS or SSH remote in this repository first.".into());
            return;
        }
        let mut browser = Browser::default();
        if let Some((root, url)) = &target {
            let store = &self.settings.view.accounts;
            if let Some(host) = store.host_for(url) {
                let (user, _) = store.selection(root, url);
                if let Some(user) = user {
                    browser.change(&host, &user);
                }
            }
        }
        self.accounts = Picker {
            open: true,
            target,
            browser,
        };
    }
    pub fn account_dialog(&mut self, ctx: &Context) {
        let picker = &mut self.accounts;
        if !picker.open {
            return;
        }
        let store = &mut self.settings.view.accounts;
        let mut close = false;
        let modal = Modal::new(Id::new("account preferences")).show(ctx, |ui| {
            ui.set_width(490.0_f32.min(ctx.content_rect().width() - 60.0));
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            ui.heading(if picker.target.is_some() {
                "Repository account"
            } else {
                "Hosting accounts"
            });
            ui.separator();
            ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 190.0).max(145.0))
                .show(ui, |ui| {
                    if let Some((root, url)) = &picker.target {
                        ui.label(root.display().to_string());
                        ui.label(url);
                        ui.separator();
                        if let Some(host) = store.host_for(url)
                            && let Some(user) = picker.browser.profiles(ui, store, Some(&host))
                        {
                            ui.separator();
                            ui.label(format!("Use @{user} for this checkout on {host}"));
                            if primary(ui, "Save account").clicked() {
                                store.assign(root, url, &user);
                                close = true;
                            }
                        }
                    } else {
                        picker.browser.profiles(ui, store, None);
                    }
                });
            if ui.button("Close").clicked() {
                close = true;
            }
        });
        if close || modal.should_close() {
            picker.open = false;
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
