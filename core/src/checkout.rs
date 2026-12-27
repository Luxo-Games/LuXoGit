//! Switch only to an existing local branch from the displayed snapshot.
use crate::{
    Ref, RefKind, Repository, Revision,
    git::{git, lookup, run},
    review::{active_operations, filter_overrides, git_path},
};
use std::{
    io::{Error, Result, Seek, Write},
    path::Path,
};

impl Repository {
    pub fn checkout_local(&self, branch: &Ref) -> Result<()> {
        let root = &self.root;
        if branch.kind != RefKind::Local
            || !branch.name.starts_with("refs/heads/")
            || branch.short().starts_with('-')
            || !self
                .refs
                .iter()
                .any(|r| r.name == branch.name && r.tip == branch.tip)
        {
            return Err(Error::other("Choose an existing local branch."));
        }
        // If a nested checkout vanished, Git could otherwise find its parent.
        if git_path(root, &["--show-toplevel"])? != *root {
            return Err(Error::other(
                "The worktree changed. Reopen this repository.",
            ));
        }
        self.check_head()?;
        if self.branch.as_ref() == Some(&branch.name) {
            return Ok(());
        }
        let head = self
            .head
            .as_ref()
            .ok_or_else(|| Error::other("No current commit to switch from."))?;
        let target = Revision::Named(branch.clone());
        target.verify(root)?;
        if self.branch.is_none()
            && run(git(root).args([
                "for-each-ref",
                "--count=1",
                "--format=%(refname)",
                "--contains",
                head,
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ]))?
            .is_empty()
        {
            return Err(Error::other(
                "Create a branch for the detached commit before leaving it.",
            ));
        }

        let hooks = git_path(root, &["--path-format=absolute", "--git-path", "hooks"])?;
        for hook in [
            "post-checkout",
            "post-index-change",
            "reference-transaction",
        ] {
            if hooks.join(hook).try_exists()? {
                return Err(Error::other(format!(
                    "This checkout uses a {hook} hook. Review it and switch in Git outside LuXoGit."
                )));
            }
        }
        let overrides = filter_overrides(root)?;
        if !overrides.is_empty() {
            check_filters(root, head, &branch.tip)?;
        }
        let empty_hooks = tempfile::tempdir()?;
        let operations = active_operations(root)?;
        if !operations.is_empty() {
            return Err(Error::other(format!(
                "{}. Finish or abort it before switching branches.",
                operations.join(", ")
            )));
        }

        // Recheck both ends after preflight. Let Git lock the index, enforce
        // linked-worktree ownership and reject overlapping local changes.
        self.check_head()?;
        target.verify(root)?;
        run(git(root)
            .args(overrides)
            .arg("-c")
            .arg(format!("core.hooksPath={}", empty_hooks.path().display()))
            .args([
                "switch",
                "--no-guess",
                "--no-overwrite-ignore",
                "--no-recurse-submodules",
                "--",
                branch.short(),
            ]))?;
        if lookup(root, &["symbolic-ref", "-q", "HEAD"])?.as_ref() != Some(&branch.name)
            || lookup(root, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])?.as_ref()
                != Some(&branch.tip)
        {
            return Err(Error::other(
                "HEAD changed during checkout. Check the refreshed branch before continuing.",
            ));
        }
        Ok(())
    }

    fn check_head(&self) -> Result<()> {
        if lookup(&self.root, &["symbolic-ref", "-q", "HEAD"])? != self.branch
            || lookup(
                &self.root,
                &["rev-parse", "--verify", "-q", "HEAD^{commit}"],
            )? != self.head
        {
            return Err(Error::other(
                "HEAD changed since the graph was loaded. Check the refreshed branch and try again.",
            ));
        }
        Ok(())
    }
}

/// A globally installed driver (notably Git LFS) need not affect these
/// paths. Check the attributes at both ends before disabling drivers for
/// this command, so the switch cannot silently write raw filtered contents.
fn check_filters(root: &Path, head: &str, tip: &str) -> Result<()> {
    let paths = run(git(root).args([
        "diff-tree",
        "-r",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--name-only",
        "-z",
        head,
        tip,
        "--",
    ]))?;
    if paths.is_empty() {
        return Ok(());
    }
    let mut input = tempfile::tempfile()?;
    input.write_all(&paths)?;
    for tree in [None, Some(tip)] {
        input.rewind()?;
        let values = run(git(root)
            .arg("check-attr")
            .args(tree.map(|id| format!("--source={id}")))
            .args(["-z", "--stdin", "filter"])
            .stdin(input.try_clone()?))?;
        let mut fields = values.split(|b| *b == 0);
        for path in paths.split(|b| *b == 0).filter(|path| !path.is_empty()) {
            if fields.next() != Some(path) || fields.next() != Some(b"filter") {
                return Err(Error::other("Could not verify Git filter attributes."));
            }
            if !matches!(fields.next(), Some(b"unspecified" | b"unset")) {
                return Err(Error::other(format!(
                    "{} uses a Git content filter. Review the filter and switch in Git outside LuXoGit.",
                    String::from_utf8_lossy(path)
                )));
            }
        }
    }
    Ok(())
}
