//! Stash previews pin the checkout, changed paths and complete stash order.
//! Apply by immutable object ID. Removing a reflog entry is a separate step.
use crate::{
    Change, Commit, Diff, Repository, WorkingChanges,
    checkout::WriteGuard,
    git::{diagnostic, git, lookup, run},
    inspect::path,
    review::{check_hidden_entries, git_path},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Error, Result, Seek, Write},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub message: String,
    commit: Commit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub changes: WorkingChanges,
    pub entries: Vec<Entry>,
    pub retained: Option<String>,
    pub(crate) versions: BTreeMap<PathBuf, Option<[u8; 32]>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Apply,
    Pop,
    Drop,
}

/// What a parent stash can capture from a single status row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    File,
    StagedPointer,
    Keep(&'static str),
}

impl Target {
    pub fn selectable(self) -> bool {
        !matches!(self, Self::Keep(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Staged,
    Unstaged,
    Untracked,
}

pub struct SavedPatch {
    pub part: Part,
    pub status: char,
    pub text: Result<String>,
}

fn stale() -> Error {
    Error::other("The stash list or checkout changed. Refresh and choose a stash again.")
}

fn valid(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}

fn list(root: &Path) -> Result<Vec<Entry>> {
    let output = run(git(root).args([
        "stash",
        "list",
        "--format=%H%x00%P%x00%gs%x00%an%x00%aI%x00%cn%x00%cI%x00%s",
        "-z",
    ]))?;
    let fields = String::from_utf8_lossy(&output);
    let mut fields = fields.split_terminator('\0');
    let mut entries = vec![];
    while let Some(id) = fields.next() {
        let parents = fields
            .next()
            .ok_or_else(stale)?
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let message = fields.next().ok_or_else(stale)?.to_owned();
        if !valid(id) || !(2..=3).contains(&parents.len()) || parents.iter().any(|p| !valid(p)) {
            return Err(Error::other(
                "Unsupported stash entry. Inspect the stash list in Git.",
            ));
        }
        let mut field = || fields.next().map(str::to_owned).ok_or_else(stale);
        entries.push(Entry {
            message,
            commit: Commit {
                id: id.into(),
                parents,
                author: field()?,
                authored: field()?,
                committer: field()?,
                committed: field()?,
                subject: field()?,
            },
        });
    }
    Ok(entries)
}

fn marker(root: &Path) -> Result<PathBuf> {
    Ok(git_path(root, &["--absolute-git-dir"])?.join("LUXOGIT_STASH"))
}

impl Repository {
    pub fn stashes(&self) -> Result<Vec<Entry>> {
        list(&self.root)
    }

    pub fn stash_review(&self) -> Result<Review> {
        let mut review = self.stash_snapshot(self.working_changes()?)?;
        // A same-size edit with its timestamp restored must still invalidate
        // a selective save. Missing keys cannot be safely removed individually.
        review.versions = review
            .changes
            .files
            .iter()
            .filter(|file| file.stash_target() == Target::File)
            .filter_map(|file| {
                file.stash_version(&self.root)
                    .ok()
                    .map(|version| (file.path.clone(), version))
            })
            .collect();
        Ok(review)
    }

    /// Browsing saved stashes never needs to hash dirty working files.
    pub fn stash_picker(&self) -> Result<Review> {
        self.stash_snapshot(self.stash_status()?)
    }

    fn stash_snapshot(&self, changes: WorkingChanges) -> Result<Review> {
        let entries = self.stashes()?;
        let file = marker(&self.root)?;
        let retained = match fs::symlink_metadata(&file) {
            Ok(meta) if meta.is_file() && meta.len() <= 66 => {
                let id = fs::read_to_string(file)?.trim().to_owned();
                entries.iter().any(|e| e.id() == id).then_some(id)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            _ => return Err(Error::other("Unexpected Git stash recovery file.")),
        };
        Ok(Review {
            changes,
            entries,
            retained,
            versions: BTreeMap::new(),
        })
    }
}

fn paths(bytes: &[u8]) -> impl Iterator<Item = Result<PathBuf>> {
    bytes.split(|&v| v == 0).filter(|s| !s.is_empty()).map(path)
}

impl Entry {
    pub fn id(&self) -> &str {
        &self.commit.id
    }

    pub fn base(&self) -> &str {
        &self.commit.parents[0]
    }

    pub fn into_commit(self) -> Commit {
        self.commit
    }

    /// Keep all comparisons pinned to this stash object, even after a new
    /// stash or commit changes the checkout and reflog numbering.
    pub fn preview(&self, repo: &Repository, file: &Path) -> Result<Vec<SavedPatch>> {
        let index = &self.commit.parents[1];
        let mut patches = vec![];
        let mut read = |part, range: Diff, status| {
            let change = Change {
                status,
                path: file.to_owned(),
                from: None,
            };
            let text = range
                .inspect_patch(repo, &change)
                .and_then(|(text, binary)| {
                    if let Some(bytes) = binary {
                        Err(Error::other(format!(
                            "Binary file · {bytes} bytes. No text preview."
                        )))
                    } else {
                        Ok(text)
                    }
                });
            patches.push(SavedPatch { part, status, text });
        };
        for (part, base, tip) in [
            (Part::Staged, self.base(), index.as_str()),
            (Part::Unstaged, index.as_str(), self.id()),
        ] {
            let raw = run(git(&repo.root)
                .args([
                    "diff-tree",
                    "-r",
                    "--ignore-submodules=none",
                    "--no-renames",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--name-status",
                    "-z",
                    base,
                    tip,
                    "--",
                ])
                .arg(file))?;
            let mut fields = raw.split(|&byte| byte == 0).filter(|s| !s.is_empty());
            while let Some(status) = fields.next() {
                let name = path(fields.next().ok_or_else(stale)?)?;
                if name == file {
                    read(
                        part,
                        Diff::between(base, tip),
                        char::from(*status.first().ok_or_else(stale)?),
                    );
                }
            }
        }
        if let Some(extra) = self.commit.parents.get(2) {
            let raw = run(git(&repo.root)
                .args(["ls-tree", "-r", "--name-only", "-z", extra, "--"])
                .arg(file))?;
            if paths(&raw).any(|p| p.as_deref().is_ok_and(|p| p == file)) {
                read(
                    Part::Untracked,
                    Diff {
                        base: None,
                        tip: extra.clone(),
                    },
                    'A',
                );
            }
        }
        if patches.is_empty() {
            return Err(stale());
        }
        Ok(patches)
    }

    pub fn files(&self, repo: &Repository) -> Result<Vec<PathBuf>> {
        let mut files = BTreeSet::new();
        // Include index-only edits, even when the working file matched HEAD.
        for tip in [self.id(), &self.commit.parents[1]] {
            let raw = run(git(&repo.root).args([
                "diff-tree",
                "-r",
                "--ignore-submodules=none",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--name-only",
                "-z",
                self.base(),
                tip,
                "--",
            ]))?;
            for file in paths(&raw) {
                files.insert(file?);
            }
        }
        if let Some(tree) = self.commit.parents.get(2) {
            let raw =
                run(git(&repo.root).args(["ls-tree", "-r", "--name-only", "-z", tree, "--"]))?;
            for file in paths(&raw) {
                files.insert(file?);
            }
        }
        Ok(files.into_iter().collect())
    }
}

fn path_key(p: PathBuf) -> PathBuf {
    #[cfg(windows)]
    let p = PathBuf::from(p.to_string_lossy().to_lowercase());
    p
}

fn overlapping<'a>(affected: &'a BTreeSet<PathBuf>, name: &Path) -> Option<&'a PathBuf> {
    name.ancestors().find_map(|a| affected.get(a)).or_else(|| {
        affected
            .range(name.to_path_buf()..)
            .next()
            .filter(|p| p.starts_with(name))
    })
}

/// Reject hidden edits on affected paths. Return whether other flagged
/// paths need protection from the hard reset inside `git stash push`.
pub(crate) fn check_stash_flags(cmd: &mut Command, files: &[PathBuf]) -> Result<bool> {
    let affected = files.iter().cloned().map(path_key).collect();
    check_hidden_entries(cmd, |name, flag| {
        if overlapping(&affected, &path_key(name.clone())).is_some() {
            return Err(Error::other(format!(
                "Git can hide edits to {}. Clear {flag} in Git and review the file again before saving or restoring a stash.",
                name.display()
            )));
        }
        Ok(())
    })
}

/// Stash apply can follow a rename in the current checkout. When Git
/// hides a path, include possible destinations even if diff and merge
/// have different rename thresholds or limits.
fn check_restore_flags(
    repo: &Repository,
    guard: &WriteGuard,
    entry: &Entry,
    files: &[PathBuf],
) -> Result<()> {
    let root = &repo.root;
    let head = repo.head.as_deref().ok_or_else(stale)?;
    if !check_stash_flags(&mut guard.command(root), files)? || entry.base() == head {
        return Ok(());
    }
    let raw = run(git(root).args([
        "diff-tree",
        "-r",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--name-status",
        "--diff-filter=AD",
        "-z",
        entry.base(),
        head,
        "--",
    ]))?;
    let mut fields = raw.split(|&b| b == 0);
    let mut removed = false;
    let mut added = Vec::new();
    while let Some(status) = fields.next().filter(|s| !s.is_empty()) {
        let name = fields.next().ok_or_else(stale)?;
        match status {
            b"D" => removed = true,
            b"A" => added.push(path(name)?),
            _ => return Err(stale()),
        }
    }
    if removed && !added.is_empty() {
        check_stash_flags(&mut guard.command(root), &added)?;
    }
    Ok(())
}

pub(crate) fn guard(
    repo: &Repository,
    files: &[PathBuf],
    entry: Option<&Entry>,
) -> Result<WriteGuard> {
    let root = &repo.root;
    let head = repo
        .head
        .as_deref()
        .ok_or_else(|| Error::other("Create a first commit before using stashes."))?;
    let guard = WriteGuard::new(root, head, head, &["post-checkout", "post-merge"])?;
    if lookup(
        root,
        &[
            "config",
            "--name-only",
            "--get-regexp",
            r"^merge\..*\.driver$",
        ],
    )?
    .is_some()
    {
        return Err(Error::other(
            "Custom merge drivers require stashing in Git.",
        ));
    }
    // A hard reset inside stash push, or a checkout from the saved tree,
    // must not replace an ignored file or silently bypass a content filter.
    let mut input = tempfile::tempfile()?;
    for file in files {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            input.write_all(file.as_os_str().as_bytes())?;
        }
        #[cfg(not(unix))]
        input.write_all(file.to_str().ok_or_else(stale)?.as_bytes())?;
        input.write_all(&[0])?;
    }
    for source in [None, Some(head)]
        .into_iter()
        .chain(entry.map(|e| Some(e.id())))
    {
        input.rewind()?;
        let attrs = run(git(root)
            .arg("check-attr")
            .args(source.map(|id| format!("--source={id}")))
            .args(["-z", "--stdin", "filter"])
            .stdin(input.try_clone()?))?;
        let mut fields = attrs.split(|&b| b == 0);
        for _ in files {
            if fields.next().is_none()
                || fields.next() != Some(b"filter")
                || !matches!(fields.next(), Some(b"unspecified" | b"unset"))
            {
                return Err(Error::other("Review and stash filtered content in Git."));
            }
        }
    }
    let affected = files.iter().cloned().map(path_key).collect::<BTreeSet<_>>();
    let ignored = run(git(root).args([
        "ls-files",
        "-z",
        "--others",
        "--ignored",
        "--exclude-standard",
    ]))?;
    for item in paths(&ignored) {
        let name = path_key(item?);
        if overlapping(&affected, &name).is_some() {
            return Err(Error::other(format!(
                "Move the ignored file {} out of the way first.",
                name.display()
            )));
        }
    }
    Ok(guard)
}

impl Review {
    pub fn blocker(&self) -> Option<String> {
        if !self.changes.operations.is_empty() {
            return Some(self.changes.operations.join(", "));
        }
        if self.changes.files.iter().any(|f| f.unmerged) {
            return Some(
                "Resolve and stage conflicts in Changes. Your stash is still saved.".into(),
            );
        }
        None
    }

    pub(crate) fn verify(&self, repo: &Repository) -> Result<()> {
        self.verify_review(&repo.stash_review()?)
    }

    fn verify_review(&self, current: &Review) -> Result<()> {
        if self != current {
            return Err(stale());
        }
        if let Some(reason) = self.blocker() {
            return Err(Error::other(reason));
        }
        Ok(())
    }

    pub fn save(&self, repo: &Repository, message: &str, include_untracked: bool) -> Result<()> {
        let files = self
            .changes
            .files
            .iter()
            .filter(|f| f.stash_target().selectable())
            .filter(|f| include_untracked || f.unstaged != Some('?') || f.staged.is_some())
            .map(|f| f.path.clone())
            .collect::<Vec<_>>();
        if files.is_empty() {
            return Err(Error::other("Choose changes to stash."));
        }
        // Git's whole-tree push ignores unstaged gitlinks, can save an
        // empty stash for an embedded repository, and treats a staged
        // pointer differently depending on unrelated file edits.
        if self
            .changes
            .files
            .iter()
            .any(|f| f.stash_target() != Target::File)
        {
            return self.save_selected(repo, message, &files);
        }
        if self
            .changes
            .files
            .iter()
            .any(|f| f.unstaged == Some('?') && f.staged.is_some())
        {
            return Err(Error::other(
                "Review the untracked replacement of a staged deletion in Git.",
            ));
        }
        let guard = guard(repo, &files, None)?;
        // Stash push can remove untracked obstructions during its hard reset.
        // Check the fresh status after hook approval, including either direction
        // of a file/directory replacement, before Git creates a stash.
        let current = repo.stash_review()?;
        if !include_untracked {
            let affected = files.iter().cloned().map(path_key).collect();
            for file in &current.changes.files {
                if file.unstaged == Some('?')
                    && let Some(tracked) = overlapping(&affected, &path_key(file.path.clone()))
                {
                    return Err(Error::other(format!(
                        "Restoring {} could remove the untracked path {} marked Keep. Move it before stashing.",
                        tracked.display(),
                        file.path.display()
                    )));
                }
            }
        }
        self.verify_review(&current)?;
        if check_stash_flags(&mut guard.command(&repo.root), &files)? {
            // A tracked file can be absent from status yet still be reset by
            // Git. Limit cleanup to the files the user could actually review.
            return self.save_selected(repo, message, &files);
        }
        let mut cmd = guard.command(&repo.root);
        // No path arguments here. Git's internal clean invokes its own pathspec.
        cmd.args(["--no-literal-pathspecs", "stash", "push"]);
        if include_untracked {
            cmd.arg("--include-untracked");
        }
        if !message.trim().is_empty() {
            cmd.arg("--message").arg(message.trim());
        }
        run(&mut cmd)?;
        if list(&repo.root)? == self.entries {
            return Err(Error::other(
                "Git saved no stash. Check the remaining files.",
            ));
        }
        Ok(())
    }

    pub fn restore(&self, repo: &Repository, index: usize, action: Action) -> Result<()> {
        let entry = self.entries.get(index).ok_or_else(stale)?;
        let root = &repo.root;
        let retained = self.retained.as_deref() == Some(entry.id());
        let file = marker(root)?;
        if action == Action::Drop {
            // Stash numbers are volatile. A newer push may have shifted this
            // object down the list. Never guess between duplicate entries.
            repo.check_head()?;
            let current = repo.stash_picker()?;
            let mut matching = current
                .entries
                .iter()
                .enumerate()
                .filter(|(_, other)| other.id() == entry.id());
            let (now, found) = matching.next().ok_or_else(stale)?;
            if matching.next().is_some() || entry != found || self.retained != current.retained {
                return Err(stale());
            }
            if let Some(reason) = current.blocker() {
                return Err(Error::other(reason));
            }
            let head = repo.head.as_deref().ok_or_else(stale)?;
            let guard = WriteGuard::new(root, head, head, &[])?;
            current.drop_entry(repo, now, &guard)?;
            if retained {
                fs::remove_file(file)?;
            }
            return Ok(());
        }
        if retained {
            return Err(Error::other(
                "This stash was already applied with conflicts. Review the saved copy before dropping it.",
            ));
        }
        if !self.changes.files.is_empty() {
            return Err(Error::other(
                "Commit or stash local changes before restoring a stash.",
            ));
        }
        let files = entry.files(repo)?;
        let guard = guard(repo, &files, Some(entry))?;
        self.verify(repo)?;
        check_restore_flags(repo, &guard, entry, &files)?;
        let output = guard
            .command(root)
            .args([
                "-c",
                "rerere.enabled=false",
                "-c",
                "stash.index=true",
                "stash",
                "apply",
                "--index",
                entry.id(),
            ])
            .output()?;
        if !output.status.success() {
            if !run(git(root).args(["ls-files", "--unmerged", "-z"]))?.is_empty() {
                let mut record = tempfile::NamedTempFile::new_in(file.parent().ok_or_else(stale)?)?;
                record.write_all(entry.id().as_bytes())?;
                record.persist(file).map_err(|e| e.error)?;
                return Err(Error::other(
                    "Stash retained. Resolve and stage the conflicts in Changes, then use Pop → Drop saved copy.",
                ));
            }
            return Err(Error::other(format!(
                "Stash retained. Check the working copy. {}",
                diagnostic(&output.stderr)
            )));
        }
        if action == Action::Pop {
            self.drop_entry(repo, index, &guard).map_err(|e| {
                Error::other(format!(
                    "Changes applied. The stash could not be dropped. {e}"
                ))
            })?;
        }
        Ok(())
    }

    fn drop_entry(&self, repo: &Repository, index: usize, guard: &WriteGuard) -> Result<()> {
        repo.check_head()?;
        // Never feed an old stash number to Git after an external push.
        if list(&repo.root)? != self.entries {
            return Err(stale());
        }
        run(guard
            .command(&repo.root)
            .args(["stash", "drop", &format!("stash@{{{index}}}")]))?;
        Ok(())
    }
}
