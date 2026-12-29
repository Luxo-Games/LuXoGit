//! Resolve one path in a merge, linear replay or conflicted stash apply. Saving never calls git add.
//! Keep the input object IDs and a hash of the approved bytes in the
//! worktree's private Git directory, so staging cannot erase the comparison.
use crate::{
    Repository,
    git::{git, run},
    review::{active_operations, git_path},
};
use std::{
    fs,
    io::{Error, Result, Write},
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

mod choice;
mod rename;
pub use choice::{ConflictChoice, FileConflict};
pub use rename::RenameConflict;
pub(crate) use rename::rename_groups;

pub(crate) enum Saved {
    Text,
    Blob(String),
    Deleted,
    Rename { removed: [PathBuf; 2], id: String },
}

const LIMIT: u64 = 512 * 1024;
const RECORD: &str = "LUXOGIT_RESOLUTIONS";

#[derive(Default, Eq, PartialEq)]
pub struct ResolutionStatus {
    /// Saved decisions that can be reopened, including staged versions with
    /// newer edits on disk. A stale unmerged file needs fresh resolution.
    pub saved: Vec<PathBuf>,
    /// Only unstaged results whose current bytes match the approved version.
    pub pending: Vec<PathBuf>,
}

#[derive(Debug)]
pub struct Resolution {
    pub operation: &'static str,
    pub progress: Option<(usize, usize)>,
    pub current: String,
    pub incoming: String,
    pub base: Option<String>,
    pub current_name: String,
    pub incoming_name: String,
    pub draft: String,
    path: PathBuf,
    disk: String,
    marker_width: usize,
    inputs: [String; 3],
    index: Vec<u8>,
    identity: String,
}

impl Resolution {
    /// Original worktree text, including conflict markers, for comparison only.
    pub fn disk_text(&self) -> &str {
        &self.disk
    }

    pub fn has_conflict_markers(&self, draft: &str) -> bool {
        draft
            .lines()
            .any(|line| marker(line, self.marker_width).is_some())
    }

    /// The worktree text can change during editing. Only reuse line choices
    /// and history when Git still describes exactly the same conflict.
    pub fn same_inputs(&self, other: &Self) -> bool {
        self.path == other.path
            && self.operation == other.operation
            && self.progress == other.progress
            && self.identity == other.identity
            && self.marker_width == other.marker_width
            && self.inputs == other.inputs
            && self.index == other.index
    }
}

fn oid(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}

fn invalid() -> Error {
    Error::other("The active merge or resolution record changed. Refresh Changes.")
}

fn identity(repo: &Repository, dir: &Path) -> Result<(String, String)> {
    let operation = if dir.join("MERGE_HEAD").try_exists()? {
        "MERGE_HEAD"
    } else if dir.join("CHERRY_PICK_HEAD").try_exists()? {
        "CHERRY_PICK_HEAD"
    } else if dir.join("REVERT_HEAD").try_exists()? {
        "REVERT_HEAD"
    } else if dir.join("SQUASH_MSG").try_exists()? {
        "SQUASH_MSG"
    } else if dir.join("rebase-merge").try_exists()? {
        "REBASE_HEAD"
    } else {
        "LUXOGIT_STASH"
    };
    let path = dir.join(operation);
    let incoming = if operation == "SQUASH_MSG" {
        crate::transplant::pending(repo)?.ok_or_else(invalid)?.id
    } else {
        fs::read_to_string(&path)?.trim_end().to_owned()
    };
    if !oid(&incoming) {
        return Err(invalid());
    }
    let started = path
        .metadata()?
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(Error::other)?
        .as_nanos();
    let head = repo.head.as_deref().ok_or_else(invalid)?;
    Ok((
        format!("v1 {operation} {head} {incoming} {started}"),
        incoming,
    ))
}

fn operation(repo: &Repository, dir: &Path) -> Result<Option<&'static str>> {
    if dir.join("MERGE_HEAD").try_exists()? {
        if active_operations(&repo.root)? == ["Merge in progress"] {
            return Ok(Some("Merge"));
        }
    } else if dir.join("rebase-merge").try_exists()?
        && (repo.replay_state()?.is_some()
            || (dir.join("rebase-merge/luxogit-sequence").is_file()
                && active_operations(&repo.root)? == ["Rebase in progress"]))
    {
        return Ok(Some("Rebase"));
    } else if dir.join("sequencer/luxogit-sequence").is_file()
        && active_operations(&repo.root)? == ["Cherry-pick in progress", "Sequencer in progress"]
    {
        return Ok(Some("Cherry-pick"));
    } else if (dir.join("CHERRY_PICK_HEAD").try_exists()?
        || dir.join("SQUASH_MSG").try_exists()?
        || dir.join("REVERT_HEAD").try_exists()?)
        && let Some(pending) = crate::transplant::pending(repo)?
    {
        let title = if pending.op == crate::Transplant::Squash {
            "Squash merge"
        } else if matches!(pending.op, crate::Transplant::Revert(_)) {
            "Revert"
        } else {
            "Cherry-pick"
        };
        if active_operations(&repo.root)? == [format!("{title} in progress")] {
            return Ok(Some(title));
        }
    } else if dir.join("LUXOGIT_STASH").try_exists()?
        && active_operations(&repo.root)?.is_empty()
        && !run(git(&repo.root).args(["ls-files", "-u", "-z"]))?.is_empty()
    {
        return Ok(Some("Stash"));
    }
    Ok(None)
}

struct Record {
    path: PathBuf,
    inputs: [String; 3],
    hash: String,
}

impl Record {
    fn rename(&self) -> Result<Option<rename::Selection>> {
        self.hash
            .strip_prefix('R')
            .map(|s| serde_json::from_str(s).map_err(|_| invalid()))
            .transpose()
    }
}

fn records(dir: &Path, identity: &str) -> Result<Vec<Record>> {
    let file = dir.join(RECORD);
    if !file.try_exists()? {
        return Ok(vec![]);
    }
    if !file.symlink_metadata()?.is_file() || file.metadata()?.len() > 8 * 1024 * 1024 {
        return Err(invalid());
    }
    let contents = fs::read_to_string(file)?;
    let mut fields = contents.split_terminator('\0');
    if fields.next() != Some(identity) {
        return Ok(vec![]);
    }
    let mut records = vec![];
    while let Some(path) = fields.next() {
        let mut next = || fields.next().map(str::to_owned).ok_or_else(invalid);
        let inputs = [next()?, next()?, next()?];
        let hash = next()?;
        let record = Record {
            path: path.into(),
            inputs,
            hash,
        };
        let Record { inputs, hash, .. } = &record;
        if inputs.iter().any(|id| !id.is_empty() && !oid(id))
            || inputs.iter().filter(|id| !id.is_empty()).count() < 2
            || !(oid(hash)
                || record.rename()?.is_some_and(|s| {
                    s.destination() == record.path && inputs.iter().all(|id| oid(id))
                })
                || (hash == "-" && inputs[1..].iter().any(String::is_empty))
                || hash
                    .strip_prefix('=')
                    .is_some_and(|id| oid(id) && inputs[1..].iter().any(|s| s == id)))
        {
            return Err(invalid());
        }
        records.push(record);
    }
    Ok(records)
}

fn hash(root: &Path, path: &Path) -> Result<String> {
    let bytes = run(git(root)
        .args(["hash-object", "--no-filters", "--"])
        .arg(path))?;
    let id = String::from_utf8(bytes)
        .map_err(Error::other)?
        .trim_end()
        .to_owned();
    if !oid(&id) {
        return Err(invalid());
    }
    Ok(id)
}

fn text(bytes: Vec<u8>) -> Result<String> {
    let s = String::from_utf8(bytes)
        .map_err(|_| Error::other("Unsupported encoding. Resolve this path externally."))?;
    if s.contains('\0') {
        return Err(Error::other(
            "Binary file. Compare the versions and resolve externally.",
        ));
    }
    Ok(s)
}

fn blob(root: &Path, id: &str) -> Result<String> {
    text(blob_bytes(root, id, LIMIT)?)
}

fn blob_size(root: &Path, id: &str) -> Result<u64> {
    let size = run(git(root).args(["cat-file", "-s", id]))?;
    String::from_utf8_lossy(&size)
        .trim()
        .parse::<u64>()
        .map_err(Error::other)
}

fn blob_bytes(root: &Path, id: &str, limit: u64) -> Result<Vec<u8>> {
    if blob_size(root, id)? > limit {
        return Err(Error::new(
            std::io::ErrorKind::FileTooLarge,
            "This file exceeds the editor size limit. Resolve it externally.",
        ));
    }
    run(git(root).args(["cat-file", "blob", id]))
}

// Never follow directory links, a symlink, or a Windows junction when
// replacing a result. The index record must also match this exact path.
fn checked_file(root: &Path, path: &Path) -> Result<PathBuf> {
    let (full, meta) = checked_path(root, path)?;
    if meta.is_none_or(|m| m.len() > LIMIT) {
        return Err(Error::other(
            "The editor requires a regular file up to 512 KiB.",
        ));
    }
    Ok(full)
}

fn checked_path(root: &Path, path: &Path) -> Result<(PathBuf, Option<fs::Metadata>)> {
    if path.to_str().is_none() || path.as_os_str().is_empty() {
        return Err(Error::other("This path cannot be edited as UTF-8."));
    }
    let mut full = root.to_path_buf();
    let mut parts = path.components().peekable();
    while let Some(component) = parts.next() {
        let Component::Normal(part) = component else {
            return Err(invalid());
        };
        if part.eq_ignore_ascii_case(".git") || part.to_string_lossy().contains(':') {
            return Err(invalid());
        }
        #[cfg(windows)]
        if part.to_string_lossy().ends_with([' ', '.']) || part.eq_ignore_ascii_case("git~1") {
            return Err(invalid());
        }
        full.push(part);
        let last = parts.peek().is_none();
        let meta = match full.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if last && e.kind() == std::io::ErrorKind::NotFound => return Ok((full, None)),
            Err(e) => return Err(e),
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(invalid());
            }
        }
        if meta.is_symlink() {
            return Err(Error::other("Resolve symbolic links externally."));
        }
        if last && meta.is_file() {
            return Ok((full, Some(meta)));
        }
        if last || !meta.is_dir() {
            return Err(invalid());
        }
    }
    Err(invalid())
}

fn stages(root: &Path, path: &Path) -> Result<Vec<u8>> {
    run(git(root)
        .args(["ls-files", "--stage", "-z", "--"])
        .arg(path))
}

fn inputs(index: &[u8], path: &Path) -> Result<Option<[String; 3]>> {
    let mut ids = [String::new(), String::new(), String::new()];
    let mut unmerged = false;
    let mut reviewed_mode = None;
    for entry in index.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let (info, raw) = std::str::from_utf8(entry)
            .map_err(Error::other)?
            .split_once('\t')
            .ok_or_else(invalid)?;
        let mut parts = info.split(' ');
        let mode = parts.next().ok_or_else(invalid)?;
        let id = parts.next().filter(|s| oid(s)).ok_or_else(invalid)?;
        let stage = parts.next().ok_or_else(invalid)?;
        if Path::new(raw) != path || !matches!(mode, "100644" | "100755") {
            return Err(Error::other(format!(
                "Unsupported path or mode {mode} at {raw}. Resolve externally."
            )));
        }
        if stage != "0" {
            if reviewed_mode
                .replace(mode)
                .is_some_and(|previous| previous != mode)
            {
                return Err(Error::other(
                    "The conflict includes a file mode change. Resolve the file and its executable bit externally.",
                ));
            }
            let slot = match stage {
                "1" => 0,
                "2" => 1,
                "3" => 2,
                _ => return Err(invalid()),
            };
            ids[slot] = id.to_owned();
            unmerged = true;
        }
    }
    if unmerged && ids.iter().filter(|id| !id.is_empty()).count() < 2 {
        return Err(Error::other(
            "Ambiguous deletion or rename. Resolve externally.",
        ));
    }
    Ok(unmerged.then_some(ids))
}

// A path marked binary can still contain only UTF-8 bytes. Honor its merge
// driver and use the same path-specific marker width as Git.
fn text_marker_width(root: &Path, path: &Path) -> Result<usize> {
    let attrs = run(git(root)
        .args(["check-attr", "-z", "merge", "conflict-marker-size", "--"])
        .arg(path))?;
    let mut values = attrs.split(|b| *b == 0).skip(2).step_by(3);
    if matches!(values.next().ok_or_else(invalid)?, b"unset" | b"binary") {
        return Err(Error::other("Git treats this file as binary."));
    }
    match values.next().ok_or_else(invalid)? {
        b"unspecified" | b"unset" => Ok(7),
        value => std::str::from_utf8(value)
            .ok()
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|&n| (1..=LIMIT as usize).contains(&n))
            .ok_or_else(|| {
                Error::other("Unsupported conflict-marker-size. Resolve this path externally.")
            }),
    }
}

// Start with the current side of each unresolved region, retaining Git's
// automatic changes elsewhere. A file without markers is an external edit.
fn initial_draft(disk: &str, width: usize) -> Result<String> {
    let mut draft = String::new();
    let mut state = 0;
    for line in disk.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        match (state, marker(trimmed, width)) {
            (0, Some(b'<')) => state = 1,
            (1, Some(b'|')) => state = 2,
            (1 | 2, Some(b'=')) => state = 3,
            (3, Some(b'>')) => state = 0,
            (_, Some(_)) => {
                return Err(Error::other(
                    "Unexpected conflict markers. Resolve externally.",
                ));
            }
            (0 | 1, None) => draft.push_str(line),
            _ => {}
        }
    }
    if state != 0 {
        return Err(Error::other(
            "Incomplete conflict markers. Resolve externally.",
        ));
    }
    Ok(draft)
}

fn marker(line: &str, width: usize) -> Option<u8> {
    let bytes = line.as_bytes();
    let &ch @ (b'<' | b'|' | b'=' | b'>') = bytes.first()? else {
        return None;
    };
    let label = bytes.get(width..)?;
    (bytes[..width].iter().all(|&b| b == ch) && (label.is_empty() || label.starts_with(b" ")))
        .then_some(ch)
}

fn manifest(dir: &Path, identity: &str, record: Record) -> Result<NamedTempFile> {
    let mut saved = records(dir, identity)?;
    if let Some(rename) = record.rename()? {
        saved.retain(|r| !rename.paths.contains(&r.path));
    } else {
        saved.retain(|r| r.path != record.path);
    }
    saved.push(record);
    let mut manifest = NamedTempFile::new_in(dir)?;
    write!(manifest, "{}\0", identity)?;
    for r in saved {
        write!(
            manifest,
            "{}\0{}\0{}\0",
            r.path.to_str().ok_or_else(invalid)?,
            r.inputs.join("\0"),
            r.hash
        )?;
    }
    manifest.as_file().sync_all()?;
    Ok(manifest)
}

impl Repository {
    fn conflict_labels(&self, operation: &str, tip: &str) -> Result<(String, String)> {
        let current = if operation == "Rebase" {
            format!(
                "Rebased so far · {}",
                &self.head.as_deref().ok_or_else(invalid)?[..8]
            )
        } else {
            self.branch
                .as_deref()
                .unwrap_or("HEAD")
                .trim_start_matches("refs/heads/")
                .to_owned()
        };
        let incoming = if operation == "Rebase" {
            format!("Commit being replayed · {}", &tip[..8])
        } else if operation == "Revert" {
            format!("Before {}", &tip[..8])
        } else if operation == "Cherry-pick" {
            format!("Cherry-pick {}", &tip[..8])
        } else if operation == "Stash" {
            format!("Stash {}", &tip[..8])
        } else {
            // A commit can have several names. Prefer the branch explicitly
            // named by our merge message, never an arbitrary first alias.
            let mut matching = self
                .refs
                .iter()
                .filter(|r| r.tip == tip && r.kind != crate::RefKind::Tag);
            let name = match (matching.next(), matching.next()) {
                (Some(single), None) => Some(single),
                (Some(_), Some(_)) if operation == "Merge" => {
                    let dir = git_path(&self.root, &["--absolute-git-dir"])?;
                    let message = fs::read_to_string(dir.join("MERGE_MSG")).unwrap_or_default();
                    self.refs.iter().find(|r| {
                        r.tip == tip
                            && r.kind != crate::RefKind::Tag
                            && message.lines().next()
                                == Some(format!("Merge {} into {current}", r.short()).as_str())
                    })
                }
                _ => None,
            };
            name.map(|r| r.short().to_owned())
                .unwrap_or_else(|| tip[..8].to_owned())
        };
        Ok((current, incoming))
    }

    fn saved_records(&self) -> Result<Vec<Record>> {
        let dir = git_path(&self.root, &["--absolute-git-dir"])?;
        if !dir.join(RECORD).try_exists()? || operation(self, &dir)?.is_none() {
            return Ok(vec![]);
        }
        let (key, _) = identity(self, &dir)?;
        records(&dir, &key)
    }

    pub fn saved_resolutions(&self) -> Result<Vec<PathBuf>> {
        Ok(self.saved_records()?.into_iter().map(|r| r.path).collect())
    }

    /// Keep staged results available for editing, but never offer an
    /// externally modified conflict as a saved result ready to stage.
    pub fn reviewed_resolutions(&self, status: &crate::WorkingChanges) -> Result<ResolutionStatus> {
        let unstaged: std::collections::HashMap<_, _> = status
            .files
            .iter()
            .filter(|f| f.unstaged.is_some())
            .map(|f| (&f.path, f.unmerged))
            .collect();
        let mut results = ResolutionStatus::default();
        for record in self.saved_records()? {
            if let Some(&unmerged) = unstaged.get(&record.path) {
                if matches!(self.checked_resolution(&record), Ok(Some(_))) {
                    results.pending.push(record.path.clone());
                } else if unmerged {
                    continue;
                }
            }
            results.saved.push(record.path);
        }
        Ok(results)
    }

    pub fn resolution_saved(&self, path: &Path) -> Result<bool> {
        Ok(self.resolution_state(path)?.is_some())
    }

    pub(crate) fn resolution_state(&self, path: &Path) -> Result<Option<Saved>> {
        let dir = git_path(&self.root, &["--absolute-git-dir"])?;
        if operation(self, &dir)?.is_none() {
            return Ok(None);
        }
        let (key, _) = identity(self, &dir)?;
        let Some(record) = records(&dir, &key)?.into_iter().find(|r| r.path == path) else {
            return Ok(None);
        };
        self.checked_resolution(&record)
    }

    fn checked_resolution(&self, record: &Record) -> Result<Option<Saved>> {
        let path = &record.path;
        if let Some(selected) = record.rename()? {
            return self.saved_rename(record, &selected).map(Some);
        }
        let index = stages(&self.root, path)?;
        let live = inputs(&index, path)?;
        if live.as_ref().is_some_and(|ids| ids != &record.inputs) {
            return Ok(None);
        }
        if record.hash == "-" {
            choice::attributes(&self.root, path)?;
            return Ok((checked_path(&self.root, path)?.1.is_none()
                && (live.is_some() || index.is_empty()))
            .then_some(Saved::Deleted));
        }
        if let Some(id) = record.hash.strip_prefix('=') {
            let present = checked_path(&self.root, path)?.1.is_some();
            let matches_index =
                live.is_some() || index.starts_with(format!("100644 {id} 0\t").as_bytes());
            if !present || !matches_index || hash(&self.root, path)? != id {
                return Ok(None);
            }
            choice::attributes(&self.root, path)?;
            choice::verify_clean(&self.root, path, &self.root.join(path), id)?;
            return Ok(Some(Saved::Blob(id.to_owned())));
        }
        checked_file(&self.root, path)?;
        Ok((hash(&self.root, path)? == record.hash).then_some(Saved::Text))
    }

    /// Read-only handoff for ambiguous renames, links, submodules and
    /// unknown working copies. Git quotes paths containing control bytes.
    pub fn unmerged_details(&self) -> Result<String> {
        use std::fmt::Write as _;
        let data =
            run(git(&self.root).args(["-c", "core.quotePath=false", "ls-files", "--unmerged"]))?;
        let mut output = String::new();
        let mut previous = "";
        for row in String::from_utf8_lossy(&data).lines() {
            let (entry, path) = row.split_once('\t').ok_or_else(invalid)?;
            let mut fields = entry.split_ascii_whitespace();
            let mode = fields.next().ok_or_else(invalid)?;
            let id = fields.next().filter(|s| oid(s)).ok_or_else(invalid)?;
            let stage = match fields.next() {
                Some("1") => "Base",
                Some("2") => "Current",
                Some("3") => "Incoming",
                _ => return Err(invalid()),
            };
            let kind = match mode {
                "100644" => "file",
                "100755" => "executable",
                "120000" => "symlink",
                "160000" => "submodule",
                _ => "other",
            };
            if path != previous {
                if !output.is_empty() {
                    output.push('\n');
                }
                writeln!(output, "{path}").unwrap();
                previous = path;
            }
            writeln!(output, "  {stage:<8} {mode}  {kind:<10}  {}", &id[..10]).unwrap();
        }
        Ok(output)
    }

    pub fn resolution(&self, path: &Path) -> Result<Resolution> {
        self.check_head()?;
        let root = &self.root;
        let dir = git_path(root, &["--absolute-git-dir"])?;
        let operation = operation(self,&dir)?.ok_or_else(|| Error::other(
                "Resolve this operation externally. The editor only supports recognized Git operations."
            ))?;
        let (identity, tip) = identity(self, &dir)?;
        let index = stages(root, path)?;
        let live = inputs(&index, path)?;
        let saved = records(&dir, &identity)?
            .into_iter()
            .find(|r| r.path == path);
        if saved.as_ref().is_some_and(|r| r.hash.starts_with('R')) {
            return Err(Error::other("Review the competing renames together."));
        }
        let ids = match (live, saved) {
            (Some(ids), None) => ids,
            (Some(ids), Some(saved)) if saved.inputs == ids => ids,
            (None, Some(saved)) => saved.inputs,
            _ => return Err(invalid()),
        };
        if ids[1].is_empty() || ids[2].is_empty() {
            return Err(Error::other("One side deleted this file."));
        }
        if ids[0].is_empty() {
            choice::verify_paths(self, operation, &tip, path, &ids)?;
        }
        let current = blob(root, &ids[1])?;
        let incoming = blob(root, &ids[2])?;
        let base = (!ids[0].is_empty())
            .then(|| blob(root, &ids[0]))
            .transpose()?;
        let disk = text(fs::read(checked_file(root, path)?)?)?;
        let marker_width = text_marker_width(root, path)?;
        let draft = initial_draft(&disk, marker_width)?;
        let progress = if operation == "Rebase" {
            self.replay_state()?.map(|s| (s.current, s.total))
        } else {
            None
        };
        let (current_name, incoming_name) = self.conflict_labels(operation, &tip)?;
        Ok(Resolution {
            operation,
            progress,
            current,
            incoming,
            base,
            draft,
            path: path.to_owned(),
            disk,
            marker_width,
            current_name,
            incoming_name,
            inputs: ids,
            index,
            identity,
        })
    }

    pub fn save_resolution(&self, resolution: &Resolution, draft: &str) -> Result<()> {
        if draft.len() as u64 > LIMIT
            || draft.contains('\0')
            || resolution.has_conflict_markers(draft)
        {
            return Err(Error::other(
                "Remove conflict markers and keep the result UTF-8 text up to 512 KiB.",
            ));
        }
        let root = &self.root;
        let path = &resolution.path;
        let dir = git_path(root, &["--absolute-git-dir"])?;
        let (_index, _lock) = crate::changes::lock_index(root)?;
        let full = checked_file(root, path)?;
        let mut result = NamedTempFile::new_in(full.parent().ok_or_else(invalid)?)?;
        result.write_all(draft.as_bytes())?;
        result
            .as_file()
            .set_permissions(full.metadata()?.permissions())?;
        result.as_file().sync_all()?;
        let manifest = manifest(
            &dir,
            &resolution.identity,
            Record {
                path: path.clone(),
                inputs: resolution.inputs.clone(),
                hash: hash(root, result.path())?,
            },
        )?;
        self.check_head()?;
        if operation(self, &dir)? != Some(resolution.operation)
            || stages(root, path)? != resolution.index
            || text_marker_width(root, path)? != resolution.marker_width
            || identity(self, &dir)?.0 != resolution.identity
        {
            return Err(invalid());
        }
        if fs::read(checked_file(root, path)?)? != resolution.disk.as_bytes() {
            return Err(Error::other(
                "The file changed on disk. Choose Reload from disk to compare versions or Export draft to keep a copy.",
            ));
        }
        // An interrupted save cannot approve different bytes for staging.
        manifest.persist(dir.join(RECORD)).map_err(|e| e.error)?;
        result.persist(full).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_matching_conflict_can_reuse_the_draft_history() {
        let sample = || Resolution {
            operation: "Merge",
            progress: None,
            current: "ours".into(),
            incoming: "theirs".into(),
            base: None,
            current_name: "main".into(),
            incoming_name: "share".into(),
            draft: "ours".into(),
            path: "a.txt".into(),
            disk: "first".into(),
            marker_width: 7,
            inputs: ["".into(), "a".into(), "b".into()],
            index: vec![1, 2],
            identity: "merge".into(),
        };
        let mut next = sample();
        next.disk = "external".into();
        next.draft = next.disk.clone();
        let initial = sample();
        assert_eq!(next.disk_text(), "external");
        assert!(initial.same_inputs(&next));
        next.index.clear();
        assert!(!initial.same_inputs(&next));
        next = sample();
        next.inputs.swap(1, 2);
        assert!(!initial.same_inputs(&next));
        next = sample();
        next.identity.push('2');
        assert!(!initial.same_inputs(&next));
        next = sample();
        next.path = "b.txt".into();
        assert!(!initial.same_inputs(&next));
    }
}
