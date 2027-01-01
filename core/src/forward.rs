//! Integrate a pinned source into a checked-out local branch.
//! Checking out an inactive target is always a separate user action.
use crate::{
    Checkout, Ref, RefKind, Repository, Revision,
    checkout::WriteGuard,
    git::{diagnostic, git, lookup, run},
    inspect::path,
    review::{GitOperation, forecast_patch, git_path, operation_markers, worktree_blockers},
};
use std::{
    collections::BTreeSet,
    io::{Error, Result},
    path::{Path, PathBuf},
};

// Git's dry run may allow ignored files. Compare incoming additions with
// ignored paths, including both directions of file/directory replacement.
pub(crate) fn check_ignored(
    root: &Path,
    old: &str,
    new: &str,
    command: &mut std::process::Command,
) -> Result<Vec<u8>> {
    let additions = run(command.args([
        "diff-tree",
        "-r",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--name-only",
        "--diff-filter=A",
        "-z",
        old,
        new,
        "--",
    ]))?;
    check_ignored_additions(root, &additions)?;
    Ok(additions)
}

pub(crate) fn check_ignored_additions(root: &Path, additions: &[u8]) -> Result<()> {
    if additions.is_empty() {
        return Ok(());
    }
    let key = |p: PathBuf| {
        #[cfg(windows)]
        let p = PathBuf::from(p.to_string_lossy().to_lowercase());
        p
    };
    let added = additions
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| path(s).map(key))
        .collect::<Result<BTreeSet<_>>>()?;
    // Skip large ignored build trees unless an incoming path intersects
    // one. A collapsed directory is only a candidate, never proof of loss.
    for collapse in [true, false] {
        let mut list = git(root);
        list.args([
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "-z",
        ]);
        if collapse {
            list.arg("--directory");
        }
        let ignored = run(&mut list)?;
        let mut expand = false;
        for raw in ignored.split(|b| *b == 0).filter(|s| !s.is_empty()) {
            let file = path(raw)?;
            let item = key(file.clone());
            if item.ancestors().any(|parent| added.contains(parent))
                || added
                    .range(item.clone()..)
                    .next()
                    .is_some_and(|p| p.starts_with(&item))
            {
                if collapse && raw.ends_with(b"/") {
                    expand = true;
                    break;
                }
                return Err(Error::other(format!(
                    "Move the ignored file {} before integrating these changes.",
                    file.display()
                )));
            }
        }
        if !expand {
            break;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeStep {
    Checkout,
    FastForward,
    Merge,
}

pub fn merge_message(source: &Ref, target: &Ref) -> String {
    format!("Merge {} into {}", source.short(), target.short())
}

impl Repository {
    pub(crate) fn forward_plan(
        &self,
        source: &Revision,
        dest: &Ref,
        diverged: bool,
    ) -> Result<(Vec<String>, Option<MergeStep>)> {
        self.check_head()?;
        let mut reasons = worktree_blockers(&self.root)?;
        let clean = reasons.is_empty();
        let step = if self.branch.as_ref() != Some(&dest.name) {
            reasons.insert(
                0,
                if self.branch.is_none() {
                    "Detached HEAD".into()
                } else {
                    format!("{} is not checked out", dest.short())
                },
            );
            clean.then_some(MergeStep::Checkout)
        } else if clean {
            match crate::hooks::preview(|| self.prepare_merge(source, dest, diverged)) {
                Ok(_) => Some(if diverged {
                    MergeStep::Merge
                } else {
                    MergeStep::FastForward
                }),
                Err(error) => {
                    reasons.push(error.to_string());
                    None
                }
            }
        } else {
            None
        };
        Ok((reasons, step))
    }

    fn prepare_merge(&self, source: &Revision, dest: &Ref, diverged: bool) -> Result<WriteGuard> {
        if self.branch.as_ref() != Some(&dest.name) || self.head.as_ref() != Some(&dest.tip) {
            return Err(Error::other(
                "The checked-out target changed. Refresh the preview.",
            ));
        }
        let root = &self.root;
        // Branch-specific options can change the requested operation. Do not
        // run a user-configured signature verifier or bypass required checks.
        if lookup(
            root,
            &[
                "config",
                "--get",
                &format!("branch.{}.mergeOptions", dest.short()),
            ],
        )?
        .is_some()
            || lookup(
                root,
                &["config", "--bool", "--get", "merge.verifySignatures"],
            )?
            .as_deref()
                == Some("true")
        {
            return Err(Error::other(
                "Custom merge options or required signature verification need a merge outside LuXoGit.",
            ));
        }
        if diverged {
            if lookup(root, &["config", "--bool", "--get", "commit.gpgSign"])?.as_deref()
                == Some("true")
            {
                return Err(Error::other(
                    "This repository requires signed commits. Merge outside LuXoGit.",
                ));
            }
            return WriteGuard::new(
                root,
                &dest.tip,
                source.id(),
                &[
                    "pre-merge-commit",
                    "post-merge",
                    "prepare-commit-msg",
                    "commit-msg",
                    "pre-commit",
                    "post-commit",
                ],
            );
        }
        let guard = WriteGuard::new(root, &dest.tip, source.id(), &["post-merge"])?;
        check_ignored(root, &dest.tip, source.id(), &mut git(root))?;
        // A two-tree dry run compares stat data too. Refresh a private
        // index so touched but clean files do not produce false refusals.
        let temp = tempfile::tempdir()?;
        let index = temp.path().join("index");
        let real = git_path(root, &["--path-format=absolute", "--git-path", "index"])?;
        if real.try_exists()? {
            crate::changes::copy_index(&real, &std::fs::File::create_new(&index)?)?;
        }
        let silent = tempfile::tempdir()?;
        let scratch = || {
            let mut command = guard.command(root);
            command
                .arg("-c")
                .arg(format!("core.hooksPath={}", silent.path().display()))
                .env("GIT_INDEX_FILE", &index)
                .args(["-c", "core.splitIndex=false"]);
            command
        };
        run(scratch().args(["update-index", "--really-refresh"]))?;
        run(scratch().args(["read-tree", "--dry-run", "-m", "-u", &dest.tip, source.id()]))?;
        Ok(guard)
    }

    /// Called only for an explicit Merge command. A missing step is a request
    /// to show the full preview. In particular, never perform checkout here.
    pub fn merge_if_clean(
        &self,
        source: &Revision,
        target: &Revision,
    ) -> Result<Option<MergeStep>> {
        use crate::{Forecast, MergeKind};
        let Some(plan) = self.review(source, target, true, 0)?.plan else {
            return Ok(None);
        };
        if !plan.blockers.is_empty() {
            return Ok(None);
        }
        let step = match (plan.step, plan.kind, plan.forecast) {
            (Some(MergeStep::FastForward), MergeKind::FastForward, Forecast::NotNeeded) => {
                MergeStep::FastForward
            }
            (Some(MergeStep::Merge), MergeKind::TwoParents, Forecast::Clean) => MergeStep::Merge,
            _ => return Ok(None),
        };
        self.apply_merge(source, target, step, false)?;
        Ok(Some(step))
    }

    pub fn merge_step(&self, source: &Revision, target: &Revision, step: MergeStep) -> Result<()> {
        self.apply_merge(source, target, step, true)
    }

    fn apply_merge(
        &self,
        source: &Revision,
        target: &Revision,
        step: MergeStep,
        allow_conflicts: bool,
    ) -> Result<()> {
        let (Revision::Named(from), Revision::Named(dest)) = (source, target) else {
            return Err(Error::other("Choose two named references."));
        };
        if dest.kind != RefKind::Local
            || !dest.name.starts_with("refs/heads/")
            || from.name == dest.name
            || ![from, dest].iter().all(|r| {
                self.refs
                    .iter()
                    .any(|seen| seen.name == r.name && seen.tip == r.tip && seen.kind == r.kind)
            })
        {
            return Err(Error::other(
                "Choose a reviewed source and a different local target.",
            ));
        }
        self.check_head()?;
        self.verify_pair(source, target)?;
        let base = lookup(&self.root, &["merge-base", &dest.tip, &from.tip])?
            .ok_or_else(|| Error::other("No verified shared history."))?;
        let diverged = base != dest.tip;
        if base == from.tip
            || (step != MergeStep::Checkout && (step == MergeStep::Merge) != diverged)
        {
            return Err(Error::other(
                "The expected merge type changed. Refresh the preview.",
            ));
        }
        let additions = if diverged {
            let (_, current, additions) = forecast_patch(&self.root, &dest.tip, &from.tip, None)?;
            if !allow_conflicts && !matches!(current, crate::Forecast::Clean) {
                return Err(Error::other(
                    "The merge forecast changed. Review the branches again.",
                ));
            }
            additions
        } else {
            vec![]
        };
        let reasons = worktree_blockers(&self.root)?;
        if !reasons.is_empty() {
            return Err(Error::other(reasons.join(" · ")));
        }
        if step == MergeStep::Checkout {
            if self.branch.as_ref() == Some(&dest.name) {
                return Err(Error::other(
                    "The target is already checked out. Refresh the preview.",
                ));
            }
            return self.checkout_checked(&Checkout::Branch(dest.clone()), Some(source));
        }

        let guard = self.prepare_merge(source, dest, diverged)?;
        let reasons = worktree_blockers(&self.root)?;
        if !reasons.is_empty() {
            return Err(Error::other(reasons.join(" · ")));
        }
        // Pass a pinned object, never a moving branch name. Git enforces the
        // ancestry and overwrite constraints again when updating the index.
        self.verify_pair(source, target)?;
        self.check_head()?;
        if diverged {
            let root = &self.root;
            // Hook approval can outlive the ignored-file inventory. Use the
            // actual merge result, including paths created by rename handling.
            check_ignored_additions(root, &additions)?;
            let out = guard
                .command(root)
                .args([
                    "-c",
                    "rerere.enabled=false",
                    "-c",
                    "merge.conflictStyle=merge",
                    "-c",
                    "commit.gpgSign=false",
                    "merge",
                    "--strategy=ort",
                    "--no-ff",
                    "--commit",
                    "--no-overwrite-ignore",
                    "--no-autostash",
                    "--no-squash",
                    "--no-edit",
                    "--no-stat",
                    "--no-progress",
                    "--no-verify-signatures",
                    "--no-log",
                    "-m",
                    &merge_message(from, dest),
                    "--",
                    &format!("{}^{{commit}}", from.tip),
                ])
                .output()?;
            if !out.status.success() {
                if out.status.code() == Some(1)
                    && lookup(root, &["rev-parse", "--verify", "-q", "MERGE_HEAD"])?.as_ref()
                        == Some(&from.tip)
                    && !run(git(root).args(["ls-files", "-u", "-z"]))?.is_empty()
                {
                    self.check_head()?;
                    return source.verify(root);
                }
                return Err(diagnostic(if out.stderr.is_empty() {
                    &out.stdout
                } else {
                    &out.stderr
                }));
            }
            if lookup(root, &["symbolic-ref", "-q", "HEAD"])?.as_ref() != Some(&dest.name) {
                return Err(Error::other(
                    "HEAD changed during the merge. Check the refreshed history.",
                ));
            }
            if lookup(
                root,
                &[
                    "show",
                    "-s",
                    "--format=%P",
                    "--no-show-signature",
                    "--no-notes",
                    "HEAD",
                ],
            )? != Some(format!("{} {}", dest.tip, from.tip))
            {
                return Err(Error::other(
                    "The merge parents changed. Check the refreshed history.",
                ));
            }
            return source.verify(root);
        }
        run(guard.command(&self.root).args([
            "merge",
            "--ff-only",
            "--no-overwrite-ignore",
            "--no-autostash",
            "--no-squash",
            "--no-edit",
            "--no-stat",
            "--no-progress",
            "--",
            &format!("{}^{{commit}}", from.tip),
        ]))?;
        if lookup(&self.root, &["symbolic-ref", "-q", "HEAD"])?.as_ref() != Some(&dest.name)
            || lookup(
                &self.root,
                &["rev-parse", "--verify", "-q", "HEAD^{commit}"],
            )?
            .as_ref()
                != Some(&from.tip)
        {
            return Err(Error::other(
                "HEAD changed during the fast-forward. Check the refreshed history.",
            ));
        }
        Ok(())
    }

    /// The caller confirms loss of resolution work for this specific merge.
    pub fn abort_merge(&self, incoming: &str) -> Result<()> {
        let changes = self.working_changes()?;
        let root = &self.root;
        let head = self
            .head
            .as_ref()
            .ok_or_else(|| Error::other("Missing HEAD."))?;
        let dir = git_path(root, &["--absolute-git-dir"])?;
        let verify = || -> Result<()> {
            if operation_markers(&dir)? != [GitOperation::Merge]
                || dir.join("MERGE_AUTOSTASH").try_exists()?
                || incoming.len() != head.len()
                || !incoming.bytes().all(|b| b.is_ascii_hexdigit())
                || std::fs::read_to_string(dir.join("MERGE_HEAD"))?.trim_end() != incoming
                || lookup(root, &["rev-parse", "--verify", "-q", "ORIG_HEAD"])?.as_ref()
                    != Some(head)
            {
                return Err(Error::other(
                    "The active merge changed or requires external recovery. Refresh Changes.",
                ));
            }
            self.check_head()
        };
        verify()?;
        let guard = WriteGuard::new(root, head, incoming, &["post-checkout"])?;
        verify()?;
        self.check_changes(&changes)?;
        run(guard
            .command(root)
            .args(["-c", "rerere.enabled=false", "merge", "--abort"]))?;
        self.check_head()?;
        if dir.join("MERGE_HEAD").try_exists()? {
            return Err(Error::other("Merge is still active. Refresh Changes."));
        }
        Ok(())
    }
}
