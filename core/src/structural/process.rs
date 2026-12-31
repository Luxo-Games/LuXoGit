use std::{
    env, fs,
    io::{Error, ErrorKind, Read, Result},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub const VERSION: &str = "0.72.0";
const LIMIT: u64 = 4 * 1024 * 1024;
const NAME: &str = if cfg!(windows) { "difft.exe" } else { "difft" };

fn locate(
    override_path: Option<PathBuf>,
    managed: Option<PathBuf>,
    search: impl Iterator<Item = PathBuf>,
) -> Result<PathBuf> {
    if let Some(path) = override_path {
        let valid_type = !cfg!(windows)
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
        if valid_type && path.is_absolute() && path.is_file() {
            return Ok(path);
        }
        return Err(Error::other(format!(
            "Invalid LUXOGIT_DIFFT. Set it to the full path of {NAME} or remove the override."
        )));
    }
    // Never implicitly search the current directory or a selected checkout.
    managed
        .into_iter()
        .chain(search)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(NAME))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::NotFound,
                format!("Missing Difftastic {VERSION}. Install {NAME} or set LUXOGIT_DIFFT."),
            )
        })
}

fn validate(version: &[u8]) -> Result<()> {
    let first = std::str::from_utf8(version)
        .ok()
        .and_then(|s| s.lines().next())
        .unwrap_or_default();
    if first != format!("Difftastic {VERSION}") {
        let detected = first
            .strip_prefix("Difftastic ")
            .filter(|s| !s.is_empty() && s.len() <= 64 && !s.contains(char::is_control))
            .unwrap_or("unknown version");
        return Err(Error::other(format!(
            "Incompatible Difftastic ({detected}). Structural view requires {VERSION}."
        )));
    }
    Ok(())
}

/// Never cache a successful probe. A helper may have been replaced or removed
/// since the last comparison, even if PATH has not changed.
pub(super) fn executable(cancel: &AtomicBool) -> Result<PathBuf> {
    let managed = crate::dependency::tools_dir().map(|dir| dir.join("difftastic").join(VERSION));
    #[cfg(target_os = "macos")]
    let search = crate::dependency::macos::tool_path();
    #[cfg(not(target_os = "macos"))]
    let search = env::var_os("PATH").unwrap_or_default();
    let path = locate(
        env::var_os("LUXOGIT_DIFFT").map(PathBuf::from),
        managed,
        env::split_paths(&search),
    )?;
    probe(&path, cancel)?;
    Ok(path)
}

fn probe(path: &Path, cancel: &AtomicBool) -> Result<()> {
    let dir = scratch()?;
    let version = run(path, dir.path(), &["--version"], cancel).map_err(|error| {
        if error.kind() == ErrorKind::Interrupted {
            return error;
        }
        Error::other(format!("Cannot run Difftastic at {}. Check executable permissions or replace the helper. {error}", path.display()))
    })?;
    validate(&version).map_err(|error| Error::other(format!("{error} Found at {}", path.display())))
}

fn scratch() -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("luxogit-diff-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.tempdir()
}

pub(super) fn compare(
    tool: &Path,
    path: &Path,
    before: &str,
    after: &str,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    let dir = scratch()?;
    // Use fixed private filenames. Only the display argument in Difftastic's
    // Git protocol carries the original name for language detection.
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| Error::other("Unsupported filename."))?;
    fs::write(dir.path().join("before"), before)?;
    fs::write(dir.path().join("after"), after)?;
    run(
        tool,
        dir.path(),
        &[
            "--display",
            "json",
            "--color",
            "never",
            "--",
            name,
            "before",
            "1111111",
            "100644",
            "after",
            "2222222",
            "100644",
        ],
        cancel,
    )
}

fn run(tool: &Path, dir: &Path, args: &[&str], cancel: &AtomicBool) -> Result<Vec<u8>> {
    let mut command = Command::new(tool);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    for (key, _) in env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("DFT_")
        {
            command.env_remove(key);
        }
    }
    let cancelled = || Error::from(ErrorKind::Interrupted);
    if cancel.load(Ordering::Relaxed) {
        return Err(cancelled());
    }
    let mut child = command
        .current_dir(dir)
        .env("DFT_UNSTABLE", "yes")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| Error::other("Could not start Difftastic."))?;
    let stdout = child.stdout.take().unwrap();
    let start = Instant::now();
    thread::scope(|scope| {
        let reader = scope.spawn(move || {
            let mut data = Vec::new();
            stdout.take(LIMIT + 1).read_to_end(&mut data)?;
            if data.len() as u64 > LIMIT {
                return Err(Error::other("Structural preview exceeded 4 MiB."));
            }
            Ok(data)
        });
        let result = loop {
            if cancel.load(Ordering::Relaxed) {
                break Err(cancelled());
            }
            if start.elapsed() >= Duration::from_secs(6) {
                break Err(Error::other("Difftastic timed out."));
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => thread::sleep(Duration::from_millis(15)),
                Err(error) => break Err(error),
            }
        };
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let status = result?;
        let data = reader
            .join()
            .map_err(|_| Error::other("Could not read Difftastic output."))??;
        if !status.success() {
            return Err(Error::other("Difftastic could not compare these files."));
        }
        Ok(data)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn difftastic_selects_only_absolute_candidates_and_rechecks_after_removal() {
        let dir = tempfile::tempdir().unwrap();
        let managed = dir.path().join("managed");
        let bin = dir.path().join("bin");
        for folder in [&managed, &bin] {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join(NAME), b"invalid executable").unwrap();
        }
        let find = |path| {
            locate(
                path,
                Some(managed.clone()),
                [PathBuf::from("."), bin.clone()].into_iter(),
            )
        };
        assert_eq!(find(None).unwrap(), managed.join(NAME));
        assert_eq!(find(Some(bin.join(NAME))).unwrap(), bin.join(NAME));
        for path in [PathBuf::from(NAME), dir.path().join("absent").join(NAME)] {
            assert!(
                find(Some(path))
                    .unwrap_err()
                    .to_string()
                    .contains("Invalid LUXOGIT_DIFFT")
            );
        }
        let result = probe(&find(None).unwrap(), &AtomicBool::new(false)).unwrap_err();
        assert!(result.to_string().contains("Cannot run Difftastic"));
        fs::remove_file(managed.join(NAME)).unwrap();
        assert_eq!(find(None).unwrap(), bin.join(NAME));
        fs::remove_file(bin.join(NAME)).unwrap();
        let absent = find(None).unwrap_err();
        assert_eq!(absent.kind(), ErrorKind::NotFound);
        assert!(absent.to_string().contains("Missing Difftastic"));
        assert_ne!(
            find(Some(bin.join(NAME))).unwrap_err().kind(),
            ErrorKind::NotFound
        );
    }

    #[test]
    fn difftastic_requires_the_pinned_version_and_reports_the_detected_one() {
        assert!(validate(b"Difftastic 0.72.0\r\nMore information").is_ok());
        for version in ["0.71.0", "0.72.0-pre", "1.0"] {
            let error = validate(format!("Difftastic {version}\n").as_bytes())
                .unwrap_err()
                .to_string();
            assert!(error.contains(version) && error.contains(VERSION));
        }
        assert!(
            validate(b"unknown")
                .unwrap_err()
                .to_string()
                .contains("unknown version")
        );
    }
}
