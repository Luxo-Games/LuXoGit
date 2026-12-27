//! Only fast-forward a checked-out local branch to a reviewed commit.
//! Checking out an inactive target is always a separate user action.
use crate::{
    Checkout, Ref, RefKind, Repository, Revision,
    checkout::WriteGuard,
    git::{git, lookup, run},
    inspect::path,
    review::{git_path, worktree_blockers},
};
use std::{
    collections::BTreeSet,
    io::{Error, Result},
    path::{Path, PathBuf},
};

// Git's dry run may allow ignored files. Compare incoming additions with
// ignored paths, including both directions of file/directory replacement.
fn check_ignored(root: &Path, old: &str, new: &str) -> Result<()> {
    let additions = run(git(root).args([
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
                    "Move the ignored file {} before fast-forwarding.",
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
}

impl Repository {
    pub(crate) fn forward_plan(
        &self,
        source: &Revision,
        dest: &Ref,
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
            match self.prepare_forward(source, dest) {
                Ok(_) => Some(MergeStep::FastForward),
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

    fn prepare_forward(&self, source: &Revision, dest: &Ref) -> Result<WriteGuard> {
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
        let guard = WriteGuard::new(
            root,
            &dest.tip,
            source.id(),
            &["pre-merge-commit", "post-merge"],
        )?;
        check_ignored(root, &dest.tip, source.id())?;
        // A two-tree dry run compares stat data too. Refresh a private
        // index so touched but clean files do not produce false refusals.
        let temp = tempfile::tempdir()?;
        let index = temp.path().join("index");
        let real = git_path(root, &["--path-format=absolute", "--git-path", "index"])?;
        if real.try_exists()? {
            std::fs::copy(real, &index)?;
        }
        let scratch = || {
            let mut command = guard.command(root);
            command
                .env("GIT_INDEX_FILE", &index)
                .args(["-c", "core.splitIndex=false"]);
            command
        };
        run(scratch().args(["update-index", "--really-refresh"]))?;
        run(scratch().args(["read-tree", "--dry-run", "-m", "-u", &dest.tip, source.id()]))?;
        Ok(guard)
    }

    pub fn merge_step(&self, source: &Revision, target: &Revision, step: MergeStep) -> Result<()> {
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
        if from.tip == dest.tip
            || lookup(
                &self.root,
                &["merge-base", "--is-ancestor", &dest.tip, &from.tip],
            )?
            .is_none()
        {
            return Err(Error::other(
                "The target cannot advance by fast-forward. Refresh the preview.",
            ));
        }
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

        let guard = self.prepare_forward(source, dest)?;
        let reasons = worktree_blockers(&self.root)?;
        if !reasons.is_empty() {
            return Err(Error::other(reasons.join(" · ")));
        }
        // Pass a pinned object, never a moving branch name. Git enforces the
        // ancestry and overwrite constraints again when updating the index.
        self.verify_pair(source, target)?;
        self.check_head()?;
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
}
