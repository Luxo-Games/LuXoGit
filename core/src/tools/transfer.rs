use super::*;
use crate::{branch_admin::RemoteAccess, sync::Transfer};

const PAGE_SIZE: usize = 64;

pub struct DisplacedPage {
    /// Zero-based index of the page in the reviewed range.
    pub index: usize,
    pub pages: usize,
    pub total: usize,
    pub(super) summary: String,
}

fn tips(state: &State) -> Result<(&str, &str)> {
    std::str::from_utf8(&state.payload)
        .map_err(Error::other)?
        .split_once('\n')
        .ok_or_else(stale)
}

fn complete_history(root: &Path) -> Result<()> {
    // Git can stop at a shallow boundary and still report a successful walk.
    if read(root, &["rev-parse", "--is-shallow-repository"])? != "false" {
        return Err(invalid(
            "Force push needs complete history to list displaced commits. Run git fetch --unshallow and review again.",
        ));
    }
    Ok(())
}

// Count and page the same immutable graph. git() already disables replacement
// refs, but a legacy graft can also hide or substitute parents between reads.
fn displaced_history(root: &Path) -> Command {
    let mut cmd = git(root);
    cmd.env(
        "GIT_GRAFT_FILE",
        if cfg!(windows) { "NUL" } else { "/dev/null" },
    );
    cmd
}

impl Plan {
    pub fn displaced_page(&self) -> Option<&DisplacedPage> {
        self.displaced.as_ref()
    }

    /// Page locally over the two reviewed objects, never over moving ref names.
    /// Publication rechecks both tips, routes and count independently of this page.
    pub fn show_displaced_page(&mut self, index: usize) -> Result<()> {
        let total = self.state.displaced_count;
        let pages = total.div_ceil(PAGE_SIZE);
        if index >= pages {
            return Err(invalid("Choose an existing page of displaced commits."));
        }
        if self.displaced.is_some() {
            complete_history(&self.root)?;
        }
        let (source, expected) = tips(&self.state)?;
        let skip = index * PAGE_SIZE;
        let rows = (total - skip).min(PAGE_SIZE);
        // Bound both row count and subject width in Git. Keep a separate byte
        // ceiling for multibyte text and zero-width combining characters.
        let bytes = run_bounded(
            displaced_history(&self.root).args([
                "log",
                "--no-show-signature",
                "--no-notes",
                "--no-decorate",
                "--no-patch",
                "--no-color",
                "-z",
                "--format=%H %<(160,trunc)%s",
                &format!("--skip={skip}"),
                &format!("--max-count={rows}"),
                &format!("{source}..{expected}"),
                "--",
            ]),
            128 * 1024,
            "This page exceeds the preview limit. Review the displaced commits in Git.",
        )?;
        let mut summary = format!(
            "{}\n\nDisplaced commits {}–{} of {total} (long subjects shortened)",
            self.state.summary,
            skip + 1,
            skip + rows
        );
        let text = String::from_utf8_lossy(&bytes);
        let mut records = text.split_terminator('\0');
        for _ in 0..rows {
            let (id, subject) = records
                .next()
                .and_then(|row| row.split_once(' '))
                .ok_or_else(stale)?;
            if !oid(id) {
                return Err(stale());
            }
            summary.push('\n');
            summary.push_str(id);
            summary.push(' ');
            summary.push_str(&subject.trim_end().replace(char::is_control, " "));
        }
        if records.next().is_some() {
            return Err(stale());
        }
        self.displaced = Some(DisplacedPage {
            index,
            pages,
            total,
            summary,
        });
        Ok(())
    }
}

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
            complete_history(&repo.root)?;
            state.displaced_count = text(displaced_history(&repo.root).args([
                "rev-list",
                "--count",
                &format!("{source}..{expected}"),
                "--",
            ]))
            .map_err(|_| invalid("Fetch this remote before reviewing displaced commits."))?
            .parse()
            .map_err(|_| stale())?;
            if state.displaced_count == 0 {
                return Err(invalid("No commits would be displaced. Use normal Push."));
            }
            format!(
                "Replace server tip {expected}\nWith {} at {source}",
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
    let (id, expect) = tips(state)?;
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
