//! Resolve one UTF-8 path in a merge, linear replay or conflicted stash apply. Saving never calls git add.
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

const LIMIT: u64 = 512 * 1024;
const RECORD: &str = "LUXOGIT_RESOLUTIONS";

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
    inputs: [String; 3],
    index: Vec<u8>,
    identity: String,
}

impl Resolution {
    /// Original worktree text, including conflict markers, for comparison only.
    pub fn disk_text(&self) -> &str {
        &self.disk
    }

    /// The worktree text can change during editing. Only reuse line choices
    /// and history when Git still describes exactly the same conflict.
    pub fn same_inputs(&self, other: &Self) -> bool {
        self.path == other.path
            && self.operation == other.operation
            && self.progress == other.progress
            && self.identity == other.identity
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
    } else if dir.join("rebase-merge").try_exists()? && repo.replay_state()?.is_some() {
        return Ok(Some("Rebase"));
    } else if (dir.join("CHERRY_PICK_HEAD").try_exists()? || dir.join("SQUASH_MSG").try_exists()?)
        && let Some(pending) = crate::transplant::pending(repo)?
    {
        let title = if pending.op == crate::Transplant::Squash {
            "Squash merge"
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
        if (!inputs[0].is_empty() && !oid(&inputs[0]))
            || !oid(&inputs[1])
            || !oid(&inputs[2])
            || !oid(&hash)
        {
            return Err(invalid());
        }
        records.push(Record {
            path: path.into(),
            inputs,
            hash,
        });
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
    let size = run(git(root).args(["cat-file", "-s", id]))?;
    if String::from_utf8_lossy(&size)
        .trim()
        .parse::<u64>()
        .map_err(Error::other)?
        > LIMIT
    {
        return Err(Error::other(
            "This file is larger than 512 KiB. Resolve it externally.",
        ));
    }
    text(run(git(root).args(["cat-file", "blob", id]))?)
}

// Never follow directory links, a symlink, or a Windows junction when
// replacing a result. The index record must also match this exact path.
fn checked_file(root: &Path, path: &Path) -> Result<PathBuf> {
    if path.to_str().is_none() {
        return Err(Error::other("This path cannot be edited as UTF-8."));
    }
    let mut full = root.to_path_buf();
    for component in path.components() {
        let Component::Normal(part) = component else {
            return Err(invalid());
        };
        if part.eq_ignore_ascii_case(".git") || part.to_string_lossy().contains(':') {
            return Err(invalid());
        }
        full.push(part);
        let meta = full.symlink_metadata()?;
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
    }
    let meta = full.symlink_metadata()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err(Error::other(
            "The editor requires a regular file up to 512 KiB.",
        ));
    }
    Ok(full)
}

fn stages(root: &Path, path: &Path) -> Result<Vec<u8>> {
    run(git(root)
        .args(["ls-files", "--stage", "-z", "--"])
        .arg(path))
}

fn inputs(index: &[u8], path: &Path) -> Result<Option<[String; 3]>> {
    let mut ids = [String::new(), String::new(), String::new()];
    let mut unmerged = false;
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
    if unmerged && (ids[1].is_empty() || ids[2].is_empty()) {
        let missing = if ids[1].is_empty() {
            "Current"
        } else {
            "Incoming"
        };
        return Err(Error::other(format!(
            "{missing} file absent. Review the deletion or rename and resolve externally."
        )));
    }
    Ok(unmerged.then_some(ids))
}

// Start with the current side of each unresolved region, retaining Git's
// automatic changes elsewhere. A file without markers is an external edit.
fn initial_draft(disk: &str) -> Result<String> {
    let mut draft = String::new();
    let mut state = 0;
    for line in disk.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        match state {
            0 if trimmed.starts_with("<<<<<<< ") => state = 1,
            1 if trimmed.starts_with("||||||| ") => state = 2,
            1 | 2 if trimmed == "=======" => state = 3,
            3 if trimmed.starts_with(">>>>>>> ") => state = 0,
            _ if marker(trimmed) => {
                return Err(Error::other(
                    "Unexpected conflict markers. Resolve externally.",
                ));
            }
            0 | 1 => draft.push_str(line),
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

fn marker(line: &str) -> bool {
    ["<<<<<<<", "|||||||", "=======", ">>>>>>>"]
        .iter()
        .any(|prefix| line.starts_with(prefix))
}

impl Repository {
    pub fn saved_resolutions(&self) -> Result<Vec<PathBuf>> {
        let dir = git_path(&self.root, &["--absolute-git-dir"])?;
        if !dir.join(RECORD).try_exists()? || operation(self, &dir)?.is_none() {
            return Ok(vec![]);
        }
        let (key, _) = identity(self, &dir)?;
        Ok(records(&dir, &key)?.into_iter().map(|r| r.path).collect())
    }

    pub fn resolution_saved(&self, path: &Path) -> Result<bool> {
        let dir = git_path(&self.root, &["--absolute-git-dir"])?;
        if operation(self, &dir)?.is_none() {
            return Ok(false);
        }
        let (key, _) = identity(self, &dir)?;
        let Some(record) = records(&dir, &key)?.into_iter().find(|r| r.path == path) else {
            return Ok(false);
        };
        checked_file(&self.root, path)?;
        if let Some(ids) = inputs(&stages(&self.root, path)?, path)?
            && ids != record.inputs
        {
            return Ok(false);
        }
        Ok(hash(&self.root, path)? == record.hash)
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
        let ids = match (live, saved) {
            (Some(ids), None) => ids,
            (Some(ids), Some(saved)) if saved.inputs == ids => ids,
            (None, Some(saved)) => saved.inputs,
            _ => return Err(invalid()),
        };
        let current = blob(root, &ids[1])?;
        let incoming = blob(root, &ids[2])?;
        let base = (!ids[0].is_empty())
            .then(|| blob(root, &ids[0]))
            .transpose()?;
        let disk = text(fs::read(checked_file(root, path)?)?)?;
        let draft = initial_draft(&disk)?;
        let progress = if operation == "Rebase" {
            self.replay_state()?.map(|s| (s.current, s.total))
        } else {
            None
        };
        Ok(Resolution {
            operation,
            progress,
            current,
            incoming,
            base,
            draft,
            path: path.to_owned(),
            disk,
            current_name: if operation == "Rebase" {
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
            },
            incoming_name: if operation == "Rebase" {
                format!("Commit being replayed · {}", &tip[..8])
            } else if operation == "Cherry-pick" {
                format!("Cherry-pick {}", &tip[..8])
            } else if operation == "Stash" {
                format!("Stash {}", &tip[..8])
            } else {
                self.refs
                    .iter()
                    .find(|r| r.tip == tip)
                    .map(|r| r.short().to_owned())
                    .unwrap_or_else(|| tip[..8].to_owned())
            },
            inputs: ids,
            index,
            identity,
        })
    }

    pub fn save_resolution(&self, resolution: &Resolution, draft: &str) -> Result<()> {
        if draft.len() as u64 > LIMIT || draft.contains('\0') || draft.lines().any(marker) {
            return Err(Error::other(
                "Remove conflict markers and keep the result UTF-8 text up to 512 KiB.",
            ));
        }
        let root = &self.root;
        let path = &resolution.path;
        let dir = git_path(root, &["--absolute-git-dir"])?;
        let full = checked_file(root, path)?;
        let mut result = NamedTempFile::new_in(full.parent().ok_or_else(invalid)?)?;
        result.write_all(draft.as_bytes())?;
        result
            .as_file()
            .set_permissions(full.metadata()?.permissions())?;
        result.as_file().sync_all()?;
        let mut saved = records(&dir, &resolution.identity)?;
        saved.retain(|r| r.path != *path);
        saved.push(Record {
            path: path.clone(),
            inputs: resolution.inputs.clone(),
            hash: hash(root, result.path())?,
        });
        let mut manifest = NamedTempFile::new_in(&dir)?;
        write!(manifest, "{}\0", resolution.identity)?;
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
        self.check_head()?;
        if operation(self, &dir)? != Some(resolution.operation)
            || stages(root, path)? != resolution.index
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
