//! Snapshot and history reads use object IDs and literal repository paths.
//! The sole live name here is the reflog being listed. Recovery goes through
//! the normal branch operation with a pinned commit, never a reflog ordinal.
use crate::{
    Change, Diff, Repository,
    git::{git, run},
    inspect::{path, read},
};
use std::{
    io::{Error, Result},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

mod blame;
pub use blame::Attribution;

#[derive(Default, Debug, Clone)]
pub struct Filters {
    /// Inclusive UTC Unix timestamps, applied to commit dates.
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub path: Option<PathBuf>,
    pub patch: String,
}

impl Filters {
    pub(crate) fn configure(&self, command: &mut Command) -> Result<()> {
        if let (Some(a), Some(b)) = (self.since, self.until)
            && a > b
        {
            return Err(Error::other("The start date is after the end date."));
        }
        if let Some(t) = self.since {
            // Do not stop walking at the first out-of-order timestamp.
            command.arg(format!("--since-as-filter=@{t}"));
        }
        if let Some(t) = self.until {
            command.arg(format!("--until=@{t}"));
        }
        if !self.patch.is_empty() {
            if self.patch.contains(['\n', '\r', '\0']) {
                return Err(Error::other("Search one line of patch text at a time."));
            }
            // -G checks removed and added lines, including a move with no
            // net change in occurrence count. Quote the POSIX ERE operators.
            let mut pattern = String::from("-G");
            for ch in self.patch.chars() {
                if r"\.^$|?*+()[]{}".contains(ch) {
                    pattern.push('\\');
                }
                pattern.push(ch);
            }
            // Include merge resolutions using the same parent as file_diff.
            // -G needs diff generation, but the history stream is metadata only.
            command
                .args([
                    "--no-textconv",
                    "--no-ext-diff",
                    "--root",
                    "--diff-merges=first-parent",
                    "--no-patch",
                ])
                .arg(pattern);
        }
        Ok(())
    }
}

fn malformed() -> Error {
    Error::other("Incomplete Git history or tree record.")
}

fn object_id(bytes: &[u8]) -> Result<String> {
    if !matches!(bytes.len(), 40 | 64) || !bytes.iter().all(u8::is_ascii_hexdigit) {
        return Err(Error::other("Expected a complete Git object ID."));
    }
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

// -z produces a trailing delimiter and may include legitimate empty
// subjects. Only the final empty field is disposable.
fn fields(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut parts = bytes.split(|&b| b == 0);
    parts.next_back();
    parts
}

fn display(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[derive(Debug, Clone)]
pub struct TreeEntry {
    pub path: PathBuf,
    pub mode: String,
    pub id: String,
    /// Unknown for submodules and blobs missing from the local object store.
    pub size: Option<u64>,
}

impl TreeEntry {
    pub fn is_submodule(&self) -> bool {
        self.mode == "160000"
    }
}

fn entries(data: &[u8]) -> Result<Vec<TreeEntry>> {
    data.split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|record| {
            let tab = record
                .iter()
                .position(|&b| b == b'\t')
                .ok_or_else(malformed)?;
            let info = std::str::from_utf8(&record[..tab]).map_err(Error::other)?;
            let fields: Vec<_> = info.split_ascii_whitespace().collect();
            let [mode, kind, id, length] = fields[..] else {
                return Err(malformed());
            };
            Ok(TreeEntry {
                path: path(&record[tab + 1..])?,
                mode: mode.into(),
                id: object_id(id.as_bytes())?,
                // With lazy fetching disabled, ls-tree still knows the
                // path and object ID when a promised blob is unavailable.
                size: match (kind, length) {
                    ("blob", "BAD") | ("tree" | "commit", "-") => None,
                    ("blob", length) => Some(length.parse().map_err(Error::other)?),
                    _ => return Err(malformed()),
                },
            })
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct FileRevision {
    pub id: String,
    pub author: String,
    pub date: String,
    pub subject: String,
    pub change: Change,
}

#[derive(Debug, Default)]
pub struct FileHistory {
    pub revisions: Vec<FileRevision>,
    pub warning: Option<String>,
}

#[derive(Debug)]
pub struct LogEntry {
    pub id: String,
    pub selector: String,
    pub action: String,
    pub subject: String,
}

impl Repository {
    pub fn tracked_files(&self, id: &str) -> Result<Vec<TreeEntry>> {
        object_id(id.as_bytes())?;
        entries(&run(git(&self.root).args([
            "ls-tree",
            "-rlz",
            "--full-tree",
            id,
            "--",
        ]))?)
    }

    /// The size and ID come from the same immutable tree record. Never fetch
    /// unknown-length data or follow a submodule into another repository.
    pub fn snapshot_bytes(&self, id: &str, file: &Path) -> Result<Vec<u8>> {
        self.snapshot_bytes_with(id, file, run)
    }

    fn snapshot_bytes_with(
        &self,
        id: &str,
        file: &Path,
        run: impl Fn(&mut Command) -> Result<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        object_id(id.as_bytes())?;
        let data = run(git(&self.root).args(["ls-tree", "-lz", id, "--"]).arg(file))?;
        let list = entries(&data)?;
        let [entry] = list.as_slice() else {
            return Err(Error::other(
                "This file is absent from the selected commit.",
            ));
        };
        if entry.path.as_os_str() != file.as_os_str()
            || entry.is_submodule()
            || entry.mode == "040000"
        {
            return Err(Error::other("Only tracked blobs have a file preview."));
        }
        let Some(size) = entry.size else {
            return Err(Error::other(
                "This file is unavailable locally. Retrieve it in Git, then reopen Browse.",
            ));
        };
        if size > 12 * 1024 * 1024 {
            return Err(Error::other("This blob exceeds the 12 MiB preview limit."));
        }
        run(git(&self.root).args(["cat-file", "blob", &entry.id]))
    }

    /// Ask Git to follow the selected name backwards across renames.
    /// Carry each historical name through to snapshot and patch reads.
    pub fn file_history(&self, id: &str, file: &Path) -> Result<Vec<FileRevision>> {
        Ok(self.file_history_with_warning(id, file)?.revisions)
    }

    /// Keep confirmed changes visible when a hidden parent prevents us
    /// from verifying an older entry in the same file's history.
    pub fn file_history_with_warning(&self, id: &str, file: &Path) -> Result<FileHistory> {
        self.file_history_cancellable(id, file, &AtomicBool::new(false))
    }

    /// Cancel the entire walk, including any follow-up comparisons needed
    /// to recover the historical name. Never publish a partial page on cancel.
    pub fn file_history_cancellable(
        &self,
        id: &str,
        file: &Path,
        cancel: &AtomicBool,
    ) -> Result<FileHistory> {
        object_id(id.as_bytes())?;
        let mut result = FileHistory::default();
        let mut next = Some((id.to_owned(), file.to_owned()));
        while let Some((start, name)) = next {
            next = self.follow_file(&start, &name, &mut result, cancel)?;
        }
        read::active(cancel)?;
        if result.revisions.is_empty()
            && let Some(reason) = result.warning.take()
        {
            return Err(Error::other(reason));
        }
        Ok(result)
    }

    fn follow_file(
        &self,
        id: &str,
        file: &Path,
        result: &mut FileHistory,
        cancel: &AtomicBool,
    ) -> Result<Option<(String, PathBuf)>> {
        let data = read::run(
            git(&self.root)
                .args([
                    "log",
                    "--follow",
                    "--root",
                    "-M",
                    "--diff-merges=first-parent",
                    "--name-status",
                    "-z",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-notes",
                    "--no-show-signature",
                    "--encoding=UTF-8",
                    "--format=%x00%H%x00%P%x00%an%x00%cI%x00%s",
                    id,
                    "--",
                ])
                .arg(file),
            cancel,
        )?;
        let mut records = fields(&data).peekable();
        let mut selected = file.to_owned();
        while let Some(boundary) = records.next() {
            read::active(cancel)?;
            if !boundary.is_empty() {
                return Err(malformed());
            }
            let mut next = || records.next().ok_or_else(malformed);
            let id = object_id(next()?)?;
            let apparent_root = next()?.is_empty();
            let author = display(next()?);
            let date = display(next()?);
            let subject = display(next()?);
            // The empty field before each header delimits a variable number
            // of status records. A former directory may contribute many.
            let mut matching = None;
            let mut multiple = false;
            while let Some(raw) = records.next_if(|s| !s.is_empty()) {
                read::active(cancel)?;
                let status = *raw.trim_ascii_start().first().ok_or_else(malformed)?;
                let mut name = || path(records.next().ok_or_else(malformed)?);
                let from = matches!(status, b'R' | b'C').then(&mut name).transpose()?;
                let path = name()?;
                if path.as_os_str() == selected.as_os_str() {
                    matching = Some(Change {
                        status: char::from(status),
                        path,
                        from,
                    });
                } else {
                    multiple = true;
                }
            }
            let Some(mut change) = matching else { continue };
            if apparent_root
                && let Some(reason) =
                    crate::changes::root_blocker(&self.root, &id, |cmd| read::run(cmd, cancel))?
            {
                result.warning = Some(format!("File history skipped {}. {reason}", &id[..8]));
                continue;
            }
            // --follow can miss a rename when the old directory also
            // changed, or pair a former child with a same-content file.
            // Use the full comparison for those ambiguous transitions.
            let mut resume = None;
            if (multiple && change.status == 'A')
                || change
                    .from
                    .as_ref()
                    .is_some_and(|p| p.starts_with(&selected) || selected.starts_with(p))
            {
                let (diff, full) = self.file_diff_cancellable(&id, &selected, cancel)?;
                if full.from != change.from {
                    resume = diff.base.map(|parent| {
                        (
                            parent,
                            full.from.clone().unwrap_or_else(|| selected.clone()),
                        )
                    });
                }
                change = full;
            }
            if let Some(old) = &change.from {
                selected.clone_from(old);
            }
            result.revisions.push(FileRevision {
                id,
                author,
                date,
                subject,
                change,
            });
            if resume.is_some() {
                return Ok(resume);
            }
        }
        Ok(None)
    }

    /// A path-limited history walk can simplify parents. Always recover the
    /// original parent from the commit before displaying a selected patch.
    pub fn file_diff(&self, id: &str, file: &Path) -> Result<(Diff, Change)> {
        self.file_diff_cancellable(id, file, &AtomicBool::new(false))
    }

    fn file_diff_cancellable(
        &self,
        id: &str,
        file: &Path,
        cancel: &AtomicBool,
    ) -> Result<(Diff, Change)> {
        object_id(id.as_bytes())?;
        let parents = read::run(
            git(&self.root).args([
                "log",
                "-1",
                "--no-show-signature",
                "--no-notes",
                "--format=%P",
                id,
                "--",
            ]),
            cancel,
        )?;
        let range = Diff {
            base: parents
                .split(|b| b.is_ascii_whitespace())
                .next()
                .filter(|s| !s.is_empty())
                .map(object_id)
                .transpose()?,
            tip: id.into(),
        };
        let changes = range.changes_cancellable(self, cancel)?;
        let change = changes
            .iter()
            .find(|c| c.path.as_os_str() == file.as_os_str())
            .or_else(|| {
                // After a name is reused, --follow can show its earlier
                // rename away as a deletion. Open the full rename patch.
                changes.iter().find(|c| {
                    c.status == 'R'
                        && c.from
                            .as_ref()
                            .is_some_and(|p| p.as_os_str() == file.as_os_str())
                })
            })
            .cloned()
            .ok_or_else(|| Error::other("No change for this path against the first parent."))?;
        Ok((range, change))
    }

    pub fn head_reflog(&self) -> Result<Vec<LogEntry>> {
        if self.head.is_none() {
            return Ok(vec![]);
        }
        let bytes = run(git(&self.root).args([
            "log",
            "-g",
            "-z",
            "--date=iso-strict",
            "--no-show-signature",
            "--no-notes",
            "--encoding=UTF-8",
            "--format=%H%x00%gD%x00%gs%x00%s",
            "HEAD",
            "--",
        ]))?;
        let mut fields = fields(&bytes);
        let mut result = Vec::new();
        while let Some(oid) = fields.next() {
            let mut next = || fields.next().map(display).ok_or_else(malformed);
            result.push(LogEntry {
                id: object_id(oid)?,
                selector: next()?,
                action: next()?,
                subject: next()?,
            });
        }
        Ok(result)
    }
}

impl Diff {
    pub fn binary_sides(&self, repo: &Repository, file: &Change) -> [Option<Result<Vec<u8>>>; 2] {
        self.binary_sides_with(repo, file, run)
    }

    pub fn binary_sides_cancellable(
        &self,
        repo: &Repository,
        file: &Change,
        cancel: &AtomicBool,
    ) -> [Option<Result<Vec<u8>>>; 2] {
        self.binary_sides_with(repo, file, |cmd| read::run(cmd, cancel))
    }

    fn binary_sides_with(
        &self,
        repo: &Repository,
        file: &Change,
        run: impl Fn(&mut Command) -> Result<Vec<u8>>,
    ) -> [Option<Result<Vec<u8>>>; 2] {
        let before = self.base.as_ref().filter(|_| file.status != 'A').map(|id| {
            repo.snapshot_bytes_with(id, file.from.as_deref().unwrap_or(&file.path), &run)
        });
        let after =
            (file.status != 'D').then(|| repo.snapshot_bytes_with(&self.tip, &file.path, run));
        [before, after]
    }
}
