//! A rename/rename(1to2) conflict has three one-stage paths. Git's ort
//! strategy may put the same merged blob (even with markers) at both
//! destinations. Only the two parent trees identify the original versions.
use super::*;
use std::{collections::BTreeMap, time::SystemTime};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Selection {
    pub paths: [PathBuf; 3],
    target: ConflictChoice,
    content: ConflictChoice,
}

fn slot(side: ConflictChoice) -> usize {
    if side == ConflictChoice::Current {
        1
    } else {
        2
    }
}

impl Selection {
    pub(super) fn destination(&self) -> &Path {
        &self.paths[slot(self.target)]
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RenameConflict {
    pub current_name: String,
    pub incoming_name: String,
    paths: [PathBuf; 3],
    inputs: [String; 3],
    versions: [Vec<u8>; 2],
    root: PathBuf,
    identity: String,
    saved: Option<Selection>,
    index: Vec<u8>,
    disk: Disk,
    staged: bool,
}

impl RenameConflict {
    pub fn original(&self) -> &Path {
        &self.paths[0]
    }

    pub fn destination(&self, side: ConflictChoice) -> &Path {
        &self.paths[slot(side)]
    }

    pub fn version(&self, side: ConflictChoice) -> (&str, &[u8]) {
        (&self.inputs[slot(side)], &self.versions[slot(side) - 1])
    }

    pub fn selected(&self) -> Option<(ConflictChoice, ConflictChoice)> {
        self.saved.as_ref().map(|s| (s.target, s.content))
    }

    pub fn staged(&self) -> bool {
        self.staged
    }
}

fn changed() -> Error {
    Error::other("A rename path or its contents changed. Start a fresh review before saving.")
}

fn ambiguous() -> Error {
    Error::other(
        "Git could not verify a single source and two ordinary renamed files. Resolve externally.",
    )
}

fn renames(root: &Path, base: &str, tip: &str) -> Result<BTreeMap<PathBuf, PathBuf>> {
    let data = run(git(root).args([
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
    let mut fields = data.split(|b| *b == 0);
    let mut result = BTreeMap::new();
    while let Some(status) = fields.next().filter(|s| !s.is_empty()) {
        let mut next = || crate::inspect::path(fields.next().ok_or_else(ambiguous)?);
        if !status.starts_with(b"R") || result.insert(next()?, next()?).is_some() {
            return Err(ambiguous());
        }
    }
    Ok(result)
}

fn base(root: &Path, head: &str, tip: &str) -> Result<String> {
    let raw = run(git(root).args(["merge-base", "--all", head, tip]))?;
    let base = std::str::from_utf8(&raw).map_err(Error::other)?.trim();
    if !oid(base) {
        return Err(ambiguous());
    }
    Ok(base.to_owned())
}

fn groups(root: &Path, base: &str, head: &str, tip: &str) -> Result<Vec<[PathBuf; 3]>> {
    let ours = renames(root, base, head)?;
    let mut theirs = renames(root, base, tip)?;
    let mut groups = vec![];
    for (old, current) in ours {
        let Some(incoming) = theirs.remove(&old) else {
            continue;
        };
        let paths = [old, current, incoming];
        let mut unique = std::collections::BTreeSet::new();
        if paths.iter().all(|p| {
            p.to_str().is_some_and(|s| {
                !s.chars().any(char::is_control) && unique.insert(s.to_lowercase())
            })
        }) {
            groups.push(paths);
        }
    }
    Ok(groups)
}

// One private index transaction, one immutable pair of parent trees. Never
// store this on a Repository or a UI snapshot. Index stages, AUTO_MERGE,
// attributes, saved records and both destinations always come from disk.
#[derive(Default)]
pub(crate) struct RenameCache(std::cell::OnceCell<Result<Analysis>>);

struct Analysis {
    root: PathBuf,
    head: String,
    tip: String,
    base: String,
    groups: Vec<[PathBuf; 3]>,
}

impl RenameCache {
    fn read(&self, root: &Path, head: &str, tip: &str) -> Result<&Analysis> {
        let analysis = self
            .0
            .get_or_init(|| {
                let base = base(root, head, tip)?;
                Ok(Analysis {
                    groups: groups(root, &base, head, tip)?,
                    base,
                    root: root.into(),
                    head: head.into(),
                    tip: tip.into(),
                })
            })
            .as_ref()
            .map_err(|error| Error::other(error.to_string()))?;
        if analysis.root != root || analysis.head != head || analysis.tip != tip {
            return Err(invalid());
        }
        Ok(analysis)
    }

    pub(crate) fn groups(&self, root: &Path, head: &str, tip: &str) -> Result<&[[PathBuf; 3]]> {
        Ok(&self.read(root, head, tip)?.groups)
    }
}

// Each tree must contain exactly its own path, with no second tracked
// destination, directory, executable, link or submodule in the way.
fn source(root: &Path, tree: &str, paths: &[PathBuf; 3], which: usize) -> Result<String> {
    let raw = run(git(root).args(["ls-tree", "-z", tree, "--"]).args(paths))?;
    let (info, path) = std::str::from_utf8(&raw)
        .map_err(Error::other)?
        .strip_suffix('\0')
        .and_then(|line| line.split_once('\t'))
        .ok_or_else(ambiguous)?;
    let id = info
        .strip_prefix("100644 blob ")
        .filter(|id| oid(id))
        .ok_or_else(ambiguous)?;
    if path != paths[which].to_str().ok_or_else(ambiguous)? {
        return Err(ambiguous());
    }
    Ok(id.into())
}

// On Windows a checked-out text blob can differ from its raw object by
// CRLF expansion. Ask Git for the exact checkout, with external drivers
// disabled, and only accept the original bytes or that single conversion.
fn checkout(root: &Path, path: &Path, id: &str, raw: &[u8]) -> Result<Vec<u8>> {
    choice::attributes(root, path)?;
    let bytes = run(git(root)
        .args(crate::review::filter_overrides(root)?)
        .args(["cat-file", "--filters"])
        .arg(format!("--path={}", path.display()))
        .arg(id))?;
    if bytes.len() as u64 > choice::FILE_LIMIT
        || (bytes != raw
            && (raw.contains(&0)
                || !bytes.iter().copied().eq(raw
                    .iter()
                    .flat_map(|&b| (b == b'\n').then_some(b'\r').into_iter().chain([b])))))
    {
        return Err(ambiguous());
    }
    Ok(bytes)
}

// A source directory can disappear when Git moves its last file.
fn absent(root: &Path, path: &Path) -> Result<()> {
    match checked_path(root, path) {
        Ok((_, None)) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        _ => Err(changed()),
    }
}

type Disk = [Option<(Vec<u8>, SystemTime)>; 2];

fn disk(root: &Path, paths: &[PathBuf; 3]) -> Result<Disk> {
    absent(root, &paths[0])?;
    let read = |path: &Path| -> Result<_> {
        let Some(bytes) = choice::read_disk(root, path)? else {
            return Ok(None);
        };
        let meta = checked_path(root, path)?.1.ok_or_else(changed)?;
        if meta.permissions().readonly() {
            return Err(changed());
        }
        Ok(Some((bytes, meta.modified()?)))
    };
    Ok([read(&paths[1])?, read(&paths[2])?])
}

impl Repository {
    pub fn save_rename_conflict(
        &self,
        review: &RenameConflict,
        target: ConflictChoice,
        content: ConflictChoice,
    ) -> Result<()> {
        let root = &self.root;
        if review.root != *root || review.staged {
            return Err(invalid());
        }
        let dir = git_path(root, &["--absolute-git-dir"])?;
        let (_index, _lock) = crate::changes::lock_index(root)?;
        let selection = Selection {
            paths: review.paths.clone(),
            target,
            content,
        };
        let path = selection.destination();
        let (full, meta) = checked_path(root, path)?;
        let (id, raw) = review.version(content);
        let bytes = checkout(root, path, id, raw)?;
        let mut output = NamedTempFile::new_in(full.parent().ok_or_else(invalid)?)?;
        output.write_all(&bytes)?;
        if let Some(meta) = meta {
            output.as_file().set_permissions(meta.permissions())?;
        }
        output.as_file().sync_all()?;
        let manifest = manifest(
            &dir,
            ResolutionSource::Merge,
            &review.identity,
            Record {
                path: path.into(),
                inputs: review.inputs.clone(),
                hash: format!("R{}", serde_json::to_string(&selection)?),
            },
        )?;
        if self.rename_conflict(path)? != *review {
            return Err(changed());
        }
        choice::verify_clean(root, path, output.path(), id)?;
        if disk(root, &review.paths)? != review.disk {
            return Err(changed());
        }
        // Move each existing file aside inside its own directory, then
        // check the moved bytes. Neither installation nor rollback is
        // allowed to clobber a file that appeared during the save.
        let mut originals = Vec::new();
        let result = (|| {
            for (name, version) in review.paths[1..].iter().zip(&review.disk) {
                let Some((expected, stamp)) = version else {
                    continue;
                };
                let (old, _) = checked_path(root, name)?;
                let backup =
                    NamedTempFile::new_in(old.parent().ok_or_else(invalid)?)?.into_temp_path();
                fs::rename(&old, &backup)?;
                originals.push((old, backup));
                let backup = &originals.last().unwrap().1;
                let relative = backup.strip_prefix(root).map_err(Error::other)?;
                if choice::read_disk(root, relative)?.as_ref() != Some(expected)
                    || fs::symlink_metadata(backup)?.modified()? != *stamp
                {
                    return Err(changed());
                }
            }
            for name in &review.paths {
                absent(root, name)?;
            }
            output.persist_noclobber(&full).map_err(|e| e.error)?;
            if let Err(e) = manifest.persist(dir.join(RECORD)) {
                if choice::read_disk(root, path)?.as_ref() == Some(&bytes) {
                    fs::remove_file(&full)?;
                }
                return Err(e.error);
            }
            Ok(())
        })();
        if let Err(error) = result {
            let mut retained = vec![];
            for (old, backup) in originals {
                if let Err(mut e) = backup.persist_noclobber(old) {
                    retained.push(e.path.display().to_string());
                    e.path.disable_cleanup(true);
                }
            }
            if !retained.is_empty() {
                return Err(Error::other(format!(
                    "{error} Original files kept at {}",
                    retained.join(", ")
                )));
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn rename_conflict(&self, path: &Path) -> Result<RenameConflict> {
        self.read_rename(path, &RenameCache::default())
    }

    fn read_rename(&self, path: &Path, renames: &RenameCache) -> Result<RenameConflict> {
        self.check_head()?;
        let root = &self.root;
        let dir = git_path(root, &["--absolute-git-dir"])?;
        if operation(self, &dir)? != Some(ResolutionSource::Merge) {
            return Err(ambiguous());
        }
        let (identity, tip) = identity(self, &dir, ResolutionSource::Merge)?;
        let head = self.head.as_deref().ok_or_else(invalid)?;
        let analysis = renames.read(root, head, &tip)?;
        let mut matches = analysis
            .groups
            .iter()
            .filter(|paths| paths.iter().any(|name| name == path));
        let paths = matches.next().ok_or_else(ambiguous)?.clone();
        if matches.next().is_some() {
            return Err(ambiguous());
        }
        let inputs = [
            source(root, &analysis.base, &paths, 0)?,
            source(root, head, &paths, 1)?,
            source(root, &tip, &paths, 2)?,
        ];
        let mut saved = None;
        for record in records(&dir, ResolutionSource::Merge, &identity)?
            .into_iter()
            .filter(|r| paths.contains(&r.path))
        {
            let selected = record.rename()?.ok_or_else(invalid)?;
            if selected.paths != paths || record.inputs != inputs || saved.is_some() {
                return Err(invalid());
            }
            saved = Some(selected);
        }
        let index = run(git(root)
            .args(["ls-files", "--stage", "-z", "--"])
            .args(&paths))?;
        let staged = saved.as_ref().is_some_and(|s| {
            index
                == format!(
                    "100644 {} 0\t{}\0",
                    inputs[slot(s.content)],
                    s.destination().display()
                )
                .as_bytes()
        });
        let mut merged = None;
        if !staged {
            // Require Git's own snapshot of the initial working copy. A
            // partially staged group cannot pass this exact index comparison.
            let auto = run(git(root)
                .args(["ls-tree", "-z", "AUTO_MERGE", "--"])
                .args(&paths))?;
            let id = std::str::from_utf8(&auto)
                .map_err(Error::other)?
                .strip_prefix("100644 blob ")
                .and_then(|s| s.split_once('\t'))
                .map(|(id, _)| id)
                .filter(|s| oid(s))
                .ok_or_else(ambiguous)?;
            let mut expected = paths[1..]
                .iter()
                .map(|p| format!("100644 blob {id}\t{}\0", p.display()))
                .collect::<Vec<_>>();
            expected.sort();
            if auto != expected.concat().as_bytes() {
                return Err(ambiguous());
            }
            let mut entries = paths
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    (
                        p,
                        format!(
                            "100644 {} {}\t{}\0",
                            if i == 0 { &inputs[0] } else { id },
                            i + 1,
                            p.display()
                        ),
                    )
                })
                .collect::<Vec<_>>();
            entries.sort_by_key(|(p, _)| p.as_os_str().as_encoded_bytes());
            if index
                != entries
                    .into_iter()
                    .map(|(_, line)| line)
                    .collect::<String>()
                    .as_bytes()
            {
                return Err(ambiguous());
            }
            if saved.is_none() {
                merged = Some((id.to_owned(), blob_bytes(root, id, choice::FILE_LIMIT)?));
            }
        }
        for name in &paths {
            choice::attributes(root, name)?;
        }
        let versions = [
            blob_bytes(root, &inputs[1], choice::FILE_LIMIT)?,
            blob_bytes(root, &inputs[2], choice::FILE_LIMIT)?,
        ];
        let disk = disk(root, &paths)?;
        for (i, version) in disk.iter().enumerate() {
            let path = &paths[i + 1];
            let expected = match &saved {
                Some(s) if s.destination() == path => Some(checkout(
                    root,
                    path,
                    &inputs[slot(s.content)],
                    &versions[slot(s.content) - 1],
                )?),
                Some(_) => None,
                None => {
                    let (id, raw) = merged.as_ref().ok_or_else(ambiguous)?;
                    if version.as_ref().is_some_and(|(bytes, _)| bytes == raw) {
                        continue;
                    }
                    Some(checkout(root, path, id, raw)?)
                }
            };
            if version.as_ref().map(|(bytes, _)| bytes) != expected.as_ref() {
                return Err(changed());
            }
        }
        let (current_name, incoming_name) = self.conflict_labels(ResolutionSource::Merge, &tip)?;
        Ok(RenameConflict {
            current_name,
            incoming_name,
            paths,
            inputs,
            versions,
            root: root.clone(),
            identity,
            saved,
            index,
            disk,
            staged,
        })
    }

    pub(super) fn saved_rename(
        &self,
        record: &Record,
        selected: &Selection,
        renames: &RenameCache,
    ) -> Result<Saved> {
        let review = self.read_rename(&record.path, renames)?;
        if review.saved.as_ref() != Some(selected) || review.inputs != record.inputs {
            return Err(invalid());
        }
        let id = review.inputs[slot(selected.content)].clone();
        choice::verify_clean(&self.root, &record.path, &self.root.join(&record.path), &id)?;
        Ok(Saved::Rename {
            removed: [
                review.paths[0].clone(),
                review.paths[3 - slot(selected.target)].clone(),
            ],
            id,
        })
    }
}
