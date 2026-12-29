//! Exact whole-file resolutions. A missing input is not the same as a
//! zero-byte blob, and an unmerged entry alone cannot prove a deletion.
use super::*;

pub(super) const FILE_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ConflictChoice {
    Current,
    Incoming,
}

#[derive(Debug)]
pub struct FileConflict {
    pub operation: &'static str,
    pub current_name: String,
    pub incoming_name: String,
    root: PathBuf,
    path: PathBuf,
    identity: String,
    index: Vec<u8>,
    inputs: [String; 3],
    versions: [Option<Vec<u8>>; 2],
    disk: Option<Vec<u8>>,
    saved: Option<String>,
}

impl FileConflict {
    pub fn version(&self, choice: ConflictChoice) -> Option<(&str, &[u8])> {
        let i = usize::from(choice == ConflictChoice::Incoming);
        Some((&self.inputs[i + 1], self.versions[i].as_deref()?))
    }

    pub fn matches_disk(&self, choice: ConflictChoice) -> bool {
        self.version(choice).map(|(_, data)| data) == self.disk.as_deref()
    }

    pub fn base(&self) -> Option<&str> {
        (!self.inputs[0].is_empty()).then_some(&self.inputs[0])
    }
}

fn ambiguous() -> Error {
    Error::other(
        "The original paths or file modes differ. Resolve possible renames, links or mode changes externally.",
    )
}

// Prove that all stages refer to this same ordinary file in the three
// trees. In particular Git can put the old base at a renamed destination.
pub(super) fn verify_paths(
    repo: &Repository,
    op: &str,
    incoming: &str,
    path: &Path,
    ids: &[String; 3],
) -> Result<()> {
    let head = repo.head.as_deref().ok_or_else(invalid)?;
    let root = &repo.root;
    let base = if matches!(op, "Merge" | "Squash merge") {
        let raw = run(git(root).args(["merge-base", "--all", head, incoming]))?;
        String::from_utf8(raw)
            .map_err(Error::other)?
            .trim()
            .to_owned()
    } else {
        let raw = run(git(root).args(["rev-list", "--parents", "-1", incoming, "--"]))?;
        let line = std::str::from_utf8(&raw).map_err(Error::other)?;
        let mut words = line.split_whitespace();
        if words.next() != Some(incoming) {
            return Err(ambiguous());
        }
        let parent = words.next().ok_or_else(ambiguous)?;
        if op != "Stash" && words.next().is_some() {
            return Err(ambiguous());
        }
        parent.to_owned()
    };
    if !oid(&base) {
        return Err(ambiguous());
    }
    for (tree, id) in [base.as_str(), head, incoming].into_iter().zip(ids) {
        let entry = run(git(root).args(["ls-tree", "-z", tree, "--"]).arg(path))?;
        let expected = if id.is_empty() {
            String::new()
        } else {
            format!(
                "100644 blob {id}\t{}\0",
                path.to_str().ok_or_else(ambiguous)?
            )
        };
        if entry != expected.as_bytes() {
            return Err(ambiguous());
        }
    }
    if ids.iter().any(String::is_empty) {
        for tip in [head, incoming] {
            let raw = run(git(root).args([
                "diff-tree",
                "-r",
                "--no-commit-id",
                "-z",
                "--name-status",
                "--no-ext-diff",
                "--no-textconv",
                "--find-renames",
                "--diff-filter=R",
                &base,
                tip,
                "--",
            ]))?;
            if raw
                .split(|b| *b == 0)
                .any(|s| s == path.as_os_str().as_encoded_bytes())
            {
                return Err(ambiguous());
            }
        }
    }
    Ok(())
}

pub(super) fn read_disk(root: &Path, path: &Path) -> Result<Option<Vec<u8>>> {
    let (full, meta) = checked_path(root, path)?;
    let Some(meta) = meta else { return Ok(None) };
    if meta.len() > FILE_LIMIT {
        return Err(Error::other(
            "Whole-file choices support regular files up to 8 MiB.",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 != 0 {
            return Err(ambiguous());
        }
    }
    Ok(Some(fs::read(full)?))
}

pub(super) fn attributes(root: &Path, path: &Path) -> Result<()> {
    let raw = run(git(root)
        .args([
            "check-attr",
            "-z",
            "filter",
            "working-tree-encoding",
            "ident",
            "eol",
            "text",
            "--",
        ])
        .arg(path))?;
    let attrs = raw
        .split(|b| *b == 0)
        .skip(2)
        .step_by(3)
        .collect::<Vec<_>>();
    if attrs.len() != 5
        || attrs
            .iter()
            .any(|value| !matches!(*value, b"unspecified" | b"unset"))
    {
        return Err(Error::other(
            "Git transforms this path on checkout. Resolve it externally to preserve its bytes.",
        ));
    }
    Ok(())
}

// core.autocrlf can still be active without a text attribute. Never stage
// a blob that Git would silently rewrite for this working file.
pub(super) fn verify_clean(root: &Path, path: &Path, source: &Path, id: &str) -> Result<()> {
    let clean = run(git(root)
        .args(crate::review::filter_overrides(root)?)
        .args(["hash-object", "--path"])
        .arg(path)
        .arg("--stdin")
        .stdin(fs::File::open(source)?))?;
    if clean.trim_ascii() != id.as_bytes() {
        return Err(Error::other(
            "Git would convert the selected file. Resolve its line endings externally.",
        ));
    }
    Ok(())
}

fn changed() -> Error {
    Error::other("The working file has changed. LuXoGit left the working copy untouched.")
}

impl Repository {
    pub fn file_conflict(&self, path: &Path) -> Result<FileConflict> {
        self.check_head()?;
        let root = &self.root;
        let dir = git_path(root, &["--absolute-git-dir"])?;
        let operation = operation(self, &dir)?.ok_or_else(invalid)?;
        let (identity, tip) = identity(self, &dir)?;
        let index = stages(root, path)?;
        let live = inputs(&index, path)?;
        let saved = records(&dir, &identity)?
            .into_iter()
            .find(|r| r.path == path);
        if let Some(record) = &saved
            && !matches!(record.hash.as_bytes().first(), Some(b'=' | b'-'))
        {
            return Err(changed());
        }
        let ids = match (live, &saved) {
            (Some(ids), None) => ids,
            (Some(ids), Some(record)) if record.inputs == ids => ids,
            (None, Some(record)) => record.inputs.clone(),
            _ => return Err(invalid()),
        };
        if index
            .split(|b| *b == 0)
            .any(|row| !row.is_empty() && !row.starts_with(b"100644 "))
        {
            return Err(ambiguous());
        }
        verify_paths(self, operation, &tip, path, &ids)?;
        attributes(root, path)?;
        let read = |side: &str, id: &str| {
            (!id.is_empty())
                .then(|| blob_bytes(root, id, FILE_LIMIT))
                .transpose()
                .map_err(|error| {
                    if error.kind() == std::io::ErrorKind::FileTooLarge {
                        Error::new(error.kind(), format!("{side} preview unavailable. This version exceeds the 8 MiB whole-file limit. Resolve it externally."))
                    } else {
                        error
                    }
                })
        };
        let versions = [read("Current", &ids[1])?, read("Incoming", &ids[2])?];
        let disk = read_disk(root, path)?;
        if let Some(record) = &saved {
            if !self.resolution_saved(path)? {
                return Err(changed());
            }
            if record.hash == "-" && disk.is_some() {
                return Err(changed());
            }
        } else if disk.is_none() || !versions.contains(&disk) {
            return Err(changed());
        }
        let (current_name, incoming_name) = self.conflict_labels(operation, &tip)?;
        Ok(FileConflict {
            operation,
            current_name,
            incoming_name,
            root: root.clone(),
            path: path.into(),
            identity,
            index,
            inputs: ids,
            versions,
            disk,
            saved: saved.map(|r| r.hash),
        })
    }

    pub fn save_file_conflict(&self, input: &FileConflict, side: ConflictChoice) -> Result<()> {
        let root = &self.root;
        let path = &input.path;
        if *root != input.root {
            return Err(invalid());
        }
        let dir = git_path(root, &["--absolute-git-dir"])?;
        let (_index, _lock) = crate::changes::lock_index(root)?;
        let (full, meta) = checked_path(root, path)?;
        let version = input.version(side);
        let change = !input.matches_disk(side);
        let mut replacement = None;
        if change && let Some((_, data)) = version {
            let mut file = NamedTempFile::new_in(full.parent().ok_or_else(invalid)?)?;
            file.write_all(data)?;
            if let Some(meta) = meta {
                file.as_file().set_permissions(meta.permissions())?;
            }
            file.as_file().sync_all()?;
            replacement = Some(file);
        }
        let marker = version.map_or_else(|| "-".to_owned(), |(id, _)| format!("={id}"));
        let manifest = manifest(
            &dir,
            &input.identity,
            Record {
                path: path.clone(),
                inputs: input.inputs.clone(),
                hash: marker,
            },
        )?;
        self.check_head()?;
        attributes(root, path)?;
        if operation(self, &dir)? != Some(input.operation)
            || identity(self, &dir)?.0 != input.identity
            || stages(root, path)? != input.index
            || records(&dir, &input.identity)?
                .into_iter()
                .find(|r| r.path == *path)
                .map(|r| r.hash)
                != input.saved
        {
            return Err(invalid());
        }
        if let Some((id, _)) = version {
            let source = replacement
                .as_ref()
                .map_or(full.as_path(), |file| file.path());
            verify_clean(root, path, source, id)?;
        }
        if read_disk(root, path)? != input.disk {
            return Err(changed());
        }
        // Retaining the source IDs lets a saved deletion be reopened before
        // staging. Approval requires the saved bytes or the exact absence.
        manifest.persist(dir.join(RECORD)).map_err(|e| e.error)?;
        if change {
            match replacement {
                Some(file) if input.disk.is_none() => file
                    .persist_noclobber(full)
                    .map(|_| ())
                    .map_err(|e| e.error)?,
                Some(file) => file.persist(full).map(|_| ()).map_err(|e| e.error)?,
                None => fs::remove_file(full)?,
            }
        }
        Ok(())
    }
}
