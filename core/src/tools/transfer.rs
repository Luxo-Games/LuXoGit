use super::*;
use crate::{branch_admin::RemoteAccess, sync::Transfer};

fn names(repo: &Repository, target: &Target) -> Result<(String, String)> {
    let root = &repo.root;
    Ok(match target {
        Target::PushTag(tag) => {
            let name = reference(root, "tags", tag)?;
            let id = read(root, &["show-ref", "--verify", "--hash", &name])?;
            (name, id)
        }
        Target::DeleteTag(tag) => (reference(root, "tags", tag)?, String::new()),
        Target::ForceBranch(branch) => {
            if repo.branch.is_none() {
                return Err(invalid("Check out a local branch to publish."));
            }
            (
                reference(root, "heads", branch)?,
                repo.head.clone().ok_or_else(stale)?,
            )
        }
    })
}

impl Access {
    pub(super) fn routes(&self, repo: &Repository) -> Result<Routes> {
        let routes = Routes::read(repo)?;
        if routes
            .remote(&self.name)
            .is_none_or(|r| r.endpoint() != self.endpoint)
        {
            return Err(stale());
        }
        Ok(routes)
    }

    fn command(&self, repo: &Repository, routes: &Routes, guard: &Transfer) -> Result<Command> {
        RemoteAccess::new(
            routes,
            &self.name,
            self.user.clone(),
            self.connection.clone(),
        )?
        .command(repo, guard)
    }
}

pub(super) fn review(
    repo: &Repository,
    access: &Access,
    target: &Target,
    state: &mut State,
) -> Result<String> {
    let routes = access.routes(repo)?;
    let guard = crate::hooks::preview(|| Transfer::new(&repo.root, true))?;
    let (name, source) = names(repo, target)?;
    let out = access
        .command(repo, &routes, &guard)?
        .args(["ls-remote", "--refs", "--", &access.name, &name])
        .output()?;
    if !out.status.success() {
        return Err(invalid(
            "Cannot verify the remote. Check the destination and account.",
        ));
    }
    let line = std::str::from_utf8(&out.stdout)
        .map_err(Error::other)?
        .trim_end();
    let expected = if line.is_empty() {
        ""
    } else {
        let (id, remote) = line.split_once('\t').ok_or_else(stale)?;
        if remote != name || !oid(id) {
            return Err(stale());
        }
        id
    };
    let desc = match target {
        Target::PushTag(_) => {
            if !expected.is_empty() {
                return Err(invalid("This tag already exists on the server."));
            }
            format!("Publish one tag at {source}")
        }
        Target::DeleteTag(_) => {
            if expected.is_empty() {
                return Err(invalid("The server has no such tag."));
            }
            format!("Remove only the server tag at {expected}")
        }
        Target::ForceBranch(_) => {
            if expected.is_empty() {
                return Err(invalid("Use normal Push to create a branch."));
            }
            // Both sides of the subtraction must be complete. Git can stop
            // at a shallow boundary and still report a successful walk.
            if read(&repo.root, &["rev-parse", "--is-shallow-repository"])? != "false" {
                return Err(invalid(
                    "Force push needs complete history to list displaced commits. Run git fetch --unshallow and review again.",
                ));
            }
            let displaced = read(
                &repo.root,
                &[
                    "log",
                    "--no-show-signature",
                    "--no-notes",
                    "--format=%H %s",
                    &format!("{source}..{expected}"),
                    "--",
                ],
            )
            .map_err(|_| invalid("Fetch this remote before reviewing displaced commits."))?;
            if displaced.is_empty() {
                return Err(invalid("No commits would be displaced. Use normal Push."));
            }
            format!(
                "Replace server tip {expected}\nWith {} at {source}\n\nDisplaced commits\n{displaced}",
                repo.branch.as_deref().ok_or_else(stale)?
            )
        }
    };
    state.routes = Some(routes);
    state.payload = format!("{source}\n{expected}").into_bytes();
    Ok(format!(
        "{}   {}\n{}   {}\n{desc}",
        access.name,
        access.endpoint,
        name,
        access.user.as_deref().unwrap_or("Git credentials")
    ))
}

pub(super) fn publish(
    repo: &Repository,
    access: &Access,
    target: &Target,
    plan: &Plan,
) -> Result<String> {
    let guard = Transfer::new(&repo.root, true)?;
    plan.recheck(repo)?;
    let state = &plan.state;
    let (name, current) = names(repo, target)?;
    let (id, expect) = std::str::from_utf8(&state.payload)
        .map_err(Error::other)?
        .split_once('\n')
        .ok_or_else(stale)?;
    if current != id {
        return Err(stale());
    }
    let mut cmd = access.command(repo, state.routes.as_ref().ok_or_else(stale)?, &guard)?;
    let output = cmd
        .args([
            "push",
            "--porcelain",
            "--no-follow-tags",
            "--recurse-submodules=no",
            &format!("--force-with-lease={name}:{expect}"),
            "--",
            &access.name,
            &format!("{id}:{name}"),
        ])
        .output()?;
    if !output.status.success() {
        return Err(invalid(
            "Update rejected or unconfirmed. Verify the server tip and permissions before reviewing again.",
        ));
    }
    Ok(format!("Updated {name} on {}.", access.name))
}
