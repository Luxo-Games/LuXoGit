//! Switch to a local branch or an exact commit from the displayed snapshot.
use crate::{
    Ref, RefKind, Repository, Revision,
    git::{git, lookup, run},
    review::{active_operations, filter_overrides, git_path},
};
use sha2::{Digest, Sha256};
use std::{
    io::{Error, Result, Seek, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HookIdentity {
    pub path: PathBuf,
    resolved: PathBuf,
    digest: [u8; 32],
}

pub struct CheckoutHook {
    pub identity: HookIdentity,
    pub contents: Vec<u8>,
}

impl CheckoutHook {
    fn read(root: &Path) -> Result<Option<Self>> {
        // Config-defined commands can run alongside the file hook, even with
        // core.hooksPath redirected. Never authorize those implicitly.
        let keys = run(git(root).args(["config", "-z", "--name-only", "--list"]))?;
        if keys
            .split(|b| *b == 0)
            .any(|k| k.starts_with(b"hook.") && k.ends_with(b".event"))
        {
            return Err(Error::other(
                "Configured hook events require checkout outside LuXoGit.",
            ));
        }
        let path = git_path(root, &["--path-format=absolute", "--git-path", "hooks"])?
            .join("post-checkout");
        if !path.try_exists()? {
            return Ok(None);
        }
        let meta = path.metadata()?;
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            return Err(Error::other(
                "Expected a regular post-checkout hook up to 1 MiB.",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                return Ok(None);
            }
        }
        let resolved = path.canonicalize()?;
        let contents = std::fs::read(&resolved)?;
        let digest = Sha256::digest(&contents).into();
        Ok(Some(Self {
            identity: HookIdentity {
                path,
                resolved,
                digest,
            },
            contents,
        }))
    }
}

impl HookIdentity {
    fn execute(&self, root: &Path, old: &str, new: &str) -> Result<()> {
        if CheckoutHook::read(root)?.as_ref().map(|h| &h.identity) != Some(self) {
            return Err(Error::other(
                "Hook changed during checkout and was skipped.",
            ));
        }
        // Preserve the actual script location for hooks sourcing sibling files.
        run(git(root).args(["hook", "run", "post-checkout", "--", old, new, "1"]))?;
        Ok(())
    }
}

/// A local branch held by another checkout. Keep the path as data instead
/// of parsing a localized diagnostic from a failed switch.
#[derive(Clone, Debug)]
pub struct WorktreeInUse {
    branch: String,
    path: PathBuf,
    common_dir: PathBuf,
}

impl WorktreeInUse {
    pub(crate) fn find(root: &Path, branch: &Ref) -> Option<Self> {
        // Query just the requested ref. NUL delimiters preserve whitespace,
        // quotes and newlines in the worktree path.
        let record = run(git(root).args([
            "for-each-ref",
            "--format=%(refname)%00%(worktreepath)%00",
            "--",
            &branch.name,
        ]))
        .ok()?;
        let path = crate::inspect::path(
            record
                .strip_prefix(branch.name.as_bytes())?
                .strip_prefix(b"\0")?
                .strip_suffix(b"\0\n")?,
        )
        .ok()?;
        if path == root || !path.is_absolute() || !path.is_dir() {
            return None;
        }
        let common_dir = git_path(root, &["--path-format=absolute", "--git-common-dir"]).ok()?;
        Some(Self {
            branch: branch.name.clone(),
            path,
            common_dir,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn branch(&self) -> &str {
        self.branch
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.branch)
    }

    /// The folder may have been removed, repurposed or switched to another
    /// branch while the user was deciding whether to open it.
    pub fn open(&self) -> Result<Repository> {
        let changed = || {
            Error::other(format!(
                "The worktree for {} changed or is unavailable. Refresh and try again.",
                self.branch()
            ))
        };
        let repo = Repository::open(&self.path).map_err(|_| changed())?;
        if repo.root != self.path
            || repo.branch.as_ref() != Some(&self.branch)
            || git_path(&repo.root, &["--path-format=absolute", "--git-common-dir"])?
                != self.common_dir
        {
            return Err(changed());
        }
        Ok(repo)
    }
}

impl std::fmt::Display for WorktreeInUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} is already checked out in {}",
            self.branch(),
            self.path.display()
        )
    }
}

impl std::error::Error for WorktreeInUse {}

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

    fn branch_start(&self, at: &Revision) -> Result<(&'static str, String)> {
        at.verify(&self.root)?;
        let commit = format!("{}^{{commit}}", at.id());
        if lookup(
            &self.root,
            &["rev-parse", "--verify", "-q", "--end-of-options", &commit],
        )?
        .as_deref()
            != Some(at.id())
        {
            return Err(Error::other(
                "This commit is no longer available. Refresh the history.",
            ));
        }
        // Only a reviewed remote-tracking ref can request upstream setup.
        // A commit, local branch or tag is a pinned, non-tracking start.
        if let Revision::Named(remote) = at
            && remote.kind == RefKind::Remote
        {
            if !remote.name.starts_with("refs/remotes/")
                || !self.refs.iter().any(|r| {
                    r.kind == RefKind::Remote && r.name == remote.name && r.tip == remote.tip
                })
            {
                return Err(Error::other(
                    "Choose a remote branch from the current snapshot.",
                ));
            }
            return Ok(("--track=direct", remote.name.clone()));
        }
        Ok(("--no-track", commit))
    }

    fn verify_created(&self, name: &str, at: &Revision) -> Result<()> {
        let local = format!("refs/heads/{name}");
        let upstream = match at {
            Revision::Named(r) if r.kind == RefKind::Remote => &r.name,
            _ => "",
        };
        let observed = run(git(&self.root).args([
            "for-each-ref",
            "--format=%(objectname)%00%(upstream)",
            "--",
            &local,
        ]))?;
        if observed != format!("{}\0{upstream}\n", at.id()).as_bytes() {
            return Err(Error::other(format!(
                "Git created {name}, but the tip or upstream differs from the preview. Check the refreshed branch."
            )));
        }
        Ok(())
    }

    /// Create a branch without switching HEAD, refreshing the index, or
    /// checking out files. Git refuses collisions, including late arrivals.
    pub fn create_branch(&self, name: &str, at: &Revision) -> Result<()> {
        self.check_new_branch(name)?;
        self.check_head()?;
        let head = self
            .head
            .as_deref()
            .ok_or_else(|| Error::other("Create a first commit before branching."))?;
        let guard = WriteGuard::new(&self.root, head, head, &[])?;
        let (track, start) = self.branch_start(at)?;
        self.check_head()?;
        at.verify(&self.root)?;
        run(guard
            .command(&self.root)
            .args(["branch", track, "--", name, &start]))?;
        self.verify_created(name, at)?;
        self.check_head()
    }

    pub fn checkout(&self, request: &Checkout) -> Result<()> {
        self.checkout_checked(request, None)
    }

    pub(crate) fn checkout_checked(
        &self,
        request: &Checkout,
        source: Option<&Revision>,
    ) -> Result<()> {
        self.switch_checked(request, source, None)
    }

    pub fn checkout_with_hook(
        &self,
        request: &Checkout,
        authorize: &dyn Fn(CheckoutHook) -> Result<()>,
    ) -> Result<()> {
        self.switch_checked(request, None, Some(authorize))
    }

    fn switch_checked(
        &self,
        request: &Checkout,
        source: Option<&Revision>,
        authorize: Option<&dyn Fn(CheckoutHook) -> Result<()>>,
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
        let (track, start) = self.branch_start(&target)?;
        let commit = format!("{}^{{commit}}", target.id());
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

        let approved = if let Some(authorize) = authorize
            && let Some(hook) = CheckoutHook::read(root)?
        {
            let identity = hook.identity.clone();
            authorize(hook)?;
            if CheckoutHook::read(root)?.as_ref().map(|h| &h.identity) != Some(&identity) {
                return Err(Error::other("Hook changed during review. Retry checkout."));
            }
            Some(identity)
        } else {
            None
        };
        let guard = WriteGuard::new(
            root,
            head,
            target.id(),
            if authorize.is_some() {
                &[]
            } else {
                &["post-checkout"]
            },
        )?;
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
            Checkout::Create { name, .. } => command.args([track, "--create", name, "--", &start]),
        };
        if let Err(error) = run(&mut command) {
            if let Checkout::Branch(branch) = request
                && let Some(worktree) = WorktreeInUse::find(root, branch)
            {
                return Err(Error::other(worktree));
            }
            return Err(error);
        }
        if let Checkout::Create { name, at } = request {
            self.verify_created(name, at)?;
        }
        if lookup(root, &["symbolic-ref", "-q", "HEAD"])? != expected
            || lookup(root, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])?.as_deref()
                != Some(target.id())
        {
            return Err(Error::other(
                "HEAD changed during checkout. Check the refreshed branch before continuing.",
            ));
        }
        if let Some(identity) = approved {
            identity.execute(root, head, target.id()).map_err(|e| {
                Error::other(format!("Checkout completed. post-checkout failed: {e}"))
            })?;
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
