use super::*;
use luxogit_core::{RefKind, Revision};

fn field(ui: &mut Ui, label: &str, value: &mut String) {
    ui.label(RichText::new(label).size(12.).color(MUTED));
    ui.add(TextEdit::singleline(value).desired_width(f32::INFINITY));
}

fn multi(ui: &mut Ui, label: &str, value: &mut String, rows: usize) {
    ui.label(RichText::new(label).size(12.).color(MUTED));
    ui.add(
        TextEdit::multiline(value)
            .desired_width(f32::INFINITY)
            .desired_rows(rows)
            .font(TextStyle::Monospace),
    );
}

fn choose(ui: &mut Ui, label: &str, value: &mut String, items: impl Iterator<Item = String>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(label).color(MUTED));
        ComboBox::from_id_salt(label)
            .selected_text(if value.is_empty() {
                "Choose…"
            } else {
                value.as_str()
            })
            .width(248.)
            .show_ui(ui, |ui| {
                for item in items {
                    ui.selectable_value(value, item.clone(), item);
                }
            });
    });
}

fn remote(ui: &mut Ui, session: &Session, value: &mut String) {
    let Some(routes) = session.sync.routes() else {
        sheet::note(
            ui,
            "No remote information available. Refresh and check your Git configuration.",
        );
        return;
    };
    if routes.remote(value).is_none()
        && let Some(first) = routes.remotes.first()
    {
        value.clone_from(&first.name);
    }
    choose(
        ui,
        "Remote",
        value,
        routes.remotes.iter().map(|r| r.name.clone()),
    );
    if let Some(r) = routes.remote(value) {
        sheet::path(ui, r.endpoint());
    }
}

fn picker(ui: &mut Ui, label: &str, value: &mut String, save: bool) {
    field(ui, label, value);
    if ui
        .small_button(if save {
            "Choose new file…"
        } else {
            "Choose file…"
        })
        .clicked()
    {
        let dialog = rfd::FileDialog::new().set_title(label);
        if let Some(path) = if save {
            dialog.save_file()
        } else {
            dialog.pick_file()
        } {
            *value = path.display().to_string();
        }
    }
}

fn action(ui: &mut Ui, label: &str) -> bool {
    ui.add_space(3.);
    ui.add(Button::new(RichText::new(label).color(CANVAS).font(bold(14.))).fill(TEAL))
        .clicked()
}

fn choice(ui: &mut Ui, selected: &mut usize, labels: &[&str]) -> bool {
    let old = *selected;
    ui.horizontal_wrapped(|ui| {
        for (i, label) in labels.iter().enumerate() {
            ui.selectable_value(selected, i, *label);
        }
    });
    old != *selected
}

impl Form {
    pub(super) fn lookup(&mut self, ctx: &Context, session: &Session, account: Access) {
        let repo = Arc::clone(&session.repo);
        let source = self.branch.clone();
        self.error.clear();
        self.matches = None;
        self.job = Some(Job::spawn(ctx, move || {
            requests::Provider::published_requests(&account, &repo, &source).map(Loaded::Published)
        }));
    }

    pub(super) fn confirmation(&self) -> &'static str {
        match (self.page, self.part) {
            (Remotes, 0) => "Add remote",
            (Remotes, 1) => "Rename remote",
            (Remotes, 2) => "Change remote URL",
            (Remotes, _) => "Remove remote",
            (Tags, 0) => "Create tag",
            (Tags, 1) => "Delete local tag",
            (Tags, 2) => "Push tag",
            (Tags, _) => "Delete remote tag",
            (Identity, 0) => "Set local identity",
            (Identity, _) => "Remove local identity",
            (Worktree, 0) => "Create worktree",
            (Worktree, _) => "Remove worktree",
            (Patch, 2) => "Apply patch",
            (Patch, _) => "Export patch",
            (Signing, _) => "Sign and commit",
            (Publish, _) => "Force push with lease",
            (Rebase, 0) => "Start interactive rebase",
            (Picks, 0) => "Start cherry-picks",
            (Picks | Rebase, 1) => "Continue sequence",
            (Picks | Rebase, 2) => "Abort sequence",
            (Picks, 3) => "Skip empty pick",
            (Rebase, _) => "Amend stopped commit",
            (Bisect, _) => "Apply bisect step",
            (Flow, _) => "Run Git Flow",
            (Lfs, 0) => "Track pattern",
            (Lfs, _) => "Fetch LFS objects",
            (Submodules, _) => "Update submodule",
            (External, 0) => "Open external diff",
            (External, _) => "Save result",
            (Custom, _) => "Run action",
            (Requests, 0) => "Open request",
            (Requests, _) => "Post review",
            (Protection, _) => "Change protection",
            _ => "Confirm action",
        }
    }

    pub(super) fn create_fields(&mut self, ui: &mut Ui) {
        sheet::note(
            ui,
            "Choose an existing folder outside any repository. Existing files stay unstaged.",
        );
        field(ui, "Folder", &mut self.path);
        if ui.small_button("Choose folder…").clicked()
            && let Some(path) = crate::folders::pick(ui.ctx(), "Choose repository folder", None)
        {
            self.path = path.display().to_string();
        }
        field(ui, "Initial branch", &mut self.branch);
        if action(ui, "Create and open") {
            let (path, name) = (PathBuf::from(&self.path), self.branch.clone());
            self.error.clear();
            self.job = Some(Job::spawn(ui.ctx(), move || {
                Ok(Loaded::Created(tools::initialize(&path, &name)?.root))
            }));
        }
    }

    fn task(
        &mut self,
        ui: &Ui,
        session: &Session,
        job: impl FnOnce(&Repository) -> io::Result<Loaded> + Send + 'static,
    ) {
        self.output.clear();
        self.error.clear();
        let repo = Arc::clone(&session.repo);
        self.job = Some(Job::spawn(ui.ctx(), move || job(&repo)));
    }
    pub(super) fn review(&mut self, ui: &Ui, session: &Session, op: Action) {
        self.open_after = match &op {
            Action::AddWorktree { path, .. } | Action::NewWorktree { path, .. } => {
                Some(path.clone())
            }
            _ => None,
        };
        self.task(ui, session, move |repo| {
            Ok(Loaded::Preview(Preview::Plan(Box::new(op.review(repo)?))))
        });
    }
    fn modes(&mut self, ui: &mut Ui, labels: &[&str]) {
        if choice(ui, &mut self.part, labels) {
            self.output.clear();
            self.error.clear();
        }
    }
    fn select(&mut self, page: Page, profile: &Profile) {
        self.page = page;
        self.part = 0;
        self.path.clear();
        self.name.clear();
        self.value.clear();
        self.message.clear();
        self.detail.clear();
        self.output.clear();
        self.error.clear();
        self.permissions = None;
        self.requests = Default::default();
        self.published = None;
        self.matches = None;
        self.file.clone_from(&self.selected_file);
        self.commit.clone_from(&self.selected);
        self.branch.clone_from(&self.selected_branch);
        match page {
            Auto => {
                if let Some(schedule) = profile.fetch_schedules.get(&self.root) {
                    self.minutes = schedule.minutes;
                    self.remote.clone_from(&schedule.name);
                }
            }
            Flow => {
                let saved = profile.flow.get(&self.root).cloned().unwrap_or_default();
                self.branch = saved.develop;
                self.value = saved.production;
                self.detail = saved.feature;
            }
            Rebase => self.commit = "HEAD~2".into(),
            Picks => self.message.clone_from(&self.selected),
            Bisect => self.value = "HEAD".into(),
            External => {
                self.value = format!("{}^", self.selected);
                self.path = profile.diff_tool.clone().unwrap_or_default();
            }
            _ => {}
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        session: &Session,
        profile: &mut Profile,
        due: &mut BTreeMap<PathBuf, Instant>,
    ) {
        if let Some(i) = sheet::sections(ui, self.tab, &["Repository", "Advanced", "Integrations"])
            && i != self.tab
        {
            self.tab = i;
            self.select(SECTIONS[i][0].0, profile);
        }
        ui.horizontal_wrapped(|ui| {
            for &(page, label) in SECTIONS[self.tab] {
                if ui.selectable_label(page == self.page, label).clicked() && page != self.page {
                    self.select(page, profile);
                }
            }
        });
        ui.separator();
        let refs = |kind| {
            session
                .repo
                .refs
                .iter()
                .filter(move |r| r.kind == kind)
                .map(|r| r.short().to_owned())
        };
        let sequence = Action::Sequence;
        let mut op = None;
        match self.page {
            Remotes => {
                self.modes(ui, &["Add", "Rename", "Change URL", "Remove"]);
                if self.part != 0 {
                    remote(ui, session, &mut self.remote);
                }
                if self.part <= 1 {
                    field(
                        ui,
                        if self.part == 0 {
                            "Remote name"
                        } else {
                            "New name"
                        },
                        &mut self.name,
                    );
                }
                if matches!(self.part, 0 | 2) {
                    field(
                        ui,
                        "URL or absolute local path, without credentials",
                        &mut self.value,
                    );
                }
                if action(ui, "Review remote") {
                    let name = self.remote.clone();
                    op = Some(match self.part {
                        0 => Action::AddRemote(self.name.clone(), self.value.clone()),
                        1 => Action::RenameRemote(name, self.name.clone()),
                        2 => Action::EditRemote(name, self.value.clone()),
                        _ => Action::RemoveRemote(name),
                    });
                }
            }
            Tags => {
                self.modes(ui, &["Create", "Delete local", "Push one", "Delete remote"]);
                if self.part == 0 {
                    field(ui, "Tag name", &mut self.name);
                    field(ui, "Commit", &mut self.commit);
                    multi(
                        ui,
                        "Annotation · leave blank for a lightweight tag",
                        &mut self.message,
                        2,
                    );
                } else if self.part == 3 {
                    field(ui, "Server tag name", &mut self.name);
                } else {
                    choose(ui, "Tag", &mut self.name, refs(RefKind::Tag));
                }
                if self.part >= 2 {
                    remote(ui, session, &mut self.remote);
                }
                if action(ui, "Review tag") {
                    let name = self.name.clone();
                    op = Some(match self.part {
                        0 => Action::Tag {
                            name,
                            commit: self.commit.clone(),
                            message: self.message.clone(),
                        },
                        1 => Action::DeleteTag(name),
                        _ => {
                            let Some(access) = self.account(session, profile) else {
                                return;
                            };
                            Action::Publish {
                                access,
                                target: if self.part == 2 {
                                    Target::PushTag(name)
                                } else {
                                    Target::DeleteTag(name)
                                },
                            }
                        }
                    });
                }
            }
            Identity => {
                if ui.button("Show effective values and sources").clicked() {
                    self.task(ui, session, |r| tools::identity(r).map(Loaded::Text));
                }
                self.modes(ui, &["Set local author", "Remove overrides"]);
                if self.part == 0 {
                    field(ui, "Author name", &mut self.name);
                    field(ui, "Email", &mut self.value);
                }
                if action(ui, "Review identity") {
                    op = Some(Action::Identity(
                        (self.part == 0).then(|| (self.name.clone(), self.value.clone())),
                    ));
                }
            }
            Auto => {
                sheet::note(
                    ui,
                    "While this checkout is open, fetch only remote-tracking branches. No pull, tags or pruning.",
                );
                if let Some(s) = profile.fetch_schedules.get(&self.root) {
                    ui.label(format!("Enabled for {} every {} min", s.name, s.minutes));
                    sheet::path(ui, &s.endpoint);
                } else {
                    ui.label("Automatic fetch is off.");
                }
                remote(ui, session, &mut self.remote);
                ui.horizontal(|ui| {
                    ui.label("Interval in minutes");
                    ui.add(DragValue::new(&mut self.minutes).range(1..=1440));
                });
                ui.horizontal(|ui| {
                    if ui.button("Enable automatic fetch").clicked()
                        && let Some(access) = self.account(session, profile)
                    {
                        profile.fetch_schedules.insert(
                            self.root.clone(),
                            Schedule {
                                name: access.name,
                                endpoint: access.endpoint,
                                minutes: self.minutes,
                            },
                        );
                        due.remove(&self.root);
                        self.error.clear();
                    }
                    if ui.button("Pause").clicked() {
                        profile.fetch_schedules.remove(&self.root);
                        due.remove(&self.root);
                    }
                });
            }
            Worktree => {
                if ui.button("List worktrees").clicked() {
                    self.task(ui, session, |r| tools::worktrees(r).map(Loaded::Text));
                }
                self.modes(ui, &["Create and open", "Remove linked checkout"]);
                if self.part == 0 {
                    choose(ui, "Local branch", &mut self.branch, refs(RefKind::Local));
                    field(ui, "New absolute folder path", &mut self.path);
                } else {
                    field(ui, "Linked worktree folder", &mut self.path);
                    if ui.button("Choose worktree…").clicked()
                        && let Some(p) = crate::folders::pick(ui.ctx(), "Choose worktree", None)
                    {
                        self.path = p.display().to_string();
                    }
                    sheet::note(
                        ui,
                        "Close its tab first. Local edits and ignored files block removal.",
                    );
                }
                if action(ui, "Review worktree") {
                    let path = PathBuf::from(&self.path);
                    op = Some(if self.part == 0 {
                        Action::AddWorktree {
                            path,
                            branch: self.branch.clone(),
                        }
                    } else {
                        Action::RemoveWorktree(path)
                    });
                }
            }
            Patch => {
                self.modes(ui, &["Export commit", "Export staged", "Apply patch"]);
                if self.part == 0 {
                    field(ui, "Commit", &mut self.commit);
                }
                if self.part != 2 {
                    field(
                        ui,
                        "Relative file path · blank includes all changes",
                        &mut self.file,
                    );
                }
                picker(ui, "Patch file", &mut self.path, self.part != 2);
                if action(ui, "Preview patch") {
                    let path = PathBuf::from(&self.path);
                    op = Some(if self.part == 2 {
                        Action::Apply(path)
                    } else {
                        Action::Export {
                            path,
                            commit: (self.part == 0).then(|| self.commit.clone()),
                            file: self.file.clone(),
                        }
                    });
                }
            }
            Signing => {
                self.modes(ui, &["Sign commit", "Verify signature"]);
                if self.part == 0 {
                    if ui.button("Use configured signing key").clicked() {
                        self.task(ui, session, |r| {
                            Ok(Loaded::SigningKey(
                                tools::signing_key(r)?,
                                tools::identity(r)?,
                            ))
                        });
                    }
                    field(ui, "Signing key ID or SSH key path", &mut self.name);
                    multi(ui, "Message for staged changes", &mut self.message, 4);
                    if action(ui, "Review signed commit") {
                        op = Some(Action::Sign {
                            key: self.name.clone(),
                            message: self.message.clone(),
                        });
                    }
                } else {
                    field(ui, "Commit", &mut self.commit);
                    if action(ui, "Verify signature") {
                        let id = self.commit.clone();
                        self.task(ui, session, move |r| {
                            tools::signature(r, &id).map(Loaded::Text)
                        });
                    }
                }
            }
            Publish => {
                remote(ui, session, &mut self.remote);
                field(
                    ui,
                    "Server branch to replace with the current local tip",
                    &mut self.branch,
                );
                sheet::note(
                    ui,
                    "Requires a fresh server lookup. If the branch changes after review, the push will stop.",
                );
                if action(ui, "Review displaced commits")
                    && let Some(access) = self.account(session, profile)
                {
                    op = Some(Action::Publish {
                        access,
                        target: Target::ForceBranch(self.branch.clone()),
                    });
                }
            }
            Rebase | Picks => {
                let rebase = self.page == Rebase;
                if rebase {
                    self.modes(ui, &["Plan", "Continue", "Abort", "Amend stopped commit"]);
                } else {
                    self.modes(ui, &["Plan", "Continue", "Abort", "Skip empty pick"]);
                }
                match self.part {
                    0 if rebase => {
                        field(ui, "Last commit to keep unchanged", &mut self.commit);
                        if ui.button("Load commits").clicked() {
                            let base = self.commit.clone();
                            self.task(ui, session, move |r| {
                                tools::todo(r, &base).map(Loaded::Todo)
                            });
                        }
                        sheet::note(
                            ui,
                            "Reorder rows and set each verb to pick, edit, reword, squash, fixup or drop. Reword and edit stop for amendment. Subjects here are labels.",
                        );
                        multi(ui, "Oldest first", &mut self.message, 6);
                        if action(ui, "Review replay") {
                            op = Some(sequence(Sequence::Interactive {
                                base: self.commit.clone(),
                                todo: self.message.clone(),
                            }));
                        }
                    }
                    0 => {
                        let queued = session.branches.picks.len();
                        if queued > 0
                            && ui
                                .button(format!("Edit cherry-pick sequence ({queued})"))
                                .clicked()
                        {
                            self.graph_picks = true;
                            self.error.clear();
                            return;
                        }
                        multi(
                            ui,
                            "Commit IDs in replay order, one per line",
                            &mut self.message,
                            5,
                        );
                        if action(ui, "Review sequence") {
                            op = Some(sequence(Sequence::CherryPick(
                                self.message
                                    .split_ascii_whitespace()
                                    .map(str::to_owned)
                                    .collect(),
                            )));
                        }
                    }
                    3 if !rebase => {
                        sheet::note(
                            ui,
                            "If the current pick made no changes, you can skip it and keep earlier picks. Git will try the remaining commits in order.",
                        );
                        if action(ui, "Review skip") {
                            op = Some(sequence(Sequence::SkipEmptyPick));
                        }
                    }
                    3 => {
                        multi(ui, "Replacement commit message", &mut self.detail, 3);
                        if action(ui, "Review amendment") {
                            op = Some(sequence(Sequence::AmendStop(self.detail.clone())));
                        }
                    }
                    _ => {
                        sheet::note(
                            ui,
                            "After resolving conflicts, stage the results before continuing. Aborting may remove resolution edits.",
                        );
                        if action(ui, "Review paused operation") {
                            op = Some(sequence(Sequence::Resume {
                                rebase,
                                abort: self.part == 2,
                            }));
                        }
                    }
                }
            }
            Bisect => {
                self.modes(ui, &["Start", "Good", "Bad", "Skip", "Finish or cancel"]);
                if self.part == 0 {
                    field(ui, "Known good commit", &mut self.commit);
                    field(ui, "Known bad commit", &mut self.value);
                } else {
                    sheet::note(
                        ui,
                        "Mark the checked-out candidate after testing. Finish or cancel returns to the original checkout.",
                    );
                }
                if action(ui, "Review bisect step") {
                    op = Some(sequence(match self.part {
                        0 => Sequence::BisectStart {
                            good: self.commit.clone(),
                            bad: self.value.clone(),
                        },
                        1 => Sequence::Good,
                        2 => Sequence::Bad,
                        3 => Sequence::Skip,
                        _ => Sequence::Reset,
                    }));
                }
            }
            Flow => {
                let was_release = self.part >= 2;
                self.modes(
                    ui,
                    &[
                        "Start feature",
                        "Finish feature",
                        "Start release",
                        "Finish release",
                    ],
                );
                let release = self.part >= 2;
                if release != was_release {
                    let saved = profile.flow.get(&self.root).cloned().unwrap_or_default();
                    self.detail = if release {
                        saved.release
                    } else {
                        saved.feature
                    };
                }
                field(ui, "Development branch", &mut self.branch);
                if release {
                    field(ui, "Production branch", &mut self.value);
                }
                field(ui, "Prefix", &mut self.detail);
                if ui
                    .small_button("Remember these branches and prefix")
                    .clicked()
                {
                    let saved = profile.flow.entry(self.root.clone()).or_default();
                    saved.develop.clone_from(&self.branch);
                    if release {
                        saved.production.clone_from(&self.value);
                        saved.release.clone_from(&self.detail);
                    } else {
                        saved.feature.clone_from(&self.detail);
                    }
                    self.output = "Saved for this worktree.".into();
                }
                field(ui, "Name without prefix", &mut self.name);
                if action(ui, "Preview Git Flow") {
                    op = Some(Action::Flow(tools::Flow {
                        develop: self.branch.clone(),
                        production: self.value.clone(),
                        prefix: self.detail.clone(),
                        name: self.name.clone(),
                        finish: self.part % 2 == 1,
                        release,
                    }));
                }
            }
            _ => op = self.integrations(ui, session, profile),
        }
        if let Some(op) = op {
            self.review(ui, session, op);
        }
    }

    fn account(&mut self, session: &Session, profile: &Profile) -> Option<Access> {
        access(session, &profile.accounts, &self.remote)
            .map_err(|e| self.error = e.to_string())
            .ok()
    }

    fn integrations(
        &mut self,
        ui: &mut Ui,
        session: &Session,
        profile: &mut Profile,
    ) -> Option<Action> {
        match self.page {
            Lfs => {
                if ui.button("Inspect LFS objects").clicked() {
                    self.task(ui, session, |r| tools::lfs_files(r).map(Loaded::Text));
                }
                self.modes(ui, &["Track", "Fetch objects"]);
                if self.part == 0 {
                    field(ui, "Pattern such as *.psd", &mut self.value);
                } else {
                    remote(ui, session, &mut self.remote);
                }
                if action(ui, "Review LFS action") {
                    return Some(Action::External(if self.part == 0 {
                        tools::External::LfsTrack(self.value.clone())
                    } else {
                        tools::External::LfsFetch(self.remote.clone())
                    }));
                }
            }
            Submodules => {
                if ui.button("List submodules").clicked() {
                    self.task(ui, session, |r| tools::submodules(r).map(Loaded::Text));
                }
                field(ui, "Submodule path relative to the project", &mut self.file);
                if action(ui, "Review initialization or update") {
                    return Some(Action::External(tools::External::Submodule(
                        self.file.clone(),
                    )));
                }
            }
            External => {
                let was = self.part;
                self.modes(ui, &["Diff revisions", "Resolve conflict"]);
                let configured = if self.part == 0 {
                    &mut profile.diff_tool
                } else {
                    &mut profile.merge_tool
                };
                if was != self.part {
                    self.path = configured.clone().unwrap_or_default();
                }
                picker(
                    ui,
                    "Trusted executable that waits until closed",
                    &mut self.path,
                    false,
                );
                field(ui, "Relative file path", &mut self.file);
                let program = PathBuf::from(&self.path);
                let file = PathBuf::from(&self.file);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(program.is_absolute(), Button::new("Remember tool"))
                        .clicked()
                    {
                        *configured = Some(self.path.clone());
                    }
                    if configured.is_some() && ui.button("Forget tool").clicked() {
                        *configured = None;
                        self.path.clear();
                    }
                });
                if self.part == 0 {
                    field(ui, "Before", &mut self.value);
                    field(ui, "After", &mut self.commit);
                    if action(ui, "Review external diff") {
                        return Some(Action::External(tools::External::Diff {
                            program,
                            file,
                            old: self.value.clone(),
                            new: self.commit.clone(),
                        }));
                    }
                } else {
                    sheet::note(
                        ui,
                        "The tool receives temporary base, current, incoming and result paths in order. Review its output before saving.",
                    );
                    if action(ui, "Open copies in merge tool") {
                        self.task(ui, session, move |r| {
                            Ok(Loaded::Preview(Preview::Merge(Box::new(
                                MergeResult::open(r, &program, &file)?,
                            ))))
                        });
                    }
                }
            }
            Custom => {
                ui.horizontal_wrapped(|ui| {
                    for (name, item) in &profile.actions {
                        if ui.button(name).clicked() {
                            self.name = name.clone();
                            self.action = item.clone();
                        }
                    }
                });
                field(ui, "Name", &mut self.name);
                picker(ui, "Trusted executable", &mut self.action.program, false);
                multi(
                    ui,
                    "Arguments · one per line · {file}, {ref} and {commit} use your selection",
                    &mut self.action.args,
                    3,
                );
                field(ui, "Relative file path", &mut self.file);
                field(ui, "Ref", &mut self.branch);
                sheet::note(
                    ui,
                    "Definitions are stored locally in plain text. Keep credentials out of arguments.",
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.name.trim().is_empty(), Button::new("Save action"))
                        .clicked()
                    {
                        profile
                            .actions
                            .insert(self.name.clone(), self.action.clone());
                    }
                    if ui.button("Forget action").clicked() {
                        profile.actions.remove(&self.name);
                    }
                });
                if action(ui, "Review command") {
                    let args = self
                        .action
                        .args
                        .lines()
                        .map(|arg| {
                            arg.replace("{commit}", &self.commit)
                                .replace("{ref}", &self.branch)
                                .replace("{file}", &self.file)
                        })
                        .collect();
                    return Some(Action::External(tools::External::Custom {
                        name: self.name.clone(),
                        program: self.action.program.clone().into(),
                        args,
                    }));
                }
            }
            Requests => {
                if let Some(access) = &self.published {
                    sheet::path(ui, &access.endpoint);
                    ui.label(format!(
                        "@{}   ·   {} / {}",
                        access.user.as_deref().unwrap_or_default(),
                        self.remote,
                        self.branch
                    ));
                } else {
                    remote(ui, session, &mut self.remote);
                }
                self.modes(ui, &["Open new request", "Inspect and review"]);
                let mut selected = None;
                if self.part == 0
                    && let Some(account) = &self.published
                {
                    let Some(rows) = &self.matches else {
                        if ui
                            .button(if self.error.is_empty() {
                                "Refresh matches"
                            } else {
                                "Retry"
                            })
                            .clicked()
                        {
                            self.lookup(ui.ctx(), session, account.clone());
                        }
                        return None;
                    };
                    field(ui, "Target branch", &mut self.value);
                    let mut matched = false;
                    for row in rows {
                        let same = row.target == self.value;
                        matched |= same;
                        let label = if same {
                            "Inspect matching request"
                        } else {
                            "Inspect other target"
                        };
                        if ui
                            .button(format!(
                                "{label} #{}   ·   {} → {}\n{}",
                                row.number, row.source, row.target, row.title
                            ))
                            .clicked()
                        {
                            self.part = 1;
                            selected = Some(row.number);
                        }
                    }
                    if selected.is_none() {
                        if self.value.is_empty() || self.value == self.branch {
                            sheet::note(ui, "Choose a different target branch on this project.");
                            return None;
                        }
                        if matched {
                            return None;
                        }
                        sheet::note(ui, "No open request for this source and target.");
                    }
                }
                if self.part == 0 {
                    if self.published.is_none() {
                        field(ui, "Source branch", &mut self.branch);
                        field(ui, "Target branch", &mut self.value);
                    }
                    field(ui, "Title", &mut self.name);
                    if action(ui, "Review request") {
                        return Some(Action::Hosted(
                            self.account(session, profile)?,
                            Hosted::Create {
                                source: self.branch.clone(),
                                target: self.value.clone(),
                                title: self.name.clone(),
                            },
                        ));
                    }
                } else {
                    let account = access(session, &profile.accounts, &self.remote);
                    if self.requests.bind(account.as_ref().ok()) {
                        self.detail.clear();
                        self.output.clear();
                        self.error.clear();
                    }
                    let selected = selected.or_else(|| match &account {
                        Ok(access) if access.connection.is_some() => {
                            self.requests.show(ui, session, access)
                        }
                        Ok(_) => {
                            sheet::note(ui, "Connect a verified HTTPS account to browse requests.");
                            None
                        }
                        Err(error) => {
                            sheet::note(ui, &error.to_string());
                            None
                        }
                    });
                    if let Some(number) = selected {
                        self.detail = number.to_string();
                    }
                    ui.label(RichText::new("Request number").size(12.).color(MUTED));
                    if ui
                        .add(TextEdit::singleline(&mut self.detail).desired_width(f32::INFINITY))
                        .changed()
                    {
                        self.output.clear();
                        self.error.clear();
                    }
                    let number = self.detail.parse::<u64>().ok().filter(|n| *n > 0)?;
                    if ui.button("Load request and diff").clicked() || selected.is_some() {
                        let access = self.account(session, profile)?;
                        self.task(ui, session, move |r| {
                            requests::Provider::inspect_request(&access, r, number)
                                .map(Loaded::Text)
                        });
                        return None;
                    }
                    let account = account.ok()?;
                    let message = self.comments.edit(ui, &account, number);
                    if action(ui, "Preview review comment") {
                        return Some(Action::Hosted(
                            account,
                            Hosted::Comment {
                                number,
                                message: message.to_owned(),
                            },
                        ));
                    }
                }
            }
            Protection => {
                remote(ui, session, &mut self.remote);
                field(ui, "Protected branch", &mut self.branch);
                if action(ui, "Read protection rules") {
                    let access = self.account(session, profile)?;
                    let branch = self.branch.clone();
                    self.task(ui, session, move |r| {
                        access
                            .rules(r, &branch)
                            .map(|(s, b)| Loaded::Protection(s, b))
                    });
                }
                if self.permissions == Some(format!("{} {}", self.remote, self.branch)) {
                    let github = session
                        .sync
                        .remote_endpoint(&self.remote)
                        .is_some_and(|s| s.starts_with("https://github.com/"));
                    sheet::note(
                        ui,
                        if github {
                            "Apply these rules to administrators"
                        } else {
                            "Block force pushes on this branch"
                        },
                    );
                    self.modes(ui, &["Enable", "Disable"]);
                    if ui.button("Review protection change").clicked() {
                        return Some(Action::Hosted(
                            self.account(session, profile)?,
                            Hosted::Protect {
                                branch: self.branch.clone(),
                                enable: self.part == 0,
                            },
                        ));
                    }
                }
            }
            _ => {}
        }
        None
    }
}

pub(super) struct NewWorktree {
    start: Revision,
    branch: String,
    parent: String,
    folder: String,
    suggested: String,
}

impl NewWorktree {
    pub(super) fn new(repo: &Repository, start: Revision) -> Self {
        Self {
            start,
            branch: String::new(),
            parent: repo
                .root
                .parent()
                .and_then(Path::to_str)
                .unwrap_or_default()
                .into(),
            folder: String::new(),
            suggested: String::new(),
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, repo: &Repository) -> Option<Action> {
        sheet::heading(ui, "New branch in worktree");
        ui.label(format!(
            "Starting point · {}",
            crate::branches::name(&self.start)
        ));
        ui.monospace(self.start.id());
        sheet::note(
            ui,
            "Open a linked checkout in a new tab. Your current files, staging and commit draft stay here.",
        );
        ui.label("New branch name");
        if ui
            .add(
                TextEdit::singleline(&mut self.branch)
                    .hint_text("hotfix/example")
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            let suggest = self.folder.is_empty() || self.folder == self.suggested;
            self.suggested = self.branch.replace('/', "-");
            if suggest {
                self.folder.clone_from(&self.suggested);
            }
        }
        field(ui, "Parent folder", &mut self.parent);
        if ui.small_button("Choose parent folder…").clicked()
            && let Some(path) = crate::folders::pick(
                ui.ctx(),
                "Choose parent folder",
                Some(Path::new(&self.parent)),
            )
        {
            self.parent = path.display().to_string();
        }
        field(ui, "New subfolder", &mut self.folder);
        let path = Path::new(&self.parent).join(&self.folder);
        let valid = if let Err(e) = repo.check_new_branch(&self.branch) {
            if !self.branch.is_empty() {
                ui.colored_label(AMBER, e.to_string());
            }
            false
        } else if self.folder.trim().is_empty()
            || self.folder.contains(['/', '\\', ':'])
            || self.folder.chars().any(char::is_control)
            || matches!(self.folder.as_str(), "." | "..")
            || self.folder.ends_with(['.', ' '])
        {
            ui.colored_label(AMBER, "Enter one new folder name without a path.");
            false
        } else {
            sheet::path(ui, &path.display().to_string());
            true
        };
        if ui
            .add_enabled(
                valid,
                Button::new(RichText::new("Review worktree").color(TEAL)),
            )
            .clicked()
        {
            return Some(Action::NewWorktree {
                path,
                branch: self.branch.clone(),
                start: self.start.clone(),
            });
        }
        None
    }
}
