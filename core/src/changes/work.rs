//! Working-copy edits use the reviewed index as the source of truth.
//! A deletion of an untracked file is always a separate operation.
use super::*;
use crate::{
    checkout::check_path_filters,
    file::{Snapshot, checked},
};
use sha2::{Digest, Sha256};

/// Keep one checkout snapshot for the whole selection. Restoring even one
/// file invalidates the status used to review the remaining files.
pub struct DiscardReview {
    changes: WorkingChanges,
    restore: BTreeMap<PathBuf, Option<[u8; 32]>>,
    delete: BTreeMap<PathBuf, Option<[u8; 32]>>,
}

impl DiscardReview {
    pub fn restore(&self) -> impl ExactSizeIterator<Item = &PathBuf> {
        self.restore.keys()
    }

    pub fn delete(&self) -> impl ExactSizeIterator<Item = &PathBuf> {
        self.delete.keys()
    }

    fn restore_names(&self) -> Vec<u8> {
        let mut names = Vec::new();
        for path in self.restore() {
            names.extend_from_slice(path.as_os_str().as_encoded_bytes());
            names.push(0);
        }
        names
    }
}

impl WorkingFile {
    /// Called only on a fresh save review. Staged-only files still need a
    /// disk read. Always enforce the editor path and writability checks.
    pub(crate) fn stash_version(&self, root: &Path) -> Result<Option<[u8; 32]>> {
        if !writable_file_exists(root, &self.path)? {
            return Ok(None);
        }
        match self.content {
            Content::File(hash) => Ok(Some(hash)),
            Content::None => Ok(Some(file_hash(&root.join(&self.path))?)),
            _ => Err(stale()),
        }
    }

    pub fn can_discard(&self) -> bool {
        self.unstaged.is_some()
            && !self.unmerged
            && matches!(self.work_mode.as_str(), "100644" | "100755" | "000000")
            && match &self.index {
                Some(e) => {
                    self.unstaged != Some('?') && matches!(e.mode.as_str(), "100644" | "100755")
                }
                None => self.unstaged == Some('?'),
            }
    }

    pub fn can_stop_tracking(&self) -> bool {
        let regular = |entry: &Entry| matches!(entry.mode.as_str(), "100644" | "100755");
        !self.unmerged
            && self.head.as_ref().is_some_and(regular)
            && self.index.as_ref().is_some_and(regular)
            && matches!(self.work_mode.as_str(), "100644" | "100755")
    }

    pub fn can_delete_and_ignore(&self) -> bool {
        self.can_discard()
            && self.unstaged == Some('?')
            && self.staged.is_none()
            && self.head.is_none()
            && matches!(self.content, Content::File(_))
            && !self.path.as_os_str().eq_ignore_ascii_case(".gitignore")
    }
}

// Hash the raw bytes, including line endings, without loading a patch or
// imposing the text viewer's size limit on a whole-file operation.
pub(crate) fn disk_version(root: &Path, path: &Path) -> Result<Option<[u8; 32]>> {
    writable_file_exists(root, path)?
        .then(|| file_hash(&root.join(path)))
        .transpose()
}

fn writable_file_exists(root: &Path, path: &Path) -> Result<bool> {
    let Some(meta) = checked(root, path, false)? else {
        return Ok(false);
    };
    if meta.permissions().readonly() {
        return Err(Error::other(format!("{} is read-only.", path.display())));
    }
    Ok(true)
}

pub(super) fn file_hash(full: &Path) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(full)?, &mut hash)?;
    #[cfg(test)]
    HASH_READS.with_borrow_mut(|reads| reads.push(full.to_owned()));
    Ok(hash.finalize().into())
}

impl WorkingDiff {
    pub fn untracked(&self) -> bool {
        self.changes
            .file(&self.path, ChangeSide::Unstaged)
            .is_ok_and(|f| f.unstaged == Some('?'))
    }

    // A deleted or empty file has no on-disk line endings for Snapshot::save to
    // preserve. Ask Git how it would check out the locked index entry.
    // Keep the selected bytes verbatim unless Git expands LF to CRLF.
    fn restore_endings(&self, root: &Path, index: &Index, selected: String) -> Result<String> {
        let mut name = std::ffi::OsString::from(":0:");
        name.push(&self.path);
        let checkout = run(index
            .command(root)
            .args(["cat-file", "--filters"])
            .arg(name))?;
        if checkout == self.before.as_bytes() {
            return Ok(selected);
        }
        if !self.before.contains("\r\n") && checkout == self.before.replace('\n', "\r\n").as_bytes()
        {
            return Ok(selected.replace('\n', "\r\n"));
        }
        Err(Error::other(
            "This file uses a working-tree conversion. Discard the whole file in Git.",
        ))
    }
}

impl Repository {
    pub fn review_discard(
        &self,
        seen: &WorkingChanges,
        paths: &[PathBuf],
    ) -> Result<DiscardReview> {
        // Compare the entire Git status and file metadata without opening
        // unrelated working files. The selection gets a fresh byte check below.
        let changes = self.read_changes(Fingerprints::Skip, &RenameCache::default())?;
        let mut expected = seen.clone();
        for file in &mut expected.files {
            if file.content != Content::None {
                file.content = Content::Deferred;
            }
        }
        if changes != expected {
            return Err(stale());
        }
        if paths.is_empty()
            || !changes.operations.is_empty()
            || changes.files.iter().any(|f| f.unmerged)
        {
            return Err(Error::other(
                "Choose unstaged files outside an active operation.",
            ));
        }
        let paths = paths
            .iter()
            .map(|p| p.as_os_str())
            .collect::<std::collections::BTreeSet<_>>();
        let mut restore = BTreeMap::new();
        let mut delete = BTreeMap::new();
        for file in &seen.files {
            let path = &file.path;
            if !paths.contains(path.as_os_str()) {
                continue;
            }
            if !file.can_discard() {
                return Err(Error::other(format!(
                    "Choose a regular unstaged file. Check {}.",
                    path.display()
                )));
            }
            let version = disk_version(&self.root, path)?;
            if version.is_none() != (file.work_mode == "000000") {
                return Err(stale());
            }
            file.content
                .check(version.map_or(Content::None, Content::File))?;
            if file.unstaged == Some('?') {
                delete.insert(path.clone(), version);
            } else {
                restore.insert(path.clone(), version);
            }
        }
        if restore.len() + delete.len() != paths.len() {
            return Err(stale());
        }
        let review = DiscardReview {
            changes,
            restore,
            delete,
        };
        check_path_filters(&self.root, &review.restore_names(), None)?;
        Ok(review)
    }

    pub fn discard_files(&self, review: &DiscardReview) -> Result<()> {
        let index = Index::new(&self.root, self.changes_guard(&[])?)?;
        if self.read_changes(Fingerprints::Skip, &index.renames)? != review.changes {
            return Err(stale());
        }
        // Check the entire selection before the first destructive action.
        let names = review.restore_names();
        check_path_filters(&self.root, &names, None)?;
        for (path, version) in review.restore.iter().chain(&review.delete) {
            if disk_version(&self.root, path)? != *version {
                return Err(stale());
            }
        }
        if !names.is_empty() {
            // Use exact NUL-delimited names and the locked copy of the index.
            self.restore_files(&index, &names)?;
        }
        for (path, version) in &review.delete {
            if disk_version(&self.root, path)? != *version {
                return Err(stale());
            }
            fs::remove_file(self.root.join(path))
                .map_err(|e| Error::other(format!("Could not delete {}. {e}", path.display())))?;
        }
        if !names.is_empty() {
            index.install()?;
        }
        Ok(())
    }

    fn restore_files(&self, index: &Index, names: &[u8]) -> Result<()> {
        // --index refreshes the stat cache without staging content. Otherwise
        // LF to CRLF conversion can leave a clean path marked as modified.
        run(index
            .command(&self.root)
            .args(["checkout-index", "--force", "--index", "-z", "--stdin"])
            .stdin(input(names)?))?;
        // A permitted hook can also write to the temporary index. Never
        // publish its staged changes as part of a working-copy discard.
        if index.guard.has_hook("post-index-change") {
            let args = ["ls-files", "--stage", "-z"];
            if run(index.command(&self.root).args(args))? != run(git(&self.root).args(args))? {
                return Err(Error::other(
                    "Files restored. A hook changed the temporary index, so the original index was kept.",
                ));
            }
        }
        Ok(())
    }

    fn check_discard(&self, view: &WorkingDiff, untracked: bool) -> Result<Index> {
        let index = Index::new(&self.root, self.changes_guard(&[])?)?;
        let file = view.changes.file(&view.path, ChangeSide::Unstaged)?;
        if view.side != ChangeSide::Unstaged
            || !view.changes.operations.is_empty()
            || view.untracked() != untracked
            || !file.can_discard()
        {
            return Err(Error::other(
                "Choose a regular unstaged file outside an active operation.",
            ));
        }
        let current = self.working_diff(&view.changes, &view.path, ChangeSide::Unstaged)?;
        if current != *view {
            return Err(stale());
        }
        let meta = checked(&self.root, &view.path, false)?;
        if meta.as_ref().is_some_and(|m| m.permissions().readonly())
            || meta.is_some() != view.disk.is_some()
        {
            return Err(stale());
        }
        Ok(index)
    }

    pub fn discard(&self, view: &WorkingDiff, selection: Option<StageSelection>) -> Result<()> {
        let index = self.check_discard(view, false)?;
        if let Some(selected) = selection {
            // Rebuild backwards from the working version, keeping all other
            // changes. Snapshot::save preserves an existing file's line endings.
            let snapshot = self.work_file(&view.path, Some(""))?;
            if snapshot.exists() != view.disk.is_some() {
                return Err(stale());
            }
            let normalize = |text: &str| text.replace("\r\n", "\n");
            if snapshot.text() != normalize(&view.after) {
                return Err(Error::other(
                    "This file uses a working-tree conversion. Discard the whole file in Git.",
                ));
            }
            let rebuilt = view.rebuild(selected, false)?;
            let updated = if snapshot.text().is_empty() {
                view.restore_endings(&self.root, &index, rebuilt)?
            } else {
                normalize(&rebuilt)
            };
            snapshot.save(self, &updated)?;
        } else {
            let mut name = view.path.as_os_str().as_encoded_bytes().to_vec();
            name.push(0);
            self.restore_files(&index, &name)?;
            index.install()?;
        }
        Ok(())
    }

    pub fn delete_untracked(&self, view: &WorkingDiff) -> Result<()> {
        let _index = self.check_discard(view, true)?;
        fs::remove_file(self.root.join(&view.path))
    }

    pub fn stop_tracking(&self, changes: &WorkingChanges, path: &Path) -> Result<()> {
        let index = Index::new(&self.root, self.changes_guard(&[])?)?;
        self.check_changes(changes)?;
        if !changes.operations.is_empty()
            || changes.files.iter().any(|f| f.unmerged)
            || checked(&self.root, path, false)?.is_none()
        {
            return Err(Error::other(
                "Select a tracked file still present in the working copy.",
            ));
        }
        // Clean tracked files are absent from porcelain status. Require an
        // exact HEAD entry even when the path was typed into Changes.
        let head = self.head.as_ref().ok_or_else(stale)?;
        let tracked = run(git(&self.root)
            .args(["ls-tree", "-z", "--name-only", head, "--"])
            .arg(path))?;
        if tracked
            .strip_suffix(&[0])
            .map(crate::inspect::path)
            .transpose()?
            .as_deref()
            != Some(path)
        {
            return Err(Error::other("Choose a file tracked in the current commit."));
        }
        // Git rejects an index version that differs from both HEAD and disk.
        run(index
            .command(&self.root)
            .args(["rm", "--cached", "--"])
            .arg(path))?;
        self.check_changes(changes)?;
        index.install()
    }

    pub fn ignore_review(&self, changes: &WorkingChanges) -> Result<IgnoreReview> {
        self.check_changes(changes)?;
        if !changes.operations.is_empty() || changes.files.iter().any(|f| f.unmerged) {
            return Err(Error::other(
                "Finish the current operation before editing ignore rules.",
            ));
        }
        let previous = self.work_file(Path::new(".gitignore"), Some(""))?;
        Ok(IgnoreReview {
            previous,
            changes: changes.clone(),
        })
    }

    pub fn add_ignore_rule(&self, review: &IgnoreReview, rule: &str) -> Result<()> {
        self.add_ignore_rule_for(review, rule, None).map(|_| ())
    }

    /// A successful append can still leave the selected untracked file
    /// visible. Return a notice for that case without undoing either rule.
    pub fn add_ignore_rule_for(
        &self,
        review: &IgnoreReview,
        rule: &str,
        target: Option<&Path>,
    ) -> Result<Option<String>> {
        if rule.trim().is_empty() || rule.starts_with('#') || rule.contains(['\n', '\r', '\0']) {
            return Err(Error::other("Enter one Git ignore pattern."));
        }
        let _index = Index::new(&self.root, self.changes_guard(&[])?)?;
        self.check_changes(&review.changes)?;
        review.append(self, rule)?;
        let Some(file) = target
            .and_then(|path| review.changes.file(path, ChangeSide::Unstaged).ok())
            .filter(|file| {
                file.unstaged == Some('?')
                    && IgnoreReview::literal(&file.path, false).is_ok_and(|literal| literal == rule)
            })
        else {
            return Ok(None);
        };
        // Check the actual untracked set with a literal path. check-ignore -v
        // can succeed for a negation, so only use it to explain the result.
        let visible = run(git(&self.root)
            .args(["ls-files", "--others", "--exclude-standard", "-z", "--"])
            .arg(&file.path));
        let path = file.path.display();
        Ok(match visible {
            Ok(paths) if paths.is_empty() => None,
            Ok(paths)
                if paths.strip_suffix(&[0]) == Some(file.path.as_os_str().as_encoded_bytes()) =>
            {
                let mut note = format!("Root rule added · {path} still visible");
                if let Some(reason) = self.ignore_override(file) {
                    note.push_str(&format!(" · {reason}"));
                }
                Some(note)
            }
            _ => Some(format!(
                "Root rule added · Could not verify whether Git ignores {path}"
            )),
        })
    }

    fn ignore_override(&self, file: &WorkingFile) -> Option<String> {
        // check-ignore rejects --literal-pathspecs. A leading "./" keeps a
        // filename starting with ':' from being parsed as pathspec magic.
        let query = format!("./{}", file.path.to_str()?);
        let raw = run(git(&self.root)
            .args([
                "--no-literal-pathspecs",
                "check-ignore",
                "-v",
                "-z",
                "--stdin",
            ])
            .stdin(input(format!("{query}\0").as_bytes()).ok()?))
        .ok()?;
        let mut fields = std::str::from_utf8(&raw).ok()?.split_terminator('\0');
        let source = fields.next()?;
        let line = fields.next()?.parse::<usize>().ok()?;
        let pattern = fields.next()?;
        let path = fields.next()?;
        (pattern.starts_with('!') && path == query && fields.next().is_none())
            .then(|| format!("Overridden by {pattern} at {source}:{line}"))
    }

    /// Delete one reviewed, untracked regular file. Derive its exact rule
    /// here so a folder or custom pattern cannot expand the deletion scope.
    pub fn delete_and_ignore(&self, review: &IgnoreReview, path: &Path) -> Result<()> {
        let file = review.changes.file(path, ChangeSide::Unstaged)?;
        if !file.can_delete_and_ignore() {
            return Err(Error::other(
                "Choose one untracked regular file other than .gitignore.",
            ));
        }
        let rule = IgnoreReview::literal(path, false)?;
        let _index = Index::new(&self.root, self.changes_guard(&[])?)?;
        self.check_changes(&review.changes)?;
        let verify = || {
            let current = disk_version(&self.root, path)?.ok_or_else(stale)?;
            file.content.check(Content::File(current))
        };
        verify()?;
        // A failed rule write must leave the file intact. Once the rule is
        // visible, status can hide the path, so check its bytes directly.
        review.append(self, &rule)?;
        let remove = || {
            self.check_head()?;
            // A deeper .gitignore can override the root rule. Ask Git for
            // the effective ignored set using the same literal path.
            let ignored = run(git(&self.root)
                .args([
                    "ls-files",
                    "--others",
                    "--ignored",
                    "--exclude-standard",
                    "-z",
                    "--",
                ])
                .arg(path))?;
            if ignored.strip_suffix(&[0]) != Some(path.as_os_str().as_encoded_bytes()) {
                return Err(Error::other(
                    "The file is not ignored. Check for overriding rules in a nested .gitignore.",
                ));
            }
            verify()?;
            fs::remove_file(self.root.join(path))
        };
        remove().map_err(|error| {
            Error::other(format!(
                "Added {rule} to .gitignore but could not delete {}. {error}",
                path.display()
            ))
        })
    }
}

#[derive(Debug)]
pub struct IgnoreReview {
    previous: Snapshot,
    changes: WorkingChanges,
}

impl IgnoreReview {
    fn append(&self, repo: &Repository, rule: &str) -> Result<()> {
        let mut text = self.previous.text().to_owned();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(rule);
        text.push('\n');
        self.previous.save(repo, &text)?;
        Ok(())
    }

    /// Escape gitignore metacharacters, including trailing spaces, so the
    /// default rule for a file cannot silently match a group of similar names.
    pub fn literal(path: &Path, folder: bool) -> Result<String> {
        let mut result = String::new();
        for part in path.components() {
            let std::path::Component::Normal(name) = part else {
                return Err(stale());
            };
            result.push('/');
            for ch in name.to_str().ok_or_else(stale)?.chars() {
                if matches!(ch, '\n' | '\r') {
                    return Err(Error::other(
                        "A newline cannot be represented in a Git ignore rule.",
                    ));
                }
                if matches!(ch, '\\' | '*' | '?' | '[' | ']' | ' ') {
                    result.push('\\');
                }
                result.push(ch);
            }
        }
        if result.is_empty() {
            return Err(Error::other("Choose a folder inside the working tree."));
        }
        if folder {
            result.push('/');
        }
        Ok(result)
    }
}

#[cfg(test)]
thread_local! {
    static HASH_READS: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[test]
fn discard_review_hashes_only_the_selected_files_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    run(git(root).args(["init", "-b", "main"]))?;
    fs::write(root.join("small"), b"small")?;
    fs::File::create(root.join("large"))?.set_len(64 * 1024 * 1024)?;
    let repo = Repository::open(root)?;
    let seen = repo.working_changes()?;
    // Count LuXoGit reads after the original Changes snapshot, separately
    // from Git's own work to refresh status.
    HASH_READS.take();
    let reads = |paths: &[PathBuf]| -> Result<Vec<std::ffi::OsString>> {
        repo.review_discard(&seen, paths)?;
        Ok(HASH_READS
            .take()
            .into_iter()
            .map(|p| p.file_name().unwrap().to_owned())
            .collect())
    };
    let small = reads(&["small".into()])?;
    let large = reads(&["large".into()])?;
    let both = reads(&["small".into(), "large".into()])?;
    assert_eq!(
        [small, large, both],
        [vec!["small"], vec!["large"], vec!["large", "small"]]
    );
    // A changed status is already stale. Do not hash the resized file.
    fs::File::options()
        .write(true)
        .open(root.join("large"))?
        .set_len(64 * 1024 * 1024 + 1)?;
    assert!(repo.review_discard(&seen, &["small".into()]).is_err());
    assert!(HASH_READS.take().is_empty());
    Ok(())
}

#[test]
fn stash_picker_and_drop_skip_file_hashes_and_save_rechecks_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let command = |args: &[&str]| {
        run(git(root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
            .args(args))
    };
    command(&["init", "-b", "main"])?;
    let tracked = root.join("tracked");
    fs::write(&tracked, "initial")?;
    command(&["add", "tracked"])?;
    command(&["commit", "-qm", "Base"])?;
    fs::write(&tracked, "saved")?;
    command(&["stash", "push", "-qm", "Saved"])?;
    fs::write(&tracked, "work")?;
    fs::write(root.join("staged"), "index")?;
    command(&["add", "staged"])?;
    fs::File::create(root.join("large"))?.set_len(8 * 1024 * 1024)?;
    let repo = Repository::open(root)?;
    let reads = || {
        let mut paths = HASH_READS.take();
        paths.sort();
        paths
            .into_iter()
            .map(|p| p.file_name().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let picker = repo.stash_picker()?;
    picker.entries[0].preview(&repo, Path::new("tracked"))?;
    let browse = reads();
    picker.restore(&repo, 0, crate::stash::Action::Drop)?;
    let drop_reads = reads();
    let review = repo.stash_review()?;
    let save = reads();
    let time = fs::metadata(&tracked)?.modified()?;
    fs::write(&tracked, "edit")?;
    fs::File::options()
        .write(true)
        .open(&tracked)?
        .set_modified(time)?;
    assert_eq!(fs::metadata(&tracked)?.modified()?, time);
    let error = review.save(&repo, "stale", true).unwrap_err();
    assert!(error.to_string().contains("changed"), "{error}");
    let verify = reads();
    assert!(repo.stashes()?.is_empty());
    assert_eq!(fs::read_to_string(&tracked)?, "edit");
    assert!(
        browse.is_empty() && drop_reads.is_empty(),
        "browse {browse:?}, drop {drop_reads:?}, save {save:?}, verify {verify:?}"
    );
    assert_eq!(save, ["large", "staged", "tracked"]);
    assert_eq!(verify, save);
    Ok(())
}
