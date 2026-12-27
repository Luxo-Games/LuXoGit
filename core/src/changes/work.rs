//! Working-copy edits use the reviewed index as the source of truth.
//! A deletion of an untracked file is always a separate operation.
use super::*;
use crate::file::{Snapshot, checked};

impl WorkingDiff {
    pub fn untracked(&self) -> bool {
        self.changes
            .file(&self.path, ChangeSide::Unstaged)
            .is_ok_and(|f| f.unstaged == Some('?'))
    }
}

impl Repository {
    fn check_discard(&self, view: &WorkingDiff, untracked: bool) -> Result<Index> {
        let index = Index::new(&self.root, self.changes_guard(&[])?)?;
        let file = view.changes.file(&view.path, ChangeSide::Unstaged)?;
        if view.side != ChangeSide::Unstaged
            || !view.changes.operations.is_empty()
            || view.untracked() != untracked
            || file.unmerged
            || !matches!(file.work_mode.as_str(), "100644" | "100755" | "000000")
            || file
                .index
                .as_ref()
                .is_some_and(|e| !matches!(e.mode.as_str(), "100644" | "100755"))
            || file.index.is_none() != untracked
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
            // changes. Snapshot::save preserves the file's line endings.
            let snapshot = self.work_file(&view.path, Some(""))?;
            let normalize = |text: &str| text.replace("\r\n", "\n");
            if snapshot.text() != normalize(&view.after) {
                return Err(Error::other(
                    "This file uses a working-tree conversion. Discard the whole file in Git.",
                ));
            }
            let updated = normalize(&view.rebuild(selected, false)?);
            snapshot.save(self, &updated)?;
        } else {
            // checkout-index accepts an exact filename. It can restore a
            // missing file and its mode without touching the actual index.
            run(index
                .command(&self.root)
                .args(["checkout-index", "--force", "--"])
                .arg(&view.path))?;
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
        if rule.trim().is_empty() || rule.starts_with('#') || rule.contains(['\n', '\r', '\0']) {
            return Err(Error::other("Enter one Git ignore pattern."));
        }
        let _index = Index::new(&self.root, self.changes_guard(&[])?)?;
        self.check_changes(&review.changes)?;
        let mut text = review.previous.text().to_owned();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(rule);
        text.push('\n');
        review.previous.save(self, &text)?;
        Ok(())
    }
}

#[derive(Debug)]
pub struct IgnoreReview {
    previous: Snapshot,
    changes: WorkingChanges,
}

impl IgnoreReview {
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
