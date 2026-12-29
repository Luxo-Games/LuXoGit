//! Validate a set of saved results against *one* live index and working copy.
//! Nothing from this read survives a refresh, a stage or a commit.
use super::*;
use crate::{WorkingChanges, checkout::WriteGuard};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
enum Check<'a> {
    Review(&'a WorkingChanges),
    Stage,
    Commit(&'a WriteGuard),
}

fn hashes(root: &Path, batch: &[&Record], clean: Option<&WriteGuard>) -> Result<Vec<String>> {
    let mut command = if let Some(guard) = clean {
        // Git's built-in text conversions can change an approved CRLF file.
        // Never run an external filter to account for a differing index ID.
        let mut paths = Vec::new();
        for r in batch {
            paths.extend_from_slice(r.path.as_os_str().as_encoded_bytes());
            paths.push(0);
        }
        crate::checkout::check_path_filters(root, &paths, None)?;
        let mut cmd = guard.command(root);
        cmd.arg("hash-object");
        cmd
    } else {
        let mut cmd = git(root);
        cmd.args(["hash-object", "--no-filters"]);
        cmd
    };
    let bytes = run(command.arg("--").args(batch.iter().map(|r| &r.path)))?;
    let ids: Vec<_> = std::str::from_utf8(&bytes)
        .map_err(Error::other)?
        .lines()
        .map(str::to_owned)
        .collect();
    if ids.len() != batch.len() || !ids.iter().all(|id| oid(id)) {
        return Err(invalid());
    }
    Ok(ids)
}

fn check_text(root: &Path, batch: &[&Record], check: Check<'_>) -> Result<Vec<PathBuf>> {
    // ls-files sorts by index path, hash-object emits one ID per argument.
    // Keep names as raw fields, including tabs and newlines.
    let bytes = run(git(root)
        .args(["ls-files", "--stage", "-z", "--"])
        .args(batch.iter().map(|r| &r.path)))?;
    let mut index = BTreeMap::<&Path, Vec<u8>>::new();
    for row in std::str::from_utf8(&bytes)
        .map_err(Error::other)?
        .split_terminator('\0')
    {
        let (_, path) = row.split_once('\t').ok_or_else(invalid)?;
        let data = index.entry(Path::new(path)).or_default();
        data.extend_from_slice(row.as_bytes());
        data.push(0);
    }
    let raw = hashes(root, batch, None)?;
    let mut accepted = Vec::new();
    let mut converted = Vec::new();
    let mut staged = Vec::new();
    for (&record, hash) in batch.iter().zip(raw) {
        let path = &record.path;
        let Some(rows) = index.get(path.as_path()).filter(|_| hash == record.hash) else {
            continue;
        };
        let unmerged = match check {
            Check::Review(status) => status.file_status(path).is_some_and(|f| f.unmerged),
            Check::Stage => true,
            Check::Commit(_) => false,
        };
        match index_version(rows, path) {
            Ok(IndexVersion::Conflict(ids)) if unmerged && ids == record.inputs => {
                accepted.push(path.clone());
            }
            Ok(IndexVersion::Staged(id)) if !unmerged => {
                // A re-saved result may still need staging. At commit the
                // reviewed bytes must describe the actual staged blob.
                if matches!(check, Check::Commit(_)) && id != hash {
                    converted.push(record);
                    staged.push(id);
                } else {
                    accepted.push(path.clone());
                }
            }
            _ => {}
        }
    }
    if let Check::Commit(guard) = check
        && !converted.is_empty()
    {
        let cleaned = hashes(root, &converted, Some(guard))?;
        for ((record, id), hash) in converted.into_iter().zip(staged).zip(cleaned) {
            if hash == id {
                accepted.push(record.path.clone());
            }
        }
    }
    Ok(accepted)
}

impl Repository {
    fn validated<'a>(
        &self,
        records: impl Iterator<Item = &'a Record>,
        check: Check<'_>,
        renames: &RenameCache,
    ) -> Result<BTreeMap<PathBuf, Saved>> {
        let mut valid = BTreeMap::new();
        let mut batch = Vec::new();
        let mut size = 0;
        let mut flush = |batch: &mut Vec<&Record>| -> Result<()> {
            if batch.is_empty() {
                return Ok(());
            }
            match check_text(&self.root, batch, check) {
                Ok(paths) => valid.extend(paths.into_iter().map(|path| (path, Saved::Text))),
                // One file may have vanished between metadata and hash-object.
                // Keep independent pending decisions visible on refresh.
                Err(_) if matches!(check, Check::Review(_)) => {
                    for &record in batch.iter() {
                        if let Ok(paths) = check_text(&self.root, &[record], check) {
                            valid.extend(paths.into_iter().map(|path| (path, Saved::Text)));
                        }
                    }
                }
                Err(error) => return Err(error),
            }
            batch.clear();
            Ok(())
        };
        let mut special = Vec::new();
        for record in records {
            if !oid(&record.hash) {
                special.push(record);
                continue;
            }
            if checked_file(&self.root, &record.path).is_err() {
                continue;
            }
            // Bound both argument count and the quoted Windows command line.
            let cost = record.path.as_os_str().len() + 3;
            if batch.len() == 64 || size + cost > 12 * 1024 {
                flush(&mut batch)?;
                size = 0;
            }
            batch.push(record);
            size += cost;
        }
        flush(&mut batch)?;
        for record in special {
            match self.checked_resolution(record, renames) {
                Ok(Some(saved)) => {
                    valid.insert(record.path.clone(), saved);
                }
                Err(error) if !matches!(check, Check::Review(_)) => return Err(error),
                _ => {}
            }
        }
        Ok(valid)
    }

    pub(super) fn pending_results(
        &self,
        records: &[Record],
        status: &WorkingChanges,
    ) -> Result<BTreeMap<PathBuf, Saved>> {
        self.validated(
            records.iter().filter(|r| {
                status
                    .file_status(&r.path)
                    .is_some_and(|f| f.unstaged.is_some())
            }),
            Check::Review(status),
            &RenameCache::default(),
        )
    }

    pub(crate) fn stage_results(
        &self,
        paths: &BTreeSet<&Path>,
        renames: &RenameCache,
    ) -> Result<BTreeMap<PathBuf, Saved>> {
        if paths.is_empty() {
            return Ok(BTreeMap::new());
        }
        let records = self.saved_records()?;
        self.validated(
            records.iter().filter(|r| paths.contains(r.path.as_path())),
            Check::Stage,
            renames,
        )
    }

    pub(crate) fn check_commit_results(
        &self,
        guard: &WriteGuard,
        renames: &RenameCache,
    ) -> Result<()> {
        let records = self.saved_records()?;
        let valid = self.validated(records.iter(), Check::Commit(guard), renames)?;
        for record in records {
            if !valid.contains_key(&record.path) {
                return Err(Error::other(format!(
                    "{} changed after saving. Review and save the result again.",
                    record.path.display()
                )));
            }
        }
        Ok(())
    }
}
