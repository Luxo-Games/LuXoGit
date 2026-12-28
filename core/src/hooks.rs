//! Per-operation Git hook approval and command-local hook directories.
use crate::{
    git::{git, run},
    review::git_path,
};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    fs,
    io::{Error, Result},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HookIdentity {
    pub path: PathBuf,
    resolved: PathBuf,
    digest: [u8; 32],
}

pub struct Hook {
    pub name: String,
    pub identity: HookIdentity,
    pub contents: Vec<u8>,
}

impl Hook {
    pub(crate) fn checkout(root: &Path) -> Result<Option<Self>> {
        Self::read(
            Self::directory(root)?.join("post-checkout"),
            "post-checkout",
        )
    }
    fn directory(root: &Path) -> Result<PathBuf> {
        Self::check_config(&mut git(root))?;
        git_path(root, &["--path-format=absolute", "--git-path", "hooks"])
    }
    fn check_config(command: &mut std::process::Command) -> Result<()> {
        // Config-defined commands can run alongside the file hook, even with
        // core.hooksPath redirected. Never authorize those implicitly.
        let keys = run(command.args(["config", "-z", "--name-only", "--list"]))?;
        if keys
            .split(|b| *b == 0)
            .any(|k| k.starts_with(b"hook.") && k.ends_with(b".event"))
        {
            return Err(Error::other(
                "Configured hook events require Git outside LuXoGit.",
            ));
        }
        Ok(())
    }
    fn read(path: PathBuf, name: &str) -> Result<Option<Self>> {
        if !path.try_exists()? {
            return Ok(None);
        }
        let meta = path.metadata()?;
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            return Err(Error::other("Expected a regular Git hook up to 1 MiB."));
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
            name: name.into(),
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
    // Both the configured path and its resolved target must follow the move.
    // Absolute hooks outside the worktree must stay exactly where they were.
    fn relocated(&self, before: &Path, after: &Path, old_real: &Path, new_real: &Path) -> Self {
        let moved = |path: &Path, from: &Path, to: &Path| {
            path.strip_prefix(from)
                .map_or_else(|_| path.to_owned(), |relative| to.join(relative))
        };
        Self {
            path: moved(&self.path, before, after),
            resolved: moved(&self.resolved, old_real, new_real),
            digest: self.digest,
        }
    }

    pub(crate) fn execute(&self, root: &Path, old: &str, new: &str) -> Result<()> {
        if Hook::checkout(root)?.as_ref().map(|h| &h.identity) != Some(self) {
            return Err(Error::other(
                "Hook changed during checkout and was skipped.",
            ));
        }
        // Preserve the actual script location for hooks sourcing sibling files.
        run(git(root).args(["hook", "run", "post-checkout", "--", old, new, "1"]))?;
        Ok(())
    }
}

pub const HOOKS: &[&str] = &[
    "post-checkout",
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-merge-commit",
    "post-merge",
    "pre-rebase",
    "post-rewrite",
    "pre-push",
    "post-index-change",
    "reference-transaction",
];

type Authorize = dyn Fn(Hook) -> Result<()>;
struct Session {
    authorize: Box<Authorize>,
    approved: Vec<HookIdentity>,
    warnings: Vec<String>,
}
thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static PREVIEW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Verify approvals against the newly published checkout. Missing, changed
/// or redirected hooks receive no persistent approval, even with equal bytes.
pub(crate) fn verified_after_move(
    before: &Path,
    old_real: &Path,
    target: &Path,
) -> Result<Vec<(HookIdentity, HookIdentity)>> {
    let approved =
        SESSION.with_borrow(|s| s.as_ref().map(|s| s.approved.clone()).unwrap_or_default());
    if approved.is_empty() {
        return Ok(Vec::new());
    }
    let after = git_path(target, &["--show-toplevel"])?;
    let new_real = target.canonicalize()?;
    if after.canonicalize()? != new_real {
        return Ok(Vec::new());
    }
    let directory = Hook::directory(&after)?;
    let mut verified = Vec::new();
    for id in approved {
        let Some(name) = id.path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let expected = id.relocated(before, &after, old_real, &new_real);
        if expected.path == directory.join(name)
            && let Some(hook) = Hook::read(expected.path.clone(), name)?
            && hook.identity == expected
        {
            verified.push((id, hook.identity));
        }
    }
    Ok(verified)
}

// Scoped to the calling worker. Never transfer an approval to a background
// refresh, a later operation or another tab.
pub fn with_hook_permissions<T>(
    authorize: impl Fn(Hook) -> Result<()> + 'static,
    action: impl FnOnce() -> T,
) -> (T, Vec<String>) {
    struct Reset(Option<Session>);
    impl Drop for Reset {
        fn drop(&mut self) {
            SESSION.replace(self.0.take());
        }
    }
    let _reset = Reset(SESSION.replace(Some(Session {
        authorize: Box::new(authorize),
        approved: vec![],
        warnings: vec![],
    })));
    let result = action();
    (result, SESSION.take().unwrap().warnings)
}

pub(crate) fn preview<T>(action: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            PREVIEW.set(self.0);
        }
    }
    let _reset = Reset(PREVIEW.replace(true));
    action()
}

pub(crate) struct HookDir(tempfile::TempDir);
impl HookDir {
    pub fn path(&self) -> &Path {
        self.0.path()
    }
    pub fn new(root: &Path, events: &[&str]) -> Result<Self> {
        Self::at(&Hook::directory(root)?, events)
    }

    // Before clone there is no repository. Only an absolute hooksPath can
    // supply hooks before the empty template and initial tree are installed.
    pub fn for_clone(isolated: &Path) -> Result<Self> {
        let command = || {
            let mut cmd = git(isolated);
            cmd.env("GIT_CEILING_DIRECTORIES", isolated.parent().unwrap());
            cmd
        };
        Hook::check_config(&mut command())?;
        let out = command()
            .args(["config", "-z", "--path", "--get", "core.hooksPath"])
            .output()?;
        if out.status.success() {
            let path = crate::inspect::path(out.stdout.strip_suffix(&[0]).unwrap_or(&out.stdout))?;
            if path.is_absolute() {
                return Self::at(&path, &["reference-transaction"]);
            }
        } else if out.status.code() != Some(1) {
            return Err(Error::other("Could not check the global hooks directory."));
        }
        Ok(Self(tempfile::tempdir()?))
    }

    fn at(source: &Path, events: &[&str]) -> Result<Self> {
        let dir = Self(tempfile::tempdir()?);
        if PREVIEW.get() {
            return Ok(dir);
        }
        for &name in events {
            let path = source.join(name);
            if !path.try_exists()? {
                continue;
            }
            // Library callers without an interactive policy still fail closed.
            if SESSION.with_borrow(Option::is_none) {
                return Err(Error::other(format!(
                    "Review the {name} hook and run this operation in Git outside LuXoGit."
                )));
            }
            let Some(hook) = Hook::read(path, name)? else {
                continue;
            };
            let id = hook.identity.clone();
            fs::write(dir.path().join(format!("{name}.approved")), &hook.contents)?;
            SESSION.with_borrow_mut(|state| -> Result<()> {
                let session = state.as_mut().unwrap();
                if !session.approved.contains(&id) {
                    (session.authorize)(hook)?;
                    session.approved.push(id.clone());
                }
                Ok(())
            })?;
            if Hook::read(id.path.clone(), name)?
                .as_ref()
                .map(|h| &h.identity)
                != Some(&id)
            {
                return Err(Error::other(format!(
                    "{name} changed during review. Retry the operation."
                )));
            }
            dir.install(name, &id)?;
        }
        Ok(dir)
    }

    fn install(&self, name: &str, id: &HookIdentity) -> Result<()> {
        // Git supplies the arguments, environment and stdin at the actual
        // hook point. Compare again here because a switch/rebase can replace
        // a tracked script. Run it at its original path for sibling imports.
        fn quote(path: &Path) -> Result<String> {
            let path = path
                .to_str()
                .ok_or_else(|| Error::other("Hook path must be UTF-8."))?;
            #[cfg(windows)]
            let path = path
                .strip_prefix(r"\\?\")
                .unwrap_or(path)
                .replace('\\', "/");
            Ok(format!("'{}'", path.replace('\'', "'\\''")))
        }
        let wrapper = self.path().join(name);
        let script = format!(
            r#"#!/bin/sh
hook={}
if ! test "$hook" -ef {} || ! cmp -s "$hook" "$0.approved"; then
    echo "Skipped changed or unreadable {name} hook" >&2
    echo skipped > "$0.failed"
    exit 1
fi
"$hook" "$@"
status=$?
if test "$status" != 0; then echo failed > "$0.failed"; fi
exit "$status"
"#,
            quote(&id.path)?,
            quote(&id.resolved)?
        );
        fs::write(&wrapper, script)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(wrapper, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
}

pub(crate) fn post_failure(name: &str, error: Error) {
    SESSION.with_borrow_mut(|state| {
        if let Some(session) = state {
            session
                .warnings
                .push(format!("{name} hook failed after amend. {error}"));
        }
    });
}

impl Drop for HookDir {
    fn drop(&mut self) {
        SESSION.with_borrow_mut(|state| {
            if let Some(session) = state {
                for name in HOOKS {
                    if let Ok(reason) =
                        fs::read_to_string(self.path().join(format!("{name}.failed")))
                    {
                        let reason = if reason.trim() == "skipped" {
                            "changed or became unreadable and was skipped"
                        } else {
                            "failed"
                        };
                        if !session
                            .warnings
                            .iter()
                            .any(|warning| warning.starts_with(name))
                        {
                            session.warnings.push(format!(
                                "{name} hook {reason}. Check the refreshed repository."
                            ));
                        }
                    }
                }
            }
        });
    }
}
