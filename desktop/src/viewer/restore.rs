//! Historical restores have a separate, read-only review. A failed write
//! consumes the review so the old comparison can never be submitted twice.
use super::*;
use crate::draft::Versions;
use luxogit_core::file::FileRestore;
use std::path::Path;

#[derive(Default)]
pub(super) struct Restore {
    pub(super) revision: Option<String>,
    state: State,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Loading(Job<Box<Review>>),
    Ready(Box<Review>),
    Writing(Job<()>),
    Failed(String),
    Done,
}

struct Review {
    plan: FileRestore,
    versions: Versions,
    branch: String,
}

impl Restore {
    pub(super) fn open(&self) -> bool {
        !matches!(self.state, State::Idle | State::Done)
    }

    pub(super) fn writing(&self) -> bool {
        matches!(self.state, State::Writing(_))
    }

    pub(super) fn poll(&mut self) -> bool {
        match &self.state {
            State::Loading(job) => {
                if let Some(result) = job.poll() {
                    self.state = match result {
                        Ok(review) => State::Ready(review),
                        Err(error) => State::Failed(error.to_string()),
                    };
                }
            }
            State::Writing(job) => {
                if let Some(result) = job.poll() {
                    self.state = match result {
                        Ok(()) => State::Done,
                        Err(error) => State::Failed(error.to_string()),
                    };
                    return matches!(self.state, State::Done);
                }
            }
            _ => {}
        }
        false
    }

    fn compare(&mut self, ctx: &Context, repo: &Arc<Repository>, path: &Path) {
        let Some(id) = self.revision.clone() else {
            return;
        };
        let repo = repo.clone();
        let path = path.to_owned();
        self.state = State::Loading(Job::spawn(ctx, move || {
            let plan = repo.preview_file_restore(&id, &path)?;
            let versions = Versions::new(
                plan.before(),
                plan.after(),
                plan.before().to_owned(),
                plan.after().to_owned(),
                None,
            );
            let branch = repo
                .branch
                .as_deref()
                .unwrap_or("detached HEAD")
                .trim_start_matches("refs/heads/")
                .to_owned();
            Ok(Box::new(Review {
                plan,
                versions,
                branch,
            }))
        }));
        ctx.request_repaint();
    }

    pub(super) fn actions(&mut self, ui: &mut Ui, repo: &Arc<Repository>, path: &Path) {
        ui.horizontal_centered(|ui| {
            if ui
                .button("Restore this version…")
                .on_hover_text("Compare with the file on disk before restoring it")
                .clicked()
            {
                self.compare(ui.ctx(), repo, path);
            }
            if matches!(self.state, State::Done) {
                ui.add(
                    Label::new(RichText::new("Restored to disk · staging unchanged").color(GREEN))
                        .truncate(),
                );
            }
        });
    }

    pub(super) fn show(&mut self, ctx: &Context, id: Id, repo: &Arc<Repository>, path: &Path) {
        let response = sheet::modal(ctx, id.with("restore file")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.).clamp(275.,780.));
            sheet::style(ui);
            ui.label(RichText::new("Restore this version?").font(bold(18.)).color(INK));
            sheet::path(ui, &path.display().to_string());
            if let Some(id) = &self.revision {
                ui.monospace(format!("Source commit {id}"));
            }
            let mut confirm = false;
            match &mut self.state {
                State::Loading(_) => { ui.spinner(); }
                State::Writing(_) => {
                    ui.label("Restoring working file…");
                    return false;
                }
                State::Failed(error) => {
                    ui.colored_label(AMBER, format!("Could not restore this file. {error}"));
                }
                State::Ready(review) => {
                    ui.add(Label::new(format!("Working copy · {}", review.branch)).truncate());
                    sheet::note(ui, "Restoring replaces the file on disk. Your staged changes will remain staged.");
                    review.versions.compare(ui, ["Changes", "On disk", "After restore"], ["− On disk", "+ From commit"]);
                    confirm = review.plan.before() != review.plan.after();
                }
                _ => return false,
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Cancel").clicked() { ui.close(); }
                if matches!(self.state, State::Failed(_)) && ui.button("Compare again").clicked() {
                    self.compare(ctx, repo, path);
                }
                confirm && ui.button(RichText::new("Restore working file").color(CORAL)).clicked()
            }).inner
        });
        if response.should_close() && !self.writing() {
            self.state = State::Idle;
        } else if response.inner
            && let State::Ready(review) = std::mem::take(&mut self.state)
        {
            let repo = repo.clone();
            self.state = State::Writing(Job::spawn(ctx, move || review.plan.apply(&repo)));
        }
    }
}
