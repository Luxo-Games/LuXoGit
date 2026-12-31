#![cfg_attr(
    all(not(debug_assertions), not(feature = "g4")),
    windows_subsystem = "windows"
)]

mod accounts;
mod branches;
mod changes;
mod clone;
mod columns;
mod dates;
mod diff_selection;
#[cfg(windows)]
mod direct3d;
mod document_find;
mod draft;
mod exit;
mod file_tree;
mod find;
mod folders;
#[cfg(feature = "g4")]
mod g4;
mod history;
mod hooks;
mod icons;
mod inspector;
mod lanes;
mod navigation;
mod notices;
mod operation;
mod profile;
mod projects;
mod resolve;
mod resume;
mod review;
mod session;
mod settings;
mod setup;
mod stash;
mod sync;
mod tabs;
#[cfg(test)]
mod tests;
mod theme;
mod tools;
mod updates;
mod viewer;
mod watch;
mod welcome;
mod workspace;

use eframe::egui::*;
use luxogit_core::Repository;
use session::{Job, Session};
use settings::Settings;
use std::{path::PathBuf, sync::Arc};
use theme::*;

type DesktopResult = Result<(), Box<dyn std::error::Error>>;

// Keep the app and the benchmark on the same input and paint path.
trait Client {
    fn raw_input_hook(&mut self, _ctx: &Context, _input: &mut RawInput) {}
    #[cfg(all(windows, feature = "g4"))]
    fn presented(&mut self, _cpu: f32, _present: std::time::Duration) {}
    fn update(&mut self, ctx: &Context, previous_cpu_seconds: f32);
}

struct Glow(Box<dyn Client>);

impl eframe::App for Glow {
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        self.0.raw_input_hook(ctx, input);
    }

    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.0
            .update(ctx, frame.info().cpu_usage.unwrap_or_default());
    }
}

fn main() -> DesktopResult {
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(tools::INTERRUPT)) {
        return Ok(tools::interrupt_console()?);
    }
    #[cfg(feature = "g4")]
    let started = std::time::Instant::now();
    // Let Git read the first page while the native window and renderer start.
    let path = std::env::args_os().nth(1);
    if path.as_deref() == Some(std::ffi::OsStr::new("--third-party-notices")) {
        return Ok(notices::export(std::env::args_os().nth(2).as_deref())?);
    }
    #[cfg(feature = "g4")]
    let benchmark = std::env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--g4"));
    #[cfg(feature = "g4")]
    let path = path.filter(|p| !benchmark || p != "--g4-startup");
    #[cfg(not(feature = "g4"))]
    let benchmark = false;
    let probe = path.as_deref() == Some(std::ffi::OsStr::new(updates::PROBE));
    let updates = if benchmark {
        Default::default()
    } else {
        let Some(updates) = updates::Updates::load(probe)? else {
            return Ok(());
        };
        updates
    };
    let opening = path
        .filter(|_| !probe)
        .map(|path| Opening::read(None, path.into()));
    let file = profile::path()
        .filter(|_| !benchmark)
        .map(|path| path.with_file_name("session.json"));
    let (resume, closed, restore_error) = resume::Resume::load(file);
    let icon = cup();
    let viewport = resume
        .viewport(ViewportBuilder::default())
        .with_title("LuXoGit")
        .with_min_inner_size([760.0, 480.0])
        .with_icon(icon.clone());
    let create = move |ctx: &Context, _renderer: &str| -> Box<dyn Client> {
        setup(ctx);
        let logo = ctx.load_texture(
            "LuXoGit",
            ColorImage::from_rgba_unmultiplied([128, 128], &icon.rgba),
            TextureOptions::LINEAR,
        );
        let app = App {
            accounts: Default::default(),
            clone: Default::default(),
            logo,
            tabs: vec![],
            closed,
            resume,
            exit: Default::default(),
            setup: if benchmark {
                Default::default()
            } else {
                setup::Setup::new(profile::path().map(|p| p.with_file_name("setup.json")))
            },
            updates,
            active: 0,
            opening,
            operation: None,
            watch: None,
            tools: Default::default(),
            error: restore_error,
            settings: Settings::load(),
        };
        #[cfg(feature = "g4")]
        if benchmark {
            return Box::new(g4::Run::new(app, started, _renderer));
        }
        Box::new(app)
    };
    #[cfg(windows)]
    if std::env::var("LUXOGIT_RENDERER").as_deref() != Ok("glow") {
        return direct3d::run(viewport, create);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "LuXoGit",
        options,
        Box::new(move |cc| {
            #[cfg(target_os = "macos")]
            exit::macos::install()?;
            folders::install(&cc.egui_ctx, rfd::FileDialog::new().set_parent(cc));
            Ok(Box::new(Glow(create(&cc.egui_ctx, "glow"))))
        }),
    )?;
    Ok(())
}

enum OpenMode {
    Focus,
    Refresh {
        original: Arc<Repository>,
        again: bool,
    },
    MergePreview(PathBuf),
}

struct Opening {
    job: Job<Session>,
    mode: OpenMode,
    initial: Option<watch::Initial>,
}

impl Opening {
    fn refresh(ctx: &Context, original: Arc<Repository>) -> Self {
        let root = original.root.clone();
        Self {
            job: Job::spawn(ctx, move || resume::open_saved(root)),
            mode: OpenMode::Refresh {
                original,
                again: false,
            },
            initial: None,
        }
    }

    fn read(ctx: Option<Context>, path: PathBuf) -> Self {
        let initial = watch::Initial::start(&path);
        Self::foreground(ctx, path, initial)
    }

    fn foreground(ctx: Option<Context>, path: PathBuf, initial: watch::Initial) -> Self {
        let before_refs = initial.before_refs();
        Self {
            job: Job::start(ctx, move || {
                let repo = Repository::open_with_root(&path, before_refs);
                #[cfg(target_os = "macos")]
                let repo = repo.map_err(|error| folders::open_error(&path, error));
                Session::from_repo(repo?)
            }),
            mode: OpenMode::Focus,
            initial: Some(initial),
        }
    }

    fn worktree(ctx: &Context, target: luxogit_core::WorktreeInUse, mode: OpenMode) -> Self {
        Self {
            job: Job::spawn(ctx, move || Session::from_repo(target.open()?)),
            mode,
            initial: None,
        }
    }
}

struct App {
    accounts: accounts::Picker,
    clone: clone::CloneView,
    logo: TextureHandle,
    tabs: Vec<Session>,
    closed: Vec<resume::Closed>,
    resume: resume::Resume,
    exit: exit::State,
    updates: updates::Updates,
    setup: setup::Setup,
    active: usize,
    opening: Option<Opening>,
    operation: Option<operation::Operation>,
    watch: Option<watch::Watch>,
    tools: tools::Workbench,
    error: Option<String>,
    settings: Settings,
}

impl App {
    fn open(&mut self, ctx: &Context, path: PathBuf) {
        self.error = None;
        self.opening = Some(Opening::read(Some(ctx.clone()), path));
    }

    fn refresh(&mut self, ctx: &Context) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        // Replacing a job drops its receiver but leaves the Git read running.
        // Let Open and other tabs finish. Only queue a repeat for this tab.
        if let Some(opening) = &mut self.opening {
            if let OpenMode::Refresh { original, again } = &mut opening.mode
                && Arc::ptr_eq(original, &tab.repo)
            {
                *again = true;
            }
            return;
        }
        self.error = None;
        self.opening = Some(Opening::refresh(ctx, tab.repo.clone()));
    }

    fn pick(&mut self, ctx: &Context) {
        if let Some(path) = folders::pick(ctx, "Open repository", None) {
            self.open(ctx, path);
        }
    }

    fn poll(&mut self, ctx: &Context) {
        self.finish_operation(ctx);
        if let Some(result) = self.opening.as_ref().and_then(|opening| opening.job.poll()) {
            let Opening { mode, initial, .. } = self.opening.take().unwrap();
            match (mode, result) {
                (OpenMode::Refresh { original, again }, result) => {
                    // A tab can move or close during the read. A new session at
                    // the same path must never receive this result or error.
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|t| Arc::ptr_eq(&t.repo, &original))
                    {
                        match result {
                            Ok(mut fresh) => {
                                fresh.restore(ctx, tab);
                                *tab = fresh;
                            }
                            Err(error) if !again => tab.warning = Some(error.to_string()),
                            Err(_) => {}
                        }
                        if again {
                            self.opening = Some(Opening::refresh(ctx, tab.repo.clone()));
                        }
                    }
                }
                (_, Err(e)) => self.error = Some(e.to_string()),
                (mode, Ok(mut session)) => {
                    let opened = session.repo.clone();
                    if let OpenMode::MergePreview(origin) = &mode {
                        // Transfer only after a successful, revalidated open. On
                        // cancellation or failure the original preview stays put.
                        let Some(source) = self.tabs.iter_mut().find(|t| &t.repo.root == origin)
                        else {
                            return;
                        };
                        let Some(mut review) = source.branches.review.take() else {
                            return;
                        };
                        source.workspace.restore_focus = true;
                        review.recheck_in(ctx, &session.repo);
                        session.branches.review = Some(review);
                    }
                    if let Some(index) = self
                        .tabs
                        .iter()
                        .position(|s| s.repo.root == session.repo.root)
                    {
                        let existing = &mut self.tabs[index];
                        // Ordinary opens focus an unchanged tab. Merge reviews
                        // need the newly read repository state.
                        if !matches!(mode, OpenMode::Focus)
                            || existing.repo.branch != session.repo.branch
                            || existing.repo.head != session.repo.head
                        {
                            session.restore(ctx, existing);
                            *existing = session;
                        }
                        if self.active != index {
                            self.active = index;
                            self.save_tab_change();
                        }
                    } else {
                        self.prepare_tab(ctx, &mut session);
                        self.active = self.tabs.len();
                        self.tabs.push(session);
                        self.save_tab_change();
                    }
                    // An open may have focused an existing tab, whose snapshot
                    // predates the new watcher even if the checkout path matches.
                    if Arc::ptr_eq(&self.tabs[self.active].repo, &opened)
                        && let Some(initial) = initial
                    {
                        self.watch = initial.attach(ctx, &opened);
                    }
                }
            }
        }
        self.poll_restore(ctx);
        // Restored tabs may never have been active. Populate their indicators
        // one worktree at a time without launching a watcher for each tab.
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if index != self.active && tab.changes.needs_status() {
                tab.changes.poll(ctx, &tab.repo);
                if tab.changes.reading() {
                    break;
                }
            }
        }
        if let Some(session) = self.tabs.get_mut(self.active) {
            session.poll(ctx);
            if session.warning.is_some() {
                self.error = session.warning.take();
            }
        }
        self.watch_active(ctx);
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let session = &mut self.tabs[self.active];
        let mut refresh = false;
        let width = ui.available_width();
        // Keep the five everyday actions and the actual push route visible.
        // On compact windows they share a second strip as in the mockup.
        let tools = session.sync.measure_toolbar(ui);
        let tools_width = tools.width;
        let right_width = 184.;
        let branch_min = if session.repo.branch.is_none() {
            162.
        } else {
            120.
        };
        let wrap = width <= 835. || width < tools_width + right_width + branch_min;
        let center = if wrap {
            (width - tools_width) * 0.5
        } else {
            ((width - tools_width) * 0.5).min(width - tools_width - right_width)
        };
        let branch_end = if wrap { width - right_width } else { center };
        let (bar, _) =
            ui.allocate_exact_size(vec2(width, if wrap { 88. } else { 44. }), Sense::hover());
        let top = bar.with_max_y(bar.top() + 44.);
        let actions = bar.with_min_y(bar.bottom() - 44.);
        if wrap {
            ui.painter()
                .hline(bar.x_range(), top.bottom() - 0.5, (1., LINE));
        }
        ui.painter()
            .hline(bar.x_range(), bar.bottom() - 0.5, (1., LINE));
        let group = |ui: &mut Ui, row: Rect, start: f32, end: f32, dir: Layout| {
            let rect = Rect::from_x_y_ranges(bar.left() + start..=bar.left() + end, row.y_range());
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(dir));
            child.spacing_mut().item_spacing.x = 3.;
            child
        };
        {
            let ui = &mut group(
                ui,
                top,
                10.,
                branch_end - 4.,
                Layout::left_to_right(Align::Center),
            );
            let branch = session
                .repo
                .branch
                .as_deref()
                .map(|name| name.trim_start_matches("refs/heads/").to_owned())
                .unwrap_or_else(|| match session.repo.head.as_deref() {
                    Some(id) => format!("Detached HEAD · {}", &id[..8]),
                    None => "No HEAD".into(),
                });
            let head = session.repo.head.clone();
            let detached = session.repo.branch.is_none() && head.is_some();
            let font = FontId::proportional(if width >= 1320. { 15. } else { 14. });
            let label_width = ui
                .painter()
                .layout_no_wrap(branch.clone(), font.clone(), TEXT)
                .size()
                .x;
            let reserve = if detached { 94. } else { 62. };
            let name_width = label_width.min((ui.available_width() - reserve).max(40.));
            let (r, head_button) =
                ui.allocate_exact_size(vec2(name_width + 37., 34.), Sense::click_and_drag());
            let ink = icons::tool_bg(ui, &head_button, "Current branch");
            icons::paint(ui, "Branch", r.left_center() + vec2(17., 0.), 22., ink);
            text(
                ui.painter(),
                r.left() + 35.,
                r.center().y,
                name_width + 1.,
                &branch,
                font,
                if detached { AMBER } else { ink },
            );
            let head_button = head_button.on_hover_text(format!("{branch}\nGo to HEAD"));
            if let Some(r) = session.repo.refs.first()
                && Some(&r.name) == session.repo.branch.as_ref()
            {
                let style = history::Pill {
                    owner: None,
                    kind: Some(r.kind),
                    dual: false,
                    checked: true,
                    color: GREEN,
                };
                session
                    .branches
                    .reference(ui, &session.repo, r, &head_button, style);
            }
            let (r, actions) = ui.allocate_exact_size(vec2(22., 32.), Sense::click());
            let ink = icons::tool_bg(ui, &actions, "Branches");
            icons::paint(ui, "Down", r.center() + vec2(-3., 3.), 13., ink);
            session
                .branches
                .checkout_menu(&actions.on_hover_text("Checkout a branch"), &session.repo);
            if detached {
                let create = if ui.available_width() >= 139. {
                    ui.button("Create branch here")
                } else {
                    let (rect, hit) = ui.allocate_exact_size(vec2(29., 32.), Sense::click());
                    let ink = icons::tool_bg(ui, &hit, "Create branch here");
                    icons::paint(ui, "Plus", rect.center(), 20., ink);
                    hit.on_hover_text("Create branch here")
                };
                if create.clicked()
                    && let Some(id) = &head
                {
                    session.branches.create_here(ui.ctx(), id, create.id);
                }
            }
            if head_button.clicked()
                && let Some(id) = head
            {
                session.branches.review = None;
                session.seek(ui.ctx(), id, false);
            }
        }
        {
            let ui = &mut group(
                ui,
                actions,
                center,
                center + tools_width,
                Layout::left_to_right(Align::Center),
            );
            ui.spacing_mut().item_spacing.x = tools.gap;
            session
                .sync
                .toolbar(ui, &session.repo, tools, &self.settings.view);
            let (divider, _) = ui.allocate_exact_size(vec2(13., 21.), Sense::hover());
            ui.painter().vline(
                divider.center().x,
                divider.y_range(),
                (1., Color32::from_rgb(60, 67, 78)),
            );
            session.stash.toolbar(ui, &session.repo);
        }
        {
            let ui = &mut group(
                ui,
                top,
                width - right_width,
                width - 9.,
                Layout::right_to_left(Align::Center),
            );
            let more = icons::tool(ui, "More", "", false, true).on_hover_text("More actions");
            Popup::menu(&more)
                .frame(branches::visuals::menu_frame().inner_margin(6))
                .show(|ui| {
                    use branches::quick::item;
                    ui.set_width(226.);
                    ui.spacing_mut().item_spacing.y = 1.;
                    if item(ui, "Branch", "Branch actions…", false).clicked() {
                        session
                            .branches
                            .picker(ui.ctx(), &session.repo, None, Some(more.id));
                        ui.close();
                    }
                    if item(ui, "Changes", "Working Changes", session.changes.open).clicked() {
                        session.branches.review = None;
                        session.changes.open = true;
                        if session.has_changes_row() {
                            session.reveal_changes();
                        }
                        ui.close();
                    }
                    ui.separator();
                    let at = session
                        .selected
                        .and_then(|i| session.entries.get(i))
                        .map(|e| &e.commit.id)
                        .or(session.repo.head.as_ref());
                    let create = ui
                        .add_enabled_ui(at.is_some(), |ui| item(ui, "Plus", "New branch…", false))
                        .inner;
                    if create.clicked()
                        && let Some(id) = at
                    {
                        session.branches.create_here(ui.ctx(), id, create.id);
                        ui.close();
                    }
                    for (title, mode) in [
                        ("Merge…", branches::Mode::Merge),
                        ("Rebase…", branches::Mode::Rebase),
                        ("Compare…", branches::Mode::Compare),
                        ("Squash merge…", branches::Mode::Squash),
                    ] {
                        if ui
                            .add_enabled_ui(session.repo.refs.len() > 1, |ui| {
                                item(
                                    ui,
                                    if mode == branches::Mode::Compare {
                                        "History"
                                    } else {
                                        "Branch"
                                    },
                                    title,
                                    false,
                                )
                            })
                            .inner
                            .clicked()
                        {
                            session
                                .branches
                                .choose_action(ui.ctx(), &session.repo, mode);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if item(ui, "Repository", "Repository account…", false).clicked() {
                        session.sync.request_account();
                        ui.close();
                    }
                    if item(ui, "Tools", "Repository tools…", false).clicked() {
                        self.tools.open(session);
                        ui.close();
                    }
                    if item(ui, "Folder", "Terminal", self.tools.terminal_open(session)).clicked() {
                        self.tools.toggle_terminal(session);
                        ui.close();
                    }
                    if item(ui, "Fetch", "Refresh   F5", false).clicked() {
                        refresh = true;
                        ui.close();
                    }
                });
            let layout = icons::tool(ui, "Layout", "Layout", false, true).on_hover_text("Layout");
            self.settings.layout_popup(&layout, session);
            find::button(ui, session);
        }
        if refresh {
            self.refresh(ui.ctx());
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.settings.editing() || Popup::is_any_open(ctx) {
            return;
        }
        if self.tabs.get(self.active).is_some_and(|s| {
            s.viewer.as_ref().is_some_and(viewer::Viewer::busy)
                || s.find.busy()
                || s.branches.busy()
                || s.stash.busy()
                || s.sync.busy()
                || s.changes.reviewing_draft()
                || s.changes.editor.is_some()
        }) {
            return;
        }
        if ctx.input_mut(|i| toggle_shortcut(i, Modifiers::COMMAND, Key::O)) {
            self.pick(ctx);
            return;
        }
        let Some(session) = self.tabs.get_mut(self.active) else {
            return;
        };
        if ctx.input_mut(|i| toggle_shortcut(i, Modifiers::COMMAND, Key::F)) {
            session.find.open();
            return;
        }
        if !session.find.trail.is_empty()
            && session.branches.review.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowLeft))
        {
            session.back(ctx);
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::F5)) {
            self.refresh(ctx);
            return;
        }
        // The file pane owns Escape and editor navigation.
        if self.tabs[self.active].viewer.is_some() {
            return;
        }
        if ctx.memory(|m| m.focused()).is_some_and(|id| {
            self.tabs
                .iter()
                .any(|tab| id == Id::new("worktree tab").with(&tab.repo.root))
        }) {
            return;
        }
        let session = &mut self.tabs[self.active];
        if session.changes.open && session.branches.review.is_none() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                session.changes.escape();
                if !session.changes.open && session.has_changes_row() {
                    session.reveal_changes();
                }
            }
            return;
        }
        if session.entries.is_empty() {
            return;
        }
        if session.branches.review.is_some() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                session.branches.review = None;
                session.workspace.restore_focus = true;
            }
            return;
        }
        let focus = ctx.memory(|m| m.focused());
        let current = session.selected.unwrap_or(0);
        if (focus.is_none() || focus == Some(session.row_id(current)))
            && ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F10))
        {
            session.branches.commit_menu(
                ctx,
                &session.entries[current].commit,
                &session.repo,
                session.row_id(current),
                None,
            );
            return;
        }
        if session.seeking() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            session.cancel_jump();
            return;
        }
        if session.showing_details()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if session.workspace.view == workspace::View::Files {
                session.workspace.view = workspace::View::Details;
                session.workspace.restore_focus = true;
            } else {
                session.hide_details();
            }
            return;
        }
        if session.showing_details()
            && let Some(details) = &session.inspector
            && ctx.input(|i| i.key_pressed(Key::ArrowLeft))
            && details.can_return(focus)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft))
        {
            session.workspace.focus_graph = true;
            session.scroll_to = session.selected;
            if session.workspace.view == workspace::View::Files {
                session.workspace.view = workspace::View::Details;
            }
            return;
        }
        let Some(current) = session.navigate_rows(ctx, focus) else {
            return;
        };
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
            session.select(ctx, current, true);
            session.inspector.as_mut().unwrap().enter();
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            session.select(ctx, current, true);
        }
    }
}

impl Client for App {
    fn update(&mut self, ctx: &Context, _previous_cpu_seconds: f32) {
        if self.update_transition(ctx) {
            return;
        }
        self.resume.observe_window(ctx);
        if self.handle_quit(ctx) || self.review_profile(ctx) {
            return;
        }
        self.settings.apply_accessibility(ctx);
        if let Some(error) = history::owners::update(ctx, &mut self.settings.view.owner_images) {
            self.error = Some(error);
        }
        self.poll(ctx);
        self.track_commit_drafts(ctx);
        self.updates.poll(ctx);
        if self.setup.show(ctx, &self.updates) {
            if self.opening.is_some() || self.resume.restoring() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
            return;
        }
        self.show_tools(ctx);
        self.show_clone(ctx);
        self.account_dialog(ctx);
        if let Some(op) = &mut self.operation {
            op.hooks.show(ctx, &mut self.settings.view.git_hooks);
        }
        self.tab_shortcuts(ctx);
        if let Some(session) = self.tabs.get_mut(self.active) {
            session.sync.poll(ctx);
            let (user, required) = session
                .sync
                .account_endpoint()
                .filter(|_| session.sync.account_host().is_some())
                .map(|url| {
                    self.settings
                        .view
                        .accounts
                        .selection(&session.repo.root, url)
                })
                .unwrap_or_default();
            let connection = session
                .sync
                .account_endpoint()
                .and_then(|url| self.settings.view.accounts.connection(url, user.as_deref()));
            session.sync.set_account(user, required, connection);
        }
        let working = self.tools.busy()
            || self.operation.is_some()
            || self
                .opening
                .as_ref()
                .is_some_and(|o| matches!(o.mode, OpenMode::MergePreview(_)));
        let editing = self.tabs.get(self.active).is_some_and(|s| {
            s.changes.exporting()
                || s.changes.editor.is_some()
                || s.viewer.as_ref().is_some_and(viewer::Viewer::busy)
        });
        let saving = self
            .tabs
            .get(self.active)
            .and_then(|s| s.changes.editor.as_ref())
            .is_some_and(resolve::Editor::saving)
            || self
                .tabs
                .get(self.active)
                .and_then(|s| s.viewer.as_ref())
                .is_some_and(viewer::Viewer::saving)
            || self
                .tabs
                .get(self.active)
                .is_some_and(|s| s.changes.exporting());
        // A dirty viewer blocks repository shortcuts but its draft is searchable.
        if !working
            && !saving
            && !self.clone.busy()
            && !self.accounts.open
            && !self.settings.editing()
            && !Popup::is_any_open(ctx)
            && ctx.memory(|m| m.top_modal_layer().is_none())
            && let Some(session) = self.tabs.get_mut(self.active)
        {
            session.document_shortcuts(ctx);
        }
        if !working && !editing && !self.clone.busy() && !self.accounts.open {
            if let Some(session) = self.tabs.get_mut(self.active)
                && let Some(id) = session.branches.single_click(ctx)
            {
                session.follow(ctx, id);
            }
            self.shortcuts(ctx);
            if let Some(path) =
                ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
            {
                self.open(ctx, path);
            }
        }
        if self.tabs.is_empty() {
            TopBottomPanel::top("welcome updates")
                .frame(
                    Frame::NONE
                        .fill(CANVAS)
                        .inner_margin(Margin::symmetric(12, 6)),
                )
                .show(ctx, |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.update_button(ui);
                        setup::button(ui);
                    });
                });
        } else {
            TopBottomPanel::top("tabs")
                .frame(Frame::NONE.fill(Color32::from_rgb(19, 22, 28)))
                .show(ctx, |ui| {
                    ui.add_enabled_ui(!working && !saving, |ui| self.tab_bar(ui));
                });
        }
        if !self.tabs.is_empty() {
            TopBottomPanel::top("toolbar")
                .frame(Frame::NONE.fill(TOOLBAR))
                .show(ctx, |ui| {
                    ui.add_enabled_ui(!working && !editing, |ui| self.toolbar(ui));
                });
        }
        self.settings
            .finish_layout(ctx, &mut self.tabs, self.active);
        self.profile_warning(ctx);
        self.worktree_offer(ctx);
        if let Some(session) = self.tabs.get_mut(self.active) {
            navigation::notices(
                ctx,
                session,
                !working && !editing,
                &mut self.tools,
                &self.settings.view.accounts,
            );
        }
        let checkout = self
            .tabs
            .get(self.active)
            .and_then(|tab| tab.branches.checkout_blocker.as_ref());
        let watch_error = self.watch.as_ref().and_then(|watch| watch.error.as_ref());
        if let Some(error) = self.error.as_ref().or(checkout).or(watch_error) {
            // Keep checkout recovery attached to its own tab. A warning from a
            // different operation must never acquire a stash or retry action.
            let blocked = self.error.is_none() && checkout.is_some();
            let can_stash = blocked
                && self.tabs.get(self.active).is_some_and(|tab| {
                    tab.repo.head.is_some()
                        && !tab.changes.paused()
                        && tab.changes.counts().is_some_and(|(count, _)| count > 0)
                });
            let mut dismiss = false;
            let mut show_changes = false;
            let mut stash = false;
            TopBottomPanel::top("error")
                .frame(
                    Frame::NONE
                        .fill(TOOLBAR)
                        .inner_margin(Margin::symmetric(14, 9)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_top(|ui| {
                        let (icon, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                        let p = ui.painter();
                        p.circle_stroke(icon.center(), 8.0, (1.5, AMBER));
                        p.text(
                            icon.center(),
                            Align2::CENTER_CENTER,
                            "!",
                            FontId::monospace(14.0),
                            AMBER,
                        );
                        let reserve = if blocked {
                            if can_stash { 277. } else { 201. }
                        } else if luxogit_core::dependency::diagnosed(error) {
                            246.
                        } else {
                            91.
                        };
                        let width = (ui.available_width() - reserve).max(100.0);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            let (title, body) = error.split_once('\n').unwrap_or((error, ""));
                            ui.add(
                                Label::new(RichText::new(title).color(AMBER).size(16.0)).truncate(),
                            )
                            .on_hover_text(title);
                            if !body.is_empty() {
                                ScrollArea::vertical()
                                    .max_height(90.0)
                                    .min_scrolled_height(90.0)
                                    .show(ui, |ui| {
                                        ui.add(Label::new(RichText::new(body).size(14.0)).wrap());
                                    });
                            }
                        });
                        if blocked {
                            ui.add_enabled_ui(!working && !editing, |ui| {
                                ui.horizontal(|ui| {
                                    show_changes = ui
                                        .button(RichText::new("View changes").color(TEAL))
                                        .clicked();
                                    if can_stash {
                                        stash = ui
                                            .button("Stash…")
                                            .on_hover_text("Review local changes before stashing")
                                            .clicked();
                                    }
                                    dismiss = ui.button("Cancel").clicked();
                                });
                            });
                        } else {
                            setup::for_error(ui, error);
                            dismiss = ui.button("Dismiss").clicked();
                        }
                    });
                });
            if blocked && (dismiss || stash || show_changes) {
                let tab = &mut self.tabs[self.active];
                tab.branches.checkout_blocker = None;
                if show_changes {
                    tab.branches.review = None;
                    tab.changes.open = true;
                } else if stash {
                    tab.stash.load(ctx, &tab.repo, false);
                }
            } else if dismiss {
                if self.error.is_some() {
                    self.error = None;
                } else if let Some(watch) = &mut self.watch {
                    watch.error = None;
                }
            }
        }
        if self.opening.is_some() || self.resume.restoring() {
            // A startup job can predate the GUI context and its repaint hook.
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            TopBottomPanel::top("loading").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    let restoring = self.opening.is_none();
                    ui.label(if restoring {
                        "Restoring tabs…"
                    } else {
                        "Reading repository…"
                    });
                    if ui.button("Cancel").clicked() {
                        if restoring {
                            self.resume.cancel();
                            self.error.get_or_insert_with(|| {
                                "Tab restore canceled. Your saved session is unchanged. Choose whether to replace it when you quit.".into()
                            });
                        } else {
                            self.opening = None;
                        }
                    }
                });
            });
        }
        let Some(session) = self.tabs.get_mut(self.active) else {
            CentralPanel::default().show(ctx, |ui| self.welcome(ui));
            self.settings.persist(ctx);
            return;
        };
        if session.loading() || session.seeking() || self.operation.is_some() {
            TopBottomPanel::bottom("status")
                .frame(
                    Frame::NONE
                        .fill(PANEL)
                        .inner_margin(Margin::symmetric(12, 4)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        let count = session.entries.len();
                        let plus = if session.more() { "+" } else { "" };
                        ui.colored_label(
                            MUTED,
                            format!("{count}{plus} commit{}", if count == 1 { "" } else { "s" }),
                        );
                        if session.loading() {
                            ui.spinner();
                        }
                        if session.seeking()
                            && ui
                                .small_button("Cancel jump")
                                .on_hover_text("Esc")
                                .clicked()
                        {
                            session.cancel_jump();
                        }
                        ui.separator();
                        let branch = if let Some(op) = &self.operation {
                            ui.spinner();
                            op.label.clone()
                        } else {
                            session.repo.branch.as_deref().map_or_else(
                                || {
                                    session.repo.head.as_deref().map_or_else(
                                        || "No HEAD".to_owned(),
                                        |id| format!("Detached HEAD · {}", &id[..8]),
                                    )
                                },
                                |branch| format!("On {}", branch.trim_start_matches("refs/heads/")),
                            )
                        };
                        ui.scope(|ui| {
                            ui.set_max_width(ui.available_width().min(300.0));
                            let ink = if session.repo.branch.is_none() && self.operation.is_none() {
                                AMBER
                            } else {
                                TEAL
                            };
                            ui.add(Label::new(RichText::new(&branch).color(ink)).truncate())
                                .on_hover_text(branch);
                        });
                        ui.separator();
                        ui.add(
                            Label::new(
                                RichText::new(session.repo.root.display().to_string()).color(MUTED),
                            )
                            .truncate(),
                        );
                    });
                });
        }
        self.tools.terminal(ctx, session, working || editing);
        session.changes.recover_message(
            ctx,
            &session.repo,
            &mut session.sync,
            !working && !editing,
        );
        let review_target = CentralPanel::default()
            .frame(Frame::NONE.fill(CANVAS))
            .show(ctx, |ui| {
                if working {
                    ui.disable();
                }
                workspace::show(ui, session, &mut self.settings)
            })
            .inner;
        if let Some(target) = review_target {
            if self.opening.is_none() {
                self.error = None;
                let mode = OpenMode::MergePreview(session.repo.root.clone());
                self.opening = Some(Opening::worktree(ctx, target, mode));
            } else {
                self.error =
                    Some("Wait for the repository to finish loading before continuing.".into());
            }
        }
        session
            .branches
            .overlay(ctx, &session.repo, self.settings.view.always_preview_merges);
        session
            .branches
            .admin_dialog(ctx, &session.repo, &self.settings.view.accounts);
        viewer::follow_selection(ctx, session);
        let workspaces = &mut self.settings.view.workspaces;
        let prefs = &session.workspace.prefs;
        if workspaces.get(&session.repo.root) != Some(prefs) {
            if *prefs == workspace::Preferences::default() {
                workspaces.remove(&session.repo.root);
            } else {
                workspaces.insert(session.repo.root.clone(), prefs.clone());
            }
        }
        self.settings.dialogs(ctx, session);
        self.settings.persist(ctx);
        if !working
            && !editing
            && let Some(cmd) = sync::dialogs(ctx, session, &self.settings.view)
        {
            session.branches.request = Some(operation::Request::Sync(cmd));
        }
        if !working
            && !editing
            && let Some(cmd) = session.stash.dialogs(ctx, &session.repo)
        {
            session.branches.request = Some(operation::Request::Stash(cmd));
        }
        if !working && !editing {
            find::dialogs(ctx, session);
        }
        if std::mem::take(&mut session.workspace.open_settings) {
            self.manage_accounts(false);
            ctx.request_repaint();
            return;
        }
        if session.sync.take_account_request() {
            self.manage_accounts(true);
            ctx.request_repaint();
            return;
        }
        if let Some(request) = session.branches.request.take() {
            if session.viewer.as_ref().is_some_and(viewer::Viewer::busy) {
                self.error =
                    Some("Save or discard the file edits before changing the repository.".into());
            } else {
                self.begin_operation(ctx, request);
            }
        } else if !working && !editing {
            self.scheduled_fetch(ctx);
        }
    }
}
