//! Serialize explicit checkout requests and reload the worktree that issued
//! the request, including after a refusal or a change outside LuXoGit.
use crate::{App, Job, Session};
use eframe::egui::Context;
use luxogit_core::{Checkout, Repository};
use std::{io::Error, sync::Arc};

pub(super) struct Switch {
    original: Arc<Repository>,
    pub name: String,
    job: Job<Session>,
}

impl App {
    pub(super) fn begin_checkout(&mut self, ctx: &Context, request: Checkout) {
        if self.checkout.is_some() {
            return;
        }
        if self.opening.is_some() {
            self.error = Some("Wait for the repository to finish loading before switching.".into());
            return;
        }
        self.error = None;
        let original = self.tabs[self.active].repo.clone();
        let repo = original.clone();
        let name = match &request {
            Checkout::Branch(branch) => branch.short().to_owned(),
            Checkout::Detached(at) => format!("commit {}", &at.id()[..8]),
            Checkout::Create { name, .. } => name.clone(),
        };
        let destination = name.clone();
        let job = Job::spawn(ctx, move || {
            let result = repo.checkout(&request);
            let mut observed = Session::open(repo.root.clone()).map_err(|error| {
                let outcome = match &result {
                    Ok(()) => format!("Checked out {destination}."),
                    Err(e) => format!("Checkout failed. {e}"),
                };
                Error::other(format!(
                    "{outcome} Could not reload the worktree. {error} Refresh before continuing."
                ))
            })?;
            if observed.repo.root != repo.root {
                return Err(Error::other(
                    "The worktree changed. Reopen this repository.",
                ));
            }
            if let Err(error) = result {
                let message = error.to_string();
                let reason = message
                    .strip_prefix("error: ")
                    .or_else(|| message.strip_prefix("fatal: "))
                    .unwrap_or(&message);
                let reason = reason.strip_suffix("\nAborting").unwrap_or(reason);
                observed.warning = Some(format!("Could not check out {destination}\n{reason}"));
            } else if observed.repo.branch != request.branch()
                || observed.repo.head.as_deref() != Some(request.id())
            {
                observed.warning = Some("HEAD changed again. Check the refreshed history.".into());
            }
            Ok(observed)
        });
        self.checkout = Some(Switch {
            original,
            name,
            job,
        });
        ctx.request_repaint();
    }

    pub(super) fn finish_checkout(&mut self, ctx: &Context) {
        let Some(result) = self.checkout.as_ref().and_then(|s| s.job.poll()) else {
            return;
        };
        let switch = self.checkout.take().unwrap();
        let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|t| Arc::ptr_eq(&t.repo, &switch.original))
        else {
            return;
        };
        match result {
            Err(error) => self.error = Some(error.to_string()),
            Ok(mut observed) => {
                if observed.warning.is_some() {
                    observed.restore(ctx, tab);
                } else if let Some(head) = observed.repo.head.clone() {
                    let inspect = tab.showing_details();
                    observed.workspace.prefs = tab.workspace.prefs.clone();
                    observed.seek(ctx, head, inspect);
                }
                *tab = observed;
            }
        }
        ctx.request_repaint();
    }
}
