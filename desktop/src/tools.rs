//! Less frequent operations share a review sheet and the same serialized
//! writer and refresh path as toolbar actions.
mod form;
mod requests;
mod terminal;

#[cfg(windows)]
pub(crate) use terminal::windows::{INTERRUPT, interrupt_console};

use crate::{
    App, Job, Session,
    accounts::{Accounts, sheet},
    operation::Request,
    profile::Profile,
    theme::*,
};
use eframe::egui::*;
use luxogit_core::{
    Repository,
    tools::{self, Access, Action, Hosted, MergeResult, Plan, Sequence, Target},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Schedule {
    name: String,
    endpoint: String,
    minutes: u32,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct SavedCommand {
    program: String,
    args: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FlowSettings {
    develop: String,
    production: String,
    feature: String,
    release: String,
}

impl Default for FlowSettings {
    fn default() -> Self {
        Self {
            develop: "develop".into(),
            production: "main".into(),
            feature: "feature/".into(),
            release: "release/".into(),
        }
    }
}

#[derive(Default)]
pub struct Workbench {
    form: Option<Form>,
    due: BTreeMap<PathBuf, Instant>,
    terminals: BTreeMap<PathBuf, terminal::Terminal>,
}

enum Preview {
    Plan(Box<Plan>),
    Merge(Box<MergeResult>),
}

impl Preview {
    fn summary(&self) -> &str {
        match self {
            Self::Plan(p) => p.summary(),
            Self::Merge(m) => &m.text,
        }
    }
}

pub struct Write {
    input: Option<Preview>,
    pub graph_picks: bool,
    pub output: String,
}
impl Write {
    pub fn perform(&mut self, repo: &Repository) -> io::Result<()> {
        self.output = match self
            .input
            .take()
            .ok_or_else(|| io::Error::other("Review again."))?
        {
            Preview::Plan(plan) => plan.apply(repo)?,
            Preview::Merge(merge) => merge.save(repo)?,
        };
        Ok(())
    }
}

enum Loaded {
    Published(tools::PublishedRequests),
    Preview(Preview),
    Text(String),
    Todo(String),
    Created(PathBuf),
    Protection(String, bool),
    SigningKey(Option<String>, String),
}

#[derive(Default)]
struct Form {
    create: bool,
    new_worktree: Option<form::NewWorktree>,
    graph_picks: bool,
    page: Page,
    part: usize,
    tab: usize,
    root: PathBuf,
    path: String,
    file: String,
    commit: String,
    branch: String,
    remote: String,
    name: String,
    value: String,
    detail: String,
    message: String,
    minutes: u32,
    action: SavedCommand,
    selected: String,
    selected_file: String,
    selected_branch: String,
    job: Option<Job<Loaded>>,
    preview: Option<Preview>,
    output: String,
    error: String,
    permissions: Option<String>,
    requests: requests::Browser,
    published: Option<Access>,
    matches: Option<Vec<tools::OpenRequest>>,
    comments: requests::Comments,
    open_after: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Remotes,
    Tags,
    Identity,
    Auto,
    Worktree,
    Patch,
    Signing,
    Publish,
    Rebase,
    Picks,
    Bisect,
    Flow,
    Lfs,
    Submodules,
    External,
    Custom,
    Requests,
    Protection,
}

use Page::*;
const SECTIONS: &[&[(Page, &str)]] = &[
    &[
        (Remotes, "Remotes"),
        (Tags, "Tags"),
        (Identity, "Author identity"),
        (Auto, "Automatic fetch"),
        (Worktree, "Worktrees"),
        (Patch, "Patches"),
        (Signing, "Commit signing"),
    ],
    &[
        (Publish, "Force push with lease"),
        (Rebase, "Interactive rebase"),
        (Picks, "Cherry-pick sequence"),
        (Bisect, "Bisect"),
        (Flow, "Git Flow"),
    ],
    &[
        (Lfs, "Git LFS"),
        (Submodules, "Submodules"),
        (External, "Diff and merge tools"),
        (Custom, "Custom actions"),
        (Requests, "Pull / merge requests"),
        (Protection, "Branch protection"),
    ],
];

impl Workbench {
    #[cfg(test)]
    pub fn fetch_now(&mut self, root: PathBuf) {
        self.due.insert(root, Instant::now());
    }
    pub fn closed(&mut self, root: &Path) {
        self.terminals.remove(root);
        self.due.remove(root);
    }

    pub fn open(&mut self, session: &Session) {
        let tip = session
            .selected
            .and_then(|i| session.entries.get(i))
            .map(|e| e.commit.id.clone())
            .or_else(|| session.repo.head.clone())
            .unwrap_or_default();
        let file = session
            .inspector
            .as_ref()
            .and_then(|i| i.inspection().file)
            .map(|(f, _)| f.display().to_string())
            .unwrap_or_default();
        let branch = session
            .repo
            .branch
            .as_deref()
            .unwrap_or_default()
            .trim_start_matches("refs/heads/")
            .to_owned();
        self.form = Some(Form {
            root: session.repo.root.clone(),
            commit: tip.clone(),
            selected: tip,
            selected_file: file.clone(),
            file,
            selected_branch: branch.clone(),
            branch,
            remote: session
                .sync
                .account_remote_name()
                .unwrap_or("origin")
                .to_string(),
            minutes: 15,
            ..Default::default()
        });
    }
    pub fn create(&mut self) {
        self.form = Some(Form {
            create: true,
            branch: "main".into(),
            ..Default::default()
        });
    }
    pub fn published(&mut self, ctx: &Context, session: &Session, account: &Access, source: &str) {
        self.open(session);
        let form = self.form.as_mut().unwrap();
        form.tab = 2;
        form.page = Requests;
        form.remote.clone_from(&account.name);
        form.branch = source.into();
        form.published = Some(account.clone());
        form.lookup(ctx, session, account.clone());
    }
    pub fn busy(&self) -> bool {
        self.form.is_some()
    }
    pub fn running(&self) -> bool {
        self.form.as_ref().is_some_and(|f| f.job.is_some())
    }

    pub fn reset_fetch_timers(&mut self) {
        self.due.clear();
    }

    pub fn complete(&mut self, result: Result<String, String>) -> Option<PathBuf> {
        let form = self.form.as_mut()?;
        match result {
            Ok(msg) => {
                if form.published.is_some() {
                    form.matches = None;
                }
                form.graph_picks = false;
                form.output = if msg.is_empty() {
                    "Completed.".into()
                } else {
                    msg
                };
                if let Some(path) = form.open_after.take() {
                    self.form = None;
                    return Some(path);
                }
            }
            Err(error) => form.error = error,
        }
        None
    }
}

pub(super) fn access(session: &Session, accounts: &Accounts, remote: &str) -> io::Result<Access> {
    let endpoint = session
        .sync
        .remote_endpoint(remote)
        .ok_or_else(|| io::Error::other("Select a configured remote."))?;
    let (user, required) = accounts.selection(&session.repo.root, endpoint);
    if required && user.is_none() {
        return Err(io::Error::other(
            "Choose a repository account for this destination first.",
        ));
    }
    let connection = accounts.connection(endpoint, user.as_deref());
    Ok(Access {
        name: remote.into(),
        endpoint: endpoint.into(),
        user,
        connection,
    })
}

impl App {
    pub(super) fn show_tools(&mut self, ctx: &Context) {
        if let Some(session) = self.tabs.get_mut(self.active)
            && let Some(start) = session.branches.worktree_start.take()
        {
            self.tools.open(session);
            if let Some(form) = &mut self.tools.form {
                form.page = Worktree;
                form.new_worktree = Some(form::NewWorktree::new(&session.repo, start));
            }
        }
        if let Some(session) = self.tabs.get_mut(self.active)
            && std::mem::take(&mut session.branches.picks.requested)
        {
            self.tools.open(session);
            if let Some(form) = &mut self.tools.form {
                form.tab = 1;
                form.page = Picks;
                form.graph_picks = true;
            }
        }
        let Some(mut form) = self.tools.form.take() else {
            return;
        };
        let session = self.tabs.get_mut(self.active);
        if !form.create && session.as_ref().is_none_or(|s| s.repo.root != form.root) {
            return;
        }
        // Never poll a previous account's lookup or submit its preview.
        if let Some(bound) = &form.published
            && let Some(tab) = session.as_deref()
            && !tab.sync.loading_routes()
            && access(tab, &self.settings.view.accounts, &form.remote)
                .as_ref()
                .ok()
                != Some(bound)
        {
            self.error = Some("The project or account changed. Open requests again.".into());
            return;
        }
        if let Some(done) = form.job.as_ref().and_then(Job::poll) {
            form.job = None;
            match done {
                Err(e) => form.error = e.to_string(),
                Ok(Loaded::Published(list)) => {
                    form.value = list.default_branch.unwrap_or_default();
                    form.matches = Some(list.requests);
                }
                Ok(Loaded::Preview(preview)) => form.preview = Some(preview),
                Ok(Loaded::Text(s)) => form.output = s,
                Ok(Loaded::Todo(s)) => form.message = s,
                Ok(Loaded::SigningKey(key, details)) => {
                    if let Some(key) = key {
                        form.name = key;
                    }
                    form.output = details;
                }
                Ok(Loaded::Created(path)) => {
                    self.open(ctx, path);
                    return;
                }
                Ok(Loaded::Protection(text, allowed)) => {
                    form.output = text;
                    form.permissions = allowed.then(|| format!("{} {}", form.remote, form.branch));
                }
            }
        }
        let writing = self.operation.is_some();
        let mut accept = false;
        let mut close = false;
        let area = ctx.content_rect().size();
        let response = sheet::modal(ctx, Id::new("Repository tools")).show(ctx, |ui| {
            ui.set_width((area.x - 70.).clamp(320., 740.));
            ui.set_max_height(area.y - 64.);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            ui.spacing_mut().button_padding = vec2(10., 6.);
            ui.spacing_mut().item_spacing = vec2(8., 7.);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if form.create {
                        "Create repository"
                    } else {
                        "Repository tools"
                    })
                    .font(bold(19.))
                    .color(INK),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui
                        .add_enabled(!writing && form.job.is_none(), Button::new("Close"))
                        .clicked();
                });
            });
            if !form.create {
                sheet::path(ui, &form.root.display().to_string());
            }
            ui.separator();
            if writing || form.job.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if writing {
                        "Applying reviewed change…"
                    } else {
                        "Reading repository…"
                    });
                });
                return;
            }
            if let Some(preview) = &form.preview {
                let label = form.confirmation();
                ui.label(
                    RichText::new("Review before continuing")
                        .font(bold(16.))
                        .color(AMBER),
                );
                let mut requested = None;
                let mut page_index = None;
                if let Preview::Plan(plan) = preview
                    && let Some(page) = plan.displaced_page()
                    && page.pages > 1
                {
                    page_index = Some(page.index);
                    ui.colored_label(
                        AMBER,
                        format!("Confirming displaces all {} commits.", page.total),
                    );
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(page.index > 0, Button::new("Previous page"))
                            .clicked()
                        {
                            requested = Some(page.index - 1);
                        }
                        ui.label(format!("Page {} of {}", page.index + 1, page.pages));
                        if ui
                            .add_enabled(page.index + 1 < page.pages, Button::new("Next page"))
                            .clicked()
                        {
                            requested = Some(page.index + 1);
                        }
                    });
                }
                if form.page == Requests && form.part == 0 {
                    // This is a short submission summary. Keep every field
                    // visible and wrap long project and branch names.
                    ScrollArea::vertical()
                        .max_height((area.y - 260.).max(78.))
                        .show(ui, |ui| {
                            ui.add(Label::new(preview.summary()).wrap().selectable(true));
                        });
                } else if let Some(index) = page_index {
                    ui.push_id(("displaced", index), |ui| {
                        output(ui, preview.summary(), area.y - 340.);
                    });
                } else {
                    output(ui, preview.summary(), area.y - 260.);
                }
                if let Some(index) = requested
                    && let Some(Preview::Plan(mut plan)) = form.preview.take()
                {
                    // Keep the entire review pinned while Git reads the next page.
                    form.job = Some(Job::spawn(ctx, move || {
                        plan.show_displaced_page(index)?;
                        Ok(Loaded::Preview(Preview::Plan(plan)))
                    }));
                    return;
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Back").clicked() {
                        form.preview = None;
                    }
                    accept = ui.button(RichText::new(label).color(AMBER)).clicked();
                });
                return;
            }
            ScrollArea::vertical()
                .id_salt("tools body")
                .min_scrolled_height((area.y - 172.).max(138.))
                .auto_shrink([false, true])
                .max_height((area.y - 172.).max(138.))
                .show(ui, |ui| {
                    if form.create {
                        form.create_fields(ui);
                    } else if let Some(session) = session {
                        if let Some(worktree) = &mut form.new_worktree {
                            if let Some(action) = worktree.show(ui, &session.repo) {
                                form.review(ui, session, action);
                            }
                        } else if form.graph_picks {
                            if let Some(sequence) = session.branches.picks.show(ui, &session.repo) {
                                form.review(ui, session, Action::Sequence(sequence));
                            }
                        } else {
                            form.show(ui, session, &mut self.settings.view, &mut self.tools.due);
                        }
                    }
                    if !form.error.is_empty() {
                        ui.colored_label(CORAL, &form.error);
                        crate::setup::for_error(ui, &form.error);
                    }
                    if !form.output.is_empty() {
                        ui.separator();
                        output(ui, &form.output, 310.);
                    }
                });
        });
        if accept && let Some(input) = form.preview.take() {
            let removing = form.page == Worktree && form.part == 1;
            if removing
                && self
                    .tabs
                    .iter()
                    .any(|t| same_path(&t.repo.root, Path::new(&form.path)))
            {
                form.error = "Close that worktree tab first to protect any drafts.".into();
            } else if self.opening.is_some() {
                form.error = "Wait for the repository to finish opening, then review again.".into();
            } else {
                self.begin_operation(
                    ctx,
                    Request::Tool(Box::new(Write {
                        input: Some(input),
                        graph_picks: form.graph_picks,
                        output: String::new(),
                    })),
                );
            }
        }
        if !(close || response.should_close()) || form.job.is_some() || self.operation.is_some() {
            self.tools.form = Some(form);
        }
    }

    pub(super) fn scheduled_fetch(&mut self, ctx: &Context) {
        if self.settings.view.fetch_schedules.is_empty()
            || self.opening.is_some()
            || self.resume.restoring()
            || self.accounts.open
            || self.clone.busy()
            || self.settings.editing()
            || Popup::is_any_open(ctx)
            || ctx.memory(|m| m.top_modal_layer().is_some())
        {
            return;
        }
        let now = Instant::now();
        for (index, session) in self.tabs.iter_mut().enumerate() {
            let path = &session.repo.root;
            let Some(schedule) = self.settings.view.fetch_schedules.get(path) else {
                continue;
            };
            let interval = Duration::from_secs(60 * u64::from(schedule.minutes.clamp(1, 1440)));
            let due = self.tools.due.entry(path.clone()).or_insert(now + interval);
            if now < *due {
                ctx.request_repaint_after(*due - now);
                continue;
            }
            if session.branches.busy()
                || session.branches.review.is_some()
                || session.find.busy()
                || session.stash.busy()
                || session.sync.busy()
                || session.changes.editor.is_some()
                || session.changes.exporting()
                || session.viewer.is_some()
            {
                ctx.request_repaint_after(Duration::from_secs(5));
                continue;
            }
            session.sync.poll(ctx);
            *due = now + interval;
            ctx.request_repaint_after(interval);
            let Ok(a) = access(session, &self.settings.view.accounts, &schedule.name) else {
                session.warning =
                    Some("Automatic fetch skipped. Review the remote and account.".into());
                continue;
            };
            if a.endpoint != schedule.endpoint {
                session.warning = Some(
                    "Automatic fetch paused. Approve the changed endpoint in Repository tools."
                        .into(),
                );
                continue;
            }
            if let Some(routes) = session.sync.routes() {
                let cmd = crate::sync::Command::scheduled(routes, &a.name, a.user, a.connection);
                self.begin_at(ctx, index, Request::Sync(cmd));
                return;
            }
        }
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .canonicalize()
            .is_ok_and(|p| right.canonicalize().is_ok_and(|q| p == q))
}

fn output(ui: &mut Ui, value: &str, height: f32) {
    let lines: Vec<_> = value.lines().collect();
    Frame::NONE
        .fill(CANVAS)
        .inner_margin(9)
        .corner_radius(5)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let row_height = ui
                .fonts_mut(|f| f.row_height(&FontId::monospace(12.)))
                .ceil();
            ScrollArea::both()
                .id_salt("tool output")
                .max_height(height.max(78.))
                .min_scrolled_height(height.max(78.))
                .auto_shrink([false, true])
                .show_rows(ui, row_height, lines.len(), |ui, range| {
                    for line in &lines[range] {
                        ui.add(
                            Label::new(RichText::new(*line).monospace().size(12.).color(TEXT))
                                .extend()
                                .selectable(true),
                        );
                    }
                });
        });
    if ui.small_button("Copy details").clicked() {
        ui.ctx().copy_text(value.into());
    }
}
