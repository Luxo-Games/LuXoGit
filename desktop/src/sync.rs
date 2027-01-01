//! Per-checkout routes are read in the background. Every transfer goes through
//! the same serialized operation worker as a branch checkout.
use crate::{
    Session,
    accounts::sheet,
    branches::{Mode, Pair},
    review::ReviewView,
    session::Job,
    theme::*,
};
use eframe::egui::*;
use luxogit_core::{
    Repository, Revision,
    hosting::Connection,
    sync::{Destination, FetchSummary, Remote, Routes},
};
use std::{io, sync::Arc, time::Duration};

/// Measure the destination and account once, before placing the entire
/// action strip. A long label can require another row or a push review.
pub struct Toolbar {
    route: Option<Destination>,
    destination: String,
    handle: Option<(String, f32)>,
    inline: bool,
    fits: bool,
    limit: f32,
    push_width: f32,
    pub gap: f32,
    pub width: f32,
}

struct Loaded {
    routes: Routes,
    counts: Option<(usize, usize)>,
}

#[derive(Clone)]
struct SavedCommit {
    destination: Destination,
    account: Option<String>,
    connection: Option<Connection>,
}

impl SavedCommit {
    fn matches(&self, repo: &Repository, routes: &Routes) -> bool {
        routes
            .destination(
                repo,
                &self.destination.remote().name,
                self.destination.branch(),
                self.account.clone(),
            )
            .is_ok_and(|route| route.with_connection(self.connection.as_ref()) == self.destination)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Fetch,
    Pull,
    Push,
    Commit,
}

enum Dialog {
    Route(Purpose),
    Integrate(String, bool),
    Failed {
        message: String,
        route: Box<Destination>,
        same_source: bool,
    },
}

pub struct SyncView {
    repo: Arc<Repository>,
    job: Option<Job<Loaded>>,
    routes: Option<Routes>,
    counts: Option<(usize, usize)>,
    error: Option<String>,
    selected: String,
    branch: String,
    account: Option<String>,
    connection: Option<Connection>,
    required: bool,
    picker: bool,
    dialog: Option<Dialog>,
    queued: Option<Command>,
    commit: Option<Destination>,
    restore: Option<Box<SavedCommit>>,
    compare: Option<String>,
}

impl SyncView {
    pub fn routes(&self) -> Option<&Routes> {
        self.routes.as_ref()
    }

    pub fn loading_routes(&self) -> bool {
        self.job.is_some()
    }

    pub fn new(repo: &Arc<Repository>) -> Self {
        Self::with_route_reader(repo, Routes::read)
    }

    pub(super) fn catch_up(&mut self, routes: io::Result<Routes>) {
        if routes.as_ref().is_ok_and(|new| self.routes() == Some(new)) {
            return;
        }
        // Catch-up can beat the original route counts. Invalidate a pending
        // approval on the first mismatch, even if another read supersedes it
        // before poll. The current profile must still match in set_account.
        let restore = self.restore.take().filter(|saved| {
            routes
                .as_ref()
                .is_ok_and(|new| saved.matches(&self.repo, new))
        });
        *self = Self {
            restore,
            ..Self::with_route_reader(&self.repo, move |_| routes)
        };
    }

    fn with_route_reader(
        repo: &Arc<Repository>,
        read: impl FnOnce(&Repository) -> io::Result<Routes> + Send + 'static,
    ) -> Self {
        let snapshot = repo.clone();
        let job = Job::start(None, move || {
            let routes = read(&snapshot)?;
            let counts = routes.counts(&snapshot);
            Ok(Loaded { routes, counts })
        });
        Self {
            repo: repo.clone(),
            job: Some(job),
            routes: None,
            counts: None,
            error: None,
            selected: String::new(),
            branch: String::new(),
            account: None,
            connection: None,
            required: false,
            picker: false,
            dialog: None,
            queued: None,
            commit: None,
            restore: None,
            compare: None,
        }
    }

    pub fn restore(&mut self, previous: &Self) {
        if self.repo.branch == previous.repo.branch && self.repo.head == previous.repo.head {
            self.restore = previous
                .commit
                .as_ref()
                .map(|destination| {
                    Box::new(SavedCommit {
                        destination: destination.clone(),
                        account: previous.account.clone(),
                        connection: previous.connection.clone(),
                    })
                })
                .or_else(|| previous.restore.clone());
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        let Some(job) = &self.job else {
            return;
        };
        let Some(loaded) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(32));
            return;
        };
        self.job = None;
        let saved = self.restore.take();
        match loaded {
            Err(error) => self.error = Some(error.to_string()),
            Ok(loaded) => {
                self.counts = loaded.counts;
                self.selected = loaded.routes.preferred.clone().unwrap_or_default();
                // Select an explicit remote for account lookup only if the
                // entire route and observed tracking tip still match.
                if let Some(saved) = saved
                    && saved.matches(&self.repo, &loaded.routes)
                {
                    self.selected.clone_from(&saved.destination.remote().name);
                    self.restore = Some(saved);
                }
                self.routes = Some(loaded.routes);
            }
        }
    }

    pub fn busy(&self) -> bool {
        self.dialog.is_some()
    }

    fn remote(&self) -> Option<&Remote> {
        self.routes.as_ref()?.remote(&self.selected)
    }

    pub fn account_remote_name(&self) -> Option<&str> {
        self.remote().map(|r| r.name.as_str())
    }

    pub fn account_host(&self) -> Option<&str> {
        self.remote()?.host()
    }

    pub fn remote_endpoint(&self, name: &str) -> Option<&str> {
        Some(self.routes.as_ref()?.remote(name)?.endpoint())
    }

    pub fn account_endpoint(&self) -> Option<&str> {
        Some(self.remote()?.endpoint())
    }

    pub fn set_account(
        &mut self,
        account: Option<String>,
        required: bool,
        connection: Option<Connection>,
    ) {
        let account = account.map(|s| s.trim_start_matches('@').to_owned());
        if self.account != account || self.required != required || self.connection != connection {
            self.connection = connection;
            self.commit = None;
            self.queued = None;
            self.account = account;
            self.required = required;
        }
        // Resolve the current profile once, even if it is now anonymous.
        // A later account change must never revive an old approval.
        if self.routes.is_some()
            && let Some(saved) = self.restore.take()
            && saved.account == self.account
            && saved.connection == self.connection
            && !self.missing_account()
        {
            self.commit = Some(saved.destination);
        }
    }

    pub fn request_account(&mut self) {
        self.picker = true;
    }
    pub fn take_account_request(&mut self) -> bool {
        std::mem::take(&mut self.picker)
    }

    fn missing_account(&self) -> bool {
        self.account.is_none()
            && (self.required || matches!(self.account_host(), Some("github.com" | "gitlab.com")))
    }

    pub fn reset_commit(&mut self) {
        self.commit = None;
        self.restore = None;
    }

    pub fn commit_route(&self) -> Option<Destination> {
        self.commit.clone()
    }

    pub fn commit_label(&self) -> String {
        self.commit.as_ref().map_or_else(
            || "Commit".into(),
            |d| format!("Commit & Push · {}", d.label()),
        )
    }

    fn tracked(&self) -> Option<Destination> {
        let routes = self.routes.as_ref()?;
        let (name, branch) = routes.tracked_push()?;
        if self.selected != name {
            return None;
        }
        routes
            .destination(&self.repo, name, branch, self.account.clone())
            .ok()
            .map(|route| route.with_connection(self.connection.as_ref()))
    }

    pub fn commit_option(&self) -> String {
        if let Some(route) = self.commit.clone().or_else(|| self.tracked()) {
            format!("Commit & Push · {}", route.label())
        } else {
            "Commit & Push…".into()
        }
    }

    pub fn commit_disabled(&self) -> Option<String> {
        if self.repo.branch.is_none() {
            Some("Check out a local branch to publish. A local commit is still available.".into())
        } else if let Some(error) = &self.error {
            Some(error.clone())
        } else if self.job.is_some() {
            Some("Reading remotes…".into())
        } else if self.routes.as_ref().is_none_or(|r| r.remotes.is_empty()) {
            Some("Add a remote in Git, then refresh.".into())
        } else {
            None
        }
    }

    pub fn choose_commit_push(&mut self) {
        if self.commit_disabled().is_some() {
            return;
        }
        if self.missing_account() {
            self.picker = true;
        } else if let Some(route) = self.tracked()
            && route.remote().host().is_none()
            && route.known_branch()
        {
            self.commit = Some(route);
        } else {
            self.review(Purpose::Commit);
        }
    }

    pub fn push_failed(&mut self, route: &Destination, message: String, committed: Option<&str>) {
        self.reset_commit();
        self.dialog = Some(Dialog::Failed {
            message,
            route: Box::new(route.clone()),
            same_source: route.matches_source(&self.repo, committed),
        });
    }

    fn review(&mut self, purpose: Purpose) {
        let Some(routes) = &self.routes else {
            return;
        };
        let upstream = if purpose == Purpose::Pull {
            routes
                .upstream
                .as_ref()
                .map(|(r, b)| (r.as_str(), b.as_str()))
        } else {
            routes.tracked_push()
        };
        let name = upstream
            .map(|(r, _)| r)
            .or(routes.preferred.as_deref())
            .unwrap_or_default();
        if self.selected != name {
            self.selected = name.to_owned();
            self.commit = None;
            self.restore = None;
            self.account = None;
            self.connection = None;
            self.required = false;
        }
        self.branch = upstream
            .map(|(_, b)| b)
            .or_else(|| self.repo.branch.as_deref()?.strip_prefix("refs/heads/"))
            .unwrap_or_default()
            .into();
        self.dialog = Some(Dialog::Route(purpose));
    }

    pub fn measure_toolbar(&self, ui: &Ui) -> Toolbar {
        let measure = |label: &str, size| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), FontId::proportional(size), TEXT)
                .size()
                .x
        };
        let width = ui.available_width();
        let gap = if width >= 1320. {
            14.
        } else if width <= 940. {
            2.
        } else {
            5.
        };
        let inline = width > 1140.;
        let limit = if inline { 135. } else { 116. };
        let route = self.tracked();
        let destination = route
            .as_ref()
            .map(|d| format!("{}/{}", d.remote().name, d.branch()))
            .unwrap_or_default();
        let measured = measure(&destination, 12.).ceil();
        let fits = !destination.is_empty()
            && measured <= limit
            && self
                .account
                .as_ref()
                .is_none_or(|name| measure(&format!("@{name}"), 12.) <= 84.);
        let push_width = if inline {
            82. + measured.min(limit)
        } else {
            44. + measured.clamp(44., limit)
        };
        let handle = self.account_host().map(|_| {
            let label = self
                .account
                .as_ref()
                .map(|a| format!("@{a}"))
                .unwrap_or_else(|| "Choose account".into());
            let w = measure(&label, 12.).min(84.) + 24.;
            (label, w)
        });
        // Four standard icon buttons plus Pop's chevron and the divider.
        let buttons = ["Fetch", "Pull", "Stash", "Pop"]
            .into_iter()
            .map(|label| 44. + measure(label, 14.))
            .sum::<f32>();
        let width = buttons
            + 17.
            + 13.
            + push_width
            + gap * 5.
            + handle.as_ref().map_or(0., |(_, w)| *w + gap);
        Toolbar {
            route,
            destination,
            handle,
            inline,
            fits,
            limit,
            push_width,
            gap,
            width: width.ceil(),
        }
    }

    fn direct_push(route: &Destination, fits: bool, enabled: bool) -> bool {
        enabled
            && fits
            && (route.remote().host().is_none() || route.connected())
            && route.known_branch()
    }

    fn direct_transfer(&self, remote: &Remote, enabled: bool) -> bool {
        remote.host().is_none()
            || (enabled && self.selected == remote.name && self.account.is_some())
    }

    pub fn toolbar(
        &mut self,
        ui: &mut Ui,
        repo: &Repository,
        tools: Toolbar,
        settings: &crate::profile::Profile,
    ) {
        use crate::icons;
        ui.scope(|ui| {
            ui.spacing_mut().button_padding.x = 6.0;
            ui.spacing_mut().item_spacing.x = tools.gap;
            let disabled = self.commit_disabled();
            let reason = disabled
                .as_deref()
                .unwrap_or("Create a commit before pushing.");
            let fetchable = self.routes.as_ref().is_some_and(|r| !r.remotes.is_empty());
            let fetch = Next::manual_fetch(repo, settings);
            if icons::tool(ui, "Fetch", "Fetch", false, fetchable)
                .on_hover_text(fetch.description())
                .on_disabled_hover_text(reason)
                .clicked()
            {
                if let Some(routes) = &self.routes
                    && routes.remotes.len() == 1
                    && self.direct_transfer(&routes.remotes[0], settings.fetch_immediately)
                {
                    self.queued = Some(Command::fetch(
                        routes,
                        &routes.remotes[0].name,
                        self.account.clone(),
                        self.connection.clone(),
                        fetch,
                    ));
                } else {
                    self.review(Purpose::Fetch);
                }
            }
            let upstream = self.routes.as_ref().and_then(|r| r.upstream.as_ref());
            let mut pull = upstream.map_or_else(
                || "Set a remote upstream for this branch before pulling.".into(),
                |(r, b)| format!("Fetch {r}/{b} and review integration"),
            );
            if let Some((ahead, behind)) = self.counts {
                pull.push_str(&format!("\n{behind} incoming · {ahead} outgoing"));
            }
            if icons::tool(
                ui,
                "Pull",
                "Pull",
                false,
                upstream.is_some() && repo.head.is_some(),
            )
            .on_hover_text(&pull)
            .on_disabled_hover_text(disabled.as_ref().unwrap_or(&pull))
            .clicked()
            {
                let immediate = settings.pull_immediately && !ui.input(|i| i.modifiers.shift);
                if let Some(routes) = &self.routes
                    && let Some((remote, branch)) = &routes.upstream
                    && routes
                        .remote(remote)
                        .is_some_and(|r| self.direct_transfer(r, immediate))
                {
                    self.queued = Some(Command::fetch(
                        routes,
                        remote,
                        self.account.clone(),
                        self.connection.clone(),
                        Next::Pull(format!("refs/remotes/{remote}/{branch}"), immediate),
                    ));
                } else {
                    self.review(Purpose::Pull);
                }
            }
            let Toolbar {
                route,
                destination,
                handle,
                inline,
                fits,
                limit,
                push_width: w,
                ..
            } = tools;
            let full = route
                .as_ref()
                .map(|d| d.label())
                .unwrap_or_else(|| "Choose a remote branch to publish".into());
            let font = FontId::proportional(12.);
            let response = ui
                .add_enabled_ui(disabled.is_none() && repo.head.is_some(), |ui| {
                    let (r, hit) = ui.allocate_exact_size(vec2(w, 40.), Sense::click());
                    let ink = icons::tool_bg(ui, &hit, "Push");
                    icons::paint(ui, "Push", r.left_center() + vec2(19., 0.), 22., ink);
                    {
                        let stacked = !inline && !destination.is_empty();
                        ui.painter().text(
                            r.left_center() + vec2(36., if stacked { -8. } else { 0. }),
                            Align2::LEFT_CENTER,
                            if route.is_none() && disabled.is_none() {
                                "Push…"
                            } else {
                                "Push"
                            },
                            FontId::proportional(14.),
                            ink,
                        );
                        if !destination.is_empty() {
                            text(
                                ui.painter(),
                                r.left() + if inline { 74. } else { 36. },
                                r.center().y + if stacked { 8. } else { 1. },
                                limit,
                                &destination,
                                font,
                                TEAL,
                            );
                        }
                    }
                    hit
                })
                .inner
                .on_hover_text(&full)
                .on_disabled_hover_text(reason);
            if response.has_focus() && !response.hovered() && !response.clicked() {
                response.show_tooltip_text(&full);
            }
            response.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    response.enabled(),
                    format!("Push {full}"),
                )
            });
            if response.clicked() {
                if self.missing_account() {
                    self.picker = true;
                } else if let Some(route) = route
                    && Self::direct_push(&route, fits, settings.push_immediately)
                    && !ui.input(|i| i.modifiers.shift)
                {
                    self.queued = Some(Command::push(route));
                } else {
                    self.review(Purpose::Push);
                }
            }
            if let Some((handle, w)) = handle {
                let (rect, response) = ui.allocate_exact_size(vec2(w, 34.), Sense::click());
                icons::tool_bg(ui, &response, "Repository account");
                text(
                    ui.painter(),
                    rect.left() + 4.,
                    rect.center().y,
                    w - 21.,
                    &handle,
                    FontId::proportional(12.),
                    Color32::from_rgb(174, 209, 239),
                );
                icons::paint(ui, "Down", rect.right_center() - vec2(10., -2.), 11., MUTED);
                if response
                    .on_hover_text(format!("{handle}\nRepository account"))
                    .clicked()
                {
                    self.picker = true;
                }
            }
        });
    }
}

enum Next {
    Receipt,
    FastForward {
        include_current: bool,
        summary: FetchSummary,
    },
    Pull(String, bool),
    Compare(String),
}

impl Next {
    fn manual_fetch(repo: &Repository, profile: &crate::profile::Profile) -> Self {
        if profile.fast_forward_on_fetch.contains(&repo.root) {
            Self::FastForward {
                include_current: profile.pull_immediately && !profile.always_preview_merges,
                summary: FetchSummary::default(),
            }
        } else {
            Self::Receipt
        }
    }

    fn description(&self) -> &'static str {
        match self {
            Self::FastForward {
                include_current: true,
                ..
            } => {
                "Fetch all branches on this remote and fast-forward eligible local branches. This can update files in a clean checkout."
            }
            Self::FastForward { .. } => {
                "Fetch all branches on this remote and fast-forward eligible local branches. Checked-out branches stay in place."
            }
            _ => {
                "Only remote-tracking branches will update. Local files and commits stay in place."
            }
        }
    }
}

enum Task {
    Fetch(Routes, String, Option<String>, Option<Connection>, Next),
    Push(Destination, String),
}

pub struct Command(Box<Task>);

impl Command {
    pub fn scheduled(
        routes: &Routes,
        remote: &str,
        user: Option<String>,
        connection: Option<Connection>,
    ) -> Self {
        Self::fetch(routes, remote, user, connection, Next::Receipt)
    }

    fn fetch(
        routes: &Routes,
        remote: &str,
        account: Option<String>,
        connection: Option<Connection>,
        next: Next,
    ) -> Self {
        // The toolbar account may belong to a separate push remote. Local
        // upstreams never use a hosted identity, even when one is selected.
        let (account, connection) = match routes.remote(remote).and_then(Remote::host) {
            Some(_) => (account, connection),
            None => (None, None),
        };
        Self(Box::new(Task::Fetch(
            routes.clone(),
            remote.to_owned(),
            account,
            connection,
            next,
        )))
    }
    fn push(route: Destination) -> Self {
        Self(Box::new(Task::Push(route, String::new())))
    }
    pub fn label(&self) -> String {
        match self.0.as_ref() {
            Task::Push(route, _) => format!("Pushing {}…", route.label()),
            Task::Fetch(_, name, _, _, _) => format!("Fetching {name}…"),
        }
    }

    pub fn perform(&mut self, repo: &Repository) -> io::Result<()> {
        match self.0.as_mut() {
            Task::Fetch(routes, name, account, connection, next) => {
                let tracking = match next {
                    Next::Receipt => None,
                    Next::FastForward {
                        include_current,
                        summary,
                    } => {
                        *summary = routes.fetch_and_fast_forward(
                            repo,
                            name,
                            account.as_deref(),
                            connection.as_ref(),
                            *include_current,
                        )?;
                        return Ok(());
                    }
                    Next::Pull(reference, _) | Next::Compare(reference) => Some(reference.as_str()),
                };
                routes.fetch_with(
                    repo,
                    name,
                    account.as_deref(),
                    tracking,
                    connection.as_ref(),
                )
            }
            Task::Push(route, message) => route.push(repo).map(|result| *message = result),
        }
    }

    pub fn apply(self, session: &mut Session, result: io::Result<()>) {
        match (*self.0, result) {
            (Task::Push(route, _), Err(error)) => {
                session.sync.push_failed(&route, error.to_string(), None)
            }
            (_, Err(error)) => session.warning = Some(error.to_string()),
            (Task::Push(route, message), Ok(())) => {
                session.branches.pushed(&route);
                session.branches.receipt = Some(message);
            }
            (Task::Fetch(routes, name, _, _, next), Ok(())) => match next {
                Next::Receipt => {
                    session.branches.receipt =
                        Some(format!("Fetched {name} · Local files unchanged"))
                }
                Next::FastForward { summary, .. } => {
                    let mut message = format!("Fetched {name} · {} updated", summary.updated);
                    for (count, label) in [
                        (summary.diverged, "diverged"),
                        (summary.in_use, "in use"),
                        (summary.skipped, "skipped"),
                    ] {
                        if count > 0 {
                            message.push_str(&format!(" · {count} {label}"));
                        }
                    }
                    if let Some(warning) = summary.warning {
                        session.warning = Some(warning);
                    } else if let Some((before, after)) = summary.current {
                        session.branches.after =
                            Some(crate::navigation::After::compare(&before, &after));
                    }
                    session.branches.receipt = Some(message);
                }
                Next::Pull(reference, immediate) => {
                    // A checkout switched outside the app while the transfer
                    // completed must never inherit the previous Pull action.
                    if !routes.same_checkout(&session.repo) {
                        session.warning = Some("The checkout changed during fetch. Pull again to check the current branch.".into());
                    } else {
                        session.sync.dialog = Some(Dialog::Integrate(reference, immediate));
                    }
                }
                Next::Compare(reference) => {
                    if routes.same_checkout(&session.repo) {
                        session.sync.compare = Some(reference);
                    } else {
                        session.warning = Some("The checkout changed during fetch. Review the original branch before comparing.".into());
                    }
                }
            },
        }
    }
}

fn pair(repo: &Repository, tracking: &str) -> Option<Pair> {
    let source = repo.refs.iter().find(|r| r.name == tracking)?;
    let target = repo
        .refs
        .iter()
        .find(|r| Some(&r.name) == repo.branch.as_ref())?;
    Some(Pair {
        source: Revision::Named(source.clone()),
        target: Revision::Named(target.clone()),
    })
}

fn show_review(ctx: &Context, session: &mut Session, tracking: &str, mode: Mode) {
    if let Some(pair) = pair(&session.repo, tracking) {
        session.branches.review = Some(ReviewView::new(ctx, &session.repo, pair, mode));
    } else {
        session.warning =
            Some("The remote branch is unavailable. Check your upstream in Git.".into());
    }
}

impl SyncView {
    pub fn is_commit_push(&self) -> bool {
        self.commit.is_some()
    }

    fn route_dialog(
        &mut self,
        ui: &mut Ui,
        purpose: Purpose,
        profile: &crate::profile::Profile,
    ) -> bool {
        let Some(routes) = &self.routes else {
            return false;
        };
        let publish = matches!(purpose, Purpose::Push | Purpose::Commit);
        let local = self
            .repo
            .branch
            .as_deref()
            .unwrap_or("detached HEAD")
            .trim_start_matches("refs/heads/");
        sheet::path(ui, &self.repo.root.display().to_string());
        ui.separator();
        let fixed = purpose == Purpose::Pull || (publish && routes.tracked_push().is_some());
        if !fixed {
            let before = self.selected.clone();
            ui.colored_label(MUTED, "Remote");
            ui.scope(|ui| {
                ui.spacing_mut().interact_size.y = 34.;
                ui.style_mut().visuals.widgets.inactive.weak_bg_fill = CANVAS;
                ComboBox::from_id_salt("remote")
                    .width(ui.available_width())
                    .selected_text(if before.is_empty() {
                        "Choose…"
                    } else {
                        &before
                    })
                    .truncate()
                    .show_ui(ui, |ui| {
                        for r in &routes.remotes {
                            ui.selectable_value(&mut self.selected, r.name.clone(), &r.name);
                        }
                    });
            });
            if publish {
                ui.colored_label(MUTED, "Remote branch");
                sheet::input(ui, &mut self.branch, "feature/share");
            }
            if before != self.selected {
                // Wait one frame for the profile to bind this exact endpoint.
                // Never enable a transfer using another remote's identity.
                self.commit = None;
                self.restore = None;
                self.account = None;
                self.connection = None;
                self.required = false;
                ui.ctx().request_repaint();
                return false;
            }
        }
        let Some(remote) = routes.remote(&self.selected) else {
            sheet::note(ui, "Choose the remote to use for this operation.");
            return false;
        };
        ui.add_space(3.);
        endpoint(ui, remote);
        if let Some(only) = remote.fetch_branch() {
            sheet::note(
                ui,
                &format!(
                    "{} tracks only {only}. Fetch updates just that branch.",
                    remote.name
                ),
            );
            if purpose == Purpose::Pull && self.branch != only {
                ui.colored_label(
                    AMBER,
                    "Review this branch’s upstream in Git before pulling.",
                );
                return false;
            }
        }
        if remote.host().is_some() {
            ui.horizontal_wrapped(|ui| {
                let account = self.account.as_ref().map(|name| {
                    if self.connection.is_some() {
                        format!("Connected @{name}")
                    } else {
                        format!("Expected @{name}")
                    }
                });
                ui.label(
                    RichText::new(account.as_deref().unwrap_or("Identity unknown"))
                        .font(bold(13.))
                        .color(if account.is_some() { TEAL } else { AMBER }),
                );
                if sheet::action(ui, "Choose account…").clicked() {
                    self.picker = true;
                }
            });
            if self.picker {
                return true;
            }
            sheet::note(
                ui,
                if self.connection.is_some() {
                    "LuXoGit will recheck the account ID and use the same sign-in for this HTTPS transfer."
                } else {
                    "Git uses the credentials or SSH key available on this computer. Verify the login before continuing."
                },
            );
            if self.missing_account() {
                ui.colored_label(
                    AMBER,
                    "Choose a linked account for this host before continuing.",
                );
                return false;
            }
        }
        if publish {
            let route = match routes.destination(
                &self.repo,
                &self.selected,
                &self.branch,
                self.account.clone(),
            ) {
                Ok(route) => route.with_connection(self.connection.as_ref()),
                Err(error) => {
                    ui.colored_label(AMBER, error.to_string());
                    return false;
                }
            };
            route_line(
                ui,
                &format!("{local} → {}/{}", self.selected, route.branch()),
            );
            sheet::note(
                ui,
                if route.known_branch() {
                    "Update the existing branch. Git will reject a non-fast-forward push."
                } else {
                    "Create this branch if absent. If it already exists, fetch and review first."
                },
            );
            if let Some(label) = routes.tracking_label() {
                sheet::note(
                    ui,
                    &format!("This push keeps the current upstream ({label})."),
                );
            } else {
                sheet::note(ui, "After the first successful push, track this branch.");
            }
            if purpose == Purpose::Commit {
                sheet::note(
                    ui,
                    "This selects the destination. Commit & Push starts the transfer after the commit is created.",
                );
                if confirm(ui, "Use destination") {
                    self.commit = Some(route);
                    return true;
                }
            } else if confirm(ui, "Push") {
                self.queued = Some(Command::push(route));
                return true;
            }
        } else {
            let next = if purpose == Purpose::Pull {
                route_line(ui, &format!("{}/{} → {local}", self.selected, self.branch));
                Next::Pull(
                    format!("refs/remotes/{}/{}", self.selected, self.branch),
                    false,
                )
            } else {
                Next::manual_fetch(&self.repo, profile)
            };
            sheet::note(ui, next.description());
            if confirm(
                ui,
                if purpose == Purpose::Pull {
                    "Fetch and review"
                } else if matches!(next, Next::FastForward { .. }) {
                    "Fetch and fast-forward"
                } else {
                    "Fetch"
                },
            ) {
                self.queued = Some(Command::fetch(
                    routes,
                    &self.selected,
                    self.account.clone(),
                    self.connection.clone(),
                    next,
                ));
                return true;
            }
        }
        false
    }
}

fn confirm(ui: &mut Ui, label: &str) -> bool {
    match sheet::footer(ui, label, true, true) {
        sheet::Reply::Accept => return true,
        sheet::Reply::Cancel => ui.close(),
        sheet::Reply::Wait => (),
    }
    false
}

fn endpoint(ui: &mut Ui, remote: &Remote) {
    ui.horizontal_wrapped(|ui| {
        let (icon, _) = ui.allocate_exact_size(Vec2::splat(17.), Sense::hover());
        crate::icons::paint(
            ui,
            if remote.host().is_some() {
                "Remote"
            } else {
                "Local"
            },
            icon.center(),
            17.,
            BLUE,
        );
        sheet::heading(ui, &remote.name);
        sheet::note(ui, remote.method());
    });
    sheet::path(ui, remote.endpoint());
}

fn route_line(ui: &mut Ui, line: &str) {
    ui.add_space(3.);
    Frame::new()
        .fill(CANVAS)
        .corner_radius(6)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(Label::new(RichText::new(line).font(bold(14.)).color(TEAL)).wrap());
        });
}

fn same_upstream(session: &Session, upstream: Option<&str>, tracking: &str) -> bool {
    upstream == Some(tracking)
        && session
            .sync
            .routes
            .as_ref()
            .and_then(|r| r.upstream.as_ref())
            .is_some_and(|(remote, branch)| format!("refs/remotes/{remote}/{branch}") == tracking)
}

fn integration(
    ui: &mut Ui,
    session: &Session,
    tracking: &str,
    always_preview: bool,
) -> Option<Mode> {
    let Some(pair) = pair(&session.repo, tracking) else {
        ui.colored_label(
            AMBER,
            "The upstream is unavailable. Check branch settings in Git.",
        );
        return None;
    };
    let (Revision::Named(upstream), Revision::Named(local)) = (&pair.source, &pair.target) else {
        return None;
    };
    route_line(ui, &format!("{} → {}", upstream.short(), local.short()));
    if session.sync.job.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            sheet::note(ui, "Comparing branch tips…");
        });
        return None;
    }
    if !same_upstream(session, local.upstream.as_deref(), tracking) {
        ui.colored_label(
            AMBER,
            "The upstream changed. Pull again to review the current branch.",
        );
        return None;
    }
    let counts = session.sync.counts;
    let diverged = matches!(counts, Some((a,b)) if a>0 && b>0);
    if let Some((ahead, behind)) = counts {
        ui.horizontal_wrapped(|ui| {
            sheet::heading(ui, &format!("{behind} incoming · {ahead} outgoing"));
            sheet::path(ui, &format!("{} → {}", &upstream.tip[..8], &local.tip[..8]));
        });
        if behind == 0 {
            ui.colored_label(TEAL, "Already up to date.");
        } else if diverged {
            ui.colored_label(AMBER, "The branches have diverged.");
            sheet::note(
                ui,
                "Merge keeps both histories. Rebase replays your local commits on the fetched tip and gives them new IDs.",
            );
        } else {
            sheet::note(
                ui,
                "Fast-forward updates the checked-out branch without a merge commit.",
            );
        }
    } else {
        sheet::note(
            ui,
            "The commit counts are unavailable. Compare the tips before integrating.",
        );
    }
    let mut choice = None;
    ui.horizontal_wrapped(|ui| {
        if sheet::action(ui, "Compare").clicked() {
            choice = Some(Mode::Compare);
        }
        if diverged && sheet::action(ui, "Review rebase").clicked() {
            choice = Some(Mode::Rebase);
        }
    });
    if counts.is_some_and(|(_, behind)| behind > 0) {
        if !always_preview {
            sheet::note(
                ui,
                "Only clean updates apply immediately. Hold Shift to preview first.",
            );
        }
        let label = match (diverged, always_preview) {
            (true, true) => "Review merge",
            (true, false) => "Merge",
            (false, true) => "Review fast-forward",
            (false, false) => "Fast-forward",
        };
        if confirm(ui, label) {
            choice = Some(Mode::Merge);
        }
    } else if sheet::footer(ui, "Close", true, false) == sheet::Reply::Accept {
        ui.close();
    }
    choice
}

pub fn dialogs(
    ctx: &Context,
    session: &mut Session,
    profile: &crate::profile::Profile,
) -> Option<Command> {
    use crate::profile::PullPreference;
    let always_preview = profile.always_preview_merges;
    session.sync.poll(ctx);
    if let Some(tracking) = session.sync.compare.take() {
        show_review(ctx, session, &tracking, Mode::Compare);
        return None;
    }
    let Some(dialog) = session.sync.dialog.take() else {
        return session.sync.queued.take();
    };
    if let Dialog::Integrate(tracking, immediate) = &dialog {
        // Wait for refreshed refs and counts before deciding whether review is needed.
        if session.sync.job.is_some() {
            session.sync.dialog = Some(dialog);
            return None;
        }
        if let Some(pair) = pair(&session.repo, tracking)
            && let Revision::Named(local) = &pair.target
            && same_upstream(session, local.upstream.as_deref(), tracking)
        {
            match session.sync.counts {
                Some((_, 0)) if *immediate => {
                    session.branches.receipt = Some("Already up to date.".into());
                    return None;
                }
                Some((0, behind)) if behind > 0 && *immediate && !always_preview => {
                    session.branches.request = Some(crate::operation::Request::MergeIfClean(pair));
                    return None;
                }
                Some((ahead, behind)) if ahead > 0 && behind > 0 => {
                    let preferred = profile
                        .pull_preferences
                        .get(&session.repo.root)
                        .copied()
                        .unwrap_or_default();
                    let mode = match preferred {
                        PullPreference::Ask => None,
                        PullPreference::Merge => Some(Mode::Merge),
                        PullPreference::Rebase => Some(Mode::Rebase),
                    };
                    if let Some(mode) = mode {
                        // A saved choice selects a preview, never a write.
                        session.branches.review =
                            Some(ReviewView::pull(ctx, &session.repo, pair, mode));
                        ctx.request_repaint();
                        return None;
                    }
                }
                _ => {}
            }
        }
    }
    let (key, title) = match &dialog {
        Dialog::Route(purpose) => (
            "sync route",
            match purpose {
                Purpose::Pull => "Pull and review",
                Purpose::Fetch => "Fetch remote branches",
                Purpose::Push => "Review push",
                Purpose::Commit => "Commit & Push",
            },
        ),
        Dialog::Integrate(..) => ("incoming commits", "Pull · Review incoming commits"),
        Dialog::Failed { .. } => ("publication error", "Check publication"),
    };
    let mut review = None;
    let mut done = false;
    let closed = sheet::show(ctx, key, "Remote repository", title, |ui| match &dialog {
        Dialog::Route(purpose) => done = session.sync.route_dialog(ui, *purpose, profile),
        Dialog::Integrate(tracking, _) => {
            if let Some(mode) = integration(ui, session, tracking, always_preview) {
                review = Some((tracking.clone(), mode));
            }
        }
        Dialog::Failed {
            message,
            route,
            same_source,
        } => {
            endpoint(ui, route.remote());
            route_line(ui, &route.label());
            ui.colored_label(AMBER, message);
            // Commit & Push prefixes the provider error with the local commit receipt.
            crate::setup::for_error(ui, message.lines().last().unwrap_or_default());
            let blocked = if session.unrefreshed_commit.is_some() {
                Some("Close this dialog and press F5 to refresh before comparing tips.")
            } else if !same_source {
                Some(
                    "The local branch or tip changed. Review the original branch before comparing.",
                )
            } else {
                None
            };
            if let Some(reason) = blocked {
                sheet::note(ui, reason);
                done = sheet::footer(ui, "Close", true, false) == sheet::Reply::Accept;
                return;
            }
            sheet::note(
                ui,
                "Local commits remain in history. Fetch the latest remote changes and compare both tips before retrying.",
            );
            let tracking = route.tracking();
            if pair(&session.repo, &tracking).is_some()
                && sheet::action(ui, "Compare last fetched tips").clicked()
            {
                review = Some((tracking.clone(), Mode::Compare));
                return;
            }
            let sync = &mut session.sync;
            if let Some(routes) = &sync.routes
                && sync.remote() == Some(route.remote())
                && !sync.missing_account()
            {
                if confirm(ui, "Fetch and compare") {
                    sync.queued = Some(Command::fetch(
                        routes,
                        &route.remote().name,
                        sync.account.clone(),
                        sync.connection.clone(),
                        Next::Compare(tracking),
                    ));
                    done = true;
                }
            } else if sheet::footer(ui, "Close", true, false) == sheet::Reply::Accept {
                ui.close();
            }
        }
    });
    if !closed && !done && review.is_none() {
        session.sync.dialog = Some(dialog);
    }
    if let Some((tracking, mode)) = review
        && let Some(mut pair) = pair(&session.repo, &tracking)
    {
        if mode == Mode::Merge && !always_preview && !ctx.input(|i| i.modifiers.shift) {
            session.branches.request = Some(crate::operation::Request::MergeIfClean(pair));
        } else {
            // Merge brings upstream into local. Rebase moves local onto upstream.
            if mode == Mode::Rebase {
                pair.swap();
            }
            session.branches.review = Some(ReviewView::new(ctx, &session.repo, pair, mode));
        }
    }
    session.sync.queued.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catch_up_during_route_loading_rechecks_the_destination_and_account() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let endpoint = "https://git.example/team/notes.git";
        assert!(
            crate::tests::git(dir.path())
                .args(["remote", "add", "origin", endpoint])
                .status()
                .unwrap()
                .success()
        );
        let repo = Arc::new(Repository::open(dir.path()).unwrap());
        let ctx = Context::default();
        let finish = |sync: &mut SyncView| {
            let (loaded, send) = sync.job.as_mut().unwrap().hold_result();
            assert!(send.send(Ok(loaded)).is_ok());
            sync.poll(&ctx);
            assert!(!sync.loading_routes() && !sync.is_commit_push());
        };
        let bind = |sync: &mut SyncView, id| {
            let login = Connection::from_profile("https://git.example", "sam", id).unwrap();
            sync.set_account(Some("sam".into()), true, Some(login));
        };
        let mut original = SyncView::new(&repo);
        finish(&mut original);
        bind(&mut original, 7);
        let routes = original.routes().unwrap().clone();
        let destination = routes
            .destination(&repo, "origin", "topic", original.account.clone())
            .unwrap()
            .with_connection(original.connection.as_ref());
        original.commit = Some(destination.clone());
        let delayed = |latest| {
            let mut sync = SyncView::new(&repo);
            sync.restore(&original);
            let (old, send) = sync.job.as_mut().unwrap().hold_result();
            sync.catch_up(latest);
            assert!(send.send(Ok(old)).is_err());
            sync
        };
        let mut unchanged = delayed(Ok(routes.clone()));
        finish(&mut unchanged);
        bind(&mut unchanged, 7);
        assert_eq!(unchanged.commit_route(), Some(destination));

        let mut replaced = delayed(Ok(routes.clone()));
        finish(&mut replaced);
        bind(&mut replaced, 8);
        assert!(!replaced.is_commit_push());
        bind(&mut replaced, 7);
        assert!(!replaced.is_commit_push());

        let mut removed = routes.clone();
        removed.remotes.clear();
        removed.preferred = None;
        for latest in [Ok(removed), Err(io::Error::other("Unreadable routes"))] {
            let mut changed = delayed(latest);
            // A second catch-up can arrive before the first result is polled.
            changed.catch_up(Ok(routes.clone()));
            finish(&mut changed);
            bind(&mut changed, 7);
            assert!(!changed.is_commit_push());
        }
    }

    #[test]
    fn fetch_for_a_failed_push_never_compares_a_different_checkout() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        assert!(
            crate::tests::git(dir.path())
                .args(["remote", "add", "origin", "."])
                .status()
                .unwrap()
                .success()
        );
        let repo = Repository::open(dir.path()).unwrap();
        let routes = Routes::read(&repo).unwrap();
        let tracking = "refs/remotes/origin/main";
        let fetch = || {
            let mut command = Command::fetch(
                &routes,
                "origin",
                None,
                None,
                Next::Compare(tracking.into()),
            );
            command.perform(&repo).unwrap();
            command
        };
        let first = fetch();
        let mut original = Session::open(dir.path().into()).unwrap();
        first.apply(&mut original, Ok(()));
        assert_eq!(original.sync.compare.as_deref(), Some(tracking));
        let second = fetch();
        assert!(
            crate::tests::git(dir.path())
                .args(["switch", "-qc", "another"])
                .status()
                .unwrap()
                .success()
        );
        let mut changed = Session::open(dir.path().into()).unwrap();
        assert_eq!(changed.repo.head, repo.head);
        second.apply(&mut changed, Ok(()));
        assert!(changed.sync.compare.is_none());
        assert!(
            changed
                .warning
                .as_deref()
                .unwrap()
                .contains("changed during fetch")
        );
    }

    #[test]
    fn toolbar_request_shortcut_requires_confirmed_publication() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let endpoint = "https://git.example/team/notes.git";
        assert!(
            crate::tests::git(dir.path())
                .args(["remote", "add", "origin", endpoint])
                .status()
                .unwrap()
                .success()
        );
        let repo = Repository::open(dir.path()).unwrap();
        let account = Connection::from_profile("https://git.example", "sam", 7).unwrap();
        let route = Routes::read(&repo)
            .unwrap()
            .destination(&repo, "origin", "published/topic", Some("sam".into()))
            .unwrap()
            .with_connection(Some(&account));
        for reason in ["Push rejected", "Push unconfirmed"] {
            let mut failed = Session::open(dir.path().into()).unwrap();
            Command::push(route.clone()).apply(&mut failed, Err(io::Error::other(reason)));
            assert!(failed.branches.receipt.is_none() && failed.branches.published.is_none());
            assert!(
                matches!(failed.sync.dialog, Some(Dialog::Failed { message, same_source: true, .. }) if message == reason)
            );
        }
        let mut tab = Session::open(dir.path().into()).unwrap();
        Command(Box::new(Task::Push(route, "Pushed".into()))).apply(&mut tab, Ok(()));
        assert_eq!(tab.branches.receipt.as_deref(), Some("Pushed"));
        let (access, branch) = tab.branches.published.unwrap();
        assert_eq!(branch, "published/topic");
        assert_eq!(access.endpoint, endpoint);
        assert_eq!(access.connection, Some(account));
    }

    #[test]
    fn connected_https_requires_exact_account_and_visible_route_before_direct_push() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let run = |args: &[&str]| {
            assert!(
                crate::tests::git(dir.path())
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        run(&[
            "remote",
            "add",
            "origin",
            "https://git.example/team/notes.git",
        ]);
        run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        run(&["branch", "--set-upstream-to=origin/main", "main"]);
        let ctx = Context::default();
        setup(&ctx);
        let mut tab = Session::open(dir.path().into()).unwrap();
        let start = std::time::Instant::now();
        while tab.sync.job.is_some() {
            assert!(start.elapsed() < Duration::from_secs(10));
            tab.sync.poll(&ctx);
            std::thread::sleep(Duration::from_millis(8));
        }
        let login = |user: &str| Connection::from_profile("https://git.example", user, 35).unwrap();
        let fit = |sync: &SyncView| {
            let mut answer = false;
            let _ = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let tools = sync.measure_toolbar(ui);
                    answer = tools.route.as_ref().is_some_and(|route| {
                        assert!(!SyncView::direct_push(route, tools.fits, false));
                        SyncView::direct_push(route, tools.fits, true)
                    });
                });
            });
            answer
        };
        tab.sync.set_account(Some("alex".into()), true, None);
        assert!(!fit(&tab.sync));
        let origin = tab.sync.remote().unwrap();
        assert!(!tab.sync.direct_transfer(origin, false));
        assert!(tab.sync.direct_transfer(origin, true));
        tab.sync
            .set_account(Some("alex".into()), true, Some(login("alex")));
        assert!(fit(&tab.sync));
        tab.sync.commit = tab.sync.tracked();
        assert!(tab.sync.commit_route().unwrap().connected());
        tab.sync
            .set_account(Some("sam".into()), true, Some(login("alex")));
        assert!(!fit(&tab.sync));
        assert!(tab.sync.commit_route().is_none());
        let long = "sam-way-too-long-for-the-toolbar";
        tab.sync
            .set_account(Some(long.into()), true, Some(login(long)));
        assert!(!fit(&tab.sync));
        tab.sync.set_account(None, true, None);
        assert!(tab.sync.missing_account() && tab.sync.queued.is_none());
    }

    #[test]
    fn push_review_exposes_the_route_and_requires_a_known_hosts_account_before_queuing() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        for args in [
            ["branch", "--set-upstream-to=side", "main"],
            ["config", "branch.main.pushRemote", "origin"],
        ] {
            assert!(
                crate::tests::git(dir.path())
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let url = "https://git.team.example/engineering/Compass.git";
        assert!(
            std::process::Command::new("git")
                .current_dir(dir.path())
                .args(["remote", "add", "origin", url])
                .status()
                .unwrap()
                .success()
        );
        let ctx = Context::default();
        setup(&ctx);
        let mut tab = Session::open(dir.path().into()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while tab.sync.job.is_some() {
            assert!(std::time::Instant::now() < deadline);
            tab.sync.poll(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        tab.sync.review(Purpose::Push);
        tab.sync.set_account(None, true, None);
        // No operation worker runs here. Reading a route and cancelling must
        // never even queue a transfer.
        let frame = |session: &mut Session, events| {
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(710., 650.))),
                    events,
                    ..Default::default()
                },
                |ctx| assert!(dialogs(ctx, session, &Default::default()).is_none()),
            );
            out.shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        frame(&mut tab, vec![]);
        let labels = frame(&mut tab, vec![]);
        assert!(labels.iter().any(|s| s == url), "{labels:?}");
        assert!(labels.iter().any(|s| s == "Choose account…"));
        assert!(!labels.iter().any(|s| s == "Push"));
        tab.sync.set_account(Some("alex".into()), true, None);
        frame(&mut tab, vec![]);
        let labels = frame(&mut tab, vec![]);
        for expected in [
            "Expected @alex",
            "main → origin/main",
            "This push keeps the current upstream (local branch side).",
            "Push",
        ] {
            assert!(labels.iter().any(|s| s == expected), "{labels:?}");
        }
        frame(
            &mut tab,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!tab.sync.busy());
        assert!(tab.sync.queued.is_none());
    }

    #[test]
    fn choosing_commit_push_preserves_the_checked_out_source_and_resets_on_account_change() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        for args in [
            &["remote", "add", "origin", "."][..],
            &["update-ref", "refs/remotes/origin/trunk", "HEAD"][..],
            &["branch", "--set-upstream-to", "origin/trunk", "main"][..],
        ] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(dir.path())
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
        let ctx = Context::default();
        let mut tab = Session::open(dir.path().into()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while tab.sync.job.is_some() {
            assert!(std::time::Instant::now() < deadline);
            tab.sync.poll(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        tab.select(&ctx, 7, false);
        assert!(tab.sync.commit_option().contains("main → origin/trunk"));
        assert!(!tab.sync.is_commit_push());
        tab.sync.choose_commit_push();
        assert!(tab.sync.commit_label().contains("main → origin/trunk"));
        assert!(tab.sync.queued.is_none());
        tab.sync.set_account(Some("alex".into()), true, None);
        assert_eq!(tab.sync.commit_label(), "Commit");
        tab.sync.set_account(None, true, None);
        tab.sync.choose_commit_push();
        assert!(tab.sync.take_account_request());
        assert!(tab.sync.queued.is_none());
    }
}
