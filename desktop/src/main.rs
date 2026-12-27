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
#[cfg(windows)]
mod direct3d;
mod find;
#[cfg(feature = "g4")]
mod g4;
mod history;
mod inspector;
mod lanes;
mod operation;
mod profile;
mod projects;
mod resolve;
mod review;
mod session;
mod settings;
mod stash;
mod sync;
mod tabs;
#[cfg(test)]
mod tests;
mod theme;
mod viewer;
mod workspace;

use eframe::egui::*;
use session::{Job, Session};
use settings::Settings;
use std::path::PathBuf;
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
    #[cfg(feature = "g4")]
    let started = std::time::Instant::now();
    // Let Git read the first page while the native window and renderer start.
    let path = std::env::args_os().nth(1);
    #[cfg(feature = "g4")]
    let benchmark = std::env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--g4"));
    #[cfg(feature = "g4")]
    let path = path.filter(|p| !benchmark || p != "--g4-startup");
    let opening = path.map(|path| Opening::read(None, path.into()));
    let icon = cup();
    let viewport = ViewportBuilder::default()
        .with_title("LuXoGit")
        .with_inner_size([1280.0, 760.0])
        .with_min_inner_size([760.0, 480.0])
        .with_icon(icon.clone());
    let create = move |ctx: &Context, _renderer: &str| -> Box<dyn Client> {
        setup(ctx);
        let logo = ctx.load_texture(
            "LuXoGit",
            ColorImage::from_rgba_unmultiplied([128, 128], &icon.rgba),
            TextureOptions::LINEAR,
        );
        let (settings, error) = Settings::load();
        let app = App {
            accounts: Default::default(),
            clone: Default::default(),
            logo,
            tabs: vec![],
            closed: Default::default(),
            active: 0,
            opening,
            operation: None,
            error,
            settings,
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
        Box::new(move |cc| Ok(Box::new(Glow(create(&cc.egui_ctx, "glow"))))),
    )?;
    Ok(())
}

struct Opening {
    job: Job<Session>,
    focus_existing: bool,
}

impl Opening {
    fn read(ctx: Option<Context>, path: PathBuf) -> Self {
        Self {
            job: Job::start(ctx, move || Session::open(path)),
            focus_existing: false,
        }
    }

    fn worktree(ctx: &Context, target: luxogit_core::WorktreeInUse) -> Self {
        Self {
            job: Job::spawn(ctx, move || Session::from_repo(target.open()?)),
            focus_existing: true,
        }
    }
}

struct App {
    accounts: accounts::Picker,
    clone: clone::CloneView,
    logo: TextureHandle,
    tabs: Vec<Session>,
    closed: std::collections::HashMap<PathBuf, Session>,
    active: usize,
    opening: Option<Opening>,
    operation: Option<operation::Operation>,
    error: Option<String>,
    settings: Settings,
}

impl App {
    fn open(&mut self, ctx: &Context, path: PathBuf) {
        self.error = None;
        self.opening = Some(Opening::read(Some(ctx.clone()), path));
    }

    fn pick(&mut self, ctx: &Context) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Open repository")
            .pick_folder()
        {
            self.open(ctx, path);
        }
    }

    fn poll(&mut self, ctx: &Context) {
        self.finish_operation(ctx);
        if let Some(result) = self.opening.as_ref().and_then(|opening| opening.job.poll()) {
            let focus_existing = self.opening.take().unwrap().focus_existing;
            match result {
                Err(e) => self.error = Some(e.to_string()),
                Ok(mut session) => {
                    if let Some(index) = self
                        .tabs
                        .iter()
                        .position(|s| s.repo.root == session.repo.root)
                    {
                        let existing = &mut self.tabs[index];
                        // Following an in-use branch should preserve an open
                        // tab's preview, drafts and focus. F5 still reloads it.
                        if !focus_existing
                            || existing.repo.branch != session.repo.branch
                            || existing.repo.head != session.repo.head
                        {
                            session.restore(ctx, existing);
                            *existing = session;
                        }
                        self.active = index;
                    } else {
                        if let Some(mut old) = self.closed.remove(&session.repo.root) {
                            session.restore(ctx, &mut old);
                        } else if let Some(prefs) =
                            self.settings.view.workspaces.get(&session.repo.root)
                        {
                            session.workspace.prefs = prefs.clone();
                        }
                        self.active = self.tabs.len();
                        self.tabs.push(session);
                    }
                }
            }
        }
        if let Some(session) = self.tabs.get_mut(self.active) {
            session.poll(ctx);
            if session.warning.is_some() {
                self.error = session.warning.take();
            }
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let session = &mut self.tabs[self.active];
        let mut pick = false;
        let mut refresh = false;
        let compact = ui.available_width() < 1240.0 || session.repo.branch.is_none();
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            ui.add_space(8.0);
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
            if session.repo.branch.is_some() {
                let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                checkmark(ui.painter(), rect.center());
            }
            let head_button = ui
                .scope(|ui| {
                    ui.set_max_width(if detached {
                        224.0
                    } else {
                        (ui.available_width() - if compact { 580.0 } else { 1100.0 })
                            .clamp(64.0, 245.0)
                    });
                    ui.add_enabled(
                        head.is_some(),
                        Button::new(RichText::new(&branch).color(if detached {
                            AMBER
                        } else {
                            GREEN
                        }))
                        .frame(false)
                        .truncate()
                        .min_size(vec2(0.0, 30.0)),
                    )
                    .on_hover_text(format!("{branch}\nGo to HEAD"))
                })
                .inner;
            if let Some(r) = session.repo.refs.first()
                && Some(&r.name) == session.repo.branch.as_ref()
            {
                let style = history::Pill {
                    kind: Some(r.kind),
                    dual: false,
                    checked: true,
                    color: GREEN,
                };
                session
                    .branches
                    .reference(ui, &session.repo, r, &head_button, style);
            }
            if detached {
                let create = ui.button("Create branch here");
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
            let actions = ui
                .add_enabled(session.repo.refs.len() > 1, Button::new("Branches"))
                .on_hover_text(
                    "Check out or compare branches, or preview a merge or rebase   Shift+F10",
                )
                .on_disabled_hover_text("Open a repository with at least two refs.");
            if actions.clicked() {
                session
                    .branches
                    .picker(ui.ctx(), &session.repo, None, Some(actions.id));
            }
            if !compact {
                session.sync.toolbar(ui, &session.repo);
                ui.separator();
                session.stash.toolbar(ui, &session.repo);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                pick = primary(ui, "Open repository…")
                    .on_hover_text("Ctrl+O")
                    .clicked();
                ui.menu_button("More", |ui| {
                    ui.set_min_width(186.0);
                    let at = session
                        .selected
                        .and_then(|i| session.entries.get(i))
                        .map(|e| &e.commit.id)
                        .or(session.repo.head.as_ref());
                    let create = ui.add_enabled(at.is_some(), Button::new("New branch…"));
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
                            .add_enabled(session.repo.refs.len() > 1, Button::new(title))
                            .clicked()
                        {
                            session
                                .branches
                                .choose_action(ui.ctx(), &session.repo, mode);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Repository account…").clicked() {
                        session.sync.request_account();
                        ui.close();
                    }
                    if ui.button("Refresh   F5").clicked() {
                        refresh = true;
                        ui.close();
                    }
                });
                ui.menu_button("Layout", |ui| {
                    workspace::menu(ui, session);
                    self.settings.layout_menu(ui);
                });
                find::button(ui, session);
                if !compact
                    && ui
                        .selectable_label(session.changes.open, "Changes")
                        .clicked()
                {
                    session.branches.review = None;
                    session.changes.open = !session.changes.open;
                }
            });
        });
        if compact {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                session.sync.toolbar(ui, &session.repo);
                ui.separator();
                session.stash.toolbar(ui, &session.repo);
                if ui
                    .selectable_label(session.changes.open, "Changes")
                    .clicked()
                {
                    session.branches.review = None;
                    session.changes.open = !session.changes.open;
                }
            });
        }
        if refresh {
            let path = session.repo.root.clone();
            self.open(ui.ctx(), path);
        }
        if pick {
            self.pick(ui.ctx());
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.settings.editing() || Popup::is_any_open(ctx) {
            return;
        }
        if self.tabs.get(self.active).is_some_and(|s| {
            s.viewer.is_some()
                || s.find.busy()
                || s.branches.busy()
                || s.stash.busy()
                || s.sync.busy()
                || s.changes.editor.is_some()
        }) {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            self.pick(ctx);
        }
        let Some(session) = self.tabs.get_mut(self.active) else {
            return;
        };
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            session.find.open();
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::F5)) {
            let path = session.repo.root.clone();
            self.open(ctx, path);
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
                if !session.changes.open
                    && let Some(head) = session.graph_rows().changes
                {
                    session.scroll_to = Some(head);
                    session.workspace.focus_graph = false;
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
        if ctx.wants_keyboard_input() && focus != Some(session.row_id(current)) {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
            session.select(ctx, current, true);
            session.inspector.as_mut().unwrap().enter();
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            session.select(ctx, current, true);
        } else if let Some(next) = ctx.input(|i| {
            if i.key_pressed(Key::ArrowDown) {
                Some(session.selected.map_or(0, |n| n + 1))
            } else if i.key_pressed(Key::ArrowUp) {
                Some(current.saturating_sub(1))
            } else if i.key_pressed(Key::Home) {
                Some(0)
            } else {
                None
            }
        }) && next < session.entries.len()
        {
            session.scroll_to = Some(next);
            session.workspace.focus_graph = true;
            session.select(ctx, next, session.showing_details());
        }
    }
}

impl Client for App {
    fn update(&mut self, ctx: &Context, _previous_cpu_seconds: f32) {
        self.poll(ctx);
        self.show_clone(ctx);
        self.account_dialog(ctx);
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
            session.sync.set_account(user, required);
        }
        let working = self.operation.is_some();
        let editing = self
            .tabs
            .get(self.active)
            .is_some_and(|s| s.changes.editor.is_some() || s.viewer.is_some());
        let saving = self
            .tabs
            .get(self.active)
            .and_then(|s| s.changes.editor.as_ref())
            .is_some_and(resolve::Editor::saving)
            || self
                .tabs
                .get(self.active)
                .and_then(|s| s.viewer.as_ref())
                .is_some_and(viewer::Viewer::saving);
        if !working && !editing && !self.clone.busy() && !self.accounts.open {
            if let Some(session) = self.tabs.get_mut(self.active)
                && let Some(id) = session.branches.single_click(ctx)
            {
                session.seek(ctx, id, true);
            }
            self.shortcuts(ctx);
            if let Some(path) =
                ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
            {
                self.open(ctx, path);
            }
        }
        if !self.tabs.is_empty() {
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
        self.worktree_offer(ctx);
        if let Some(session) = self.tabs.get_mut(self.active)
            && let Some(receipt) = &session.branches.receipt
        {
            let mut dismiss = false;
            TopBottomPanel::top("merge result")
                .frame(
                    Frame::NONE
                        .fill(PANEL)
                        .inner_margin(Margin::symmetric(14, 7)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        checkmark(ui.painter(), r.center());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            dismiss = ui.button("Dismiss").clicked();
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(Label::new(RichText::new(receipt).color(GREEN)).truncate())
                                    .on_hover_text(receipt);
                            });
                        });
                    });
                });
            if dismiss {
                session.branches.receipt = None;
            }
        }
        if let Some(error) = &self.error {
            let mut dismiss = false;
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
                        let width = (ui.available_width() - 96.0).max(100.0);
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
                        dismiss = ui.button("Dismiss").clicked();
                    });
                });
            if dismiss {
                self.error = None;
            }
        }
        if self.opening.is_some() {
            // A startup job can predate the GUI context and its repaint hook.
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            TopBottomPanel::top("loading").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading repository…");
                    if ui.button("Cancel").clicked() {
                        self.opening = None;
                    }
                });
            });
        }
        let Some(session) = self.tabs.get_mut(self.active) else {
            CentralPanel::default().show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.5 - 140.0).max(0.0));
                    ui.image((self.logo.id(), vec2(104.0, 104.0)));
                    ui.label(RichText::new("LuXoGit").size(30.0).strong());
                    ui.colored_label(MUTED, "Explore the history of a local Git repository.");
                    ui.add_space(16.0);
                    if primary(ui, "Open repository…").clicked() {
                        self.pick(ctx);
                    }
                    ui.add_space(3.0);
                    ui.colored_label(MUTED, "Ctrl+O   ·   or drop a folder here");
                    if ui.button("Clone repository…").clicked() {
                        self.start_clone();
                    }
                    if ui.button("Hosting accounts…").clicked() {
                        self.manage_accounts(false);
                    }
                    if ui.button("Cloning settings…").clicked() {
                        self.clone_settings();
                    }
                });
            });
            if let Some(error) = self.settings.persist(ctx) {
                self.error = Some(error);
            }
            return;
        };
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
        CentralPanel::default()
            .frame(Frame::NONE.fill(CANVAS))
            .show(ctx, |ui| {
                if working || session.viewer.is_some() {
                    ui.disable();
                }
                workspace::show(ui, session, &mut self.settings);
            });
        session.branches.overlay(ctx, &session.repo);
        viewer::show(ctx, session);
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
        if let Some(error) = self.settings.persist(ctx) {
            self.error = Some(error);
        }
        if !working
            && !editing
            && let Some(cmd) = sync::dialogs(ctx, session)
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
        if session.sync.take_account_request() {
            self.manage_accounts(true);
            ctx.request_repaint();
            return;
        }
        if let Some(request) = session.branches.request.take() {
            self.begin_operation(ctx, request);
        }
    }
}
