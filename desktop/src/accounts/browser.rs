//! The selected host and username own the project list and any in-flight
//! request. Switching either immediately drops the old receiver.
use super::{
    Accounts, GITHUB, account_select, dropdown, host_field, project_name, provider, sheet,
};
use crate::{Job, icons, theme::*};
use eframe::egui::*;

#[derive(Default)]
pub struct Browser {
    custom: String,
    host: String,
    user: String,
    selected: String,
    path: String,
    filter: String,
    bound_id: Option<u64>,
    fetch: Option<Job<Vec<String>>>,
    message: String,
    manual: bool,
    pub manage: Option<(String, bool)>,
}

impl Browser {
    fn choose(&mut self, host: &str, user: &str) {
        if self.host != host || self.user != user {
            self.host = host.to_owned();
            self.user = user.to_owned();
            self.selected.clear();
            self.path.clear();
            self.filter.clear();
            self.fetch = None;
            self.message.clear();
            self.manual = false;
        }
    }

    pub fn resume(&mut self, host: &str, user: &str) -> usize {
        if provider(host) == 2 {
            self.custom = host.to_owned();
        }
        self.choose(host, user);
        provider(host) + 1
    }

    pub fn change_source(&mut self, store: &Accounts, source: usize) {
        self.choose("", "");
        if source == 3 && self.custom.is_empty() {
            self.custom = store
                .hosts
                .keys()
                .find(|h| provider(h) == 2)
                .cloned()
                .unwrap_or_default();
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        store: &mut Accounts,
        source: usize,
    ) -> Option<(String, String)> {
        let Some(host) = host_field(ui, store, source - 1, &mut self.custom) else {
            self.choose("", "");
            return None;
        };
        let users = store.hosts.get(&host).map_or(&[][..], Vec::as_slice);
        if self.host != host || !users.contains(&self.user) {
            self.choose(&host, users.first().map_or("", String::as_str));
        }
        if users.is_empty() {
            sheet::note(
                ui,
                "Add an account for this host to browse projects. You can also clone by URL.",
            );
            if sheet::action(ui, "Add account…").clicked() {
                self.manage = Some((host, true));
            }
            return None;
        }
        let mut user = self.user.clone();
        ui.colored_label(MUTED, "Account");
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() - 140.0).max(125.0);
            ui.allocate_ui(vec2(width, 34.0), |ui| {
                ui.set_width(width);
                account_select(ui, users, &mut user, true);
            });
            if sheet::action(ui, "Manage accounts").clicked() {
                self.manage = Some((host.clone(), false));
            }
        });
        self.choose(&host, &user);

        let connection = store.identity(&host, &user);
        let id = connection.as_ref().map(|c| c.id());
        if id != self.bound_id {
            self.fetch = None;
            self.selected.clear();
            self.message.clear();
            self.bound_id = id;
        }
        let key = format!("{host}@{user}");
        let mut empty = Default::default();
        let projects = store.projects.get_mut(&key).unwrap_or(&mut empty);
        if let Some(result) = self.fetch.as_ref().and_then(Job::poll) {
            self.fetch = None;
            if connection.is_some() {
                projects.clear();
                self.message.clear();
            }
            match result {
                Ok(paths) => {
                    if paths.is_empty() {
                        self.message = "No projects returned. Enter a namespace below.".into();
                    }
                    projects.extend(paths.into_iter().filter(|p| project_name(p)));
                }
                Err(error) => self.message = error.to_string(),
            }
        }

        ui.horizontal(|ui| {
            ui.colored_label(MUTED, "Repository");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let cli = if host == GITHUB { "gh" } else { "glab" };
                if ui
                    .add_enabled(
                        self.fetch.is_none(),
                        Button::new(RichText::new("Load projects").size(12.0).color(TEAL))
                            .frame(false),
                    )
                    .on_hover_text(if connection.is_some() {
                        "Recheck the connected account and load its projects".into()
                    } else {
                        format!("Use the signed-in {cli} account for this host")
                    })
                    .clicked()
                {
                    let (h, u) = (host.clone(), user.clone());
                    self.message.clear();
                    self.fetch = Some(Job::spawn(ui.ctx(), move || {
                        if let Some(account) = connection {
                            account.projects()
                        } else {
                            crate::projects::discover(&h, &u)
                        }
                    }));
                }
                if self.fetch.is_some() {
                    ui.spinner();
                }
                if !projects.is_empty()
                    && icons::button(ui, "Plus", "Add project by namespace", self.manual).clicked()
                {
                    self.manual = !self.manual;
                }
            });
        });
        if !self.message.is_empty() {
            ui.colored_label(AMBER, &self.message);
            crate::setup::for_error(ui, &self.message);
        }
        if !projects.is_empty() {
            if !projects.contains(&self.selected) {
                self.selected = projects.first().unwrap().clone();
            }
            let label = self.selected.clone();
            dropdown(ui, "project", &label, |ui| {
                ui.add(
                    TextEdit::singleline(&mut self.filter)
                        .hint_text("Find project")
                        .desired_width(f32::INFINITY),
                );
                let query = self.filter.to_lowercase();
                let filtered: Vec<_> = projects
                    .iter()
                    .filter(|p| query.is_empty() || p.to_lowercase().contains(&query))
                    .collect();
                if filtered.is_empty() {
                    sheet::note(ui, "No matching projects");
                }
                ScrollArea::vertical()
                    .id_salt("matching projects")
                    .max_height(155.0)
                    .show_rows(ui, 26.0, filtered.len(), |ui, range| {
                        for p in &filtered[range] {
                            if ui.selectable_label(self.selected == **p, *p).clicked() {
                                self.selected = (*p).clone();
                                self.filter.clear();
                                self.manual = false;
                                ui.close();
                            }
                        }
                    });
            });
        }
        if projects.is_empty() || self.manual {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 114.0).max(76.0);
                ui.add(
                    TextEdit::singleline(&mut self.path)
                        .desired_width(width)
                        .margin(Margin::symmetric(8, 7))
                        .hint_text("group/subgroup/project"),
                );
                if sheet::action(ui, "Add project").clicked() {
                    let path = self.path.trim().trim_end_matches(".git");
                    if project_name(path) {
                        self.selected = path.to_owned();
                        projects.insert(self.selected.clone());
                        self.path.clear();
                        self.message.clear();
                        self.manual = false;
                    } else {
                        self.message = "Enter a project with its full namespace.".into();
                    }
                }
            });
        }
        let valid =
            !self.manual && project_name(&self.selected) && projects.contains(&self.selected);
        if !empty.is_empty() {
            store.projects.insert(key, empty);
        }
        if !valid {
            return None;
        }
        let url = format!("{host}/{}.git", self.selected);
        sheet::path(ui, &url);
        Some((url, user))
    }
}
