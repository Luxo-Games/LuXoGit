//! Exact whole-file resolutions. A missing input is not the same as a
//! zero-byte blob, and an unmerged entry alone cannot prove a deletion.
use super::*;
use std::io::ErrorKind;

pub(super) const FILE_LIMIT: u64 = 8 * 1024 * 1024;
const IMAGE_PREVIEW_LIMIT: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ConflictChoice {
    Current,
    Incoming,
}

#[derive(Debug)]
pub struct FileConflict {
    pub operation: &'static str,
    source: ResolutionSource,
    pub current_name: String,
    pub incoming_name: String,
    root: PathBuf,
    path: PathBuf,
    identity: String,
    index: Vec<u8>,
    inputs: [String; 3],
    sizes: [Option<u64>; 2],
    disk: Option<String>,
    saved: Option<String>,
}

impl FileConflict {
    /// Return the pinned object ID and byte length. Only deletion returns None.
    pub fn version(&self, choice: ConflictChoice) -> Option<(&str, u64)> {
        let i = usize::from(choice == ConflictChoice::Incoming);
        Some((&self.inputs[i + 1], self.sizes[i]?))
    }

    pub fn matches_disk(&self, choice: ConflictChoice) -> bool {
        self.version(choice).map(|(id, _)| id) == self.disk.as_deref()
    }

    pub fn image_path(path: &Path) -> bool {
        path.extension().is_some_and(|ext| {
            ["png", "jpg", "jpeg"]
                .iter()
                .any(|kind| ext.eq_ignore_ascii_case(kind))
        })
    }

    /// Read one bounded display copy on a worker. Neither a rejected preview
    /// nor a dropped texture changes which blob Save and Export will use.
    pub fn preview_bytes(&self, choice: ConflictChoice) -> Result<Vec<u8>> {
        let (id, size) = self.version(choice).ok_or_else(invalid)?;
        if size > IMAGE_PREVIEW_LIMIT {
            return Err(Error::new(
                ErrorKind::FileTooLarge,
                "Image exceeds the 32 MiB preview limit.",
            ));
        }
        run(git(&self.root).args(["cat-file", "blob", id]))
    }

    // Let Git stream directly to the unpublished file. Check both length and
    // raw object identity before that file can become an export or a result.
    fn write_version(&self, choice: ConflictChoice, file: &NamedTempFile) -> Result<()> {
        let (id, size) = self.version(choice).ok_or_else(invalid)?;
        run(git(&self.root)
            .args(["cat-file", "blob", id])
            .stdout(file.as_file().try_clone()?))?;
        // Git for Windows cannot always open a canonical export path. Pass
        // an independent handle at offset zero, as for the clean check.
        let copied = run(git(&self.root)
            .args(["hash-object", "--no-filters", "--stdin"])
            .stdin(file.reopen()?))?;
        if file.as_file().metadata()?.len() != size || copied.trim_ascii() != id.as_bytes() {
            return Err(Error::other(
                "The copied bytes differ from the selected Git version.",
            ));
        }
        Ok(())
    }

    pub fn export_version(&self, choice: ConflictChoice, destination: &Path) -> Result<()> {
        let parent = destination
            .parent()
            .ok_or_else(|| Error::other("Choose a destination folder."))?
            .canonicalize()?;
        let name = destination
            .file_name()
            .filter(|s| !s.eq_ignore_ascii_case(".git") && !s.to_string_lossy().contains(':'))
            .ok_or_else(|| Error::other("Choose a new file name."))?;
        if parent.starts_with(self.root.canonicalize()?)
            || parent.iter().any(|part| part.eq_ignore_ascii_case(".git"))
        {
            return Err(Error::other("Choose a new file outside this checkout."));
        }
        let target = parent.join(name);
        let exists = || {
            Error::new(
                ErrorKind::AlreadyExists,
                "That file already exists. Choose a new name.",
            )
        };
        if target.try_exists()? {
            return Err(exists());
        }
        let file = NamedTempFile::new_in(&parent)?;
        self.write_version(choice, &file)?;
        file.as_file().sync_all()?;
        if parent.canonicalize()? != parent {
            return Err(Error::other(
                "The destination folder changed. Choose it again.",
            ));
        }
        file.persist_noclobber(target).map_err(|error| {
            if error.error.kind() == ErrorKind::AlreadyExists {
                exists()
            } else {
                error.error
            }
        })?;
        Ok(())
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
    source: ResolutionSource,
    tip: &str,
    path: &Path,
    ids: &[String; 3],
) -> Result<()> {
    let head = repo.head.as_deref().ok_or_else(invalid)?;
    let root = &repo.root;
    let comparison = if matches!(
        source,
        ResolutionSource::Merge | ResolutionSource::Transplant(Transplant::Squash)
    ) {
        let raw = run(git(root).args(["merge-base", "--all", head, tip]))?;
        String::from_utf8(raw)
            .map_err(Error::other)?
            .trim()
            .to_owned()
    } else {
        let raw = run(git(root).args(["rev-list", "--parents", "-1", tip, "--"]))?;
        let line = std::str::from_utf8(&raw).map_err(Error::other)?;
        let mut words = line.split_whitespace();
        if words.next() != Some(tip) {
            return Err(ambiguous());
        }
        let parents = words.map(str::to_owned).collect::<Vec<_>>();
        if source == ResolutionSource::Stash {
            parents.first().ok_or_else(ambiguous)?.clone()
        } else {
            if let Some(reason) = crate::changes::ancestry_blocker(root, tip, &parents)? {
                return Err(Error::other(reason));
            }
            let mainline = if parents.len() > 1 {
                let pending = crate::transplant::pending(repo)?
                    .filter(|p| p.id == tip && source == ResolutionSource::Transplant(p.op))
                    .ok_or_else(ambiguous)?;
                match pending.op {
                    Transplant::Revert(n) | Transplant::CherryPick(n) => n,
                    _ => return Err(ambiguous()),
                }
            } else {
                None
            };
            crate::transplant::patch_parent(root, &parents, mainline)?
        }
    };
    if !oid(&comparison) {
        return Err(ambiguous());
    }
    // REVERT_HEAD is the patch base. Its selected parent is the incoming
    // version, including for rename checks on absent sides.
    let (base, incoming) = if matches!(source, ResolutionSource::Transplant(Transplant::Revert(_)))
    {
        (tip, comparison.as_str())
    } else {
        (comparison.as_str(), tip)
    };
    for (tree, id) in [base, head, incoming].into_iter().zip(ids) {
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
                base,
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

fn disk_path(root: &Path, path: &Path, allow_large: bool) -> Result<Option<PathBuf>> {
    let (full, meta) = checked_path(root, path)?;
    let Some(meta) = meta else { return Ok(None) };
    if !allow_large && meta.len() > FILE_LIMIT {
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
    Ok(Some(full))
}

pub(super) fn read_disk(root: &Path, path: &Path) -> Result<Option<Vec<u8>>> {
    disk_path(root, path, false)?.map(fs::read).transpose()
}

fn disk_id(root: &Path, path: &Path) -> Result<Option<String>> {
    disk_path(root, path, FileConflict::image_path(path))?
        .map(|full| hash(root, &full))
        .transpose()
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
        let source = operation(self, &dir)?.ok_or_else(invalid)?;
        let (identity, tip) = identity(self, &dir, source)?;
        let index = stages(root, path)?;
        let live = inputs(&index, path)?;
        let saved = records(&dir, source, &identity)?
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
        verify_paths(self, source, &tip, path, &ids)?;
        attributes(root, path)?;
        let size = |side: &str, id: &str| {
            if id.is_empty() {
                return Ok(None);
            }
            let size = blob_size(root, id)?;
            if size > FILE_LIMIT && !FileConflict::image_path(path) {
                return Err(Error::new(
                    ErrorKind::FileTooLarge,
                    format!(
                        "{side} preview unavailable. This version exceeds the 8 MiB whole-file limit. Resolve it externally."
                    ),
                ));
            }
            Ok(Some(size))
        };
        let sizes = [size("Current", &ids[1])?, size("Incoming", &ids[2])?];
        let disk = disk_id(root, path)?;
        if let Some(record) = &saved {
            if record.hash.strip_prefix('=') != disk.as_deref() || !self.resolution_saved(path)? {
                return Err(changed());
            }
        } else if disk.as_ref().is_none_or(|id| !ids[1..].contains(id)) {
            return Err(changed());
        }
        let (current_name, incoming_name) = self.conflict_labels(source, &tip)?;
        Ok(FileConflict {
            operation: source.label(),
            source,
            current_name,
            incoming_name,
            root: root.clone(),
            path: path.into(),
            identity,
            index,
            inputs: ids,
            sizes,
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
        // A concurrent git add must never pick up the partially written
        // temporary file. Recheck the reviewed state after the copy too.
        let (_index, _lock) = crate::changes::lock_index(root)?;
        let (full, meta) = checked_path(root, path)?;
        let version = input.version(side);
        let change = !input.matches_disk(side);
        let mut replacement = None;
        if change && version.is_some() {
            let file = NamedTempFile::new_in(full.parent().ok_or_else(invalid)?)?;
            input.write_version(side, &file)?;
            if let Some(meta) = meta {
                file.as_file().set_permissions(meta.permissions())?;
            }
            file.as_file().sync_all()?;
            replacement = Some(file);
        }
        let marker = version.map_or_else(|| "-".to_owned(), |(id, _)| format!("={id}"));
        let manifest = manifest(
            &dir,
            input.source,
            &input.identity,
            Record {
                path: path.clone(),
                inputs: input.inputs.clone(),
                hash: marker,
            },
        )?;
        self.check_head()?;
        attributes(root, path)?;
        if operation(self, &dir)? != Some(input.source)
            || identity(self, &dir, input.source)?.0 != input.identity
            || stages(root, path)? != input.index
            || records(&dir, input.source, &input.identity)?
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
        if disk_id(root, path)? != input.disk {
            return Err(changed());
        }
        // Retaining the source IDs lets a saved deletion be reopened before
        // staging. Approval requires the saved bytes or the exact absence.
        manifest
            .persist(input.source.record_file(&dir))
            .map_err(|e| e.error)?;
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
