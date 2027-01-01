//! Reviews shared by the graph and Changes. A switch of mode, message or
//! staged scope invalidates the proposed result before enabling confirmation.
use super::*;
use crate::{
    branches::{Branches, Mode, Pair},
    inspector::Read,
    review::ReviewView,
};
use luxogit_core::{
    Amendment, DiscardReview, IgnoreReview, ParentStage, ResetMode, Revision, TipEdit, TipReview,
};

pub enum Action {
    StageParent(Arc<ParentStage>),
    DiscardFiles(Arc<DiscardReview>),
    Discard(Arc<WorkingDiff>, Option<StageSelection>),
    Delete(Arc<WorkingDiff>),
    DeleteAndIgnore(Arc<IgnoreReview>, PathBuf),
    Ignore {
        review: Arc<IgnoreReview>,
        rule: String,
        target: Option<PathBuf>,
        notice: Option<String>,
    },
    Untrack(Arc<WorkingChanges>, PathBuf),
    Reset(Arc<TipReview>),
    Amend(Arc<TipReview>, Arc<Amendment>),
}

impl Action {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::StageParent(_) => "Staging parent paths…",
            Self::DiscardFiles(_) => "Discarding unstaged changes…",
            Self::Discard(..) => "Restoring from the index…",
            Self::Delete(_) => "Deleting untracked file…",
            Self::DeleteAndIgnore(..) => "Deleting file and updating .gitignore…",
            Self::Ignore { .. } => "Updating .gitignore…",
            Self::Untrack(..) => "Stopping tracking…",
            Self::Reset(review) if review.edit == TipEdit::Undo => "Undoing last commit…",
            Self::Reset(_) => "Resetting branch…",
            Self::Amend(..) => "Amending commit…",
        }
    }

    pub(super) fn perform(&mut self, repo: &Repository) -> io::Result<()> {
        match self {
            Self::StageParent(review) => repo.stage_parent(review),
            Self::DiscardFiles(review) => repo.discard_files(review),
            Self::Discard(view, selection) => repo.discard(view, *selection),
            Self::Delete(view) => repo.delete_untracked(view),
            Self::DeleteAndIgnore(review, path) => repo.delete_and_ignore(review, path),
            Self::Ignore {
                review,
                rule,
                target,
                notice,
            } => {
                *notice = repo.add_ignore_rule_for(review, rule, target.as_deref())?;
                Ok(())
            }
            Self::Untrack(snapshot, path) => repo.stop_tracking(snapshot, path),
            Self::Reset(review) => repo.reset_tip(review),
            Self::Amend(review, proposal) => repo.amend_tip(review, proposal),
        }
    }

    pub(super) fn apply(self, session: &mut Session) {
        let changes = &mut session.changes;
        let note = match self {
            Self::StageParent(review) => format!(
                "Paths staged ({}) · Nested repositories excluded ({})",
                review.remaining(),
                review.excluded().len()
            ),
            Self::DiscardFiles(review) => {
                let noun = |n| if n == 1 { "file" } else { "files" };
                match (review.restore().len(), review.delete().len()) {
                    (n, 0) => format!("Restored {n} {} from the index", noun(n)),
                    (0, n) => format!("Deleted {n} untracked {}", noun(n)),
                    (n, m) => format!(
                        "Restored {n} {} · Deleted {m} untracked {}",
                        noun(n),
                        noun(m)
                    ),
                }
            }
            Self::Discard(view, _) => {
                format!("Discarded unstaged edits in {}", view.path.display())
            }
            Self::Delete(view) => format!("Deleted untracked file {}", view.path.display()),
            Self::DeleteAndIgnore(_, path) => format!(
                "Deleted {} and added its rule to .gitignore",
                path.display()
            ),
            Self::Ignore { rule, notice, .. } => {
                notice.unwrap_or_else(|| format!("Added {rule} to .gitignore"))
            }
            Self::Untrack(_, path) => {
                format!("Staged removal of {} · File kept on disk", path.display())
            }
            Self::Reset(review) if review.edit == TipEdit::Undo => {
                changes.clear_file();
                changes.open = true;
                changes.filter.clear();
                let mut lines = review.message.lines();
                let summary = lines.next().unwrap_or_default().into();
                let description = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
                changes.pause_message();
                changes.message = CommitMessage {
                    summary,
                    description,
                    edited: true,
                    refocus: true,
                    ..Default::default()
                };
                session.sync.reset_commit();
                format!("Undid {} · Changes staged", &review.old[..8])
            }
            Self::Reset(review) => {
                changes.clear_file();
                session.sync.reset_commit();
                format!(
                    "Reset {} → {}",
                    &review.old[..8],
                    &review.destination().unwrap()[..8]
                )
            }
            Self::Amend(review, proposal) => {
                changes.clear_file();
                session.sync.reset_commit();
                format!("Amended {} → {}", &review.old[..8], &proposal.id()[..8])
            }
        };
        session.branches.receipt = Some(note);
    }
}

enum Form {
    StageParent(Arc<ParentStage>),
    DiscardFiles(Read<Arc<DiscardReview>>),
    Discard(Arc<WorkingDiff>, Option<StageSelection>),
    Literal {
        review: Read<Arc<IgnoreReview>>,
        rule: String,
        path: PathBuf,
        delete: bool,
    },
    Ignore {
        review: Read<Arc<IgnoreReview>>,
        path: Option<PathBuf>,
        pattern: String,
    },
    Untrack(Arc<WorkingChanges>, Option<PathBuf>, String),
    Tip(Box<TipForm>),
}

struct TipForm {
    edit: TipEdit,
    review: Read<Arc<TipReview>>,
    paths: Option<TipPaths>,
    message: Option<String>,
    staged: bool,
    amendment: Option<Read<Arc<Amendment>>>,
}

pub struct EditReview {
    form: Form,
    confirmed: bool,
}

enum Outcome {
    Apply(Action),
    Revert(String),
}

fn load_ignore(
    ctx: &Context,
    repo: &Arc<Repository>,
    snapshot: Arc<WorkingChanges>,
) -> Read<Arc<IgnoreReview>> {
    let repo = repo.clone();
    Read::Loading(Job::spawn(ctx, move || {
        repo.ignore_review(&snapshot).map(Arc::new)
    }))
}

pub(super) fn path_actions(
    ui: &mut Ui,
    repo: &Arc<Repository>,
    snapshot: &Arc<WorkingChanges>,
    file: &WorkingFile,
) -> Option<EditReview> {
    let path = &file.path;
    let ctx = ui.ctx().clone();
    let literal = |rule, delete| {
        EditReview::new(Form::Literal {
            review: load_ignore(&ctx, repo, snapshot.clone()),
            rule,
            path: path.clone(),
            delete,
        })
    };
    let rule = IgnoreReview::literal(path, false).ok();
    if let Some(rule) = &rule
        && ui.button("Ignore file…").clicked()
    {
        return Some(literal(rule.clone(), false));
    }
    if let Some(parent) = path.parent()
        && let Ok(rule) = IgnoreReview::literal(parent, true)
        && ui.button("Ignore containing folder…").clicked()
    {
        return Some(literal(rule, false));
    }
    if file.can_stop_tracking() && ui.button("Stop tracking…").clicked() {
        return Some(EditReview::new(Form::Untrack(
            snapshot.clone(),
            Some(path.clone()),
            String::new(),
        )));
    }
    if let Some(rule) = rule
        && file.can_delete_and_ignore()
        && ui.button("Delete and ignore…").clicked()
    {
        return Some(literal(rule, true));
    }
    None
}

impl EditReview {
    fn new(form: Form) -> Self {
        Self {
            form,
            confirmed: false,
        }
    }

    pub fn tip(ctx: &Context, repo: &Arc<Repository>, edit: TipEdit) -> Self {
        let review = load_tip(ctx, repo, edit.clone());
        Self::new(Form::Tip(Box::new(TipForm {
            edit,
            review,
            paths: None,
            message: None,
            staged: false,
            amendment: None,
        })))
    }

    pub(super) fn discard(diff: Arc<WorkingDiff>, selection: Option<StageSelection>) -> Self {
        Self::new(Form::Discard(diff, selection))
    }

    pub(super) fn discard_files(
        ctx: &Context,
        repo: &Arc<Repository>,
        snapshot: Arc<WorkingChanges>,
        paths: Vec<PathBuf>,
    ) -> Self {
        let repo = repo.clone();
        Self::new(Form::DiscardFiles(Read::Loading(Job::spawn(
            ctx,
            move || repo.review_discard(&snapshot, &paths).map(Arc::new),
        ))))
    }

    fn ignore(
        ctx: &Context,
        repo: &Arc<Repository>,
        snapshot: Arc<WorkingChanges>,
        path: Option<PathBuf>,
    ) -> Self {
        let pattern = path
            .as_deref()
            .and_then(|p| IgnoreReview::literal(p, false).ok())
            .unwrap_or_default();
        Self::new(Form::Ignore {
            review: load_ignore(ctx, repo, snapshot),
            path,
            pattern,
        })
    }

    fn show(&mut self, ui: &mut Ui, repo: &Arc<Repository>) -> Option<Outcome> {
        match &mut self.form {
            Form::StageParent(review) => {
                ui.heading(format!(
                    "Nested repositories excluded ({})",
                    review.excluded().len()
                ));
                if let Some(folder) = review.folder() {
                    ui.label(format!("Folder · {}", folder.display()));
                }
                ui.label("These changes will stay unstaged. The nested repositories and their entries in the parent index will stay intact.");
                for (path, hint) in review.excluded() {
                    ui.monospace(path.display().to_string());
                    ui.label(*hint);
                    ui.add_space(6.);
                }
                if review.remaining() == 0 {
                    ui.strong("No other paths to stage.");
                    return None;
                }
                let label = format!("Stage remaining paths ({})", review.remaining());
                confirm(ui, &label, true)
                    .then(|| Outcome::Apply(Action::StageParent(review.clone())))
            }
            Form::DiscardFiles(review) => {
                let ready = review.show(ui)?;
                let restore = ready.restore().len();
                let delete = ready.delete().len();
                let label = match (restore, delete) {
                    (0, 1) => "Delete untracked file",
                    (0, _) => "Delete untracked files",
                    (_, 0) => "Discard changes",
                    _ => "Discard changes and delete files",
                };
                ui.heading(format!("{label}?"));
                if restore > 0 {
                    ui.label("Staged changes stay intact. Unstaged edits will be lost.");
                    ui.strong(format!("Restore from the index ({restore})"));
                    for path in ready.restore() {
                        ui.monospace(path.display().to_string());
                    }
                }
                if delete > 0 {
                    ui.add_space(6.);
                    ui.colored_label(CORAL, format!("Permanently delete from disk ({delete})"));
                    for path in ready.delete() {
                        ui.monospace(path.display().to_string());
                    }
                    ui.checkbox(
                        &mut self.confirmed,
                        if delete == 1 {
                            "Delete this untracked file permanently"
                        } else {
                            "Delete these untracked files permanently"
                        },
                    );
                }
                confirm(ui, label, delete == 0 || self.confirmed)
                    .then(|| Outcome::Apply(Action::DiscardFiles(ready.clone())))
            }
            Form::Discard(diff, selection) => {
                let untracked = diff.untracked();
                let label = match selection {
                    _ if untracked => "Delete untracked file",
                    Some(StageSelection::Hunk(_)) => "Discard hunk",
                    Some(StageSelection::Line(_)) => "Discard line",
                    None => "Discard unstaged changes",
                };
                ui.heading(format!("{label}?"));
                ui.monospace(diff.path.display().to_string());
                if untracked {
                    ui.colored_label(CORAL, "This permanently deletes the file from disk. Git has no staged copy to restore.");
                    ui.checkbox(
                        &mut self.confirmed,
                        "Delete this untracked file permanently",
                    );
                } else {
                    ui.label(
                        "Restore the selected changes from the index. Staged content stays intact.",
                    );
                }
                let index = match selection {
                    Some(StageSelection::Line(i) | StageSelection::Hunk(i)) => *i,
                    None => 0,
                };
                let limit = match selection {
                    Some(StageSelection::Line(_)) => 1,
                    Some(StageSelection::Hunk(_)) => diff
                        .lines
                        .iter()
                        .skip(index + 1)
                        .position(|l| matches!(l.selection, Some(StageSelection::Hunk(_))))
                        .map_or(diff.lines.len() - index, |i| i + 1),
                    None => diff.lines.len(),
                };
                if let Some(note) = &diff.notice {
                    ui.label(note);
                }
                ScrollArea::both()
                    .max_height(190.)
                    .show_rows(ui, 18., limit, |ui, rows| {
                        for i in rows {
                            let text = &diff.lines[index + i].text;
                            let ink = if text.starts_with('+') {
                                GREEN
                            } else if text.starts_with('-') {
                                CORAL
                            } else {
                                TEXT
                            };
                            ui.label(RichText::new(text).monospace().color(ink));
                        }
                    });
                confirm(ui, label, !untracked || self.confirmed).then(|| {
                    Outcome::Apply(if untracked {
                        Action::Delete(diff.clone())
                    } else {
                        Action::Discard(diff.clone(), *selection)
                    })
                })
            }
            Form::Literal {
                review,
                rule,
                path,
                delete,
            } => {
                let ready = review.show(ui)?;
                ui.heading("Add a rule to .gitignore");
                ui.label("Rule appended to the root .gitignore");
                ui.monospace(rule.as_str());
                if *delete {
                    ui.colored_label(CORAL, "Permanently delete this file from disk");
                    ui.monospace(path.display().to_string());
                    ui.checkbox(
                        &mut self.confirmed,
                        "Delete this untracked file permanently",
                    );
                    confirm(ui, "Delete and ignore", self.confirmed).then(|| {
                        Outcome::Apply(Action::DeleteAndIgnore(ready.clone(), path.clone()))
                    })
                } else {
                    if rule.ends_with('/') {
                        ui.label("This rule covers the entire folder, including its subfolders.");
                    }
                    ui.label("Files stay on disk. Tracked files stay tracked until you choose Stop tracking.");
                    confirm(ui, "Add rule", true).then(|| {
                        Outcome::Apply(Action::Ignore {
                            review: ready.clone(),
                            rule: rule.clone(),
                            target: Some(path.clone()),
                            notice: None,
                        })
                    })
                }
            }
            Form::Ignore {
                review,
                path,
                pattern,
            } => {
                ui.heading("Add a rule to .gitignore");
                if let Some(path) = path {
                    ui.horizontal_wrapped(|ui| {
                        if let Ok(rule) = IgnoreReview::literal(path, false)
                            && ui.button("This file").clicked()
                        {
                            *pattern = rule;
                        }
                        if let Some(folder) = path.parent()
                            && let Ok(rule) = IgnoreReview::literal(folder, true)
                            && ui.button("Containing folder").clicked()
                        {
                            *pattern = rule;
                        }
                    });
                }
                ui.label("Rule appended to the root .gitignore");
                ui.add(
                    TextEdit::singleline(pattern)
                        .desired_width(f32::INFINITY)
                        .hint_text("*.tmp"),
                );
                ui.colored_label(
                    MUTED,
                    "Tracked files stay tracked. Use Stop tracking separately to stage removal.",
                );
                let ready = review.show(ui)?;
                confirm(
                    ui,
                    "Add rule",
                    !pattern.trim().is_empty() && !pattern.starts_with('#'),
                )
                .then(|| {
                    Outcome::Apply(Action::Ignore {
                        review: ready.clone(),
                        rule: pattern.clone(),
                        target: path.clone(),
                        notice: None,
                    })
                })
            }
            Form::Untrack(snapshot, selected, input) => {
                ui.heading("Stop tracking this file?");
                let path = if let Some(path) = selected {
                    ui.monospace(path.display().to_string());
                    path.clone()
                } else {
                    ui.label("File path relative to the repository root");
                    ui.add(
                        TextEdit::singleline(input)
                            .desired_width(f32::INFINITY)
                            .hint_text("config/local.toml"),
                    );
                    PathBuf::from(input.as_str())
                };
                ui.label("Stage its removal from the repository and keep the working file on disk. A matching ignore rule will then take effect.");
                confirm(ui, "Stop tracking", !path.as_os_str().is_empty())
                    .then(|| Outcome::Apply(Action::Untrack(snapshot.clone(), path)))
            }
            Form::Tip(form) => form.show(ui, repo, &mut self.confirmed),
        }
    }
}

fn confirm(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    ui.add_space(6.);
    ui.add_enabled(enabled, Button::new(RichText::new(label).strong()))
        .clicked()
}

fn load_tip(ctx: &Context, repo: &Arc<Repository>, edit: TipEdit) -> Read<Arc<TipReview>> {
    let repo = repo.clone();
    Read::Loading(Job::spawn(ctx, move || repo.review_tip(edit).map(Arc::new)))
}

// Keep the full immutable review for confirmation. Index just the displayed
// files once per review, followed by any untracked obstructions.
#[derive(Default)]
struct TipPaths {
    files: Vec<(usize, &'static str)>,
    layout: Vec2,
    offsets: Vec<f32>,
}

impl TipPaths {
    fn new(review: &TipReview, hard: bool) -> Self {
        let files = review
            .files()
            .iter()
            .enumerate()
            .filter_map(|(i, file)| {
                let unstaged = hard && file.unstaged.is_some_and(|s| s != '?');
                let state = match (file.staged.is_some(), unstaged) {
                    (true, true) => "Staged and unstaged",
                    (true, false) => "Staged",
                    (false, true) => "Unstaged",
                    _ => return None,
                };
                Some((i, state))
            })
            .collect();
        Self {
            files,
            ..Self::default()
        }
    }

    fn show(&mut self, ui: &mut Ui, review: &TipReview) {
        let count = self.files.len() + review.obstructions.len();
        let spacing = ui.spacing().item_spacing.y;
        let height = ui.text_style_height(&TextStyle::Body) + spacing;
        let layout = vec2(ui.available_width(), height);
        if self.layout != layout {
            self.layout = layout;
            self.offsets = (0..=count).map(|i| i as f32 * height).collect();
        }

        // Share the modal's scrollbar. Estimate one line until the row is
        // visible, then remember its wrapped height at this width.
        let clip = ui.clip_rect();
        let top = ui.next_widget_position().y;
        let mut i = self
            .offsets
            .partition_point(|&y| y <= clip.top() - top)
            .saturating_sub(1);
        let mut y = self.offsets[i];
        ui.add_space(y);
        ui.skip_ahead_auto_ids(i);
        let mut delta = 0.;
        while i < count && top + y <= clip.bottom() {
            let text = if let Some(&(index, state)) = self.files.get(i) {
                RichText::new(format!(
                    "{state}   {}",
                    review.files()[index].path.display()
                ))
            } else {
                let path = &review.obstructions[i - self.files.len()];
                RichText::new(format!("Untracked obstruction   {}", path.display())).color(CORAL)
            };
            y += ui.add(Label::new(text).wrap()).rect.height() + spacing;
            i += 1;
            delta = y - self.offsets[i];
            self.offsets[i] = y;
        }
        if delta != 0. {
            for offset in &mut self.offsets[i + 1..] {
                *offset += delta;
            }
        }
        ui.add_space(self.offsets[count] - y);
        ui.skip_ahead_auto_ids(count - i);
    }
}

impl TipForm {
    fn show(
        &mut self,
        ui: &mut Ui,
        repo: &Arc<Repository>,
        confirmed: &mut bool,
    ) -> Option<Outcome> {
        let label = match self.edit {
            TipEdit::Amend => "Amend commit",
            TipEdit::Undo => "Undo last commit",
            TipEdit::Reset(_, _) => "Reset to commit",
        };
        ui.heading(format!("Review · {label}"));
        ui.colored_label(
            TEAL,
            repo.branch
                .as_deref()
                .unwrap_or_default()
                .trim_start_matches("refs/heads/"),
        );
        if let TipEdit::Reset(mode, _) = &mut self.edit {
            let previous = *mode;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(mode, ResetMode::Soft, "Soft");
                ui.selectable_value(mode, ResetMode::Mixed, "Mixed");
                ui.selectable_value(mode, ResetMode::Hard, "Hard");
            });
            ui.label(match mode {
                ResetMode::Soft => "Move the branch. Keep the index and working files.",
                ResetMode::Mixed => "Move the branch and replace the index. Keep working files.",
                ResetMode::Hard => "Move the branch and replace both the index and working files.",
            });
            if previous != *mode {
                *confirmed = false;
                self.paths = None;
                self.review = load_tip(ui.ctx(), repo, self.edit.clone());
            }
        }
        let review = self.review.show(ui)?;
        ui.monospace(format!("Current    {}", review.old));
        if let Some(id) = review.destination() {
            ui.monospace(format!("Proposed   {id}"));
        }
        if review.published > 0 {
            let count = review.published;
            let text = if count == 1 {
                "One displaced commit is on a remote-tracking branch.".to_owned()
            } else {
                format!("{count} displaced commits are on remote-tracking branches.")
            };
            ui.colored_label(
                AMBER,
                format!("{text} Rewriting can disrupt collaborators."),
            );
            if ui.button("Review a revert of the current tip…").clicked() {
                return Some(Outcome::Revert(review.old.clone()));
            }
        } else {
            ui.colored_label(
                MUTED,
                "No displaced commits found on local remote-tracking refs.",
            );
        }
        if let Some(reason) = &review.blocked {
            ui.colored_label(AMBER, reason);
            return None;
        }
        let hard = matches!(review.edit, TipEdit::Reset(ResetMode::Hard, _));
        if self.edit == TipEdit::Undo {
            ui.label("The patch returns to the index and the message to the composer.");
            ui.monospace(&review.message);
        } else if self.edit == TipEdit::Amend {
            ui.label("Keep the original author and parents. Unstaged edits stay on disk.");
            let staged_count = self
                .paths
                .get_or_insert_with(|| TipPaths::new(review, false))
                .files
                .len();
            let text = self.message.get_or_insert_with(|| review.message.clone());
            if ui
                .add(
                    TextEdit::multiline(text)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                )
                .changed()
                || staged_count > 0
                    && ui
                        .checkbox(
                            &mut self.staged,
                            format!("Include {staged_count} staged file(s)"),
                        )
                        .changed()
            {
                self.amendment = None;
                *confirmed = false;
            }
        }
        if hard || self.staged || matches!(self.edit, TipEdit::Reset(ResetMode::Mixed, _)) {
            ui.separator();
            ui.strong(if hard {
                "Working changes and obstructions at risk"
            } else {
                "Staged paths"
            });
            self.paths
                .get_or_insert_with(|| TipPaths::new(review, hard))
                .show(ui, review);
        }
        let proposal = if let Some(message) = &self.message {
            if ui
                .add_enabled(
                    !message.trim().is_empty(),
                    Button::new("Preview replacement"),
                )
                .clicked()
            {
                let repo = repo.clone();
                let current = review.clone();
                let text = message.clone();
                let staged = self.staged;
                *confirmed = false;
                self.amendment = Some(Read::Loading(Job::spawn(ui.ctx(), move || {
                    repo.plan_amendment(&current, &text, staged).map(Arc::new)
                })));
            }
            let proposal = self.amendment.as_mut()?.show(ui)?;
            ui.monospace(format!("Proposed   {}", proposal.id()));
            Some(proposal.clone())
        } else {
            None
        };
        let needs_ack = hard || review.published > 0;
        if needs_ack {
            ui.checkbox(
                confirmed,
                if hard {
                    "I understand these edits and obstructions may be lost."
                } else {
                    "I understand this rewrites published history."
                },
            );
        }
        confirm(ui, label, !needs_ack || *confirmed).then(|| {
            Outcome::Apply(match proposal {
                Some(proposal) => Action::Amend(review.clone(), proposal),
                None => Action::Reset(review.clone()),
            })
        })
    }
}

impl Branches {
    pub(super) fn stage_group(
        &mut self,
        status: &Arc<WorkingChanges>,
        side: ChangeSide,
        folder: Option<PathBuf>,
    ) {
        if side == Unstaged
            && let Some(review) = ParentStage::review(status, folder.as_deref())
        {
            self.edit = Some(EditReview::new(Form::StageParent(Arc::new(review))));
            return;
        }
        let write = match folder {
            Some(path) => Write::Folder(status.clone(), (path, side)),
            None => Write::Group(status.clone(), side),
        };
        self.request = Some(Request::Changes(Box::new(write)));
    }

    pub fn review_revert(&mut self, ctx: &Context, repo: &Arc<Repository>, id: &str) {
        if let Some(branch) = repo
            .refs
            .iter()
            .find(|r| Some(&r.name) == repo.branch.as_ref())
        {
            let pair = Pair {
                source: Revision::Commit(id.into()),
                target: Revision::Named(branch.clone()),
            };
            self.review = Some(ReviewView::new(ctx, repo, pair, Mode::Revert));
        }
    }

    pub fn edit_overlay(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        let Some(mut review) = self.edit.take() else {
            return;
        };
        let response = Modal::new(Id::new(("changes review", &repo.root))).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 62.).clamp(210., 525.));
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    ui.close();
                }
                let path = repo.root.display().to_string();
                ui.add(Label::new(RichText::new(&path).small().color(MUTED)).truncate())
                    .on_hover_text(path);
            });
            ui.separator();
            // Reserve enough room for async review details after the spinner.
            let height = (ctx.content_rect().height() - 126.).max(95.);
            ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .show(ui, |ui| review.show(ui, repo))
                .inner
        });
        if response.should_close() {
            ctx.request_repaint();
            return;
        }
        match response.inner {
            None => {
                self.edit = Some(review);
                return;
            }
            Some(Outcome::Apply(action)) => {
                self.request = Some(Request::Changes(Box::new(Write::Edit(action))))
            }
            Some(Outcome::Revert(id)) => self.review_revert(ctx, repo, &id),
        }
        ctx.request_repaint();
    }
}

pub(super) fn actions(ui: &mut Ui, session: &mut Session, rect: Rect) {
    let Some(status) = session.changes.snapshot.clone() else {
        return;
    };
    let hit = panel::outlined(ui, rect, "Actions ▾", TEAL);
    Popup::from_toggle_button_response(&hit).show(|ui| {
        ui.set_min_width(180.);
        if let Some(head) = &session.repo.head
            && session.repo.branch.is_some()
        {
            for (name, action) in [
                ("Amend commit…", TipEdit::Amend),
                ("Undo last commit…", TipEdit::Undo),
            ] {
                if ui.button(name).clicked() {
                    session.branches.edit = Some(EditReview::tip(ui.ctx(), &session.repo, action));
                    ui.close();
                }
            }
            if ui.button("Revert last commit…").clicked() {
                session
                    .branches
                    .review_revert(ui.ctx(), &session.repo, head);
                ui.close();
            }
            ui.separator();
        }
        if session.repo.head.is_some() && ui.button("Stop tracking…").clicked() {
            session.branches.edit = Some(EditReview::new(Form::Untrack(
                status.clone(),
                None,
                String::new(),
            )));
            ui.close();
        }
        if ui.button("Add ignore pattern…").clicked() {
            session.branches.edit = Some(EditReview::ignore(ui.ctx(), &session.repo, status, None));
            ui.close();
        }
    });
}

pub(super) fn file_menu(ui: &mut Ui, session: &mut Session, rect: Rect) {
    let Some(status) = session.changes.snapshot.clone() else {
        return;
    };
    let c = &mut session.changes;
    let Some((path, side)) = &c.selection else {
        return;
    };
    let Some(file) = working_file(&status.files, path) else {
        return;
    };
    let hit = panel::outlined(
        ui,
        rect,
        if c.discard_mode {
            "Discard ▾"
        } else {
            "File ▾"
        },
        if c.discard_mode { CORAL } else { TEAL },
    );
    Popup::from_toggle_button_response(&hit).show(|ui| {
        ui.set_min_width(190.);
        if let Some(diff) = c.diff.as_ref()
            && *side == Unstaged
        {
            if ui
                .button(if diff.untracked() {
                    "Delete untracked file…"
                } else {
                    "Discard unstaged file…"
                })
                .clicked()
            {
                session.branches.edit = Some(EditReview::discard(diff.clone(), None));
                ui.close();
            }
            if !diff.untracked()
                && !diff.lines.is_empty()
                && ui
                    .button(if c.discard_mode {
                        "Switch to staging"
                    } else {
                        "Discard hunks or lines…"
                    })
                    .clicked()
            {
                c.discard_mode = !c.discard_mode;
                ui.close();
            }
            ui.separator();
        }
        if ui.button("Ignore file, folder or pattern…").clicked() {
            session.branches.edit = Some(EditReview::ignore(
                ui.ctx(),
                &session.repo,
                status.clone(),
                Some(path.clone()),
            ));
            ui.close();
        }
        if file.can_stop_tracking() && ui.button("Stop tracking…").clicked() {
            session.branches.edit = Some(EditReview::new(Form::Untrack(
                status.clone(),
                Some(path.clone()),
                String::new(),
            )));
            ui.close();
        }
    });
}
