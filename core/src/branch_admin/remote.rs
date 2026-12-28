//! Server deletion uses an exact lease. Pruning never issues a push or a
//! fetch: it conditionally removes only the reviewed tracking refs.
use crate::{
    Ref, RefKind, Repository,
    git::git,
    hosting::Connection,
    sync::{Remote, Routes, Transfer, valid_branch},
};
use std::{
    collections::HashMap,
    io::{Error, Result, Seek, Write},
    process::{Command, Stdio},
};

#[derive(Clone, PartialEq, Eq)]
pub struct RemoteAccess {
    routes: Routes,
    remote: Remote,
    account: Option<String>,
    connection: Option<Connection>,
}

impl RemoteAccess {
    pub fn new(
        routes: &Routes,
        name: &str,
        account: Option<String>,
        connection: Option<Connection>,
    ) -> Result<Self> {
        let remote = routes
            .remote(name)
            .ok_or_else(|| Error::other("Choose a remote."))?;
        if routes.remotes.iter().any(|r| {
            r.name.starts_with(&format!("{name}/")) || name.starts_with(&format!("{}/", r.name))
        }) {
            return Err(Error::other(
                "Overlapping remote branch namespaces. Review the mappings in Git.",
            ));
        }
        if account.as_ref().is_some_and(|s| {
            s.is_empty()
                || !s
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        }) {
            return Err(Error::other("Choose a valid hosting account."));
        }
        Ok(Self {
            routes: routes.clone(),
            remote: remote.clone(),
            account,
            connection,
        })
    }

    fn branch<'a>(&self, repo: &Repository, tracking: &'a Ref) -> Result<&'a str> {
        if tracking.kind == RefKind::Remote
            && repo.refs.iter().any(|r| {
                r.kind == RefKind::Remote && r.name == tracking.name && r.tip == tracking.tip
            })
            && let Some(branch) = tracking
                .name
                .strip_prefix(&format!("refs/remotes/{}/", self.remote.name))
            && valid_branch(branch)
        {
            return Ok(branch);
        }
        Err(Error::other("Choose a tracking branch of this remote."))
    }

    pub(crate) fn command(&self, repo: &Repository, guard: &Transfer) -> Result<Command> {
        self.routes.verify(repo, false)?;
        let mut cmd = guard.command(&repo.root, &self.remote, self.account.as_deref());
        if let Some(identity) = &self.connection {
            let credential = identity.authorize(self.remote.endpoint(), self.account.as_deref())?;
            self.routes.verify(repo, false)?;
            credential.configure(&mut cmd, self.remote.endpoint(), identity.login());
        }
        Ok(cmd)
    }

    fn heads(&self, repo: &Repository, guard: &Transfer) -> Result<HashMap<String, String>> {
        let out = self
            .command(repo, guard)?
            .args(["ls-remote", "--refs", "--heads", "--", &self.remote.name])
            .output()?;
        if !out.status.success() {
            return Err(Error::other(format!(
                "Could not verify {}. Check access and connection. No tracking records were removed.",
                self.remote.name
            )));
        }
        let invalid = || Error::other("Incomplete or ambiguous response from the remote.");
        let mut heads = HashMap::new();
        for line in std::str::from_utf8(&out.stdout)
            .map_err(|_| invalid())?
            .lines()
        {
            let (id, name) = line.split_once("\trefs/heads/").ok_or_else(invalid)?;
            if !matches!(id.len(), 40 | 64)
                || !id.bytes().all(|b| b.is_ascii_hexdigit())
                || name.is_empty()
                || heads.insert(name.to_owned(), id.to_owned()).is_some()
            {
                return Err(invalid());
            }
        }
        Ok(heads)
    }

    pub fn preview_prune(&self, repo: &Repository) -> Result<Vec<Ref>> {
        let guard = crate::hooks::preview(|| Transfer::new(&repo.root, false))?;
        let heads = self.heads(repo, &guard)?;
        let prefix = format!("refs/remotes/{}/", self.remote.name);
        Ok(repo
            .refs
            .iter()
            .filter(|r| {
                r.kind == RefKind::Remote
                    && r.name
                        .strip_prefix(&prefix)
                        .is_some_and(|name| valid_branch(name) && !heads.contains_key(name))
            })
            .cloned()
            .collect())
    }

    pub fn prune(&self, repo: &Repository, selected: &[Ref]) -> Result<()> {
        let guard = Transfer::new(&repo.root, false)?;
        let heads = self.heads(repo, &guard)?;
        for r in selected {
            if heads.contains_key(self.branch(repo, r)?) {
                return Err(Error::other(format!(
                    "{} is present on the server. Review again.",
                    r.short()
                )));
            }
        }
        self.remove_records(repo, &guard, selected)
    }

    fn remove_records(&self, repo: &Repository, guard: &Transfer, selected: &[Ref]) -> Result<()> {
        let mut input = tempfile::tempfile()?;
        for r in selected {
            self.branch(repo, r)?;
            writeln!(input, "delete {} {}", r.name, r.tip)?;
        }
        input.rewind()?;
        self.routes.verify(repo, false)?;
        let out = guard
            .command(&repo.root, &self.remote, None)
            .args(["update-ref", "--no-deref", "--stdin"])
            .stdin(Stdio::from(input))
            .output()?;
        if !out.status.success() {
            return Err(Error::other(
                "A tracking record changed or is locked. Refresh and review before pruning.",
            ));
        }
        Ok(())
    }

    pub fn delete_remote(&self, repo: &Repository, tracking: &Ref) -> Result<()> {
        let name = self.branch(repo, tracking)?;
        let target = format!("refs/heads/{name}");
        let guard = Transfer::new(&repo.root, true)?;
        if self.heads(repo, &guard)?.get(name) != Some(&tracking.tip) {
            return Err(Error::other(format!(
                "{} changed on the server. Fetch and review again.",
                tracking.short()
            )));
        }
        let mut cmd = self.command(repo, &guard)?;
        let current = git(&repo.root)
            .args([
                "for-each-ref",
                "--format=%(objectname)%(symref)",
                "--",
                &tracking.name,
            ])
            .output()?;
        if !current.status.success() || current.stdout != format!("{}\n", tracking.tip).as_bytes() {
            return Err(super::changed(tracking));
        }
        // Git 2.56 also updates tracking refs for pushes by URL. Keep the push
        // separate from the conditional local deletion in remove_records.
        let destination = guard.untracked_push_remote(&mut cmd, &self.remote);
        let out = cmd
            .args([
                "push",
                "--porcelain",
                "--no-follow-tags",
                "--recurse-submodules=no",
                &format!("--force-with-lease={target}:{}", tracking.tip),
                "--",
                &destination,
                &format!(":{target}"),
            ])
            .output()?;
        let response = String::from_utf8_lossy(&out.stdout);
        if response.lines().any(|line| line.starts_with("!\t")) {
            return Err(Error::other(
                "Remote deletion rejected. Check branch protection, access and the latest tip.",
            ));
        }
        if !out.status.success()
            || !response
                .lines()
                .any(|s| s.starts_with(&format!("-\t:{target}\t")))
        {
            match self.heads(repo, &guard) {
                Ok(heads) if !heads.contains_key(name) => (),
                Ok(_) => {
                    return Err(Error::other(
                        "The server branch remains. Check access, branch protection and its current tip.",
                    ));
                }
                Err(_) => {
                    return Err(Error::other(
                        "Deletion unconfirmed. Verify the server branch before trying again.",
                    ));
                }
            }
        }
        self.remove_records(repo, &guard, std::slice::from_ref(tracking))
            .map_err(|e| Error::other(format!("Server branch removed. {e}")))
    }
}
