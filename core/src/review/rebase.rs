//! A read-only preview of a linear local branch replay. Never run rebase,
//! create commits, update refs, or borrow the checkout's index.
use super::{Forecast, Repository, Revision, TreePreview, blockers, git, run, valid_id};
use std::{
    io::{Error, Result},
    path::{Path, PathBuf},
};

#[derive(Debug, PartialEq, Eq)]
pub enum RebaseKind {
    UpToDate,
    FastForward,
    Replay,
    CompareOnly(&'static str),
}

#[derive(Debug, PartialEq, Eq)]
pub enum StepStatus {
    Unchecked,
    AlreadyApplied,
    Clean,
    Conflicts(Vec<PathBuf>),
}

#[derive(Debug)]
pub struct ReplayStep {
    pub id: String,
    pub subject: String,
    pub status: StepStatus,
}

#[derive(Debug)]
pub struct RebasePlan {
    pub kind: RebaseKind,
    pub base: Option<String>,
    /// Source-only candidates before Git skips equivalent patches.
    pub total: usize,
    /// On a linear branch the published commits form a prefix of the list.
    pub published: usize,
    pub steps: Vec<ReplayStep>,
    pub blockers: Vec<String>,
    pub unavailable: Option<String>,
}

impl Repository {
    pub fn rebase_preview(
        &self,
        source: &Revision,
        target: &Revision,
        limit: usize,
    ) -> Result<RebasePlan> {
        let Revision::Named(branch) = source else {
            return Err(Error::other("Choose a local branch to rebase."));
        };
        if !source.can_rebase_onto(target) {
            return Err(Error::other(
                "Choose another local branch or the configured upstream as the base.",
            ));
        }
        if let Revision::Named(base) = target
            && !target.local()
        {
            let current = run(git(&self.root).args([
                "for-each-ref",
                "--format=%(upstream)",
                "--",
                &branch.name,
            ]))?;
            if String::from_utf8_lossy(&current).trim_end() != base.name {
                return Err(Error::other(
                    "The upstream changed. Refresh and review the new branch pair.",
                ));
            }
        }
        let history = self.review(source, target, false, 0)?;
        let (tip, onto) = (source.id(), target.id());
        let total = history.incoming.count;
        let base = match history.bases.as_slice() {
            [base] => Some(base.clone()),
            _ => None,
        };
        let kind = if history.bases.is_empty() {
            RebaseKind::CompareOnly("No verified shared history")
        } else if base.is_none() {
            RebaseKind::CompareOnly("Multiple merge bases")
        } else if tip == onto {
            RebaseKind::UpToDate
        } else if total == 0 {
            RebaseKind::FastForward
        } else if !run(git(&self.root).args([
            "rev-list",
            "--merges",
            "--max-count=1",
            &format!("{onto}..{tip}"),
            "--",
        ]))?
        .is_empty()
        {
            RebaseKind::CompareOnly("The source history includes merge commits")
        } else if history.current.count == 0 {
            RebaseKind::UpToDate
        } else {
            RebaseKind::Replay
        };
        let mut plan = RebasePlan {
            kind,
            base,
            total,
            published: 0,
            steps: Vec::new(),
            unavailable: None,
            blockers: blockers(&self.root, branch)
                .unwrap_or_else(|e| vec![format!("Could not check the worktree. {e}")]),
        };
        if plan.kind == RebaseKind::Replay {
            let count = run(git(&self.root).args([
                "rev-list",
                "--count",
                &format!("{onto}..{tip}"),
                "--not",
                "--remotes",
                "--",
            ]))?;
            plan.published = String::from_utf8_lossy(&count)
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|local| total.checked_sub(local))
                .ok_or_else(|| Error::other("Invalid local commit count."))?;
            plan.steps = candidates(&self.root, tip, onto, total, limit)?;
            if let Err(e) = predict(
                &self.root,
                onto,
                plan.base.as_deref().unwrap(),
                &mut plan.steps,
            ) {
                plan.unavailable = Some(e.to_string());
            }
        }
        self.verify_pair(source, target)?;
        Ok(plan)
    }
}

fn candidates(
    root: &Path,
    tip: &str,
    onto: &str,
    total: usize,
    limit: usize,
) -> Result<Vec<ReplayStep>> {
    // Git applies --max-count before --reverse. Skip the newest commits so
    // loading more always appends to the oldest-first replay order.
    let bytes = run(git(root).args([
        "log",
        "--no-color",
        "--no-notes",
        "--no-show-signature",
        "--no-ext-diff",
        "--no-textconv",
        "--cherry-mark",
        "--right-only",
        "--topo-order",
        "--reverse",
        "--format=%m%H%x00%s",
        "-z",
        &format!("--skip={}", total.saturating_sub(limit)),
        &format!("--max-count={limit}"),
        &format!("{onto}...{tip}"),
        "--",
    ]))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut fields = text.split_terminator('\0');
    let mut steps = Vec::new();
    while let Some(marked) = fields.next() {
        let (mark, id) = marked
            .split_at_checked(1)
            .filter(|(_, id)| valid_id(id))
            .ok_or_else(|| Error::other("Invalid replay commit."))?;
        let subject = fields
            .next()
            .ok_or_else(|| Error::other("Incomplete replay commit."))?;
        steps.push(ReplayStep {
            id: id.into(),
            subject: subject.into(),
            status: if mark == "=" {
                StepStatus::AlreadyApplied
            } else {
                StepStatus::Unchecked
            },
        });
    }
    if steps.len() != limit.min(total) {
        return Err(Error::other("Could not verify the replay order."));
    }
    Ok(steps)
}

fn predict(root: &Path, onto: &str, base: &str, steps: &mut [ReplayStep]) -> Result<()> {
    // The caller requests a bounded prefix. Stop at the first conflict,
    // since the next tree depends on a human resolution.
    if steps
        .iter()
        .all(|step| step.status == StepStatus::AlreadyApplied)
    {
        return Ok(());
    }
    let trees = TreePreview::new(root)?;
    let mut result = onto.to_owned();
    let mut parent = base;
    for step in steps {
        if step.status == StepStatus::Unchecked {
            let (tree, forecast) = trees.merge(&result, &step.id, Some(parent))?;
            if let Forecast::Conflicts(paths) = forecast {
                step.status = StepStatus::Conflicts(paths);
                break;
            }
            step.status = StepStatus::Clean;
            result = tree;
        }
        // Equivalent patches still supply the original parent for the next pick.
        parent = &step.id;
    }
    Ok(())
}
