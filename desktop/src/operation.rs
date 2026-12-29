//! Serialize worktree operations. Only the tab that issued a request can
//! receive its result. Always reread Git, including after a refusal.
use crate::{
    App, Job, Session,
    branches::{Mode, Pair, name},
    review::ReviewView,
};
use eframe::egui::Context;
use luxogit_core::{
    Checkout, MergeStep, RebaseAction, ReplayState, Repository, Revision, Transplant,
    WorkingChanges, WorktreeInUse,
};
use std::{
    io::{self, Error},
    sync::Arc,
};

pub enum Request {
    Tool(Box<crate::tools::Write>),
    BranchAdmin(Box<crate::branches::admin::Command>),
    CreateBranch { name: String, at: Revision },
    Transplant(Pair, Transplant, bool),
    Rebase(Pair, RebaseAction),
    Resume(Box<ReplayState>, RebaseAction, Arc<WorkingChanges>),
    Sync(crate::sync::Command),
    Stash(crate::stash::Command),
    Changes(Box<crate::changes::Write>),
    Checkout(Checkout),
    Merge(Pair, MergeStep),
    MergeIfClean(Pair),
    Refresh(Pair),
}

pub(super) struct Operation {
    original: Arc<Repository>,
    pub label: String,
    job: Job<Completed>,
    pub hooks: crate::hooks::Dialog,
}

struct Completed {
    siblings: Vec<(Arc<Repository>, io::Result<Session>)>,
    session: io::Result<Session>,
    request: Request,
    result: io::Result<()>,
    hook_warnings: Vec<String>,
}

fn destination(request: &Checkout) -> String {
    match request {
        Checkout::Branch(branch) => branch.short().to_owned(),
        Checkout::Detached(at) => format!("commit {}", &at.id()[..8]),
        Checkout::Create { name, .. } => name.clone(),
    }
}

fn message(error: Error) -> String {
    let text = error.to_string();
    let reason = text
        .strip_prefix("error: ")
        .or_else(|| text.strip_prefix("fatal: "))
        .unwrap_or(&text);
    reason.strip_suffix("\nAborting").unwrap_or(reason).into()
}

impl Request {
    fn refresh_siblings(&self) -> bool {
        matches!(self, Self::BranchAdmin(_) | Self::Tool(_) | Self::Sync(_))
    }

    fn label(&self) -> String {
        match self {
            Self::BranchAdmin(op) => op.label(),
            Self::Tool(_) => "Running repository tool…".into(),
            Self::CreateBranch { name, .. } => format!("Creating {name}…"),
            Self::Transplant(pair, _, true) => format!("Switching to {}…", name(&pair.target)),
            Self::Transplant(_, Transplant::Squash, false) => "Preparing squash merge…".into(),
            Self::Transplant(_, Transplant::Revert(_), false) => "Reverting commit…".into(),
            Self::Transplant(_, Transplant::CherryPick(_), false) => {
                "Cherry-picking commit…".into()
            }
            Self::Rebase(pair, RebaseAction::Checkout) => {
                format!("Switching to {}…", name(&pair.source))
            }
            Self::Rebase(pair, _) => format!(
                "Rebasing {} onto {}…",
                name(&pair.source),
                name(&pair.target)
            ),
            Self::Resume(_, action, _) => format!("{action:?} rebase…"),
            Self::Changes(op) => op.label(),
            Self::Sync(op) => op.label(),
            Self::Stash(op) => op.label(),
            Self::MergeIfClean(pair) => format!(
                "Checking merge of {} into {}…",
                name(&pair.source),
                name(&pair.target)
            ),
            Self::Merge(pair, MergeStep::Merge) => format!("Merging into {}…", name(&pair.target)),
            Self::Checkout(request) => format!("Switching to {}…", destination(request)),
            Self::Merge(pair, MergeStep::Checkout) => {
                format!("Switching to {}…", name(&pair.target))
            }
            Self::Merge(pair, MergeStep::FastForward) => {
                format!("Fast-forwarding {}…", name(&pair.target))
            }
            Self::Refresh(_) => "Refreshing preview…".into(),
        }
    }

    fn perform(
        mut self,
        repo: &Repository,
        authorize: &dyn Fn(luxogit_core::CheckoutHook) -> io::Result<()>,
    ) -> Completed {
        let result = match &mut self {
            Self::BranchAdmin(op) => op.perform(repo),
            Self::Tool(op) => op.perform(repo),
            Self::CreateBranch { name, at } => repo.create_branch(name, at),
            Self::Transplant(pair, op, checkout) => {
                repo.transplant(&pair.source, &pair.target, *op, *checkout)
            }
            Self::Rebase(pair, action) => repo.start_rebase(&pair.source, &pair.target, *action),
            Self::Resume(state, action, status) => {
                if repo
                    .working_changes()
                    .as_ref()
                    .is_ok_and(|s| s == status.as_ref())
                {
                    repo.resume_rebase(state, *action)
                } else {
                    Err(Error::other("The checkout changed. Review Changes again."))
                }
            }
            Self::Changes(op) => op.perform(repo),
            Self::Sync(op) => op.perform(repo),
            Self::Stash(op) => op.perform(repo),
            Self::Checkout(request) => repo.checkout_with_hook(request, authorize),
            Self::MergeIfClean(pair) => match repo.merge_if_clean(&pair.source, &pair.target) {
                Ok(Some(step)) => {
                    // Share the normal success receipt and selection handling.
                    self = Self::Merge(pair.clone(), step);
                    Ok(())
                }
                Ok(None) => Ok(()),
                Err(error) => Err(error),
            },
            Self::Merge(pair, step) => repo.merge_step(&pair.source, &pair.target, *step),
            Self::Refresh(_) => Ok(()),
        };
        let session = Session::open(repo.root.clone()).and_then(|session| {
            if session.repo.root == repo.root {
                Ok(session)
            } else {
                Err(Error::other(
                    "The worktree changed. Reopen this repository.",
                ))
            }
        });
        Completed {
            siblings: Vec::new(),
            session,
            request: self,
            hook_warnings: vec![],
            result,
        }
    }
}

// Rebind by full ref name only when the user explicitly requests a new
// preview. Confirmation and checkout must use the original, pinned pair.
fn refreshed(repo: &Repository, pair: &Pair) -> io::Result<Pair> {
    let find = |old: &Revision| {
        let Revision::Named(old) = old else {
            return Err(Error::other("Choose two named references."));
        };
        repo.refs
            .iter()
            .find(|r| r.name == old.name)
            .cloned()
            .map(Revision::Named)
            .ok_or_else(|| {
                Error::other(format!(
                    "{} no longer exists. Choose the branches again.",
                    old.name
                ))
            })
    };
    Ok(Pair {
        source: find(&pair.source)?,
        target: find(&pair.target)?,
    })
}

impl Completed {
    fn apply(self, ctx: &Context, tab: &mut Session) {
        let mut session = match self.session {
            Ok(session) => session,
            Err(error) => {
                if let Request::Changes(op) = self.request
                    && let Some(id) = op.reconcile_commit(&mut tab.changes)
                {
                    tab.unrefreshed_commit = Some(id.to_owned());
                    tab.warning = Some(format!(
                        "Committed {}. History and Changes are out of date. Press F5 to refresh.\n{error}",
                        &id[..8]
                    ));
                    op.apply(tab, self.result);
                    return;
                }
                let outcome = match self.result {
                    Ok(()) => "Git finished.".to_owned(),
                    Err(e) => format!("Git reported an error. {e}"),
                };
                tab.warning = Some(format!(
                    "{outcome} Could not reload the worktree. {error} Refresh before continuing."
                ));
                return;
            }
        };
        let fresh = &mut session;
        if let Err(error) = &self.result
            && let Some(worktree) = error
                .get_ref()
                .and_then(|e| e.downcast_ref::<WorktreeInUse>())
        {
            fresh.restore(ctx, tab);
            if let Request::Merge(pair, MergeStep::Checkout) = self.request {
                // The target was claimed after the preview loaded. Offer the
                // same review handoff as if it had been occupied all along.
                fresh.branches.review = Some(ReviewView::new(ctx, &fresh.repo, pair, Mode::Merge));
            } else {
                fresh.branches.review = tab.branches.review.take();
                fresh.branches.worktree = Some(worktree.clone());
            }
            *tab = session;
            return;
        }
        let repo = &fresh.repo;
        let mut review = None;
        let mut select_head = false;
        let switched_for_review = matches!(
            &self.request,
            Request::Merge(_, MergeStep::Checkout)
                | Request::Rebase(_, RebaseAction::Checkout)
                | Request::Transplant(_, _, true)
        ) && self.result.is_ok();
        match self.request {
            Request::Tool(tool) => {
                fresh.restore(ctx, tab);
                if tool.graph_picks && self.result.is_ok() {
                    fresh.branches.picks = Default::default();
                }
                *tab = session;
                return;
            }
            Request::BranchAdmin(op) => {
                if self.result.is_ok() {
                    op.follow_rename(tab);
                }
                fresh.restore(ctx, tab);
                op.apply(fresh, self.result);
                *tab = session;
                return;
            }
            Request::CreateBranch { name, .. } => match self.result {
                Ok(()) => {
                    fresh.branches.receipt = Some(format!("Created {name} · Checkout unchanged"))
                }
                Err(e) => fresh.warning = Some(message(e)),
            },
            Request::Transplant(pair, op, checkout) => {
                let mode = if op == Transplant::Squash {
                    Mode::Squash
                } else if matches!(op, Transplant::Revert(_)) {
                    Mode::Revert
                } else {
                    Mode::CherryPick
                };
                if let Err(e) = self.result {
                    fresh.warning = Some(message(e));
                } else if checkout {
                    select_head = true;
                    review = Some(ReviewView::new(ctx, repo, pair, mode));
                } else if repo.head.as_deref() == Some(pair.target.id()) {
                    fresh.restore(ctx, tab);
                    fresh.changes.open_conflict();
                    *tab = session;
                    return;
                } else {
                    select_head = true;
                    let source = &pair.source.id()[..8];
                    let target = name(&pair.target);
                    fresh.branches.receipt = Some(if mode == Mode::Revert {
                        format!("Reverted {source} on {target}")
                    } else {
                        format!("Cherry-picked {source} onto {target}")
                    });
                }
            }
            Request::Rebase(pair, RebaseAction::Checkout) => match self.result {
                Ok(()) => {
                    select_head = true;
                    review = Some(ReviewView::new(ctx, repo, pair, Mode::Rebase));
                }
                Err(e) => fresh.warning = Some(message(e)),
            },
            Request::Rebase(_, action) | Request::Resume(_, action, _) => {
                let paused = repo.branch.is_none();
                fresh.restore(ctx, tab);
                fresh.changes.open = paused;
                if paused && self.result.is_ok() {
                    fresh.changes.open_conflict();
                }
                if let Err(e) = self.result {
                    fresh.warning = Some(message(e));
                } else if !paused {
                    fresh.branches.receipt = Some(
                        if action == RebaseAction::Abort {
                            "Rebase aborted"
                        } else {
                            "Rebase complete"
                        }
                        .into(),
                    );
                    if let Some(id) = fresh.repo.head.clone() {
                        fresh.seek(ctx, id, false);
                    }
                }
                *tab = session;
                return;
            }
            Request::Changes(op) => {
                let created = op.reconcile_commit(&mut tab.changes);
                fresh.restore_after_write(ctx, tab, created);
                if self.result.is_ok()
                    && matches!(&*op, crate::changes::Write::Edit(_))
                    && fresh.repo.head != tab.repo.head
                    && let Some(id) = fresh.repo.head.clone()
                {
                    fresh.seek(ctx, id, false);
                }
                let completed_merge = matches!(&*op,
                    crate::changes::Write::Commit {snapshot, created: Some(_), ..} if !snapshot.merge_parents.is_empty()
                );
                op.apply(fresh, self.result);
                if completed_merge
                    && let (Some(before), Some(after)) = (&tab.repo.head, fresh.repo.head.clone())
                {
                    fresh.branches.after = Some(crate::navigation::After::compare(before, &after));
                    fresh.seek(ctx, after, true);
                }
                *tab = session;
                return;
            }
            Request::Stash(op) => {
                fresh.restore(ctx, tab);
                op.apply(fresh, self.result);
                *tab = session;
                return;
            }
            Request::Sync(op) => {
                fresh.restore(ctx, tab);
                op.apply(fresh, self.result);
                *tab = session;
                return;
            }
            Request::Merge(pair, MergeStep::Merge) => {
                let paused = repo.head.as_deref() == Some(pair.target.id());
                if !paused && self.result.is_ok() {
                    select_head = true;
                    fresh.branches.receipt = Some(format!(
                        "Merged {} into {}",
                        name(&pair.source),
                        name(&pair.target)
                    ));
                } else {
                    fresh.restore(ctx, tab);
                    if self.result.is_ok() {
                        fresh.changes.open_conflict();
                    } else {
                        fresh.changes.open = true;
                    }
                    fresh.warning = self.result.err().map(message);
                    *tab = session;
                    return;
                }
            }
            Request::Checkout(request) => {
                if let Err(error) = &self.result
                    && error.kind() == io::ErrorKind::Interrupted
                {
                    fresh.branches.receipt = Some("Checkout cancelled".into());
                } else if let Err(error) = &self.result
                    && repo.branch == request.branch()
                    && repo.head.as_deref() == Some(request.id())
                {
                    fresh.warning = Some(error.to_string());
                    select_head = true;
                } else if let Err(error) = self.result {
                    fresh.branches.checkout_blocker = Some(format!(
                        "Could not check out {}\n{}",
                        destination(&request),
                        message(error)
                    ));
                } else if repo.branch != request.branch()
                    || repo.head.as_deref() != Some(request.id())
                {
                    fresh.warning = Some("HEAD changed again. Check the refreshed history.".into());
                } else {
                    select_head = true;
                }
            }
            Request::MergeIfClean(pair) => {
                // A conflict, uncertain forecast, dirty checkout or inactive
                // target requires review. Never rebind the approved tips here.
                review = Some(match self.result {
                    Ok(()) => ReviewView::new(ctx, repo, pair, Mode::Merge),
                    Err(error) => ReviewView::interrupted(pair, error),
                });
            }
            Request::Refresh(pair) => {
                review = Some(match refreshed(repo, &pair) {
                    Ok(pair) => ReviewView::new(ctx, repo, pair, Mode::Merge),
                    Err(error) => ReviewView::interrupted(pair, error),
                });
            }
            Request::Merge(pair, step) => {
                let Revision::Named(dest) = &pair.target else {
                    unreachable!()
                };
                let expected = match step {
                    MergeStep::Merge => unreachable!(),
                    MergeStep::Checkout => dest.tip.as_str(),
                    MergeStep::FastForward => pair.source.id(),
                };
                let result = self.result.and_then(|()| {
                    if repo.branch.as_ref() == Some(&dest.name)
                        && repo.head.as_deref() == Some(expected)
                    {
                        Ok(())
                    } else {
                        Err(Error::other(
                            "HEAD changed again. Check the refreshed history.",
                        ))
                    }
                });
                match result {
                    Err(error) => {
                        review = Some(ReviewView::interrupted(pair, Error::other(message(error))))
                    }
                    Ok(()) => {
                        select_head = true;
                        if step == MergeStep::Checkout {
                            review = Some(ReviewView::new(ctx, repo, pair, Mode::Merge));
                        } else {
                            fresh.branches.receipt = Some(format!(
                                "Fast-forwarded {}   {} → {}",
                                dest.short(),
                                &dest.tip[..8],
                                &expected[..8]
                            ));
                        }
                    }
                }
            }
        }
        if select_head && let Some(head) = repo.head.clone() {
            if switched_for_review
                && let Some(previous) = tab.repo.refs.iter().find(|r| {
                    Some(&r.name) == tab.repo.branch.as_ref()
                        && Some(&r.tip) == tab.repo.head.as_ref()
                })
            {
                fresh.branches.after = Some(crate::navigation::After::Return(previous.clone()));
            } else if fresh.branches.receipt.is_some()
                && let Some(before) = &tab.repo.head
                && tab.repo.branch == repo.branch
                && *before != head
            {
                fresh.branches.after = Some(crate::navigation::After::compare(before, &head));
            }
            fresh.find.restore(&mut tab.find);
            fresh.branches.picks = std::mem::take(&mut tab.branches.picks);
            fresh
                .changes
                .restore(&mut tab.changes, &tab.repo, repo, None);
            fresh.changes.open = false;
            fresh.workspace.prefs = tab.workspace.prefs.clone();
            fresh.seek(
                ctx,
                head,
                tab.showing_details() && tab.branches.review.is_none(),
            );
        } else {
            fresh.restore(ctx, tab);
        }
        fresh.branches.review = review;
        *tab = session;
    }
}

impl App {
    pub(super) fn begin_operation(&mut self, ctx: &Context, request: Request) {
        self.begin_at(ctx, self.active, request);
    }

    pub(super) fn begin_at(&mut self, ctx: &Context, index: usize, request: Request) {
        if self.operation.is_some() {
            return;
        }
        if self.opening.is_some() {
            self.error =
                Some("Wait for the repository to finish loading before continuing.".into());
            return;
        }
        self.error = None;
        let original = self.tabs[index].repo.clone();
        let repo = original.clone();
        let label = request.label();
        let siblings: Vec<_> = self
            .tabs
            .iter()
            .filter(|t| request.refresh_siblings() && !Arc::ptr_eq(&t.repo, &original))
            .map(|t| t.repo.clone())
            .collect();
        let (hooks, authorize) =
            crate::hooks::Dialog::new(ctx, &repo.root, &self.settings.view.git_hooks);
        let job = Job::spawn(ctx, move || {
            let authorize = std::rc::Rc::new(authorize);
            let direct = authorize.clone();
            let (mut completed, warnings) = luxogit_core::with_hook_permissions(
                move |hook| authorize(hook),
                || request.perform(&repo, &*direct),
            );
            completed.hook_warnings = warnings;
            if !siblings.is_empty()
                && let Ok(common) = repo.common_directory()
            {
                for other in siblings {
                    if other.common_directory().is_ok_and(|dir| dir == common) {
                        let fresh = Session::open(other.root.clone());
                        completed.siblings.push((other, fresh));
                    }
                }
            }
            Ok(completed)
        });
        self.operation = Some(Operation {
            hooks,
            original,
            label,
            job,
        });
        ctx.request_repaint();
    }

    pub(super) fn finish_operation(&mut self, ctx: &Context) {
        let Some(mut result) = self.operation.as_ref().and_then(|op| op.job.poll()) else {
            return;
        };
        let op = self.operation.take().unwrap();
        if let Ok(completed) = &mut result
            && let Request::Tool(tool) = &mut completed.request
        {
            let receipt = match &completed.result {
                Ok(()) => Ok(std::mem::take(&mut tool.output)),
                Err(error) => Err(error.to_string()),
            };
            if let Some(path) = self.tools.complete(receipt) {
                self.open(ctx, path);
            }
        }
        if let Ok(completed) = &mut result {
            for (other, fresh) in completed.siblings.drain(..) {
                let Some(tab) = self.tabs.iter_mut().find(|t| Arc::ptr_eq(&t.repo, &other)) else {
                    continue;
                };
                match fresh {
                    Ok(mut fresh) if fresh.repo.root == other.root => {
                        if let Request::BranchAdmin(op) = &completed.request
                            && completed.result.is_ok()
                        {
                            op.follow_rename(tab);
                        }
                        fresh.restore(ctx, tab);
                        fresh.branches.review = tab.branches.review.take();
                        *tab = fresh;
                    }
                    _ => {
                        tab.warning = Some(
                            "Could not reload this linked worktree. Refresh before continuing."
                                .into(),
                        )
                    }
                }
            }
        }
        let Some(index) = self
            .tabs
            .iter()
            .position(|t| Arc::ptr_eq(&t.repo, &op.original))
        else {
            return;
        };
        let tab = &mut self.tabs[index];
        match result {
            Err(error) => self.error = Some(error.to_string()),
            Ok(mut completed) => {
                let mut warnings = std::mem::take(&mut completed.hook_warnings);
                completed.apply(ctx, tab);
                // A failed reload kept the original Repository Arc. Discard
                // any watcher read started before the confirmed commit.
                if index == self.active && tab.unrefreshed_commit.is_some() {
                    self.watch = None;
                }
                if !warnings.is_empty() {
                    if let Some(outcome) = tab.warning.take() {
                        warnings.insert(0, outcome);
                    }
                    tab.warning = Some(warnings.join("\n"));
                }
            }
        }
        ctx.request_repaint();
    }
}
