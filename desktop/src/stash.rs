//! Stash preview is local to this tab. The selected ID and worktree snapshot
//! travel to the serialized writer together, even if the stash order changes.
use crate::{Job, Session, inspector::Read, theme::*};
use eframe::egui::*;
use luxogit_core::{
    Repository,
    stash::{Action, Review},
};
use std::{io, path::PathBuf, sync::Arc};

pub enum Command {
    Save(Arc<Review>, String, bool),
    Restore(Arc<Review>, usize, Action),
}

impl Command {
    pub fn label(&self) -> String {
        match self {
            Self::Save(..) => "Stashing changes…",
            Self::Restore(_, _, Action::Apply) => "Applying stash…",
            Self::Restore(_, _, Action::Pop) => "Popping stash…",
            Self::Restore(_, _, Action::Drop) => "Dropping saved copy…",
        }
        .into()
    }

    pub fn perform(&mut self, repo: &Repository) -> io::Result<()> {
        match self {
            Self::Save(review, message, include) => review.save(repo, message, *include),
            Self::Restore(review, i, action) => review.restore(repo, *i, *action),
        }
    }

    pub fn apply(self, session: &mut Session, result: io::Result<()>) {
        if matches!(self, Self::Restore(_, _, Action::Apply | Action::Pop)) {
            session.changes.open = true;
        }
        match result {
            Err(error) => {
                if let Self::Save(_, message, include) = self {
                    session.stash.message = message;
                    session.stash.include = include;
                }
                session.warning = Some(error.to_string());
            }
            Ok(()) => {
                let text = match self {
                    Self::Save(..) => "Changes stashed",
                    Self::Restore(_, _, Action::Apply) => "Applied changes · stash retained",
                    Self::Restore(_, _, Action::Pop) => "Applied changes and removed the stash",
                    Self::Restore(_, _, Action::Drop) => "Dropped the saved copy",
                };
                session.branches.receipt = Some(text.into());
            }
        }
    }
}

#[derive(Default)]
pub struct StashView {
    review: Option<Read<Arc<Review>>>,
    picker: bool,
    message: String,
    include: bool,
    selected: usize,
    paths: Option<Read<Vec<PathBuf>>>,
    confirm: bool,
}

impl StashView {
    pub fn busy(&self) -> bool {
        self.review.is_some()
    }

    pub fn load(&mut self, ctx: &Context, repo: &Arc<Repository>, picker: bool) {
        self.picker = picker;
        self.selected = 0;
        self.paths = None;
        self.confirm = false;
        let repo = repo.clone();
        self.review = Some(Read::Loading(Job::spawn(ctx, move || {
            repo.stash_review().map(Arc::new)
        })));
    }

    pub fn toolbar(&mut self, ui: &mut Ui, repo: &Arc<Repository>, compact: bool) {
        if crate::icons::tool(ui, "Stash", if compact { "" } else { "Stash" }, false, true)
            .on_hover_text("Review changes to set aside")
            .clicked()
        {
            self.load(ui.ctx(), repo, false);
        }
        if crate::icons::tool(ui, "Pop", if compact { "" } else { "Pop" }, true, true)
            .on_hover_text("Choose a saved stash")
            .clicked()
        {
            self.load(ui.ctx(), repo, true);
        }
    }

    pub fn dialogs(&mut self, ctx: &Context, repo: &Arc<Repository>) -> Option<Command> {
        self.review.as_ref()?;
        let mut close = false;
        let mut command = None;
        let response = Modal::new(Id::new(("stash", &repo.root))).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 70.0).clamp(210.0, 490.0));
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            let branch = repo
                .branch
                .as_deref()
                .map(|b| b.trim_start_matches("refs/heads/"))
                .unwrap_or("detached HEAD");
            let title = if self.picker {
                "Pop onto"
            } else {
                "Stash changes on"
            };
            ui.heading(format!("{title} {branch}"));
            if let Some(head) = &repo.head {
                ui.colored_label(MUTED, format!("Current commit · {}", &head[..8]));
            }
            ui.separator();
            ScrollArea::vertical()
                .id_salt("body")
                .max_height((ctx.content_rect().height() - 190.0).max(130.0))
                .show(ui, |ui| {
                    let Some(review) = self.review.as_mut().and_then(|r| r.show(ui)).cloned()
                    else {
                        return;
                    };
                    let blocked = review.blocker();
                    if let Some(reason) = &blocked {
                        ui.colored_label(AMBER, reason);
                    }
                    if repo.head.is_none() {
                        ui.label("Create a first commit before using stashes.");
                        return;
                    }
                    command = if self.picker {
                        self.restore(ui, repo, review, blocked.is_none())
                    } else {
                        self.save(ui, review, blocked.is_none())
                    };
                });
            ui.separator();
            ui.horizontal(|ui| {
                close = ui.button("Cancel").clicked();
                if ui.button("Refresh").clicked() {
                    self.load(ctx, repo, self.picker);
                }
            });
        });
        if response.should_close() || close || command.is_some() {
            self.review = None;
            self.paths = None;
        }
        command
    }

    fn save(&mut self, ui: &mut Ui, review: Arc<Review>, allowed: bool) -> Option<Command> {
        let files = &review.changes.files;
        if files.is_empty() {
            ui.label("No local changes to stash.");
            return None;
        }
        ui.add(
            TextEdit::singleline(&mut self.message)
                .hint_text("Optional stash message")
                .desired_width(f32::INFINITY),
        );
        let untracked = files.iter().filter(|f| f.unstaged == Some('?')).count();
        if untracked > 0 {
            ui.checkbox(
                &mut self.include,
                format!("Include untracked files ({untracked})"),
            );
        }
        let count = files.len() - if self.include { 0 } else { untracked };
        ui.strong(format!(
            "Set aside {count} · Leave {} on disk",
            files.len() - count
        ));
        ScrollArea::vertical()
            .id_salt("save")
            .max_height(205.0)
            .show(ui, |ui| {
                for file in files {
                    let included = self.include || file.unstaged != Some('?');
                    let (badge, color) = if included {
                        ("Stash", TEXT)
                    } else {
                        ("Keep", MUTED)
                    };
                    ui.colored_label(color, format!("{badge}   {}", file.path.display()));
                }
            });
        ui.colored_label(
            MUTED,
            "Includes staged and unstaged edits. Ignored files stay on disk.",
        );
        ui.add_enabled(allowed && count > 0, Button::new("Stash changes"))
            .clicked()
            .then(|| Command::Save(review, self.message.clone(), self.include))
    }

    fn restore(
        &mut self,
        ui: &mut Ui,
        repo: &Arc<Repository>,
        review: Arc<Review>,
        allowed: bool,
    ) -> Option<Command> {
        if review.entries.is_empty() {
            ui.label("No saved stashes");
            return None;
        }
        ScrollArea::vertical()
            .id_salt("entries")
            .max_height(132.0)
            .show(ui, |ui| {
                for (i, entry) in review.entries.iter().enumerate() {
                    let label = format!("stash@{{{i}}} · {}   {}", &entry.id()[..8], entry.message);
                    if ui.selectable_label(i == self.selected, label).clicked() {
                        self.selected = i;
                        self.paths = None;
                        self.confirm = false;
                    }
                }
            });
        let entry = &review.entries[self.selected];
        ui.separator();
        ui.monospace(entry.id());
        let files = self
            .paths
            .get_or_insert_with(|| {
                let repo = repo.clone();
                let entry = entry.clone();
                Read::Loading(Job::spawn(ui.ctx(), move || entry.files(&repo)))
            })
            .show(ui)?;
        ui.strong(format!("{} affected paths", files.len()));
        ScrollArea::vertical()
            .id_salt(("paths", self.selected))
            .max_height(130.0)
            .show(ui, |ui| {
                for path in files {
                    ui.label(path.display().to_string());
                }
            });
        if review.retained.as_deref() == Some(entry.id()) {
            ui.colored_label(
                AMBER,
                "This stash was applied with conflicts. Review the resolution in Changes.",
            );
            if self.confirm {
                ui.label("Remove this saved copy from the stash list? Working files will stay as they are.");
                if ui
                    .add_enabled(allowed, Button::new("Confirm drop"))
                    .clicked()
                {
                    return Some(Command::Restore(review, self.selected, Action::Drop));
                }
            } else if ui
                .add_enabled(allowed, Button::new("Drop saved copy…"))
                .clicked()
            {
                self.confirm = true;
            }
            return None;
        }
        let clean = review.changes.files.is_empty();
        if !clean {
            ui.colored_label(
                AMBER,
                format!(
                    "{} local files changed. Commit or stash them before restoring.",
                    review.changes.files.len()
                ),
            );
        }
        ui.colored_label(
            MUTED,
            "Apply keeps a copy. Pop removes the stash after a successful apply.",
        );
        ui.horizontal(|ui| {
            for (label, action) in [("Apply", Action::Apply), ("Pop stash", Action::Pop)] {
                if ui
                    .add_enabled(allowed && clean, Button::new(label))
                    .clicked()
                {
                    return Some(Command::Restore(review, self.selected, action));
                }
            }
            None
        })
        .inner
    }
}
