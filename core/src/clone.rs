//! Clone trusted repositories into a private sibling directory. A failed transfer
//! or checkout never publishes a partially populated destination.
use crate::{
    checkout::WriteGuard,
    git::{git, lookup, run},
};
use std::{
    fs,
    io::{Error, ErrorKind, Result},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
    thread,
    time::Duration,
};

fn invalid() -> Error {
    Error::other(
        "Enter an HTTPS or SSH repository address without passwords or tokens, or an absolute local repository path.",
    )
}

fn host_valid(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with(['-', '.'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
}

fn ssh_host(authority: &str) -> Result<&str> {
    match authority.split_once('@') {
        Some((user, host))
            if !user.is_empty()
                && !user.starts_with('-')
                && user
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) =>
        {
            Ok(host)
        }
        Some(_) => Err(invalid()),
        None => Ok(authority),
    }
}

fn source_parts(source: &str) -> Result<(&'static str, &str)> {
    if source.is_empty() || source.trim() != source || source.chars().any(char::is_control) {
        return Err(invalid());
    }
    if Path::new(source).is_absolute() && !source.contains("://") {
        return Ok((
            "file",
            Path::new(source)
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or_else(invalid)?,
        ));
    }
    if source.contains(['?', '#', '\\', ' ']) {
        return Err(invalid());
    }
    let (transport, path) = if let Some((scheme, value)) = source.split_once("://") {
        let (authority, path) = value.split_once('/').ok_or_else(invalid)?;
        let (protocol, host) = match scheme {
            "https" => ("https", authority),
            "ssh" => ("ssh", ssh_host(authority)?),
            _ => return Err(invalid()),
        };
        let host = match host.split_once(':') {
            Some((name, port)) if port.parse::<u16>().is_ok_and(|n| n != 0) => name,
            None => host,
            _ => return Err(invalid()),
        };
        if !host_valid(host) {
            return Err(invalid());
        }
        (protocol, path)
    } else {
        let (authority, path) = source.split_once(':').ok_or_else(invalid)?;
        if !authority.contains('@') || !host_valid(ssh_host(authority)?) || path.contains('@') {
            return Err(invalid());
        }
        ("ssh", path)
    };
    let path = path.trim_end_matches('/');
    if path.is_empty()
        || path.starts_with('-')
        || path.contains(':')
        || path.split('/').any(|p| matches!(p, "." | ".."))
    {
        return Err(invalid());
    }
    Ok((transport, path.rsplit('/').next().ok_or_else(invalid)?))
}

/// A user override stays independent of subsequent URL edits.
pub fn suggested_name(source: &str) -> Result<&str> {
    let (_, name) = source_parts(source)?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    if name.is_empty() {
        return Err(invalid());
    }
    Ok(name)
}

/// Validate syntax only. Never probe remote file systems in the paint loop.
pub fn destination(parent: &Path, name: &str) -> Result<PathBuf> {
    if !parent.is_absolute() {
        return Err(Error::other("Choose an absolute parent folder."));
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "AUX" | "CON" | "PRN" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if name.is_empty()
        || name.trim() != name
        || name.eq_ignore_ascii_case(".git")
        || name.ends_with('.')
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
        || reserved
    {
        return Err(Error::other(
            "Enter a single local folder name without separators or reserved characters.",
        ));
    }
    Ok(parent.join(name))
}

fn vacant(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
        Ok(_) => Err(Error::new(
            ErrorKind::AlreadyExists,
            "This folder already exists. Open the existing repository or choose another folder.",
        )),
    }
}

#[derive(Default)]
pub struct Progress {
    phase: AtomicU8,
    cancel: AtomicBool,
}

impl Progress {
    pub fn label(&self) -> &'static str {
        if self.cancel.load(Ordering::Relaxed) {
            return "Cancelling…";
        }
        match self.phase.load(Ordering::Relaxed) {
            0 => "Checking the destination…",
            1 => "Cloning repository…",
            _ => "Preparing working files…",
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::new(ErrorKind::Interrupted, "Clone cancelled."));
        }
        Ok(())
    }

    fn execute(&self, command: &mut Command, failure: &str) -> Result<()> {
        self.check()?;
        let mut child = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(crate::dependency::launch_error)?;
        loop {
            if let Some(status) = child.try_wait()? {
                self.check()?;
                return if status.success() {
                    Ok(())
                } else {
                    Err(Error::other(failure))
                };
            }
            if let Err(error) = self.check() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
            thread::sleep(Duration::from_millis(60));
        }
    }
}

/// No local hardlinks or submodule recursion. Check out only after verifying
/// the repository's filters. Git authentication remains with the OS and Git.
pub fn clone_repository(
    source: &str,
    parent: &Path,
    name: &str,
    username: Option<&str>,
    progress: &Progress,
) -> Result<PathBuf> {
    clone_with_connection(source, parent, name, username, progress, None)
}

pub fn clone_with_connection(
    source: &str,
    parent: &Path,
    name: &str,
    username: Option<&str>,
    progress: &Progress,
    connection: Option<&crate::hosting::Connection>,
) -> Result<PathBuf> {
    clone_with_verified_hooks(source, parent, name, username, progress, connection)
        .map(|result| result.path)
}

/// A published clone and the hook identities verified at its final location.
pub struct CloneOutcome {
    pub path: PathBuf,
    verified: Vec<(crate::HookIdentity, crate::HookIdentity)>,
}

impl CloneOutcome {
    pub fn verified_hook(&self, reviewed: &crate::HookIdentity) -> Option<&crate::HookIdentity> {
        self.verified
            .iter()
            .find(|(old, _)| old == reviewed)
            .map(|(_, new)| new)
    }
}

pub fn clone_with_verified_hooks(
    source: &str,
    parent: &Path,
    name: &str,
    username: Option<&str>,
    progress: &Progress,
    connection: Option<&crate::hosting::Connection>,
) -> Result<CloneOutcome> {
    let (protocol, _) = source_parts(source)?;
    let target = destination(parent, name)?;
    progress.check()?;
    vacant(&target)?;
    let staging = tempfile::Builder::new()
        .prefix(".luxogit-")
        .tempdir_in(parent)?;
    let checkout = staging.path().join("checkout");
    // Run from a clean directory, independent of any enclosing checkout.
    let isolated = tempfile::tempdir()?;
    let empty = isolated.path().join("empty");
    fs::create_dir(&empty)?;
    let transfer_hooks = crate::hooks::HookDir::for_clone(isolated.path())?;
    let base = || {
        let mut command = git(isolated.path());
        command
            .env("GIT_CEILING_DIRECTORIES", isolated.path().parent().unwrap())
            .env("GIT_ALLOW_PROTOCOL", protocol)
            .env("GCM_INTERACTIVE", "never")
            .env(
                "GIT_SSH_COMMAND",
                "ssh -o BatchMode=yes -o StrictHostKeyChecking=yes",
            )
            .args([
                "-c",
                "credential.interactive=false",
                "-c",
                "http.followRedirects=false",
                "-c",
                "submodule.recurse=false",
                "-c",
                "maintenance.auto=false",
            ])
            .arg("-c")
            .arg(format!(
                "core.hooksPath={}",
                transfer_hooks.path().display()
            ));
        command
    };
    let resolved = base()
        .args(["ls-remote", "--get-url", "--", source])
        .output()
        .map_err(crate::dependency::launch_error)?;
    if crate::dependency::unsupported_git(&resolved.stderr) {
        return Err(Error::other(crate::dependency::OLD_GIT));
    }
    if !resolved.status.success() || String::from_utf8_lossy(&resolved.stdout).trim_end() != source
    {
        return Err(Error::other(
            "Git rewrites this address. Review the effective URL in Git before cloning.",
        ));
    }
    let mut command = base();
    if let Some(username) = username {
        if protocol != "https"
            || username.is_empty()
            || username.starts_with('-')
            || username.contains(['@', ':', '\\', '/'])
            || username.chars().any(char::is_whitespace)
        {
            return Err(Error::other(
                "Choose an account for the selected HTTPS address.",
            ));
        }
        command
            .arg("-c")
            .arg(format!("credential.username={username}"));
    }
    if let Some(account) = connection {
        let secret = account.authorize(source, username)?;
        progress.check()?;
        secret.configure(&mut command, source, account.login());
    }
    progress.phase.store(1, Ordering::Relaxed);
    command
        .args([
            "clone",
            "--origin",
            "origin",
            "--no-checkout",
            "--no-local",
            "--no-recurse-submodules",
            "--template",
        ])
        .arg(&empty)
        .args(["--", source])
        .arg(&checkout);
    progress.execute(&mut command,"Clone failed. Check the address, available Git credentials, connection and folder permissions.")?;
    progress.phase.store(2, Ordering::Relaxed);
    if let Some(head) = lookup(&checkout, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])? {
        let empty_tree = String::from_utf8(run(git(&checkout).args([
            "hash-object",
            "-t",
            "tree",
            "--stdin",
        ]))?)
        .map_err(Error::other)?;
        let guard = WriteGuard::new(&checkout, empty_tree.trim(), &head, &[])?;
        progress.execute(
            guard
                .command(&checkout)
                .args(["read-tree", "-m", "-u", &head]),
            "Could not prepare the checkout. Check permissions and Git filters.",
        )?;
        // read-tree prepares the checkout without firing post-checkout.
        let guard = WriteGuard::new(&checkout, &head, &head, &["post-checkout"])?;
        if guard.has_hook("post-checkout") {
            progress.execute(
                guard.command(&checkout).args([
                    "hook",
                    "run",
                    "post-checkout",
                    "--",
                    &"0".repeat(head.len()),
                    &head,
                    "1",
                ]),
                "The post-checkout hook failed. The destination was not published.",
            )?;
        }
    }
    let before = crate::review::git_path(&checkout, &["--show-toplevel"])?;
    let old_real = checkout.canonicalize()?;
    progress.check()?;
    vacant(&target)?;
    fs::rename(&checkout, &target)?;
    // A verification failure after publication must not turn a successful
    // clone into a failed clone. Leave unverified hooks in Ask mode.
    let verified =
        crate::hooks::verified_after_move(&before, &old_real, &target).unwrap_or_default();
    Ok(CloneOutcome {
        path: target,
        verified,
    })
}
