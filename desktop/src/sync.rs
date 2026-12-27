//! Per-checkout routes are read in the background. Every transfer goes through
//! the same serialized operation worker as a branch checkout.
use crate::{
    Session,
    branches::{Mode, Pair},
    review::ReviewView,
    session::Job,
    theme::*,
};
use eframe::egui::*;
use luxogit_core::{
    Repository, Revision,
    sync::{Destination, Remote, Routes},
};
use std::{io, sync::Arc, time::Duration};

struct Loaded {
    routes: Routes,
    counts: Option<(usize, usize)>,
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
    Integrate(String),
    Failed(String, Box<Destination>),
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
    required: bool,
    picker: bool,
    dialog: Option<Dialog>,
    queued: Option<Command>,
    commit: Option<Destination>,
    restore: Option<Destination>,
    compare: Option<String>,
}

impl SyncView {
    pub fn new(repo: &Arc<Repository>) -> Self {
        let snapshot = repo.clone();
        let job = Job::start(None, move || {
            let routes = Routes::read(&snapshot)?;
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
            self.restore = previous.commit.clone().or_else(|| previous.restore.clone());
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
        match loaded {
            Err(error) => self.error = Some(error.to_string()),
            Ok(loaded) => {
                self.counts = loaded.counts;
                self.selected = loaded.routes.preferred.clone().unwrap_or_default();
                if let Some(saved) = &self.restore {
                    self.selected.clone_from(&saved.remote().name);
                }
                self.routes = Some(loaded.routes);
                self.restore_route();
            }
        }
    }

    fn restore_route(&mut self) {
        if let (Some(saved), Some(routes)) = (&self.restore, &self.routes)
            && let Ok(route) = routes.destination(
                &self.repo,
                &self.selected,
                saved.branch(),
                self.account.clone(),
            )
            && &route == saved
        {
            self.commit = self.restore.take();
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

    pub fn account_endpoint(&self) -> Option<&str> {
        Some(self.remote()?.endpoint())
    }

    pub fn set_account(&mut self, account: Option<String>, required: bool) {
        let account = account.map(|s| s.trim_start_matches('@').to_owned());
        if self.account != account || self.required != required {
            self.commit = None;
            self.queued = None;
            self.account = account;
            self.required = required;
            self.restore_route();
            self.restore = None;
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

    pub fn push_failed(&mut self, route: &Destination, message: String) {
        self.reset_commit();
        self.dialog = Some(Dialog::Failed(message, Box::new(route.clone())));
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
            self.required = false;
        }
        self.branch = upstream
            .map(|(_, b)| b)
            .or_else(|| self.repo.branch.as_deref()?.strip_prefix("refs/heads/"))
            .unwrap_or_default()
            .into();
        self.dialog = Some(Dialog::Route(purpose));
    }

    pub fn toolbar(&mut self, ui: &mut Ui, repo: &Repository, compact: bool) {
        use crate::icons;
        ui.scope(|ui| {
            ui.spacing_mut().button_padding.x = 6.0;
            ui.spacing_mut().item_spacing.x = 4.0;
            let disabled = self.commit_disabled();
            let reason = disabled
                .as_deref()
                .unwrap_or("Create a commit before pushing.");
            let fetchable = self.routes.as_ref().is_some_and(|r| !r.remotes.is_empty());
            if icons::tool(
                ui,
                "Fetch",
                if compact { "" } else { "Fetch" },
                false,
                fetchable,
            )
            .on_hover_text("Update remote-tracking branches without changing local files")
            .on_disabled_hover_text(reason)
            .clicked()
            {
                if let Some(routes) = &self.routes
                    && routes.remotes.len() == 1
                    && routes.remotes[0].host().is_none()
                {
                    self.queued = Some(Command::fetch(
                        routes,
                        &routes.remotes[0].name,
                        None,
                        Next::Receipt,
                    ));
                } else {
                    self.review(Purpose::Fetch);
                }
            }
            let upstream = self.routes.as_ref().and_then(|r| r.upstream.as_ref());
            let mut pull = upstream.map_or_else(
                || "Push a branch to set its upstream first.".into(),
                |(r, b)| format!("Fetch {r}/{b} and review integration"),
            );
            if let Some((ahead, behind)) = self.counts {
                pull.push_str(&format!("\n{behind} incoming · {ahead} outgoing"));
            }
            if icons::tool(
                ui,
                "Pull",
                if compact { "" } else { "Pull" },
                false,
                upstream.is_some() && repo.head.is_some(),
            )
            .on_hover_text(&pull)
            .on_disabled_hover_text(disabled.as_ref().unwrap_or(&pull))
            .clicked()
            {
                self.review(Purpose::Pull);
            }
            let route = self.tracked();
            let full = route
                .as_ref()
                .map(|d| d.label())
                .unwrap_or_else(|| "Choose a remote branch to publish".into());
            let destination = route
                .as_ref()
                .and_then(|_| {
                    full.split(" · ")
                        .next()?
                        .split_once(" → ")
                        .map(|(_, dest)| dest)
                })
                .unwrap_or_default();
            let font = FontId::proportional(12.);
            let destination_width = ui
                .painter()
                .layout_no_wrap(destination.into(), font.clone(), TEAL)
                .size()
                .x;
            let limit = if compact { 0. } else { 105. };
            let fits = !compact && !destination.is_empty() && destination_width <= limit;
            let inline = ui.ctx().content_rect().width() >= 1440.;
            let w = if compact {
                38.
            } else if inline {
                80. + destination_width.min(limit)
            } else {
                42. + destination_width.min(limit).max(38.)
            };
            let response = ui
                .add_enabled_ui(disabled.is_none() && repo.head.is_some(), |ui| {
                    let (r, hit) = ui.allocate_exact_size(vec2(w, 40.), Sense::click());
                    let ink = icons::tool_bg(ui, &hit, "Push");
                    icons::paint(ui, "Push", r.left_center() + vec2(19., 0.), 22., ink);
                    if !compact {
                        let stacked = !inline && !destination.is_empty();
                        ui.painter().text(
                            r.left_center() + vec2(36., if stacked { -8. } else { 0. }),
                            Align2::LEFT_CENTER,
                            "Push",
                            FontId::proportional(14.),
                            ink,
                        );
                        if !destination.is_empty() {
                            text(
                                ui.painter(),
                                r.left() + if inline { 74. } else { 36. },
                                r.center().y + if stacked { 8. } else { 1. },
                                limit,
                                destination,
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
                } else if fits
                    && let Some(route) = route
                    && route.remote().host().is_none()
                    && route.known_branch()
                {
                    self.queued = Some(Command::push(route));
                } else {
                    self.review(Purpose::Push);
                }
            }
            if self.account_host().is_some() {
                let handle = self
                    .account
                    .as_ref()
                    .map(|a| format!("@{a}"))
                    .unwrap_or_else(|| "Choose account".into());
                let w = ui
                    .painter()
                    .layout_no_wrap(handle.clone(), FontId::proportional(12.), MUTED)
                    .size()
                    .x
                    .min(if compact { 50. } else { 84. })
                    + 24.;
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
    Pull(String),
    Compare(String),
}

enum Task {
    Fetch(Routes, String, Option<String>, Next),
    Push(Destination, String),
}

pub struct Command(Box<Task>);

impl Command {
    fn fetch(routes: &Routes, remote: &str, account: Option<String>, next: Next) -> Self {
        Self(Box::new(Task::Fetch(
            routes.clone(),
            remote.to_owned(),
            account,
            next,
        )))
    }
    fn push(route: Destination) -> Self {
        Self(Box::new(Task::Push(route, String::new())))
    }
    pub fn label(&self) -> String {
        match self.0.as_ref() {
            Task::Push(route, _) => format!("Pushing {}…", route.label()),
            Task::Fetch(_, name, _, _) => format!("Fetching {name}…"),
        }
    }

    pub fn perform(&mut self, repo: &Repository) -> io::Result<()> {
        match self.0.as_mut() {
            Task::Fetch(routes, name, account, next) => {
                let tracking = match next {
                    Next::Receipt => None,
                    Next::Pull(reference) | Next::Compare(reference) => Some(reference.as_str()),
                };
                routes.fetch_as(repo, name, account.as_deref(), tracking)
            }
            Task::Push(route, message) => route.push(repo).map(|result| *message = result),
        }
    }

    pub fn apply(self, session: &mut Session, result: io::Result<()>) {
        match (*self.0, result) {
            (Task::Push(route, _), Err(error)) => {
                session.sync.push_failed(&route, error.to_string())
            }
            (_, Err(error)) => session.warning = Some(error.to_string()),
            (Task::Push(_, message), Ok(())) => session.branches.receipt = Some(message),
            (Task::Fetch(_, name, _, next), Ok(())) => match next {
                Next::Receipt => {
                    session.branches.receipt =
                        Some(format!("Fetched {name} · Local files unchanged"))
                }
                Next::Pull(reference) => session.sync.dialog = Some(Dialog::Integrate(reference)),
                Next::Compare(reference) => session.sync.compare = Some(reference),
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

    fn route_dialog(&mut self, ui: &mut Ui, purpose: Purpose) -> bool {
        let Some(routes) = &self.routes else {
            return false;
        };
        let publish = matches!(purpose, Purpose::Push | Purpose::Commit);
        ui.heading(match purpose {
            Purpose::Pull => "Pull and review",
            Purpose::Fetch => "Fetch remote branches",
            Purpose::Push => "Review push",
            Purpose::Commit => "Commit & Push",
        });
        ui.label(self.repo.root.display().to_string());
        ui.separator();
        let fixed = purpose == Purpose::Pull || (publish && routes.tracked_push().is_some());
        let before = self.selected.clone();
        if !fixed {
            ComboBox::from_label("Remote")
                .selected_text(if before.is_empty() {
                    "Choose…"
                } else {
                    &before
                })
                .show_ui(ui, |ui| {
                    for r in &routes.remotes {
                        ui.selectable_value(&mut self.selected, r.name.clone(), &r.name);
                    }
                });
            if publish {
                ui.label("Remote branch");
                ui.text_edit_singleline(&mut self.branch);
            }
        }
        let Some(remote) = routes.remote(&self.selected) else {
            return false;
        };
        if before != self.selected {
            // Wait one frame for the profile to bind this exact endpoint.
            // Never enable a transfer using another remote's identity.
            self.commit = None;
            self.restore = None;
            self.account = None;
            self.required = false;
            ui.ctx().request_repaint();
            return false;
        }
        ui.label(RichText::new(remote.endpoint()).color(TEAL));
        if let Some(host) = remote.host() {
            ui.label(format!("{host} · {}", remote.method()));
            let label = self
                .account
                .as_ref()
                .map(|name| format!("Expected @{name}"))
                .unwrap_or_else(|| "Identity unknown".into());
            ui.label(format!("{label}. Git uses the credentials or SSH key available on this computer. Verify the login before continuing."));
            if ui.button("Choose account…").clicked() {
                self.picker = true;
                return true;
            }
            if self.missing_account() {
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
                Ok(route) => route,
                Err(error) => {
                    ui.colored_label(AMBER, error.to_string());
                    return false;
                }
            };
            ui.label(RichText::new(route.label()).strong());
            ui.label(if route.known_branch() {
                "Update the existing branch. Git will reject a non-fast-forward push."
            } else {
                "Create this branch if absent. If it already exists, fetch and review first."
            });
            if routes.upstream.is_none() {
                ui.label("After the first successful push, track this branch.");
            }
            if purpose == Purpose::Commit {
                if primary(ui, "Use destination").clicked() {
                    self.commit = Some(route);
                    return true;
                }
            } else if primary(ui, "Push").clicked() {
                self.queued = Some(Command::push(route));
                return true;
            }
        } else {
            let next = if purpose == Purpose::Pull {
                let local = self
                    .repo
                    .branch
                    .as_deref()
                    .unwrap_or_default()
                    .trim_start_matches("refs/heads/");
                ui.label(
                    RichText::new(format!("{}/{} → {local}", self.selected, self.branch)).strong(),
                );
                Next::Pull(format!("refs/remotes/{}/{}", self.selected, self.branch))
            } else {
                Next::Receipt
            };
            ui.label(
                "Only remote-tracking branches will update. Local files and commits stay in place.",
            );
            if primary(
                ui,
                if purpose == Purpose::Pull {
                    "Fetch and review"
                } else {
                    "Fetch"
                },
            )
            .clicked()
            {
                self.queued = Some(Command::fetch(
                    routes,
                    &self.selected,
                    self.account.clone(),
                    next,
                ));
                return true;
            }
        }
        false
    }
}

pub fn dialogs(ctx: &Context, session: &mut Session) -> Option<Command> {
    let sync = &mut session.sync;
    sync.poll(ctx);
    if let Some(tracking) = sync.compare.take() {
        show_review(ctx, session, &tracking, Mode::Compare);
        return None;
    }
    let Some(dialog) = sync.dialog.take() else {
        return sync.queued.take();
    };
    let mut review = None;
    let response = Modal::new(Id::new(("sync", &session.repo.root))).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width()-64.0).clamp(210.0,480.0));
        let done = ScrollArea::vertical().max_height((ctx.content_rect().height()-110.0).max(100.0)).show(ui,|ui|{
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            match &dialog {
                Dialog::Route(purpose) => sync.route_dialog(ui,*purpose),
                Dialog::Integrate(tracking) => {
                    ui.heading("Pull · Review incoming commits");
                    let Some(pair) = pair(&session.repo,tracking) else {
                        ui.label("The upstream is unavailable. Check branch settings in Git.");
                        return false;
                    };
                    ui.label(pair.title(Mode::Merge));
                    if sync.job.is_some() {
                        ui.spinner();
                        return false;
                    }
                    match sync.counts {
                        Some((_,0)) => {ui.label("Already up to date.");},
                        Some((ahead,behind)) => {
                            ui.label(format!("{behind} incoming · {ahead} outgoing"));
                            if ahead != 0 {
                                ui.colored_label(AMBER,"These branches have diverged. Review a merge here or rebase the local branch onto the upstream in Git.");
                            }
                            if primary(ui,if ahead == 0 {"Review fast-forward"} else {"Review merge"}).clicked() {
                                review = Some((tracking.clone(),Mode::Merge));
                            }
                        },
                        None => {ui.label("Review the two tips before integrating.");}
                    }
                    if ui.button("Compare").clicked() {review = Some((tracking.clone(),Mode::Compare));}
                    review.is_some()
                }
                Dialog::Failed(message,route) => {
                    ui.heading("Check publication");
                    ui.label(route.label());
                    ui.colored_label(AMBER,message);
                    ui.label("Local commits remain in history. Fetch the latest remote changes and compare both tips before retrying.");
                    let tracking = route.tracking();
                    if pair(&session.repo,&tracking).is_some() && ui.button("Compare last fetched tips").clicked() {
                        review = Some((tracking.clone(),Mode::Compare));
                        return true;
                    }
                    if let Some(routes) = &sync.routes && sync.remote() == Some(route.remote()) && !sync.missing_account()
                        && primary(ui,"Fetch and compare").clicked() {
                        sync.queued = Some(Command::fetch(routes,&route.remote().name,sync.account.clone(),Next::Compare(tracking)));
                        return true;
                    }
                    false
                }
            }
        }).inner;
        ui.separator();
        ui.button("Cancel").clicked() || done
    });
    if !response.should_close() && !response.inner {
        sync.dialog = Some(dialog);
    }
    if let Some((tracking, mode)) = review {
        show_review(ctx, session, &tracking, mode);
    }
    session.sync.queued.take()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        tab.sync.set_account(Some("alex".into()), true);
        assert_eq!(tab.sync.commit_label(), "Commit");
        tab.sync.set_account(None, true);
        tab.sync.choose_commit_push();
        assert!(tab.sync.take_account_request());
        assert!(tab.sync.queued.is_none());
    }
}
