pub(crate) mod read;

use crate::{
    Commit, Repository,
    git::{git, run},
};
use std::{
    collections::HashMap,
    io::{Error, Result},
    path::PathBuf,
    process::Command,
    sync::atomic::AtomicBool,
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
    pub(crate) base: Option<String>,
    pub(crate) tip: String,
}

impl Diff {
    /// Use the same immutable endpoints as the patch, including the old name
    /// for a rename. Never read a similarly named working file.
    pub(crate) fn texts(
        &self,
        repo: &Repository,
        file: &Change,
        cancel: &AtomicBool,
    ) -> Result<[String; 2]> {
        let Some(base) = &self.base else {
            return Err(Error::other("No previous version."));
        };
        let before = file.from.as_ref().unwrap_or(&file.path);
        Ok([
            repo.commit_text_with(base, before, |cmd| read::run(cmd, cancel))?,
            repo.commit_text_with(&self.tip, &file.path, |cmd| read::run(cmd, cancel))?,
        ])
    }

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

    fn comparison(
        &self,
        repo: &Repository,
        options: &[&str],
        file: Option<&Change>,
        cancel: &AtomicBool,
    ) -> Result<Command> {
        let mut cmd = git(&repo.root);
        if file.is_some() {
            cmd.arg("--no-literal-pathspecs");
        }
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
            if let Some(reason) =
                crate::changes::root_blocker(&repo.root, &self.tip, |cmd| read::run(cmd, cancel))?
            {
                return Err(Error::other(reason));
            }
            cmd.arg("--root");
        }
        if let Some(change) = file {
            if change.status == 'R' {
                cmd.arg("--diff-filter=R");
            } else {
                cmd.arg("--no-renames");
            }
        }
        cmd.args(options)
            .arg("--end-of-options")
            .args(&self.base)
            .arg(&self.tip)
            .arg("--");
        if let Some(change) = file {
            // A literal path also matches its children on the side where
            // it was a directory. Keep only the selected rename endpoints.
            let paths = change.from.iter().chain([&change.path]);
            for name in paths.clone() {
                if paths
                    .clone()
                    .any(|other| other != name && other.starts_with(name))
                {
                    // For dir/b -> dir (or the reverse), excluding dir/
                    // would also drop dir/b. Force Git's full-path glob
                    // match by escaping the first byte and all metacharacters.
                    // Otherwise Git can pair dir with a sibling of dir/b.
                    let mut escaped = Vec::new();
                    for (i, &byte) in name.as_os_str().as_encoded_bytes().iter().enumerate() {
                        if i == 0 || matches!(byte, b'*' | b'?' | b'[' | b'\\') {
                            escaped.push(b'\\');
                        }
                        escaped.push(byte);
                    }
                    // Git also tries the pattern as a literal path. A name
                    // containing those extra backslashes is a different file.
                    let escaped = path(&escaped)?;
                    for magic in [":(top,glob)", ":(top,exclude,literal)"] {
                        let mut spec = std::ffi::OsString::from(magic);
                        spec.push(&escaped);
                        cmd.arg(spec);
                    }
                    continue;
                }
                let mut include = std::ffi::OsString::from(":(top,literal)");
                include.push(name);
                cmd.arg(include);
                let mut exclude = std::ffi::OsString::from(":(top,exclude,literal)");
                exclude.push(name);
                exclude.push("/");
                cmd.arg(exclude);
            }
        }
        Ok(cmd)
    }

    pub fn changes(&self, repo: &Repository) -> Result<Vec<Change>> {
        let cancel = AtomicBool::new(false);
        let bytes = run(&mut self.comparison(repo, &["--name-status", "-z"], None, &cancel)?)?;
        Self::parse_changes(&bytes, &cancel)
    }

    pub fn changes_cancellable(
        &self,
        repo: &Repository,
        cancel: &AtomicBool,
    ) -> Result<Vec<Change>> {
        let bytes = read::run(
            &mut self.comparison(repo, &["--name-status", "-z"], None, cancel)?,
            cancel,
        )?;
        Self::parse_changes(&bytes, cancel)
    }

    fn parse_changes(bytes: &[u8], cancel: &AtomicBool) -> Result<Vec<Change>> {
        let mut fields = bytes.split(|&b| b == 0);
        let mut changes = vec![];
        while let Some(status) = fields.next() {
            read::active(cancel)?;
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
        self.line_counts_cancellable(repo, &AtomicBool::new(false))
    }

    pub fn line_counts_cancellable(
        &self,
        repo: &Repository,
        cancel: &AtomicBool,
    ) -> Result<HashMap<PathBuf, Option<[usize; 2]>>> {
        let bytes = read::run(
            &mut self.comparison(repo, &["--numstat", "-z"], None, cancel)?,
            cancel,
        )?;
        let mut fields = bytes.split(|&b| b == 0);
        let mut counts = HashMap::new();
        let bad = || Error::other("Incomplete Git line counts.");
        while let Some(record) = fields.next().filter(|s| !s.is_empty()) {
            read::active(cancel)?;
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

    /// Ask Git whether this patch is binary rather than parsing a localized
    /// "Binary files differ" diagnostic. Only a selected binary path needs a
    /// second query, which reads its size from the tree without opening it.
    pub fn inspect_patch(&self, repo: &Repository, file: &Change) -> Result<(String, Option<u64>)> {
        self.inspect_patch_cancellable(repo, file, &AtomicBool::new(false))
    }

    pub fn inspect_patch_cancellable(
        &self,
        repo: &Repository,
        file: &Change,
        cancel: &AtomicBool,
    ) -> Result<(String, Option<u64>)> {
        let mut cmd = self.comparison(repo, &["--numstat", "-p"], Some(file), cancel)?;
        let mut data = read::preview(&mut cmd, "patch", cancel)?;
        let Some((stats, _)) = data.split_once("\n\n") else {
            return Ok((data, None));
        };
        let binary = stats.lines().any(|line| line.starts_with("-\t-\t"));
        let header = stats.len() + 2;
        data.drain(..header);
        if !binary {
            return Ok((data, None));
        }
        let revision = if file.status == 'D' {
            self.base.as_ref()
        } else {
            Some(&self.tip)
        }
        .ok_or_else(|| Error::other("Missing binary revision."))?;
        let record = read::run(
            git(&repo.root)
                .args(["ls-tree", "-l", "-z", "--end-of-options", revision, "--"])
                .arg(&file.path),
            cancel,
        )?;
        let size = record
            .split(|&b| b == b'\t')
            .next()
            .and_then(|entry| std::str::from_utf8(entry).ok())
            .and_then(|entry| entry.split_ascii_whitespace().nth(3))
            .and_then(|n| n.parse().ok());
        Ok((data, size))
    }

    pub fn patch(&self, repo: &Repository, file: &Change) -> Result<String> {
        let cancel = AtomicBool::new(false);
        let mut cmd = self.comparison(repo, &["-p"], Some(file), &cancel)?;
        read::preview(&mut cmd, "patch", &cancel)
    }
}

impl Repository {
    /// Read only the selected message, keeping descriptions out of history pages.
    pub fn commit_description(&self, id: &str) -> Result<String> {
        self.commit_description_cancellable(id, &AtomicBool::new(false))
    }

    pub fn commit_description_cancellable(&self, id: &str, cancel: &AtomicBool) -> Result<String> {
        if !matches!(id.len(), 40 | 64) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::other("Expected a complete commit ID."));
        }
        let mut cmd = git(&self.root);
        cmd.args([
            "log",
            "-1",
            "--no-patch",
            "--no-show-signature",
            "--no-notes",
            "--encoding=UTF-8",
            "--format=%b",
            "--end-of-options",
            id,
            "--",
        ]);
        let mut body = read::preview(&mut cmd, "commit message", cancel)?;
        body.truncate(body.trim_end_matches(['\r', '\n']).len());
        Ok(body)
    }

    pub fn changes(&self, commit: &Commit, parent: usize) -> Result<Vec<Change>> {
        Diff::for_commit(commit, parent)?.changes(self)
    }

    pub fn patch(&self, commit: &Commit, parent: usize, file: &Change) -> Result<String> {
        Diff::for_commit(commit, parent)?.patch(self, file)
    }
}
