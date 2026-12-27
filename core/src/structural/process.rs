use std::{
    env, fs,
    io::{Error, ErrorKind, Read, Result},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const VERSION: &str = "0.72.0";
const LIMIT: u64 = 4 * 1024 * 1024;

fn locate() -> Result<PathBuf> {
    let name = if cfg!(windows) { "difft.exe" } else { "difft" };
    if let Some(path) = env::var_os("LUXOGIT_DIFFT") {
        let path = PathBuf::from(path);
        let valid_type = !cfg!(windows)
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
        if valid_type && path.is_absolute() && path.is_file() {
            return Ok(path);
        }
        return Err(Error::other(
            "Set LUXOGIT_DIFFT to the full path of Difftastic 0.72.0.",
        ));
    }
    // Never implicitly search the current directory or a selected checkout.
    let local = env::var_os("LOCALAPPDATA").map(|dir| {
        PathBuf::from(dir)
            .join("LuXoGit/tools/difftastic")
            .join(VERSION)
    });
    let path = env::var_os("PATH").unwrap_or_default();
    local
        .into_iter()
        .chain(env::split_paths(&path))
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| Error::other("Install Difftastic 0.72.0 or set LUXOGIT_DIFFT."))
}

pub(super) fn executable(cancel: &AtomicBool) -> Result<&'static Path> {
    static TOOL: OnceLock<PathBuf> = OnceLock::new();
    if let Some(path) = TOOL.get() {
        return Ok(path);
    }
    let path = locate()?;
    let dir = scratch()?;
    let version = run(&path, dir.path(), &["--version"], cancel)?;
    if std::str::from_utf8(&version)
        .ok()
        .and_then(|s| s.lines().next())
        != Some(&format!("Difftastic {VERSION}"))
    {
        return Err(Error::other("Structural view requires Difftastic 0.72.0."));
    }
    Ok(TOOL.get_or_init(|| path))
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
