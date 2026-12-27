//! Switch to a local branch or an exact commit from the displayed snapshot.
use crate::{
    Ref, RefKind, Repository, Revision,
    git::{git, lookup, run},
    review::{active_operations, filter_overrides, git_path},
};
use std::{
    io::{Error, Result, Seek, Write},
    path::Path,
};

#[derive(Clone, Debug)]
pub enum Checkout {
    Branch(Ref),
    Detached(Revision),
    Create { name: String, at: Revision },
}

impl Checkout {
    pub fn id(&self) -> &str {
        match self {
            Self::Branch(branch) => &branch.tip,
            Self::Detached(at) | Self::Create { at, .. } => at.id(),
        }
    }

    pub fn branch(&self) -> Option<String> {
        match self {
            Self::Branch(branch) => Some(branch.name.clone()),
            Self::Detached(_) => None,
            Self::Create { name, .. } => Some(format!("refs/heads/{name}")),
        }
    }
}

impl Repository {
    pub fn checkout_local(&self, branch: &Ref) -> Result<()> {
        self.checkout(&Checkout::Branch(branch.clone()))
    }

    /// Give immediate feedback while typing. Git makes the final decision
    /// inside switch -c, including when a branch appeared since the last read.
    pub fn check_new_branch(&self, name: &str) -> Result<()> {
        if name.is_empty()
            || name.trim() != name
            || name.starts_with(['-', '/'])
            || name.starts_with("refs/")
            || name.eq_ignore_ascii_case("HEAD")
            || name == "@"
            || name.contains("@{")
            || name.contains("..")
            || name.ends_with('.')
            || name.contains([' ', '~', '^', ':', '?', '*', '[', '\\'])
            || name.chars().any(char::is_control)
            || name
                .split('/')
                .any(|s| s.is_empty() || s.starts_with('.') || s.ends_with(".lock"))
        {
            return Err(Error::other(
                "Enter a valid local branch name, such as feature/share.",
            ));
        }
        if self
            .refs
            .iter()
            .any(|r| r.kind == RefKind::Local && r.short() == name)
        {
            return Err(Error::other("A local branch already has this name."));
        }
        Ok(())
    }

    pub fn checkout(&self, request: &Checkout) -> Result<()> {
        self.checkout_checked(request, None)
    }

    pub(crate) fn checkout_checked(
        &self,
        request: &Checkout,
        source: Option<&Revision>,
    ) -> Result<()> {
        let root = &self.root;
        let target = match request {
            Checkout::Branch(branch) => {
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
                Revision::Named(branch.clone())
            }
            Checkout::Detached(at) => at.clone(),
            Checkout::Create { name, at } => {
                self.check_new_branch(name)?;
                at.clone()
            }
        };
        let expected = request.branch();
        self.check_head()?;
        let head = self
            .head
            .as_ref()
            .ok_or_else(|| Error::other("No current commit to switch from."))?;
        target.verify(root)?;
        // A syntactically valid object ID could name a tree, a missing
        // object, or an abbreviation in a repository with longer IDs.
        let commit = format!("{}^{{commit}}", target.id());
        if lookup(
            root,
            &["rev-parse", "--verify", "-q", "--end-of-options", &commit],
        )?
        .as_deref()
            != Some(target.id())
        {
            return Err(Error::other(
                "This commit is no longer available. Refresh the history.",
            ));
        }
        if head == target.id() && self.branch == expected {
            return Ok(());
        }
        // Attaching a new branch at a detached tip preserves that tip.
        if self.branch.is_none()
            && head != target.id()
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

        let guard = WriteGuard::new(root, head, target.id(), &["post-checkout"])?;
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
        if let Some(source) = source {
            source.verify(root)?;
        }
        let mut command = guard.command(root);
        command.args([
            "switch",
            "--no-guess",
            "--no-overwrite-ignore",
            "--no-recurse-submodules",
        ]);
        match request {
            Checkout::Branch(branch) => command.args(["--", branch.short()]),
            Checkout::Detached(_) => command.args(["--detach", "--", &commit]),
            Checkout::Create { name, .. } => {
                command.args(["--no-track", "--create", name, "--", &commit])
            }
        };
        run(&mut command)?;
        if lookup(root, &["symbolic-ref", "-q", "HEAD"])? != expected
            || lookup(root, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])?.as_deref()
                != Some(target.id())
        {
            return Err(Error::other(
                "HEAD changed during checkout. Check the refreshed branch before continuing.",
            ));
        }
        Ok(())
    }

    pub(crate) fn check_head(&self) -> Result<()> {
        // If a nested checkout vanished, Git could otherwise find its parent.
        if git_path(&self.root, &["--show-toplevel"])? != self.root {
            return Err(Error::other(
                "The worktree changed. Reopen this repository.",
            ));
        }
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

/// Only allow operations that don't depend on repository programs. Keep
/// hooks disabled for the lifetime of the command even if configuration changes.
pub(crate) struct WriteGuard {
    overrides: Vec<String>,
    hooks: tempfile::TempDir,
}

impl WriteGuard {
    pub fn new(root: &Path, head: &str, tip: &str, hooks: &[&str]) -> Result<Self> {
        let dir = git_path(root, &["--path-format=absolute", "--git-path", "hooks"])?;
        for hook in ["post-index-change", "reference-transaction"]
            .into_iter()
            .chain(hooks.iter().copied())
        {
            if dir.join(hook).try_exists()? {
                return Err(Error::other(format!(
                    "This repository uses a {hook} hook. Review it and run this operation in Git outside LuXoGit."
                )));
            }
        }
        let overrides = filter_overrides(root)?;
        if !overrides.is_empty() && head != tip {
            check_filters(root, head, tip)?;
        }
        Ok(Self {
            overrides,
            hooks: tempfile::tempdir()?,
        })
    }

    pub fn command(&self, root: &Path) -> std::process::Command {
        let mut command = git(root);
        command
            .args(&self.overrides)
            .arg("-c")
            .arg(format!("core.hooksPath={}", self.hooks.path().display()))
            .args([
                "-c",
                "submodule.recurse=false",
                "-c",
                "maintenance.auto=false",
            ]);
        command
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
                    "{} uses a Git content filter. Review it and run this operation in Git outside LuXoGit.",
                    String::from_utf8_lossy(path)
                )));
            }
        }
    }
    Ok(())
}
