//! Explicit, single-branch publishing and remote-tracking updates for trusted checkouts.
//! Read the route locally. Only an explicit transfer may contact a server.
use crate::{
    RefKind, Repository,
    git::{git, run},
    hosting::Connection,
    review::active_operations,
};
use std::{
    io::{Error, Result},
    path::{Path, PathBuf},
    process::{Command, Output},
};

mod fast_forward;
pub use fast_forward::FetchSummary;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    endpoint: String,
    host: Option<String>,
    ssh: bool,
    fetch_branch: Option<String>,
}

impl Remote {
    /// A remote configured with Git's "remote add -t <branch>".
    pub fn fetch_branch(&self) -> Option<&str> {
        self.fetch_branch.as_deref()
    }

    fn check_branch(&self, branch: &str) -> Result<()> {
        if let Some(only) = self.fetch_branch()
            && only != branch
        {
            return Err(Error::other(format!(
                "{} tracks only {only}. Review its fetch mapping in Git before using another branch.",
                self.name
            )));
        }
        Ok(())
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn host(&self) -> Option<&str> {
        self.host.as_deref()
    }

    pub fn method(&self) -> &'static str {
        if self.ssh {
            "SSH · login unverified"
        } else if self.host.is_some() {
            "HTTPS · Git credentials, login unverified"
        } else {
            "Local Git"
        }
    }

    pub(crate) fn parse(name: String, endpoint: String) -> Result<Self> {
        let unsupported = || {
            Error::other(format!(
                "Check {name} in Git. Choose one HTTPS, SSH or local URL without passwords or tokens."
            ))
        };
        if endpoint.is_empty()
            || endpoint.starts_with(['-', ' '])
            || endpoint.trim() != endpoint
            || endpoint.contains(['?', '#'])
            || endpoint.chars().any(char::is_control)
            || endpoint.contains("::")
        {
            return Err(unsupported());
        }
        let (host, ssh) = if let Some(rest) = endpoint.strip_prefix("https://") {
            (Some(rest.split('/').next().unwrap()), false)
        } else if let Some(rest) = endpoint.strip_prefix("ssh://") {
            (Some(rest.split('/').next().unwrap()), true)
        } else if endpoint.starts_with("file:///") || Path::new(&endpoint).is_absolute() {
            (None, false)
        } else if endpoint.contains("://") {
            return Err(unsupported());
        } else if let Some((authority, _)) = endpoint.split_once(':') {
            (Some(authority), true)
        } else {
            (None, false)
        };
        let host = host
            .map(|authority| {
                let hostname = if ssh {
                    match authority.split_once('@') {
                        Some((login, name)) if !login.contains(':') && !login.is_empty() => name,
                        _ => authority,
                    }
                } else {
                    authority
                };
                if hostname.is_empty()
                    || hostname.starts_with('-')
                    || hostname.contains(['@', '\\', '%', ' '])
                {
                    return Err(unsupported());
                }
                Ok(hostname.to_ascii_lowercase())
            })
            .transpose()?;
        Ok(Self {
            name,
            endpoint,
            host,
            ssh,
            fetch_branch: None,
        })
    }
}

/// Use exact config keys (including branch names with dots) and retain duplicates.
/// Never put unvalidated URL values or transfer diagnostics in user-visible errors.
struct Config(Vec<(String, String)>);

impl Config {
    fn read(path: &Path) -> Result<Self> {
        let out = git(path).args([
            "config", "-z", "--get-regexp",
            r"^(branch\..*\.(remote|merge|pushremote)|remote\..*|url\..*\.(insteadof|pushinsteadof))$"
        ]).output().map_err(crate::dependency::launch_error)?;
        if crate::dependency::unsupported_git(&out.stderr) {
            return Err(Error::other(crate::dependency::OLD_GIT));
        }
        if out.status.code() == Some(1) {
            return Ok(Self(Vec::new()));
        }
        if !out.status.success() {
            return Err(Error::other("Could not read the Git remote configuration."));
        }
        let data = std::str::from_utf8(&out.stdout)
            .map_err(|_| Error::other("Remote configuration must use UTF-8."))?;
        let mut entries = Vec::new();
        for record in data.split_terminator('\0') {
            let (key, value) = record.split_once('\n').unwrap_or((record, "true"));
            entries.push((key.to_owned(), value.to_owned()));
        }
        Ok(Self(entries))
    }

    fn values(&self, key: &str) -> Vec<&str> {
        self.0
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    fn one(&self, key: &str) -> Result<Option<String>> {
        match self.values(key).as_slice() {
            [] => Ok(None),
            [value] => Ok(Some(value.to_string())),
            _ => Err(Error::other(format!(
                "Multiple {key} settings. Choose one in Git."
            ))),
        }
    }

    fn remote(&self, name: &str) -> Result<Remote> {
        let key = |k| format!("remote.{name}.{k}");
        let url = self
            .one(&key("url"))?
            .ok_or_else(|| Error::other("Missing remote URL."))?;
        // Accept just one symmetric heads mapping. Keep its exact scope in
        // the route snapshot so a later configuration change cancels review.
        let mappings = self.values(&key("fetch"));
        let branch = match mappings.as_slice() {
            [mapping] => mapping
                .strip_prefix("+refs/heads/")
                .and_then(|spec| spec.split_once(':'))
                .filter(|(branch, dest)| {
                    (*branch == "*" || valid_branch(branch))
                        && *dest == format!("refs/remotes/{name}/{branch}")
                })
                .map(|(branch, _)| branch),
            _ => None,
        };
        if !valid_branch(name)
            || branch.is_none()
            || self.one(&key("pushurl"))?.is_some_and(|push| push != url)
            || ["push", "mirror", "receivepack", "uploadpack", "vcs"]
                .iter()
                .any(|k| !self.values(&key(k)).is_empty())
            || self
                .0
                .iter()
                .any(|(key, prefix)| key.starts_with("url.") && url.starts_with(prefix))
        {
            return Err(Error::other(format!(
                "Review {name} in Git. LuXoGit needs a standard fetch mapping, one shared URL and no custom push or mirror settings."
            )));
        }
        let mut remote = Remote::parse(name.to_owned(), url)?;
        remote.fetch_branch = branch.filter(|&b| b != "*").map(str::to_owned);
        Ok(remote)
    }
}

pub(crate) fn valid_branch(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.starts_with("refs/")
        && !name.eq_ignore_ascii_case("HEAD")
        && name != "@"
        && !name.contains("@{")
        && !name.contains("..")
        && !name.ends_with('.')
        && !name.contains([' ', '~', '^', ':', '?', '*', '[', '\\'])
        && !name.chars().any(char::is_control)
        && name
            .split('/')
            .all(|s| !s.is_empty() && !s.starts_with('.') && !s.ends_with(".lock"))
}

// Preserve even local and unsupported upstreams in the review snapshot.
// Only named remotes usable for Pull appear in Routes::upstream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Tracking {
    remote: Option<String>,
    merge: Option<String>,
}

impl Tracking {
    fn unset(&self) -> bool {
        self.remote.is_none() && self.merge.is_none()
    }

    fn branch(&self) -> Option<&str> {
        self.merge
            .as_deref()?
            .strip_prefix("refs/heads/")
            .filter(|s| valid_branch(s))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routes {
    root: PathBuf,
    branch: Option<String>,
    head: Option<String>,
    pub remotes: Vec<Remote>,
    tracking: Tracking,
    pub upstream: Option<(String, String)>,
    pub preferred: Option<String>,
}

impl Routes {
    pub fn read(repo: &Repository) -> Result<Self> {
        let config = Config::read(&repo.root)?;
        let mut names: Vec<_> = config
            .0
            .iter()
            .filter_map(|(k, _)| k.strip_prefix("remote.")?.strip_suffix(".url"))
            .collect();
        names.sort_unstable();
        names.dedup();
        let remotes = names
            .iter()
            .map(|name| config.remote(name))
            .collect::<Result<Vec<_>>>()?;
        let branch = repo
            .branch
            .as_deref()
            .and_then(|b| b.strip_prefix("refs/heads/"))
            .map(str::to_owned);
        let mut tracking = Tracking::default();
        let mut upstream = None;
        let mut preferred = None;
        if let Some(b) = &branch {
            tracking.remote = config.one(&format!("branch.{b}.remote"))?;
            tracking.merge = config.one(&format!("branch.{b}.merge"))?;
            preferred = config
                .one(&format!("branch.{b}.pushremote"))?
                .or(config.one("remote.pushdefault")?)
                .or_else(|| tracking.remote.clone());
            if let (Some(name), Some(dest)) = (&tracking.remote, tracking.branch())
                && names.contains(&name.as_str())
            {
                upstream = Some((name.clone(), dest.to_owned()));
            }
        }
        if preferred.is_none() && names.len() == 1 {
            preferred = Some(names[0].to_owned());
        }
        Ok(Self {
            root: repo.root.clone(),
            branch,
            head: repo.head.clone(),
            remotes,
            tracking,
            upstream,
            preferred,
        })
    }

    pub fn same_checkout(&self, repo: &Repository) -> bool {
        self.root == repo.root
            && self.head == repo.head
            && self.branch.as_deref()
                == repo
                    .branch
                    .as_deref()
                    .and_then(|b| b.strip_prefix("refs/heads/"))
    }

    pub fn remote(&self, name: &str) -> Option<&Remote> {
        self.remotes.iter().find(|r| r.name == name)
    }

    pub(crate) fn transfer_remote(&self, name: &str) -> Result<&Remote> {
        let remote = self
            .remote(name)
            .ok_or_else(|| Error::other("Choose a remote."))?;
        let prefix = format!("{}/", name.to_lowercase());
        if self.remotes.iter().any(|other| {
            if other.name == name {
                return false;
            }
            let other = format!("{}/", other.name.to_lowercase());
            prefix.starts_with(&other) || other.starts_with(&prefix)
        }) {
            return Err(Error::other(
                "Overlapping remote branch namespaces. Review the mappings in Git.",
            ));
        }
        Ok(remote)
    }

    pub fn tracked_push(&self) -> Option<(&str, &str)> {
        let (name, branch) = self.upstream.as_ref()?;
        (self.preferred.as_ref() == Some(name)).then_some((name, branch))
    }

    pub fn tracking_label(&self) -> Option<String> {
        if self.tracking.unset() {
            return None;
        }
        if let Some((name, branch)) = &self.upstream {
            return Some(format!("{name}/{branch}"));
        }
        if self.tracking.remote.as_deref() == Some(".")
            && let Some(branch) = self.tracking.branch()
        {
            return Some(format!("local branch {branch}"));
        }
        Some("existing Git tracking settings".into())
    }

    pub fn destination(
        &self,
        repo: &Repository,
        name: &str,
        branch: &str,
        account: Option<String>,
    ) -> Result<Destination> {
        let local = self
            .branch
            .as_deref()
            .filter(|s| valid_branch(s))
            .ok_or_else(|| Error::other("Check out a local branch before pushing."))?;
        self.destination_from(repo, local, name, branch, account)
    }

    /// An explicit branch-menu push is independent of the checked-out
    /// branch. Pin its object ID and leave both tracking settings untouched.
    pub fn branch_destination(
        &self,
        repo: &Repository,
        source: &crate::Ref,
        name: &str,
        branch: &str,
        account: Option<String>,
    ) -> Result<Destination> {
        repo.check_local_snapshot(source)?;
        let mut dest = self.destination_from(repo, source.short(), name, branch, account)?;
        dest.selected_tip = Some(source.tip.clone());
        Ok(dest)
    }

    fn destination_from(
        &self,
        repo: &Repository,
        local: &str,
        name: &str,
        branch: &str,
        account: Option<String>,
    ) -> Result<Destination> {
        if !valid_branch(branch) {
            return Err(Error::other(
                "Enter a remote branch name, such as feature/share.",
            ));
        }
        let remote = self.transfer_remote(name)?;
        remote.check_branch(branch)?;
        if account.as_ref().is_some_and(|a| {
            a.is_empty()
                || a.starts_with('-')
                || a.contains(['@', ':', '/', '\\'])
                || a.chars().any(char::is_whitespace)
        }) {
            return Err(Error::other("Choose a valid hosting account."));
        }
        let tracking = format!("refs/remotes/{name}/{branch}");
        let observed = repo
            .refs
            .iter()
            .find(|r| r.kind == RefKind::Remote && r.name == tracking)
            .map(|r| r.tip.clone());
        Ok(Destination {
            routes: self.clone(),
            local: local.to_owned(),
            selected_tip: None,
            remote: remote.clone(),
            branch: branch.to_owned(),
            observed,
            account,
            connection: None,
        })
    }

    pub(crate) fn verify(&self, repo: &Repository, after_commit: bool) -> Result<()> {
        repo.check_head()?;
        let mut current = Self::read(repo)?;
        if after_commit {
            current.head.clone_from(&self.head);
        }
        if self != &current {
            return Err(Error::other(
                "The branch or remote configuration changed. Refresh and review the route again.",
            ));
        }
        let pending = active_operations(&repo.root)?;
        if !pending.is_empty() {
            return Err(Error::other(format!(
                "Finish or abort the current operation first. {}",
                pending.join(", ")
            )));
        }
        Ok(())
    }

    pub fn fetch(&self, repo: &Repository, name: &str) -> Result<()> {
        self.fetch_as(repo, name, None, None)
    }
    /// For Pull and Compare, ask Git for the exact upstream so a deleted
    /// branch cannot leave a stale remote-tracking ref eligible for review.
    pub fn fetch_as(
        &self,
        repo: &Repository,
        name: &str,
        account: Option<&str>,
        tracking: Option<&str>,
    ) -> Result<()> {
        self.fetch_with(repo, name, account, tracking, None)
    }

    pub fn fetch_with(
        &self,
        repo: &Repository,
        name: &str,
        account: Option<&str>,
        tracking: Option<&str>,
        connection: Option<&Connection>,
    ) -> Result<()> {
        self.fetch_refs(repo, name, account, tracking, connection, false)
            .map(|_| ())
    }

    fn fetch_refs(
        &self,
        repo: &Repository,
        name: &str,
        account: Option<&str>,
        tracking: Option<&str>,
        connection: Option<&Connection>,
        report: bool,
    ) -> Result<Vec<u8>> {
        let remote = self.transfer_remote(name)?;
        let guard = Transfer::new(&repo.root, false)?;
        self.verify(repo, false)?;
        let branch = match tracking {
            Some(reference) => {
                let branch = reference
                    .strip_prefix(&format!("refs/remotes/{name}/"))
                    .filter(|branch| valid_branch(branch))
                    .ok_or_else(|| Error::other("Choose a remote branch to fetch."))?;
                remote.check_branch(branch)?;
                branch
            }
            None => remote.fetch_branch().unwrap_or("*"),
        };
        let mapping = format!("+refs/heads/{branch}:refs/remotes/{name}/{branch}");
        let mut command = guard.command(&repo.root, remote, account);
        if let Some(identity) = connection {
            let credential = identity.authorize(remote.endpoint(), account)?;
            self.verify(repo, false)?;
            credential.configure(&mut command, remote.endpoint(), identity.login());
        }
        // Match Git's own errors consistently on localized desktops.
        command.env("LC_ALL", "C").arg("fetch");
        if report {
            // Include unchanged tips, but never infer a live upstream from
            // an old tracking ref left behind by --no-prune.
            command.args(["--porcelain", "--verbose"]);
        }
        let out = command
            .args([
                "--atomic",
                "--no-tags",
                "--no-prune",
                "--no-recurse-submodules",
                "--no-write-fetch-head",
                "--refmap=",
                "--",
                name,
                &mapping,
            ])
            .output()
            .map_err(crate::dependency::launch_error)?;
        if !out.status.success() {
            let hint = fetch_hint(&out.stderr, connection.is_some());
            return Err(Error::other(format!("Could not fetch {name}. {hint}")));
        }
        repo.check_head()?;
        Ok(out.stdout)
    }

    pub fn counts(&self, repo: &Repository) -> Option<(usize, usize)> {
        let (name, branch) = self.upstream.as_ref()?;
        let remote = repo
            .refs
            .iter()
            .find(|r| r.name == format!("refs/remotes/{name}/{branch}"))?;
        crate::tracking::counts(&self.root, self.head.as_ref()?, &remote.tip)
    }
}

// Git errors can include private URLs, helper output and text supplied by the
// server. Use only fixed hints, never the diagnostic itself or a remote banner.
fn fetch_hint(stderr: &[u8], connected: bool) -> &'static str {
    let output = String::from_utf8_lossy(stderr);
    let reason = output
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("fatal: "))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let status = reason
        .rsplit_once("the requested url returned error: ")
        .map(|(_, code)| code);
    if reason.starts_with("couldn't find remote ref ") {
        "Check whether the upstream branch still exists."
    } else if matches!(status, Some("301" | "302" | "303" | "307" | "308")) {
        "Redirect blocked. Use the project's current HTTPS clone URL."
    } else if reason.contains("ssl certificate")
        || reason.contains("certificate verification failed")
        || reason.contains("certificate verify failed")
    {
        "TLS certificate check failed. Verify the hostname and trusted CA."
    } else if reason.contains("could not resolve host") || reason.contains("failed to connect to") {
        "Cannot reach the server. Check the hostname, network and VPN."
    } else if status == Some("403") {
        "Access denied (403). Check project permissions and token access."
    } else if status == Some("404")
        || (reason.starts_with("repository '") && reason.ends_with("not found"))
    {
        "Repository unavailable. Check the clone URL and project access."
    } else if status == Some("401")
        || reason.starts_with("authentication failed")
        || reason.starts_with("unable to get password from user")
        || reason.ends_with("terminal prompts disabled")
    {
        if connected {
            "Check the linked account's repository access in Settings → Accounts."
        } else {
            "HTTPS login required. Sign in under Settings → Accounts or use a Git credential helper."
        }
    } else {
        "Check the remote address, branch, access and connection."
    }
}

pub(crate) struct Transfer(crate::hooks::HookDir);

impl Transfer {
    pub(crate) fn new(root: &Path, push: bool) -> Result<Self> {
        let custom = git(root).args([
            "config", "--local", "--get-regexp",
            r"^(core\.(sshcommand|askpass)|credential(\..*)?\.helper|http(\..*)?\.extraheader|push\.(pushoption|gpgsign))$"
        ]).output().map_err(crate::dependency::launch_error)?;
        if custom.status.code() != Some(1) {
            return Err(Error::other(
                "Review custom transport, credentials or signing settings and transfer with Git outside LuXoGit.",
            ));
        }
        Ok(Self(crate::hooks::HookDir::new(
            root,
            if push {
                &["reference-transaction", "pre-push"]
            } else {
                &["reference-transaction"]
            },
        )?))
    }

    /// A command-local remote without a fetch refspec. Reuse this transfer's
    /// unique directory name so the alias is independent of the user's remotes.
    pub(crate) fn untracked_push_remote(&self, cmd: &mut Command, remote: &Remote) -> String {
        let suffix = self.0.path().file_name().unwrap().to_string_lossy();
        let alias = format!("luxogit-{suffix}");
        cmd.arg("-c")
            .arg(format!("remote.{alias}.url={}", remote.endpoint()));
        alias
    }

    pub(crate) fn command(&self, root: &Path, remote: &Remote, account: Option<&str>) -> Command {
        let mut command = git(root);
        command
            .env(
                "GIT_ALLOW_PROTOCOL",
                if remote.ssh {
                    "ssh"
                } else if remote.host.is_some() {
                    "https"
                } else {
                    "file"
                },
            )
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
                "-c",
                "gc.auto=0",
            ])
            .arg("-c")
            .arg(format!("core.hooksPath={}", self.0.path().display()));
        if !remote.ssh
            && remote.host.is_some()
            && let Some(account) = account
        {
            command
                .arg("-c")
                .arg(format!("credential.username={account}"));
        }
        command
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    routes: Routes,
    local: String,
    selected_tip: Option<String>,
    remote: Remote,
    branch: String,
    observed: Option<String>,
    account: Option<String>,
    connection: Option<Connection>,
}

impl Destination {
    pub fn with_connection(mut self, connection: Option<&Connection>) -> Self {
        self.connection = connection.cloned();
        self
    }
    pub fn connected(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|c| c.matches(self.remote.endpoint(), self.account.as_deref()))
    }

    pub fn request_access(&self) -> Option<crate::tools::Access> {
        self.connected().then(|| crate::tools::Access {
            name: self.remote.name.clone(),
            endpoint: self.remote.endpoint().into(),
            user: self.account.clone(),
            connection: self.connection.clone(),
        })
    }

    pub fn label(&self) -> String {
        if let Some(account) = &self.connection {
            return format!(
                "{} → {}/{} · @{} · verify HTTPS login before transfer",
                self.local,
                self.remote.name,
                self.branch,
                account.login()
            );
        }
        let account = self
            .account
            .as_deref()
            .map(|name| format!(" · expected @{name}"))
            .unwrap_or_default();
        format!(
            "{} → {}/{}{} · {}",
            self.local,
            self.remote.name,
            self.branch,
            account,
            self.remote.method()
        )
    }

    pub fn branch(&self) -> &str {
        &self.branch
    }

    pub fn remote(&self) -> &Remote {
        &self.remote
    }

    pub fn tracking(&self) -> String {
        format!("refs/remotes/{}/{}", self.remote.name, self.branch)
    }

    pub fn known_branch(&self) -> bool {
        self.observed.is_some()
    }

    /// A comparison after a failed push uses the active local branch. After
    /// Commit & Push its expected tip is the new commit, not the preflight tip.
    pub fn matches_source(&self, repo: &Repository, committed: Option<&str>) -> bool {
        let Some(branch) = &repo.branch else {
            return false;
        };
        let tip = self
            .selected_tip
            .as_deref()
            .or(committed)
            .or(self.routes.head.as_deref());
        self.routes.root == repo.root
            && branch.strip_prefix("refs/heads/") == Some(self.local.as_str())
            && repo.head.as_deref() == tip
            && repo
                .refs
                .iter()
                .any(|r| r.name == *branch && Some(r.tip.as_str()) == tip)
    }

    pub fn validate(&self, repo: &Repository) -> Result<()> {
        self.routes.verify(repo, false)?;
        Transfer::new(&repo.root, true)?;
        self.verify_tracking(repo)
    }

    fn verify_tracking(&self, repo: &Repository) -> Result<()> {
        if let Some(tip) = &self.selected_tip {
            crate::Revision::Named(crate::Ref {
                name: format!("refs/heads/{}", self.local),
                kind: RefKind::Local,
                tip: tip.clone(),
                upstream: None,
            })
            .verify(&repo.root)?;
        }
        let observed = crate::git::lookup(
            &repo.root,
            &[
                "rev-parse",
                "--verify",
                "-q",
                "--end-of-options",
                &self.tracking(),
            ],
        )?;
        if observed != self.observed {
            return Err(Error::other(format!(
                "{} changed. Fetch and review before publishing.",
                self.label()
            )));
        }
        Ok(())
    }

    pub fn push(&self, repo: &Repository) -> Result<String> {
        self.send(repo, false, Command::output)
    }

    pub fn push_commit(&self, repo: &Repository, id: &str) -> Result<String> {
        if self.selected_tip.is_some() || repo.head.as_deref() != Some(id) {
            return Err(Error::other(
                "The checkout changed after committing. Review the local commit before pushing.",
            ));
        }
        let line = run(git(&repo.root).args(["rev-list", "-1", "--parents", id, "--"]))?;
        let expected = match self.routes.head.as_ref() {
            Some(parent) => format!("{id} {parent}"),
            None => id.to_owned(),
        };
        if String::from_utf8_lossy(&line).trim() != expected {
            return Err(Error::other(
                "Commit parents changed. Review the local commit before pushing.",
            ));
        }
        self.send(repo, true, Command::output)
    }

    fn send(
        &self,
        repo: &Repository,
        after_commit: bool,
        transfer: impl FnOnce(&mut Command) -> Result<Output>,
    ) -> Result<String> {
        let id = self
            .selected_tip
            .as_ref()
            .or(repo.head.as_ref())
            .ok_or_else(|| Error::other("Create a commit before pushing."))?;
        let guard = Transfer::new(&repo.root, true)?;

        let target = format!("refs/heads/{}", self.branch);
        let remote = &self.remote.name;
        let label = self.label();
        self.routes.verify(repo, after_commit)?;
        self.verify_tracking(repo)?;
        let credential = self
            .connection
            .as_ref()
            .map(|account| account.authorize(self.remote.endpoint(), self.account.as_deref()))
            .transpose()?;
        let command = || {
            let mut cmd = guard.command(&repo.root, &self.remote, self.account.as_deref());
            if let Some(secret) = &credential
                && let Some(account) = &self.connection
            {
                secret.configure(&mut cmd, self.remote.endpoint(), account.login());
            }
            cmd
        };
        // A deleted or moved destination needs a fresh review even when Git
        // could fast-forward it. Never implicitly recreate a deleted branch.
        let check = || -> Result<Option<String>> {
            let out = command()
                .args(["ls-remote", "--refs", "--", remote, &target])
                .output()
                .map_err(crate::dependency::launch_error)?;
            if !out.status.success() {
                return Err(Error::other(format!(
                    "Cannot verify {label}. Check credentials, address and connection."
                )));
            }
            if out.stdout.is_empty() {
                return Ok(None);
            }
            let raw = String::from_utf8_lossy(&out.stdout);
            let (oid, reference) = raw
                .trim_end()
                .split_once('\t')
                .ok_or_else(|| Error::other("Unexpected remote response."))?;
            if reference != target
                || oid.len() != id.len()
                || !oid.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(Error::other(
                    "Ambiguous remote destination. Review it in Git.",
                ));
            }
            Ok(Some(oid.to_owned()))
        };
        let changed = || {
            Error::other(format!(
                "Push stopped · {label}. The server branch changed. Fetch and compare before pushing."
            ))
        };
        if check()? != self.observed {
            return Err(changed());
        }
        // A matching lease alone permits a rewrite. Prove a real fast-forward
        // between the two pinned objects first, ignoring legacy local grafts
        // as well as the replacement refs already disabled by git().
        if let Some(old) = &self.observed
            && old != id
            && !git(&repo.root)
                .args(["merge-base", "--is-ancestor", old, id])
                .output()
                .map_err(crate::dependency::launch_error)?
                .status
                .success()
        {
            return Err(Error::other(format!(
                "Push rejected · {label}. Could not verify a fast-forward. Fetch and compare the tips before retrying."
            )));
        }
        self.routes.verify(repo, after_commit)?;
        self.verify_tracking(repo)?;
        // Pin the reviewed server ID through publication. An empty expectation
        // requires a genuinely new branch, even if a concurrent fetch ran.
        let expected = self.observed.as_deref().unwrap_or_default();
        let out = transfer(command().args([
            "push",
            "--porcelain",
            "--no-follow-tags",
            "--recurse-submodules=no",
            &format!("--force-with-lease={target}:{expected}"),
            "--",
            remote,
            &format!("{id}:{target}"),
        ]))
        .map_err(crate::dependency::launch_error)?;
        let response = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<_> = response
            .lines()
            .filter(|line| {
                line.split('\t')
                    .nth(1)
                    .is_some_and(|field| field.ends_with(&format!(":{target}")))
            })
            .collect();
        let status = match lines.as_slice() {
            [line] => line.as_bytes().first().copied(),
            _ => None,
        };
        // Git reports an identical tip as up to date before checking a lease.
        // Do not accept another client's update or set an upstream for it.
        if status == Some(b'=') && expected != id {
            return Err(changed());
        }
        if status == Some(b'!') {
            return Err(Error::other(format!(
                "Push rejected · {label}. Fetch and compare the tips. Integrate incoming changes before retrying."
            )));
        }
        let outcome = if !out.status.success() || !matches!(status, Some(b' ' | b'*' | b'=')) {
            if check().ok().flatten().as_ref() != Some(id) {
                return Err(Error::other(format!(
                    "Push unconfirmed · {label}. Check access, fetch and compare before retrying."
                )));
            }
            "Remote tip verified"
        } else if status == Some(b'=') {
            "Already up to date"
        } else {
            "Pushed"
        };
        if self.selected_tip.is_none() && self.routes.tracking.unset() {
            let remember = || -> Result<()> {
                self.routes.verify(repo, after_commit)?;
                run(command().args([
                    "branch",
                    "--set-upstream-to",
                    &self.tracking(),
                    "--",
                    &self.local,
                ]))?;
                Ok(())
            };
            if remember().is_err() {
                return Err(Error::other(format!(
                    "{outcome} · {label}. Could not set the upstream. Refresh and check branch settings in Git."
                )));
            }
        }
        Ok(format!("{outcome} · {label}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_pins_the_server_ref_after_the_remote_probe() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let local = fixture.path();
        let remote = local.join("bare");
        let run_git = |root: &Path, args: &[&str]| -> Result<String> {
            let bytes = run(git(root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
                .args(args))?;
            Ok(String::from_utf8(bytes).unwrap().trim_end().to_owned())
        };
        run_git(local, &["init", "-b", "main"])?;
        run_git(local, &["init", "--bare", "-b", "trunk", "bare"])?;
        run_git(
            local,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        )?;
        let commit = |name| -> Result<String> {
            run_git(local, &["commit", "--allow-empty", "-m", name])?;
            run_git(local, &["rev-parse", "HEAD"])
        };
        let first = commit("base")?;
        run_git(local, &["push", "origin", "HEAD:trunk", "HEAD:moved"])?;
        let middle = commit("middle")?;
        let tip = commit("tip")?;
        run_git(local, &["push", "origin", "HEAD:backup"])?;
        let repo = Repository::open(local)?;
        let routes = Routes::read(&repo)?;
        // Every intervening commit is an ancestor of the proposed tip, or
        // that very tip. A plain non-forced push would accept all four cases.
        for (branch, new_tip) in [
            ("trunk", None),
            ("moved", Some(&middle)),
            ("new", Some(&first)),
            ("identical", Some(&tip)),
        ] {
            let dest = routes.destination(&repo, "origin", branch, None)?;
            let target = format!("refs/heads/{branch}");
            let mut attempted = false;
            let err = dest
                .send(&repo, false, |cmd| {
                    attempted = true;
                    match new_tip {
                        Some(oid) => run_git(&remote, &["update-ref", &target, oid])?,
                        None => run_git(&remote, &["update-ref", "-d", &target])?,
                    };
                    cmd.output()
                })
                .unwrap_err();
            assert!(
                attempted && err.to_string().contains("Fetch"),
                "{branch}: {err}"
            );
            assert_eq!(
                run_git(
                    &remote,
                    &["for-each-ref", "--format=%(objectname)", &target]
                )?,
                new_tip.map_or("", String::as_str)
            );
            assert_eq!(
                run_git(
                    local,
                    &["for-each-ref", "--format=%(upstream)", "refs/heads/main"]
                )?,
                ""
            );
        }
        Ok(())
    }

    #[test]
    fn https_login_hints_distinguish_git_credentials_from_connected_accounts() {
        for error in [
            "fatal: unable to get password from user",
            "fatal: could not read Username for 'https://private.invalid': terminal prompts disabled",
            "fatal: Authentication failed for 'https://private.invalid/team/repo.git/'",
            "fatal: unable to access 'https://private.invalid/': The requested URL returned error: 401",
        ] {
            let hint = fetch_hint(error.as_bytes(), false);
            assert!(hint.contains("Git credential helper"), "{hint}");
            let linked = fetch_hint(error.as_bytes(), true);
            assert!(linked.contains("linked account"), "{linked}");
        }
    }

    #[test]
    fn fetch_hints_keep_urls_and_server_text_private() {
        for (detail, expected) in [
            ("The requested URL returned error: 302", "Redirect"),
            ("The requested URL returned error: 403", "Access denied"),
            ("SSL certificate problem: self-signed certificate", "TLS"),
            (
                "server certificate verification failed. CAfile: private",
                "TLS",
            ),
            ("Could not resolve host: private.invalid", "Cannot reach"),
            ("The requested URL returned error: 503", "Check the remote"),
        ] {
            let error = format!(
                "remote: fatal: Authentication failed for private\nfatal: unable to access 'https://private.invalid/': {detail}\r\n"
            );
            let hint = fetch_hint(error.as_bytes(), false);
            assert!(hint.starts_with(expected), "{hint}");
            assert!(!hint.contains("private"));
        }
        let missing = b"fatal: repository 'https://private.invalid/repo.git/' not found";
        assert!(fetch_hint(missing, false).starts_with("Repository unavailable"));
        let banner = b"remote: fatal: Authentication failed for private\n\xff";
        assert_eq!(fetch_hint(banner, false), fetch_hint(b"", false));
    }
}
