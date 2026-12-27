use crate::{
    Commit, Repository,
    git::{git, run},
};
use std::{
    collections::HashMap,
    io::{Error, Read, Result},
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Debug, Clone)]
pub struct Change {
    pub status: char,
    pub path: PathBuf,
    pub from: Option<PathBuf>,
}

pub(super) fn path(bytes: &[u8]) -> Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        Ok(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        Ok(PathBuf::from(std::str::from_utf8(bytes).map_err(|_| {
            Error::other("A filename cannot be represented on this platform.")
        })?))
    }
}

/// Immutable snapshots for both the file list and its on-demand patches.
#[derive(Clone, Debug, Hash)]
pub struct Diff {
    base: Option<String>,
    tip: String,
}

impl Diff {
    pub fn between(base: &str, tip: &str) -> Self {
        Self {
            base: Some(base.into()),
            tip: tip.into(),
        }
    }

    pub fn for_commit(commit: &Commit, parent: usize) -> Result<Self> {
        if commit.parents.is_empty() && parent == 0 {
            return Ok(Self {
                base: None,
                tip: commit.id.clone(),
            });
        }
        let base = commit
            .parents
            .get(parent)
            .ok_or_else(|| Error::other("Missing parent."))?;
        Ok(Self::between(base, &commit.id))
    }

    fn comparison(&self, repo: &Repository, options: &[&str]) -> Command {
        let mut cmd = git(&repo.root);
        cmd.args([
            "diff-tree",
            "-r",
            "--no-commit-id",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--ignore-submodules=none",
            "-M",
        ]);
        if self.base.is_none() {
            cmd.arg("--root");
        }
        cmd.args(options)
            .arg("--end-of-options")
            .args(&self.base)
            .arg(&self.tip)
            .arg("--");
        cmd
    }

    pub fn changes(&self, repo: &Repository) -> Result<Vec<Change>> {
        let bytes = run(&mut self.comparison(repo, &["--name-status", "-z"]))?;
        let mut fields = bytes.split(|&b| b == 0);
        let mut changes = vec![];
        while let Some(status) = fields.next() {
            let Some(&status) = status.first() else { break };
            let mut next = || {
                path(
                    fields
                        .next()
                        .ok_or_else(|| Error::other("Incomplete file record."))?,
                )
            };
            let from = matches!(status, b'R' | b'C').then(&mut next).transpose()?;
            changes.push(Change {
                status: char::from(status),
                path: next()?,
                from,
            });
        }
        Ok(changes)
    }

    /// One count pass for the entire comparison. Keep this independent of
    /// the quick path list so a large patch cannot delay tree navigation.
    /// Binary files have no text counts. Renames use the destination path.
    pub fn line_counts(&self, repo: &Repository) -> Result<HashMap<PathBuf, Option<[usize; 2]>>> {
        let bytes = run(&mut self.comparison(repo, &["--numstat", "-z"]))?;
        let mut fields = bytes.split(|&b| b == 0);
        let mut counts = HashMap::new();
        let bad = || Error::other("Incomplete Git line counts.");
        while let Some(record) = fields.next().filter(|s| !s.is_empty()) {
            let mut chunks = record.splitn(3, |&b| b == b'\t');
            let a = chunks.next().ok_or_else(bad)?;
            let d = chunks.next().ok_or_else(bad)?;
            let mut raw = chunks.next().ok_or_else(bad)?;
            if raw.is_empty() {
                // -z gives a rename as an empty path followed by two
                // separate NUL-delimited names. Either can contain a tab.
                fields.next().filter(|p| !p.is_empty()).ok_or_else(bad)?;
                raw = fields.next().filter(|p| !p.is_empty()).ok_or_else(bad)?;
            }
            let entry = counts.entry(path(raw)?).or_insert(Some([0usize; 2]));
            if (a, d) == (b"-", b"-") {
                *entry = None;
            } else if let Some(totals) = entry {
                for (total, raw) in totals.iter_mut().zip([a, d]) {
                    let n = std::str::from_utf8(raw)
                        .map_err(|_| bad())?
                        .parse()
                        .map_err(|_| bad())?;
                    *total = total.checked_add(n).ok_or_else(bad)?;
                }
            }
        }
        Ok(counts)
    }

    pub fn patch(&self, repo: &Repository, file: &Change) -> Result<String> {
        const LIMIT: u64 = 512 * 1024;
        let mut cmd = self.comparison(repo, &["-p"]);
        cmd.args(&file.from).arg(&file.path);
        let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let mut data = vec![];
        let read = child
            .stdout
            .take()
            .unwrap()
            .take(LIMIT + 1)
            .read_to_end(&mut data);
        if read.is_err() || data.len() as u64 > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            read?;
            return Err(Error::other(
                "This patch exceeds the 512 KiB preview limit.",
            ));
        }
        if !child.wait()?.success() {
            return Err(Error::other(
                "Git could not read this patch. Try refreshing the repository.",
            ));
        }
        Ok(String::from_utf8_lossy(&data).into_owned())
    }
}

impl Repository {
    pub fn changes(&self, commit: &Commit, parent: usize) -> Result<Vec<Change>> {
        Diff::for_commit(commit, parent)?.changes(self)
    }

    pub fn patch(&self, commit: &Commit, parent: usize, file: &Change) -> Result<String> {
        Diff::for_commit(commit, parent)?.patch(self, file)
    }
}
