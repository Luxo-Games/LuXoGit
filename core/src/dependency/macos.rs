//! Finder supplies a limited PATH. Use the same trusted locations for setup
//! and Git workers without evaluating a shell profile or touching global PATH.
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
};

const BREW: &str = "/opt/homebrew/bin";
const SEARCH: &str = "/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin";

#[derive(Clone)]
struct Git {
    executable: Option<PathBuf>,
    description: String,
}

fn search_path(executable: Option<&Path>) -> OsString {
    let mut path = OsString::new();
    if let Some(dir) = executable.and_then(Path::parent)
        && dir != Path::new(BREW)
    {
        path.push(dir);
        path.push(":");
    }
    path.push(SEARCH);
    path
}

fn command(executable: Option<&Path>) -> Command {
    // An empty program fails to spawn. Never fall back to searching a
    // checkout or invoking /usr/bin/git's developer-tools install prompt.
    let mut cmd = crate::git::git_process(executable.unwrap_or(Path::new("")));
    cmd.env("PATH", search_path(executable))
        .env_remove("GIT_EXEC_PATH");
    cmd
}

// Probe once on the first Git job. "Check again" replaces the selection
// after a manual install, including when a previously missing tool appears.
static SELECTED: Mutex<Option<Git>> = Mutex::new(None);

fn selection() -> Git {
    SELECTED.lock().unwrap().get_or_insert_with(detect).clone()
}

#[cfg(target_os = "macos")]
pub(crate) fn git_command() -> Command {
    command(selection().executable.as_deref())
}

pub fn tool_path() -> OsString {
    search_path(selection().executable.as_deref())
}

fn output(command: &mut Command) -> Option<String> {
    let result = command
        .current_dir("/")
        .env_remove("DEVELOPER_DIR")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn developer_git() -> Option<PathBuf> {
    // xcode-select only reports the active developer directory. Running the
    // system Git shim directly may instead ask to install Command Line Tools.
    let root = output(Command::new("/usr/bin/xcode-select").arg("--print-path"))?;
    (!root.contains(':') && Path::new(&root).is_absolute())
        .then(|| Path::new(&root).join("usr/bin/git"))
}

fn detect() -> Git {
    let paths = std::iter::once(Path::new(BREW).join("git"))
        .chain(std::iter::once_with(developer_git).flatten())
        .chain([PathBuf::from("/usr/local/bin/git")]);
    detect_candidates(paths, Path::new("/usr/bin/git"))
}

fn detect_candidates(paths: impl IntoIterator<Item = PathBuf>, shim: &Path) -> Git {
    choose(paths, |path, args| {
        if !path.is_file() || path.canonicalize().ok()? == shim {
            return None;
        }
        // A fallback installation can invoke its own helpers by name.
        // Its probe needs the same search order as repository operations.
        output(command(Some(path)).args(args))
    })
}

fn choose(
    paths: impl IntoIterator<Item = PathBuf>,
    mut probe: impl FnMut(&Path, &[&str]) -> Option<String>,
) -> Git {
    let mut reason = None;
    for path in paths.into_iter().filter(|p| p.is_absolute()) {
        let supported = probe(&path, &["--no-lazy-fetch", "--version"]);
        let capability = supported.is_some();
        let Some(version) = supported.or_else(|| probe(&path, &["--version"])) else {
            continue;
        };
        let version = version.lines().next().unwrap_or_default();
        let numbers = version.strip_prefix("git version ").and_then(|v| {
            let mut parts = v.split('.');
            Some((
                parts.next()?.parse::<u32>().ok()?,
                parts.next()?.parse::<u32>().ok()?,
            ))
        });
        let description = format!("{version} · {}", path.display());
        if capability && numbers.is_some_and(|v| v >= (2, 45)) {
            return Git {
                executable: Some(path),
                description,
            };
        }
        reason.get_or_insert(format!(
            "Incompatible {description}. Git 2.45+ with --no-lazy-fetch is required."
        ));
    }
    Git {
        executable: None,
        description: reason.unwrap_or_else(|| {
            "No usable Git found in Homebrew or Apple development tools.".into()
        }),
    }
}

pub struct Check {
    pub git: bool,
    pub description: String,
    pub https: bool,
    pub manager: bool,
}

fn https_available(version: &str) -> bool {
    version.lines().any(|line| {
        line.strip_prefix("Protocols:").is_some_and(|p| {
            p.split_ascii_whitespace()
                .any(|protocol| protocol == "https")
        })
    })
}

pub fn check() -> Check {
    let git = detect();
    *SELECTED.lock().unwrap() = Some(git.clone());
    let https = output(Command::new("/usr/bin/curl").args(["--disable", "--version"]))
        .is_some_and(|v| https_available(&v));
    let manager = git.executable.is_some()
        && output(command(git.executable.as_deref()).args(["credential-manager", "--version"]))
            .is_some();
    Check {
        git: git.executable.is_some(),
        description: git.description,
        https,
        manager,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_incompatible_git_never_falls_back_to_the_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("git");
        let absent = choose([PathBuf::from("git"), path.clone()], |candidate, _| {
            assert_eq!(candidate, path);
            None
        });
        assert!(
            command(absent.executable.as_deref())
                .get_program()
                .is_empty()
        );
        let old = choose([path.clone()], |_, args| {
            (args == ["--version"]).then(|| "git version 2.44.0 (Apple Git)".into())
        });
        assert!(old.executable.is_none());
        assert!(old.description.contains("2.44.0") && old.description.contains("--no-lazy-fetch"));
        let old = choose([path.clone()], |_, _| Some("git version 2.4.0".into()));
        assert!(old.executable.is_none());
        let missing_option = choose([path], |_, args| {
            (args == ["--version"]).then(|| "git version 2.47.0".into())
        });
        assert!(missing_option.executable.is_none());
    }

    #[test]
    fn pick_the_first_compatible_git_for_the_report_and_subprocesses() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old/git");
        let tool = dir.path().join("Developer Tools/usr/bin/git");
        let git = choose([old.clone(), tool.clone()], |path, _| {
            if path == old {
                return Some("git version 2.39.0".into());
            }
            Some("git version 2.45.0 (Apple Git-201)".into())
        });
        assert!(git.description.contains("2.45.0"));
        assert!(git.description.contains(&tool.display().to_string()));
        let command = command(git.executable.as_deref());
        assert_eq!(command.get_program(), tool);
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "PATH" && value == Some(&*search_path(Some(&tool))))
        );
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "GIT_EXEC_PATH" && value.is_none())
        );
    }

    #[cfg(unix)]
    #[test]
    fn finder_recheck_skips_the_apple_shim_and_probes_the_same_git_workers_use() {
        use std::{
            fs,
            os::unix::fs::{PermissionsExt, symlink},
        };
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shim = root.join("apple-shim");
        let alias = root.join("git");
        let old = root.join("old");
        let installed = root.join("Developer Tools/bin/git");
        let executable = |path: &Path, script: &str| {
            fs::write(path, script).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        };
        executable(
            &shim,
            "#!/bin/sh\ntouch \"$0.invoked\"\necho 'git version 2.50.0'\n",
        );
        symlink(&shim, &alias).unwrap();
        executable(
            &old,
            "#!/bin/sh\n[ \"$1\" = --version ] || exit 1\necho 'git version 2.47.0'\n",
        );
        let check = || detect_candidates([alias.clone(), old.clone(), installed.clone()], &shim);
        let unavailable = check();
        assert!(unavailable.executable.is_none());
        assert!(unavailable.description.contains("--no-lazy-fetch"));
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        executable(
            &installed,
            r#"#!/bin/sh
[ "$(command -v git)" = "$0" ] || exit 1
case "$*" in
    "--no-lazy-fetch --version") echo "git version 2.45.0 (Apple Git)" ;;
    "--exec-path") printf '%s\n' "$0" ;;
    *) exit 1 ;;
esac
"#,
        );
        let ready = check();
        assert_eq!(ready.executable.as_deref(), Some(installed.as_path()));
        assert!(ready.description.contains("2.45.0 (Apple Git)"));
        let worker = command(ready.executable.as_deref())
            .current_dir(&root)
            .arg("--exec-path")
            .output()
            .unwrap();
        assert!(worker.status.success());
        assert_eq!(
            String::from_utf8(worker.stdout).unwrap().trim(),
            installed.to_str().unwrap()
        );
        assert!(!root.join("git.invoked").exists());
    }

    #[test]
    fn check_the_protocol_list_instead_of_curl_features_or_version() {
        assert!(https_available(
            "curl 8.0\nProtocols: file http https ssh\nFeatures: SSL"
        ));
        assert!(!https_available(
            "curl 8.0 https\nProtocols: http https-alt\nFeatures: SSL"
        ));
    }
}
