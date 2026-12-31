//! Optional, explicit read-only discovery. Authentication stays with the
//! installed provider CLI. Only the login and project paths reach LuXoGit.
use std::{
    io::{Error, Result},
    process::{Command, Stdio},
};

struct Provider<'a> {
    host: &'a str,
    tool: &'static str,
}

impl<'a> Provider<'a> {
    fn new(instance: &'a str) -> Result<Self> {
        let unsupported =
            || Error::other("Enter the project namespace manually for this installation.");
        let host = instance.strip_prefix("https://").ok_or_else(unsupported)?;
        // A hostname-only CLI selector cannot distinguish two installations
        // sharing a hostname and port but using different URL prefixes.
        let name = match host.split_once(':') {
            Some((name, port)) if port.parse::<u16>().is_ok_and(|n| n != 0) => name,
            Some(_) => return Err(unsupported()),
            None => host,
        };
        if !name.split('.').all(|segment| {
            !segment.is_empty()
                && !segment.starts_with('-')
                && !segment.ends_with('-')
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
        }) {
            return Err(unsupported());
        }
        let tool = if host.eq_ignore_ascii_case("github.com") {
            "gh"
        } else {
            "glab"
        };
        Ok(Self { host, tool })
    }

    fn api(&self, endpoint: &str, filter: &str, paginate: bool) -> Result<Vec<u8>> {
        let mut cmd = Command::new(self.tool);
        #[cfg(target_os = "macos")]
        cmd.env("PATH", luxogit_core::dependency::macos::tool_path());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        // Never send an environment token to a user-selected host. Use the
        // CLI's saved login for this exact instance, outside any git worktree.
        for key in [
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "GH_ENTERPRISE_TOKEN",
            "GITHUB_ENTERPRISE_TOKEN",
            "GH_DEBUG",
            "GH_HOST",
            "GH_REPO",
            "GH_FORCE_TTY",
            "GITLAB_TOKEN",
            "OAUTH_TOKEN",
            "GLAB_TOKEN",
            "GLAB_DEBUG_HTTP",
            "GITLAB_HOST",
            "GITLAB_URI",
            "GITLAB_URL",
            "GITLAB_API_HOST",
            "CI_JOB_TOKEN",
            "GIT_DIR",
            "GIT_WORK_TREE",
        ] {
            cmd.env_remove(key);
        }
        cmd.current_dir(std::env::temp_dir())
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("GLAB_PROMPT_DISABLED", "1")
            .env("GLAB_CHECK_UPDATE", "false")
            .env("NO_COLOR", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .args([
                "api",
                "--hostname",
                self.host,
                "--method",
                "GET",
                "--jq",
                filter,
            ]);
        if paginate {
            cmd.arg("--paginate");
        }
        let output = cmd.arg(endpoint).output().map_err(|_| {
            Error::other(format!(
                "Could not start {}. Install the CLI or enter a project namespace manually.",
                self.tool
            ))
        })?;
        if !output.status.success() {
            return Err(Error::other(format!(
                "Could not list projects. Check your {} version, sign-in for this host and connection, or enter a namespace manually.",
                self.tool
            )));
        }
        Ok(output.stdout)
    }

    fn verify(&self, username: &str) -> Result<()> {
        let filter = if self.tool == "gh" {
            "[.login]"
        } else {
            "[.username]"
        };
        check_identity(&self.api("user", filter, false)?, username)
    }
}

fn unreadable() -> Error {
    Error::other("Could not verify the provider response. Enter a project namespace manually.")
}

fn check_identity(raw: &[u8], expected: &str) -> Result<()> {
    let [login]: [String; 1] = serde_json::from_slice(raw).map_err(|_| unreadable())?;
    if !login.is_empty() && login.eq_ignore_ascii_case(expected.trim_start_matches('@')) {
        Ok(())
    } else {
        Err(Error::other(
            "The CLI account differs from the selected account. Switch accounts in the CLI and try again.",
        ))
    }
}

fn parse_paths(data: &[u8]) -> Result<Vec<String>> {
    // Each --paginate page passes through --jq independently. Parse sequential
    // JSON arrays, including multiline results, without ever echoing raw output.
    let mut names = Vec::new();
    for page in serde_json::Deserializer::from_slice(data).into_iter::<Vec<String>>() {
        for name in page.map_err(|_| unreadable())? {
            if !name.contains('/')
                || !name.split('/').all(|part| {
                    !matches!(part, "" | "." | "..")
                        && part
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                })
            {
                return Err(unreadable());
            }
            names.push(name);
        }
    }
    names.sort_unstable();
    names.dedup();
    Ok(names)
}

pub fn discover(instance: &str, username: &str) -> Result<Vec<String>> {
    let provider = Provider::new(instance)?;
    provider.verify(username)?;
    let (endpoint, filter) = if provider.tool == "gh" {
        ("user/repos?per_page=100", "map(.full_name)")
    } else {
        (
            "projects?membership=true&simple=true&per_page=100",
            "map(.path_with_namespace)",
        )
    };
    let projects = parse_paths(&provider.api(endpoint, filter, true)?)?;
    // A login switch during pagination invalidates the entire result.
    provider.verify(username)?;
    Ok(projects)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_selection_preserves_port_and_refuses_ambiguous_instances() {
        assert_eq!(Provider::new("https://github.com").unwrap().tool, "gh");
        let p = Provider::new("https://git.example:8443").unwrap();
        assert_eq!((p.tool, p.host), ("glab", "git.example:8443"));
        for bad in [
            "https://host/subpath",
            "http://host",
            "https://user@host",
            "https://-option",
            "https://host:99999",
            "https://host?q=x",
        ] {
            assert!(Provider::new(bad).is_err());
        }
    }

    #[test]
    fn match_the_signed_in_user_and_reject_unexpected_output() {
        check_identity(br#"["Alex"]"#, "@alex").unwrap();
        assert!(check_identity(br#"["other"]"#, "alex").is_err());
        assert!(check_identity(br#"["Alex","other"]"#, "alex").is_err());
        assert!(
            !check_identity(b"private example", "alex")
                .unwrap_err()
                .to_string()
                .contains("private")
        );
    }

    #[test]
    fn parse_nested_namespaces_and_multiple_pages_without_accepting_addresses() {
        assert_eq!(
            parse_paths(
                br#"["studio/tools/Compass","alex/one"]
            ["alex/one","alex/two-v1.0"]"#
            )
            .unwrap(),
            ["alex/one", "alex/two-v1.0", "studio/tools/Compass"]
        );
        assert!(parse_paths(b"[]").unwrap().is_empty());
        for bad in [
            r#"["../project"]"#,
            r#"["org/project?token=value"]"#,
            r#"["https://host/org/project"]"#,
            r#"["org"]"#,
            r#"["org//project"]"#,
        ] {
            assert!(parse_paths(bad.as_bytes()).is_err());
        }
    }
}
