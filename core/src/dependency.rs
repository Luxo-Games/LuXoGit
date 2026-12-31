//! Stable diagnostics emitted only at executable launch / compatibility checks.
//! Some UI jobs store just the error text. Match complete diagnostics there,
//! never arbitrary Git stderr, program names or paths.
use std::io::{Error, ErrorKind};

#[cfg(any(target_os = "macos", test))]
pub mod macos;

#[cfg(not(target_os = "macos"))]
pub const GIT: &str = "Could not start Git. Check that Git 2.45 or newer is executable on PATH.";
#[cfg(target_os = "macos")]
pub const GIT: &str = "Could not start Git. Check dependencies for Git 2.45 or newer on this Mac.";
pub const OLD_GIT: &str = "This Git version lacks --no-lazy-fetch. Install Git 2.45 or newer.";
pub const MANAGER: &str = "The per-user Git Credential Manager installation is incomplete. Check dependencies to repair it.";
pub const MANAGER_PATH: &str =
    "Git could not find Git Credential Manager. Install it and check Git’s executable path.";
pub const MANAGER_START: &str =
    "Could not start Git Credential Manager. Check its installation and executable permissions.";
#[cfg(not(target_os = "macos"))]
pub const CURL: &str =
    "Could not start curl. Install curl with HTTPS support on PATH for account verification.";
#[cfg(target_os = "macos")]
pub const CURL: &str = "Could not start /usr/bin/curl for account verification.";

// Keep optional tools outside versioned app folders. Never resolve a relative
// environment setting against the active repository.
pub(crate) fn tools_dir() -> Option<std::path::PathBuf> {
    use std::{env, path::PathBuf};
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let root = if cfg!(windows) {
        absolute("LOCALAPPDATA")
    } else if cfg!(target_os = "linux") {
        absolute("XDG_DATA_HOME").or_else(|| absolute("HOME").map(|p| p.join(".local/share")))
    } else {
        None
    };
    root.map(|p| p.join("LuXoGit/tools"))
}

pub fn diagnosed(message: &str) -> bool {
    matches!(
        message,
        GIT | OLD_GIT | MANAGER | MANAGER_PATH | MANAGER_START | CURL
    )
}

pub(crate) fn launch_error(error: Error) -> Error {
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::PermissionDenied | ErrorKind::InvalidData => {
            Error::other(GIT)
        }
        _ => error,
    }
}

pub(crate) fn unsupported_git(stderr: &[u8]) -> bool {
    matches!(
        stderr.split(|b| matches!(b, b'\r' | b'\n')).next(),
        Some(b"unknown option: --no-lazy-fetch" | b"error: unknown option: --no-lazy-fetch")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_shortcut_requires_a_specific_dependency_diagnostic() {
        for kind in [ErrorKind::NotFound, ErrorKind::PermissionDenied] {
            assert!(diagnosed(&launch_error(Error::from(kind)).to_string()));
        }
        assert!(!diagnosed(
            &launch_error(Error::from(ErrorKind::TimedOut)).to_string()
        ));
        let error = crate::git::diagnostic(b"unknown option: --no-lazy-fetch\nusage: git ...");
        assert_eq!(error.to_string(), OLD_GIT);
        assert!(diagnosed(&error.to_string()));
        for text in [
            "Git could not open this checkout.",
            "permission denied",
            "fatal: pathspec Git did not match",
            "unknown option: --ours",
            "remote: unknown option: --no-lazy-fetch",
        ] {
            assert!(!diagnosed(
                &crate::git::diagnostic(text.as_bytes()).to_string()
            ));
        }
    }
}
