//! Resolve one path in a recognized Git operation. Saving never calls git add.
//! Keep the input object IDs and a hash of the approved bytes in the
//! worktree's private Git directory, so staging cannot erase the comparison.
use crate::{
    Repository, Transplant,
    git::{git, run},
    review::{GitOperation, git_path, operation_markers},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Error, Result, Write},
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

mod choice;
mod rename;
mod validation;
pub use choice::{ConflictChoice, FileConflict};
pub(crate) use rename::RenameCache;
pub use rename::RenameConflict;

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
    source: ResolutionSource,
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
    headings: Vec<String>,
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
        // Attributes may have changed since Git wrote the file. A matching
        // pair of boundaries at another width still marks a conflict even
        // after the separator was edited. Allow isolated quotes and headings.
        let mut opened = BTreeSet::new();
        let mut headings = self.headings.iter();
        let mut previous = "";
        for line in draft.lines() {
            let title = previous;
            previous = line;
            let Some((ch, width)) = marker(line) else {
                continue;
            };
            if width == self.marker_width {
                // Only retain the literal heading pairs seen outside the
                // conflict. An extra separator still blocks the save.
                if ch == b'=' && line.len() == width && headings.any(|known| known == title) {
                    continue;
                }
                return true;
            }
            if ch == b'<' {
                opened.insert(width);
            } else if ch == b'>' && opened.contains(&width) {
                return true;
            }
        }
        false
    }

    /// The worktree text can change during editing. Only reuse line choices
    /// and history when Git still describes exactly the same conflict.
    pub fn same_inputs(&self, other: &Self) -> bool {
        self.path == other.path
            && self.source == other.source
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

fn identity(repo: &Repository, dir: &Path, source: ResolutionSource) -> Result<(String, String)> {
    let operation = match source {
        ResolutionSource::Merge => "MERGE_HEAD",
        ResolutionSource::Replay | ResolutionSource::InteractiveRebase => "REBASE_HEAD",
        ResolutionSource::CherryPickSequence
        | ResolutionSource::Transplant(Transplant::CherryPick(_)) => "CHERRY_PICK_HEAD",
        ResolutionSource::Transplant(Transplant::Revert(_)) => "REVERT_HEAD",
        ResolutionSource::Transplant(Transplant::Squash) => "SQUASH_MSG",
        ResolutionSource::Stash => "LUXOGIT_STASH",
    };
    let path = dir.join(operation);
    let incoming = if source == ResolutionSource::Transplant(Transplant::Squash) {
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

/// The operation that can own saved conflict inputs, even when staging the
/// last result removed all unmerged paths from status.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolutionSource {
    Merge,
    Replay,
    InteractiveRebase,
    CherryPickSequence,
    Transplant(Transplant),
    Stash,
}

impl ResolutionSource {
    fn label(self) -> &'static str {
        match self {
            Self::Merge => "Merge",
            Self::Replay | Self::InteractiveRebase => "Rebase",
            Self::CherryPickSequence | Self::Transplant(Transplant::CherryPick(_)) => "Cherry-pick",
            Self::Transplant(Transplant::Squash) => "Squash merge",
            Self::Transplant(Transplant::Revert(_)) => "Revert",
            Self::Stash => "Stash",
        }
    }

    // Git removes its sequence directory on completion and abort, including
    // our inputs. Other operations retain the worktree-level record.
    fn record_file(self, dir: &Path) -> PathBuf {
        match self {
            Self::CherryPickSequence => dir.join("sequencer").join(RECORD),
            Self::InteractiveRebase => dir.join("rebase-merge").join(RECORD),
            _ => dir.join(RECORD),
        }
    }

    fn can_edit(self, repo: &Repository) -> Result<bool> {
        match self {
            Self::Replay => Ok(repo.replay_state()?.is_some()),
            Self::Stash => Ok(!run(git(&repo.root).args(["ls-files", "-u", "-z"]))?.is_empty()),
            _ => Ok(true),
        }
    }
}

fn owned_sequence(dir: &Path, sequence: &str) -> bool {
    // Saving a result writes into this directory. Reject symlinks and
    // Windows junctions in the sequence path as well as a linked marker.
    let marker = Path::new(sequence).join(crate::tools::SEQUENCE_MARKER);
    crate::file::checked(dir, &marker, false).is_ok_and(|meta| meta.is_some())
}

pub(crate) fn resolution_source(
    repo: &Repository,
    dir: &Path,
    active: &[GitOperation],
) -> Result<(Option<ResolutionSource>, Option<crate::transplant::Pending>)> {
    use GitOperation::*;
    let mut pending = None;
    let source = match active {
        [Merge] => Some(ResolutionSource::Merge),
        [Rebase, CherryPick] if matches!(repo.replay_state(), Ok(Some(state)) if state.empty_stop) => {
            Some(ResolutionSource::Replay)
        }
        [Rebase]
            if dir
                .join("rebase-merge")
                .join(crate::replay::MARKER)
                .try_exists()? =>
        {
            Some(ResolutionSource::Replay)
        }
        [Rebase] if owned_sequence(dir, "rebase-merge") && dir.join("REBASE_HEAD").is_file() => {
            Some(ResolutionSource::InteractiveRebase)
        }
        [CherryPick, Sequencer] if owned_sequence(dir, "sequencer") => {
            Some(ResolutionSource::CherryPickSequence)
        }
        [CherryPick | Revert | Squash] => {
            pending = crate::transplant::pending(repo)?;
            pending.as_ref().map(|p| ResolutionSource::Transplant(p.op))
        }
        [] if dir.join("LUXOGIT_STASH").try_exists()? => Some(ResolutionSource::Stash),
        _ => None,
    };
    Ok((source, pending))
}

fn operation(repo: &Repository, dir: &Path) -> Result<Option<ResolutionSource>> {
    let (source, _) = resolution_source(repo, dir, &operation_markers(dir)?)?;
    Ok(match source {
        Some(source) if !source.can_edit(repo)? => None,
        _ => source,
    })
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

fn records(dir: &Path, source: ResolutionSource, identity: &str) -> Result<Vec<Record>> {
    // A sequence paused in an older version may have a worktree-level
    // record. The identity still has to match this exact stop.
    let mut file = source.record_file(dir);
    if !file.try_exists()? {
        file = dir.join(RECORD);
    }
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

enum IndexVersion<'a> {
    Missing,
    Staged(&'a str),
    Conflict([String; 3]),
}

fn inputs(index: &[u8], path: &Path) -> Result<Option<[String; 3]>> {
    Ok(match index_version(index, path)? {
        IndexVersion::Conflict(ids) => Some(ids),
        IndexVersion::Missing | IndexVersion::Staged(_) => None,
    })
}

fn index_version<'a>(index: &'a [u8], path: &Path) -> Result<IndexVersion<'a>> {
    let mut ids = [String::new(), String::new(), String::new()];
    let mut staged = None;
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
        if parts.next().is_some() {
            return Err(invalid());
        }
        if stage == "0" {
            if staged.replace(id).is_some() {
                return Err(invalid());
            }
        } else {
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
            if !ids[slot].is_empty() {
                return Err(invalid());
            }
            ids[slot] = id.to_owned();
        }
    }
    match (staged, ids.iter().filter(|id| !id.is_empty()).count()) {
        (None, 0) => Ok(IndexVersion::Missing),
        (Some(id), 0) => Ok(IndexVersion::Staged(id)),
        (None, 2 | 3) => Ok(IndexVersion::Conflict(ids)),
        _ => Err(Error::other(
            "Ambiguous deletion or rename. Resolve externally.",
        )),
    }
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
// automatic changes elsewhere. Leave other widths intact for manual review.
fn initial_draft(disk: &str, width: usize, sides: [&str; 3]) -> Result<(String, Vec<String>)> {
    // A bare divider can be a Markdown underline. Check its exact preceding
    // title against the immutable inputs, independently of the filename.
    let mut titles = BTreeMap::new();
    for (side, text) in sides.into_iter().enumerate() {
        for (title, line) in text.lines().zip(text.lines().skip(1)) {
            if line.len() == width
                && line.bytes().all(|b| b == b'=')
                && !title.trim().is_empty()
                && marker(title).is_none()
            {
                titles.entry(title).or_insert([0; 3])[side] += 1;
            }
        }
    }
    let mut draft = String::new();
    let mut headings = Vec::new();
    let mut previous = "";
    let mut state = 0;
    for line in disk.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        let title = previous;
        previous = trimmed;
        let active = marker(trimmed).and_then(|(ch, n)| (n == width).then_some(ch));
        if active == Some(b'=')
            && trimmed.len() == width
            && let Some(counts) = titles.get_mut(title)
        {
            // Inside a conflict this could be either content or the separator.
            // Do not guess, even when a damaged block has no other divider.
            if state != 0 || counts[0] == 0 || counts[1] == 0 {
                return Err(Error::other(
                    "Ambiguous conflict separator. Resolve externally.",
                ));
            }
            counts[0] -= 1;
            counts[1] -= 1;
            headings.push(title.to_owned());
            draft.push_str(line);
            continue;
        }
        match (state, active) {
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
    Ok((draft, headings))
}

fn marker(line: &str) -> Option<(u8, usize)> {
    let bytes = line.as_bytes();
    let &ch @ (b'<' | b'|' | b'=' | b'>') = bytes.first()? else {
        return None;
    };
    let width = bytes.iter().take_while(|&&b| b == ch).count();
    matches!(bytes.get(width), None | Some(b' ')).then_some((ch, width))
}

fn manifest(
    dir: &Path,
    source: ResolutionSource,
    identity: &str,
    record: Record,
) -> Result<NamedTempFile> {
    let mut saved = records(dir, source, identity)?;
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
    fn conflict_labels(&self, source: ResolutionSource, tip: &str) -> Result<(String, String)> {
        let rebase = matches!(
            source,
            ResolutionSource::Replay | ResolutionSource::InteractiveRebase
        );
        let current = if rebase {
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
        let incoming = if rebase {
            format!("Commit being replayed · {}", &tip[..8])
        } else if matches!(source, ResolutionSource::Transplant(Transplant::Revert(_))) {
            format!("Before {}", &tip[..8])
        } else if matches!(
            source,
            ResolutionSource::CherryPickSequence
                | ResolutionSource::Transplant(Transplant::CherryPick(_))
        ) {
            format!("Cherry-pick {}", &tip[..8])
        } else if source == ResolutionSource::Stash {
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
                (Some(_), Some(_)) if source == ResolutionSource::Merge => {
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
        let (Some(source), _) = resolution_source(self, &dir, &operation_markers(&dir)?)? else {
            return Ok(vec![]);
        };
        // Avoid replay validation or an unmerged-index read just to find
        // there are no saved results.
        if (!source.record_file(&dir).try_exists()? && !dir.join(RECORD).try_exists()?)
            || !source.can_edit(self)?
        {
            return Ok(vec![]);
        }
        let (key, _) = identity(self, &dir, source)?;
        records(&dir, source, &key)
    }

    pub fn saved_resolutions(&self) -> Result<Vec<PathBuf>> {
        Ok(self.saved_records()?.into_iter().map(|r| r.path).collect())
    }

    /// Keep staged results available for editing, but never offer an
    /// externally modified conflict as a saved result ready to stage.
    pub fn reviewed_resolutions(&self, status: &crate::WorkingChanges) -> Result<ResolutionStatus> {
        if status.resolution_source.is_none() {
            return Ok(ResolutionStatus::default());
        }
        let records = self.saved_records()?;
        let mut results = ResolutionStatus::default();
        let valid = self.pending_results(&records, status)?;
        for record in records {
            if let Some(file) = status
                .file_status(&record.path)
                .filter(|f| f.unstaged.is_some())
            {
                if valid.contains_key(&record.path) {
                    results.pending.push(record.path.clone());
                } else if file.unmerged {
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
        self.resolution_for_stage(path, &RenameCache::default())
    }

    pub(crate) fn resolution_for_stage(
        &self,
        path: &Path,
        renames: &RenameCache,
    ) -> Result<Option<Saved>> {
        let dir = git_path(&self.root, &["--absolute-git-dir"])?;
        let Some(source) = operation(self, &dir)? else {
            return Ok(None);
        };
        let (key, _) = identity(self, &dir, source)?;
        let Some(record) = records(&dir, source, &key)?
            .into_iter()
            .find(|r| r.path == path)
        else {
            return Ok(None);
        };
        self.checked_resolution(&record, renames)
    }

    fn checked_resolution(&self, record: &Record, renames: &RenameCache) -> Result<Option<Saved>> {
        let path = &record.path;
        if let Some(selected) = record.rename()? {
            return self.saved_rename(record, &selected, renames).map(Some);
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
        let source = operation(self,&dir)?.ok_or_else(|| Error::other(
                "Resolve this operation externally. The editor only supports recognized Git operations."
            ))?;
        let (identity, tip) = identity(self, &dir, source)?;
        let index = stages(root, path)?;
        let live = inputs(&index, path)?;
        let saved = records(&dir, source, &identity)?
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
            choice::verify_paths(self, source, &tip, path, &ids)?;
        }
        let current = blob(root, &ids[1])?;
        let incoming = blob(root, &ids[2])?;
        let base = (!ids[0].is_empty())
            .then(|| blob(root, &ids[0]))
            .transpose()?;
        let disk = text(fs::read(checked_file(root, path)?)?)?;
        let marker_width = text_marker_width(root, path)?;
        let (draft, headings) = initial_draft(
            &disk,
            marker_width,
            [&current, &incoming, base.as_deref().unwrap_or_default()],
        )?;
        let progress = if source == ResolutionSource::Replay {
            self.replay_state()?.map(|s| (s.current, s.total))
        } else {
            None
        };
        let (current_name, incoming_name) = self.conflict_labels(source, &tip)?;
        Ok(Resolution {
            operation: source.label(),
            source,
            progress,
            current,
            incoming,
            base,
            draft,
            path: path.to_owned(),
            disk,
            marker_width,
            headings,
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
            resolution.source,
            &resolution.identity,
            Record {
                path: path.clone(),
                inputs: resolution.inputs.clone(),
                hash: hash(root, result.path())?,
            },
        )?;
        self.check_head()?;
        if operation(self, &dir)? != Some(resolution.source)
            || stages(root, path)? != resolution.index
            || text_marker_width(root, path)? != resolution.marker_width
            || identity(self, &dir, resolution.source)?.0 != resolution.identity
        {
            return Err(invalid());
        }
        if fs::read(checked_file(root, path)?)? != resolution.disk.as_bytes() {
            return Err(Error::other(
                "The file changed on disk. Choose Reload from disk to compare versions or Export draft to keep a copy.",
            ));
        }
        // An interrupted save cannot approve different bytes for staging.
        manifest
            .persist(resolution.source.record_file(&dir))
            .map_err(|e| e.error)?;
        result.persist(full).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_confirmed_underlines_outside_marker_blocks_are_literal() {
        let sides = ["Heading\n=====\n"; 3];
        let conflict = "<<<<< ours\ncurrent\n=====\nincoming\n>>>>> theirs\n";
        let file = format!("{conflict}Heading\r\n=====\r\n");
        let (draft, headings) = initial_draft(&file, 5, sides).unwrap();
        assert_eq!(draft, "current\nHeading\r\n=====\r\n");
        assert_eq!(headings, ["Heading"]);
        for damaged in [
            "Heading\n=====\nHeading\n=====\n",
            "Unrelated\n=====\n",
            "Heading\n===== label\n",
            "Heading\n=====\n<<<<< ours\ncurrent\n=====\nincoming\n",
            "<<<<< ours\nHeading\n=====\nincoming\n>>>>> theirs\n",
            "<<<<< ours\ncurrent\n||||| base\nHeading\n=====\nincoming\n>>>>> theirs\n",
            "<<<<< ours\ncurrent\n=====\nHeading\n=====\n>>>>> theirs\n",
        ] {
            assert!(initial_draft(damaged, 5, sides).is_err(), "{damaged}");
        }
    }

    #[test]
    fn older_sequence_records_only_apply_to_the_same_stop() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let source = ResolutionSource::CherryPickSequence;
        fs::create_dir(dir.join("sequencer")).unwrap();
        let id = "1".repeat(40);
        fs::write(
            dir.join(RECORD),
            format!("old stop\0readme\0{id}\0{id}\0{id}\0{id}\0"),
        )
        .unwrap();
        assert_eq!(records(dir, source, "old stop").unwrap().len(), 1);
        assert!(records(dir, source, "next stop").unwrap().is_empty());
        fs::write(source.record_file(dir), "next stop\0").unwrap();
        assert!(records(dir, source, "old stop").unwrap().is_empty());
    }

    #[test]
    fn only_a_matching_conflict_can_reuse_the_draft_history() {
        let sample = || Resolution {
            operation: "Merge",
            source: ResolutionSource::Merge,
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
            headings: Vec::new(),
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
