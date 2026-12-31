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

impl Git {
    fn path(&self) -> OsString {
        let mut path = OsString::new();
        if let Some(dir) = self.executable.as_deref().and_then(Path::parent)
            && dir != Path::new(BREW)
        {
            path.push(dir);
            path.push(":");
        }
        path.push(SEARCH);
        path
    }

    fn command(&self) -> Command {
        // An empty program fails to spawn. Never fall back to searching a
        // checkout or invoking /usr/bin/git's developer-tools install prompt.
        let mut cmd = crate::git::git_process(self.executable.as_deref().unwrap_or(Path::new("")));
        cmd.env("PATH", self.path()).env_remove("GIT_EXEC_PATH");
        cmd
    }
}

// Probe once on the first Git job. "Check again" replaces the selection
// after a manual install, including when a previously missing tool appears.
static SELECTED: Mutex<Option<Git>> = Mutex::new(None);

fn selection() -> Git {
    SELECTED.lock().unwrap().get_or_insert_with(detect).clone()
}

#[cfg(target_os = "macos")]
pub(crate) fn git_command() -> Command {
    selection().command()
}

pub fn tool_path() -> OsString {
    selection().path()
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
    choose(paths, |path, args| {
        if !path.is_file()
            || path
                .canonicalize()
                .is_ok_and(|p| p == Path::new("/usr/bin/git"))
        {
            return None;
        }
        output(
            crate::git::git_process(path)
                .env("PATH", SEARCH)
                .env_remove("GIT_EXEC_PATH")
                .args(args),
        )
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
        && output(git.command().args(["credential-manager", "--version"])).is_some();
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
        assert!(absent.command().get_program().is_empty());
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
        let command = git.command();
        assert_eq!(command.get_program(), tool);
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "PATH" && value == Some(&*git.path()))
        );
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "GIT_EXEC_PATH" && value.is_none())
        );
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
