//! Git's path-limited stash can still include unrelated staged blobs.
//! Start both saved trees at HEAD and keep the real index locked until the
//! stash is durable and only the selected working files have been restored.
use super::*;
use crate::stash::{Review, guard};
use std::collections::BTreeSet;

fn names<'a>(files: impl Iterator<Item = &'a WorkingFile>) -> Vec<u8> {
    let mut names = Vec::new();
    for file in files {
        names.extend_from_slice(file.path.as_os_str().as_encoded_bytes());
        names.push(0);
    }
    names
}

fn entries<'a>(
    cmd: &mut Command,
    files: impl Iterator<Item = (&'a WorkingFile, Option<&'a Entry>)>,
    head: &str,
) -> Result<()> {
    let mut data = Vec::new();
    for (file, entry) in files {
        if let Some(entry) = entry {
            write!(data, "{} {}\t", entry.mode, entry.id)?;
        } else {
            write!(data, "0 {}\t", "0".repeat(head.len()))?;
        }
        data.extend_from_slice(file.path.as_os_str().as_encoded_bytes());
        data.push(0);
    }
    if !data.is_empty() {
        run(cmd
            .args(["update-index", "-z", "--index-info"])
            .stdin(input(&data)?))?;
    }
    Ok(())
}

fn oid(cmd: &mut Command) -> Result<String> {
    let id = String::from_utf8(run(cmd)?).map_err(Error::other)?;
    let id = id.trim();
    if !matches!(id.len(), 40 | 64) || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(stale());
    }
    Ok(id.into())
}

impl Review {
    pub fn save_selected(&self, repo: &Repository, message: &str, paths: &[PathBuf]) -> Result<()> {
        let root = &repo.root;
        let head = repo.head.as_deref().ok_or_else(stale)?;
        let selected = paths
            .iter()
            .map(|p| p.as_os_str().as_encoded_bytes())
            .collect::<BTreeSet<_>>();
        let files = self
            .changes
            .files
            .iter()
            .filter(|f| selected.contains(f.path.as_os_str().as_encoded_bytes()))
            .collect::<Vec<_>>();
        if files.is_empty() || files.len() != paths.len() {
            return Err(Error::other("Choose distinct changed files to stash."));
        }
        let guard = guard(repo, paths, None)?;
        if guard.has_hook("post-index-change") {
            return Err(Error::other(
                "Stash selected files in Git when a post-index-change hook can modify the index.",
            ));
        }
        let index = Index::new(root, guard)?;
        repo.check_changes(&self.changes)?;
        // Status may report a staged edit but hide newer working bytes. Check
        // the locked index before we build a stash or force a checkout.
        for record in run(index.command(root).args(["ls-files", "-v", "-z"]))?.split(|&b| b == 0) {
            let flag = match record.first() {
                Some(b'h') => "assume-unchanged",
                Some(b'S') => "skip-worktree",
                Some(b's') => "assume-unchanged and skip-worktree",
                _ => continue,
            };
            let name = record.get(2..).ok_or_else(stale)?;
            if selected.contains(name) {
                return Err(Error::other(format!(
                    "Git can hide edits to {}. Clear {flag} in Git and review the file again before stashing it.",
                    path(name)?.display()
                )));
            }
        }
        let paths = self
            .changes
            .files
            .iter()
            .map(|f| f.path.as_path())
            .collect::<BTreeSet<_>>();
        for file in &files {
            let regular = |mode: &str| matches!(mode, "100644" | "100755");
            let overlaps = file.path.ancestors().skip(1).any(|p| paths.contains(p))
                || paths
                    .range(file.path.as_path()..)
                    .nth(1)
                    .is_some_and(|p| p.starts_with(&file.path));
            if file
                .head
                .iter()
                .chain(&file.index)
                .any(|e| !regular(&e.mode))
                || (!regular(&file.work_mode) && file.work_mode != "000000")
                || (file.unstaged == Some('?') && file.staged.is_some())
                || file.unstaged == Some('A')
                || self
                    .versions
                    .get(&file.path)
                    .is_none_or(|v| v.is_none() != (file.work_mode == "000000"))
                || overlaps
            {
                return Err(Error::other(format!(
                    "Cannot isolate {}. Choose writable regular files without overlapping paths, intent-to-add entries or replacements of staged deletions.",
                    file.path.display()
                )));
            }
        }

        let scratch = || {
            let mut cmd = index.command(root);
            cmd.env("GIT_INDEX_FILE", index.work.path().join("stash"));
            cmd
        };
        let commit = |tree: &str, parents: &[&str], subject: &str| {
            let mut cmd = scratch();
            cmd.args(["commit-tree", tree]);
            for parent in parents {
                cmd.args(["-p", parent]);
            }
            oid(cmd.args(["-m", subject]))
        };
        let snapshot = |paths: &[u8]| {
            if !paths.is_empty() {
                run(scratch()
                    .args(["update-index", "--add", "--remove", "-z", "--stdin"])
                    .stdin(input(paths)?))?;
            }
            oid(scratch().arg("write-tree"))
        };
        let branch = repo
            .branch
            .as_deref()
            .and_then(|b| b.strip_prefix("refs/heads/"))
            .unwrap_or("(no branch)");
        let message = if message.trim().is_empty() {
            format!("WIP on {branch}: {} selected files", files.len())
        } else {
            format!("On {branch}: {}", message.trim())
        };
        let staged = || files.iter().copied().filter(|f| f.staged.is_some());
        run(scratch().args(["read-tree", head]))?;
        entries(
            &mut scratch(),
            staged().map(|f| (f, f.index.as_ref())),
            head,
        )?;
        let saved_index = commit(&snapshot(&[])?, &[head], &format!("index on {branch}"))?;
        let work = names(
            files
                .iter()
                .copied()
                .filter(|f| f.unstaged.is_some_and(|s| s != '?')),
        );
        let tree = snapshot(&work)?;
        let untracked = names(files.iter().copied().filter(|f| f.unstaged == Some('?')));
        let mut parents = vec![head, &saved_index];
        let extra;
        if !untracked.is_empty() {
            run(scratch().args(["read-tree", "--empty"]))?;
            extra = commit(
                &snapshot(&untracked)?,
                &[],
                &format!("untracked files on {branch}"),
            )?;
            parents.push(&extra);
        }
        let saved = commit(&tree, &parents, &message)?;

        // Prepare the final real-index replacement before publishing anything.
        entries(
            &mut index.command(root),
            staged().map(|f| (f, f.head.as_ref())),
            head,
        )?;
        self.verify(repo)?;
        run(index
            .guard
            .command(root)
            .args(["stash", "store", "-m", &message, &saved]))?;
        let cleanup = || -> Result<()> {
            if repo.stashes()?.first().is_none_or(|e| e.id() != saved) {
                return Err(stale());
            }
            repo.check_changes(&self.changes)?;
            for file in &files {
                if disk_version(root, &file.path)? != self.versions[&file.path] {
                    return Err(stale());
                }
            }
            let restore = names(files.iter().copied().filter(|f| f.head.is_some()));
            if !restore.is_empty() {
                run(index
                    .command(root)
                    .args(["checkout-index", "--force", "--index", "-z", "--stdin"])
                    .stdin(input(&restore)?))?;
            }
            for file in files
                .iter()
                .filter(|f| f.head.is_none() && self.versions[&f.path].is_some())
            {
                if disk_version(root, &file.path)? != self.versions[&file.path] {
                    return Err(stale());
                }
                fs::remove_file(root.join(&file.path))?;
            }
            index.install()
        };
        cleanup().map_err(|e| {
            Error::other(format!(
                "Stash saved. Check the remaining files and index before retrying. {e}"
            ))
        })
    }
}
