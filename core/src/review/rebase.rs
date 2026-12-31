//! A read-only preview of a linear local branch replay. Never run rebase,
//! create commits, update refs, or borrow the checkout's index.
use super::{Forecast, Ref, Repository, Revision, TreePreview, blockers, git, run, valid_id};
use sha2::{Digest, Sha256};
use std::{
    io::{Error, ErrorKind, Result, Seek, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, PartialEq, Eq)]
pub enum RebaseKind {
    UpToDate,
    FastForward,
    Replay,
    CompareOnly(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Unchecked,
    AlreadyApplied,
    Clean,
    Conflicts(Vec<PathBuf>),
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReplayStep {
    pub id: String,
    pub subject: String,
    pub status: StepStatus,
}

#[derive(Debug, PartialEq, Eq)]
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

/// Owned by one open preview. Dropping it releases any intermediate trees.
#[derive(Default)]
pub struct RebasePreview(Option<Box<Checkpoint>>);

struct Checkpoint {
    root: PathBuf,
    source: Ref,
    target: Ref,
    base: String,
    total: usize,
    inputs: [u8; 32],
    steps: Vec<(String, StepStatus)>,
    // At a conflict we only need the checked rows. No tree can be extended.
    tree: Option<(tempfile::TempDir, String)>,
}

impl Repository {
    pub fn rebase_preview(
        &self,
        source: &Revision,
        target: &Revision,
        limit: usize,
    ) -> Result<RebasePlan> {
        self.rebase_page(source, target, limit, None, || false)
    }

    /// Recheck the pair and worktree for every page, reusing predictions
    /// only when the previous page still describes this exact replay.
    pub fn rebase_page(
        &self,
        source: &Revision,
        target: &Revision,
        limit: usize,
        mut preview: Option<&mut RebasePreview>,
        cancelled: impl Fn() -> bool,
    ) -> Result<RebasePlan> {
        let previous = preview.as_mut().and_then(|state| state.0.take());
        check_cancelled(&cancelled)?;
        let (Revision::Named(branch), Revision::Named(onto_branch)) = (source, target) else {
            return Err(Error::other("Choose a local branch to rebase."));
        };
        if !source.can_rebase_onto(target) {
            return Err(Error::other(
                "Choose another local branch or the configured upstream as the base.",
            ));
        }
        if !target.local() {
            let current = run(git(&self.root).args([
                "for-each-ref",
                "--format=%(upstream)",
                "--",
                &branch.name,
            ]))?;
            if String::from_utf8_lossy(&current).trim_end() != onto_branch.name {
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
        let mut next = None;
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
            candidates(
                &self.root,
                tip,
                onto,
                Some((total, limit)),
                |id, subject, equivalent| {
                    plan.steps.push(ReplayStep {
                        id: id.into(),
                        subject: subject.into(),
                        status: if equivalent {
                            StepStatus::AlreadyApplied
                        } else {
                            StepStatus::Unchecked
                        },
                    });
                },
            )?;
            if plan.steps.len() != limit.min(total) {
                return Err(Error::other("Could not verify the replay order."));
            }
            match predict(
                &self.root,
                branch,
                onto_branch,
                &mut plan,
                previous,
                preview.is_some(),
                &cancelled,
            ) {
                Ok(checkpoint) => next = checkpoint,
                Err(e) if e.kind() == ErrorKind::Interrupted => return Err(e),
                Err(e) => plan.unavailable = Some(e.to_string()),
            }
        }
        self.verify_pair(source, target)?;
        check_cancelled(&cancelled)?;
        if let Some(state) = preview {
            state.0 = next;
        }
        Ok(plan)
    }
}

fn check_cancelled(cancelled: &impl Fn() -> bool) -> Result<()> {
    if cancelled() {
        return Err(Error::new(
            ErrorKind::Interrupted,
            "Rebase preview cancelled.",
        ));
    }
    Ok(())
}

/// Read the same picks as the preview, without loading every subject when
/// verifying a paused replay. Git keeps commits that started empty.
pub(crate) fn replay_ids(root: &Path, tip: &str, onto: &str) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    candidates(root, tip, onto, None, |id, _, equivalent| {
        if !equivalent {
            ids.push(id.to_owned());
        }
    })?;
    Ok(ids)
}

fn candidates(
    root: &Path,
    tip: &str,
    onto: &str,
    page: Option<(usize, usize)>,
    mut visit: impl FnMut(&str, &str, bool),
) -> Result<()> {
    let mut command = git(root);
    command.args([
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
        "-z",
    ]);
    if let Some((total, limit)) = page {
        // Git applies --max-count before --reverse. Each page is an
        // oldest-first prefix, so consecutive entries share a parent edge.
        command.args([
            "--format=%m%H%x00%T%x00%s",
            &format!("--skip={}", total.saturating_sub(limit)),
            &format!("--max-count={limit}"),
        ]);
    } else {
        command.arg("--format=%m%H%x00%T%x00");
    }
    let bytes = run(command.args([&format!("{onto}...{tip}"), "--"]))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut fields = text.split_terminator('\0');
    let mut previous_tree = None;
    while let Some(marked) = fields.next() {
        let (mark, id) = marked
            .split_at_checked(1)
            .filter(|(_, id)| valid_id(id))
            .ok_or_else(|| Error::other("Invalid replay commit."))?;
        let tree = fields
            .next()
            .filter(|value| valid_id(value))
            .ok_or_else(|| Error::other("Invalid replay tree."))?;
        // --cherry-mark also pairs two intentionally empty commits. Rebase
        // skips equivalent *nonempty* patches, but keeps intentional empties.
        let equivalent = mark == "="
            && match previous_tree {
                Some(parent) => tree != parent,
                None => {
                    let parent = run(git(root).args([
                        "rev-parse",
                        "--verify",
                        &format!("{id}^1^{{tree}}"),
                    ]))?;
                    tree.as_bytes() != parent.trim_ascii()
                }
            };
        previous_tree = Some(tree);
        let subject = fields
            .next()
            .ok_or_else(|| Error::other("Incomplete replay commit."))?;
        visit(id, subject, equivalent);
    }
    Ok(())
}

// The same commits can merge differently after a configuration or attribute
// edit. Ask Git about the paths changed on either side, including intermediate
// patches that disappear from the tip diff. Never retain configuration values.
fn inputs(root: &Path, base: &str, onto: &str, steps: &[ReplayStep]) -> Result<[u8; 32]> {
    let mut pairs = tempfile::tempfile()?;
    writeln!(pairs, "{onto} {base}")?;
    let mut parent = base;
    for step in steps {
        writeln!(pairs, "{} {parent}", step.id)?;
        parent = &step.id;
    }
    pairs.rewind()?;
    let mut paths = tempfile::tempfile()?;
    run(git(root)
        .args([
            "diff-tree",
            "--stdin",
            "-r",
            "--no-commit-id",
            "--name-only",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "-z",
        ])
        .stdin(pairs)
        .stdout(paths.try_clone()?))?;
    paths.rewind()?;
    let mut hash = Sha256::new();
    hash.update(Sha256::digest(run(
        git(root).args(["config", "-z", "--list"])
    )?));
    hash.update(run(git(root)
        .args(["check-attr", "--all", "-z", "--stdin"])
        .stdin(paths))?);
    Ok(hash.finalize().into())
}

impl Checkpoint {
    fn matches(&self, root: &Path, source: &Ref, target: &Ref, plan: &RebasePlan) -> bool {
        self.root == root
            && self.source == *source
            && self.target == *target
            && Some(&self.base) == plan.base.as_ref()
            && self.total == plan.total
            && self.steps.len() <= plan.steps.len()
            && self
                .steps
                .iter()
                .zip(&plan.steps)
                .all(|((id, status), step)| {
                    id == &step.id
                        && (*status == StepStatus::AlreadyApplied)
                            == (step.status == StepStatus::AlreadyApplied)
                })
            && inputs(
                root,
                &self.base,
                &target.tip,
                &plan.steps[..self.steps.len()],
            )
            .is_ok_and(|value| value == self.inputs)
    }
}

fn predict(
    root: &Path,
    source: &Ref,
    target: &Ref,
    plan: &mut RebasePlan,
    previous: Option<Box<Checkpoint>>,
    paged: bool,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<Box<Checkpoint>>> {
    check_cancelled(cancelled)?;
    if plan
        .steps
        .iter()
        .all(|step| step.status == StepStatus::AlreadyApplied)
    {
        return Ok(None);
    }
    let base = plan.base.as_deref().unwrap();
    let partial = paged && plan.steps.len() < plan.total;
    // Cover both prefix validation and replay with the same input checks.
    // If inputs cannot be checked, fall back to a one-shot prediction.
    let snapshot = if partial || previous.is_some() {
        inputs(root, base, &target.tip, &plan.steps).ok()
    } else {
        None
    };
    // Recheck driver support, filters and object location before reusing a tree.
    let mut trees = TreePreview::new(root)?;
    let mut result = target.tip.clone();
    let mut start = 0;
    let mut conflict = false;
    if let Some(page) =
        previous.filter(|p| snapshot.is_some() && p.matches(root, source, target, plan))
    {
        for (step, (_, status)) in plan.steps.iter_mut().zip(&page.steps) {
            step.status = status.clone();
        }
        if let Some((temp, tree)) = page.tree {
            trees.temp = temp;
            result = tree;
            start = page.steps.len();
        } else {
            conflict = true;
            start = plan.steps.len();
        }
    }
    let (checked, pending) = plan.steps.split_at_mut(start);
    let mut parent = checked.last().map_or(base, |step| step.id.as_str());
    for step in pending {
        check_cancelled(cancelled)?;
        if step.status == StepStatus::Unchecked {
            let (tree, forecast) = trees.merge(&result, &step.id, Some(parent))?;
            if let Forecast::Conflicts(paths) = forecast {
                step.status = StepStatus::Conflicts(paths);
                conflict = true;
                break;
            }
            step.status = StepStatus::Clean;
            result = tree;
        }
        // Equivalent patches still supply the original parent for the next pick.
        parent = &step.id;
    }
    check_cancelled(cancelled)?;
    let Some(before) = snapshot else {
        return Ok(None);
    };
    if inputs(root, base, &target.tip, &plan.steps).ok() != Some(before) {
        return Err(Error::new(
            ErrorKind::Interrupted,
            "Merge settings or attributes changed. Recheck the rebase preview.",
        ));
    }
    Ok(partial.then(|| {
        Box::new(Checkpoint {
            root: root.into(),
            source: source.clone(),
            target: target.clone(),
            base: base.into(),
            total: plan.total,
            inputs: before,
            steps: plan
                .steps
                .iter()
                .map(|s| (s.id.clone(), s.status.clone()))
                .collect(),
            tree: (!conflict).then_some((trees.temp, result)),
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, fs};

    fn tree_dir(state: &RebasePreview) -> PathBuf {
        let checkpoint = state.0.as_ref().unwrap();
        checkpoint.tree.as_ref().unwrap().0.path().to_owned()
    }

    #[test]
    fn replay_keeps_only_valid_partial_trees_and_releases_them_on_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let command = |args: &[&str]| {
            run(git(root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
                .args(args))
            .unwrap();
        };
        let commit = |name: &str| {
            fs::write(root.join(name), name).unwrap();
            command(&["add", name]);
            command(&["commit", "-qm", name]);
        };
        command(&["init", "-q", "-b", "main"]);
        commit("base");
        command(&["branch", "topic"]);
        commit("target");
        command(&["switch", "-q", "topic"]);
        for name in ["one", "two", "three", "four"] {
            commit(name);
        }
        let repo = Repository::open(root).unwrap();
        let branch = |name: &str| {
            Revision::Named(
                repo.refs
                    .iter()
                    .find(|r| r.short() == name)
                    .unwrap()
                    .clone(),
            )
        };
        let (a, b) = (branch("topic"), branch("main"));
        let mut state = RebasePreview::default();
        let page = |limit, state: &mut RebasePreview| {
            let plan = repo
                .rebase_page(&a, &b, limit, Some(state), || false)
                .unwrap();
            assert!(
                plan.steps.iter().all(|s| s.status == StepStatus::Clean),
                "{plan:?}"
            );
        };
        page(1, &mut state);
        let first = tree_dir(&state);
        page(2, &mut state);
        assert_eq!(tree_dir(&state), first);
        assert!(first.is_dir());
        // A changed merge base invalidates even an otherwise identical prefix.
        state.0.as_mut().unwrap().base = b.id().to_owned();
        page(3, &mut state);
        assert!(!first.exists());
        let second = tree_dir(&state);
        page(4, &mut state);
        assert!(!second.exists() && state.0.is_none());

        page(1, &mut state);
        let before = tree_dir(&state);
        command(&["config", "merge.renames", "false"]);
        page(2, &mut state);
        assert!(!before.exists());
        let active = tree_dir(&state);
        // Cancel between picks, after the previous tree has been handed off.
        let polls = Cell::new(0);
        let error = repo
            .rebase_page(&a, &b, 4, Some(&mut state), || {
                polls.set(polls.get() + 1);
                polls.get() >= 4
            })
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Interrupted);
        assert!(!active.exists() && state.0.is_none());

        page(1, &mut state);
        let active = tree_dir(&state);
        polls.set(0);
        let error = repo
            .rebase_page(&a, &b, 3, Some(&mut state), || {
                polls.set(polls.get() + 1);
                if polls.get() == 3 {
                    fs::write(root.join(".git/info/attributes"), "one merge=union\n").unwrap();
                }
                false
            })
            .unwrap_err();
        assert!(error.to_string().contains("attributes changed"));
        assert!(!active.exists() && state.0.is_none());

        page(1, &mut state);
        let active = tree_dir(&state);
        drop(state);
        assert!(!active.exists());
    }
}
