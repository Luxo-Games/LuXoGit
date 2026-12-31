//! Reviewed comparisons between HEAD, the index and the working copy.
use crate::{
    Repository, ResolutionSource,
    checkout::WriteGuard,
    git::{git, lookup, run},
    inspect::path,
    resolve::{RenameCache, Saved},
    review::{GitOperation, filter_overrides, git_path, operation_markers},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Error, ErrorKind, Result, Seek, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::SystemTime,
};

mod partial;
mod stash_paths;
mod tip;
mod work;
pub use partial::{StageSelection, WorkingDiff, WorkingLine};
pub use tip::{Amendment, ResetMode, TipEdit, TipReview};
pub(crate) use work::disk_version;
pub use work::{DiscardReview, IgnoreReview};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ChangeSide {
    Staged,
    Unstaged,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkingChanges {
    /// Ordered by path components, as produced by the status map.
    pub files: Vec<WorkingFile>,
    // Keep every Git path in the snapshot, including the two other entries
    // behind a single competing-rename review.
    rename_groups: Vec<[PathBuf; 3]>,
    pub operations: Vec<String>,
    pub resolution_source: Option<ResolutionSource>,
    pub merge_parents: Vec<String>,
    // Resolution records are scoped to one merge, even if a later
    // operation happens to use the same parent IDs.
    merge_started: Option<SystemTime>,
    pub merge_message: String,
    pub transplant: Option<crate::Transplant>,
    pub transplant_source: Option<String>,
    unstaged_merge_file: bool,
    root: PathBuf,
    head: Option<String>,
    branch: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorkingFile {
    pub path: PathBuf,
    pub staged: Option<char>,
    pub unstaged: Option<char>,
    pub unmerged: bool,
    head: Option<Entry>,
    index: Option<Entry>,
    work_mode: String,
    // Porcelain v2 distinguishes a changed checkout from edits within it.
    submodule: [u8; 4],
    conflict: String,
    work_stamp: Option<(u64, SystemTime)>,
    // Raw working bytes, before Git's EOL conversion. Keep a failed read
    // distinguishable from a deletion without blocking unrelated files.
    content: Content,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Content {
    #[default]
    None,
    // A picker snapshot cannot stand in for a reviewed file or a deletion.
    Deferred,
    File([u8; 32]),
    Link([u8; 32]),
    Unreadable,
}

impl Content {
    fn read(root: &Path, path: &Path, link: bool) -> Self {
        if link {
            // Git stores the literal target, even for a dangling link.
            // Never open the target or normalize its path components.
            use sha2::{Digest, Sha256};
            return fs::read_link(root.join(path)).map_or(Self::Unreadable, |target| {
                Self::Link(Sha256::digest(target.as_os_str().as_encoded_bytes()).into())
            });
        }
        working_hash(root, path).map_or(Self::Unreadable, Self::File)
    }

    fn check(self, current: Self) -> Result<()> {
        if self == Self::Unreadable || self != current {
            return Err(stale());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Entry {
    mode: String,
    id: String,
}

fn entry(mode: &str, id: &str) -> Option<Entry> {
    (mode != "000000").then(|| Entry {
        mode: mode.into(),
        id: id.into(),
    })
}

fn unsaved() -> Error {
    Error::other("Resolve and save this conflict before staging.")
}

fn stale() -> Error {
    Error::other(
        "The checkout, index or working file changed. Refresh Changes and review it again.",
    )
}

// Git's %P deliberately hides every parent at a shallow boundary. Only an
// actual root can safely be treated as a patch against the empty tree.
pub(crate) fn ancestry_blocker(
    root: &Path,
    id: &str,
    parents: &[String],
) -> Result<Option<String>> {
    if !parents.is_empty() {
        return Ok(None);
    }
    root_blocker(root, id, run)
}

pub(crate) fn root_blocker(
    root: &Path,
    id: &str,
    run: impl FnOnce(&mut Command) -> Result<Vec<u8>>,
) -> Result<Option<String>> {
    let raw = run(git(root).args(["cat-file", "commit", id]))?;
    let hidden = raw
        .split(|&b| b == b'\n')
        .take_while(|line| !line.is_empty())
        .any(|line| line.starts_with(b"parent "));
    Ok(hidden.then(|| {
        "Git hides this commit's parents at a shallow boundary. Deepen the clone with git fetch --deepen=1 and refresh history.".into()
    }))
}

impl WorkingChanges {
    fn splits_rename(&self, include: impl Fn(&Path) -> bool) -> bool {
        self.rename_groups.iter().any(|paths| {
            let count = paths.iter().filter(|path| include(path)).count();
            count != 0 && count != paths.len()
        })
    }

    pub fn rename_paths(&self, path: &Path) -> Option<&[PathBuf; 3]> {
        self.rename_groups
            .iter()
            .find(|paths| paths.iter().any(|p| p == path))
    }

    pub fn reviews<'a>(&'a self, saved: &[PathBuf]) -> impl Iterator<Item = &'a WorkingFile> {
        self.review_indices(saved).map(|i| &self.files[i])
    }

    /// Indices into this snapshot's files, one per review even for competing renames.
    pub fn review_indices(&self, saved: &[PathBuf]) -> impl Iterator<Item = usize> {
        (0..self.files.len()).filter(move |&i| {
            let file = &self.files[i];
            self.rename_paths(&file.path).is_none_or(|paths| {
                paths
                    .iter()
                    .find(|p| saved.contains(p))
                    .unwrap_or(&paths[0])
                    == &file.path
            })
        })
    }

    pub fn commit_blocker(&self) -> Option<String> {
        if !self.operations.is_empty()
            && self.resolution_source != Some(ResolutionSource::Merge)
            && self.transplant.is_none()
        {
            return Some(format!(
                "{}. Continue the operation in Git.",
                self.operations.join(", ")
            ));
        }
        if self.files.iter().any(|f| f.unmerged) {
            return Some("Resolve and stage all conflicts first.".into());
        }
        if self.unstaged_merge_file {
            return Some("Stage the remaining merge changes before finishing.".into());
        }
        // Choosing the current side for every conflict can leave an
        // unchanged tree. Recording the other parent is still meaningful.
        if self.merge_parents.is_empty() && self.files.iter().all(|f| f.staged.is_none()) {
            return Some("Stage a change before committing.".into());
        }
        None
    }

    /// Status comes from a path-ordered map. Look up only the saved paths
    /// when a paused operation has many unrelated changes.
    pub fn file_status(&self, path: &Path) -> Option<&WorkingFile> {
        let i = self
            .files
            .binary_search_by(|file| file.path.as_path().cmp(path))
            .ok()?;
        Some(&self.files[i])
    }

    fn file(&self, path: &Path, side: ChangeSide) -> Result<&WorkingFile> {
        self.files
            .iter()
            .find(|f| {
                f.path.as_os_str() == path.as_os_str()
                    && match side {
                        ChangeSide::Staged => f.staged.is_some(),
                        ChangeSide::Unstaged => f.unstaged.is_some(),
                    }
            })
            .ok_or_else(stale)
    }
}

enum Fingerprints<'a> {
    Skip,
    Read(Option<&'a WorkingChanges>),
}

fn parse_status(
    root: &Path,
    bytes: &[u8],
    fingerprints: Fingerprints<'_>,
) -> Result<Vec<WorkingFile>> {
    let bad = || Error::other("Incomplete Git working changes record.");
    let mut files = BTreeMap::new();
    let mut untracked_dirs = BTreeSet::new();
    for record in bytes.split(|&v| v == 0).filter(|r| !r.is_empty()) {
        // Renames are deliberately two paths. Either half can be staged
        // independently, including a replacement of a staged deletion.
        let n = match record.first() {
            Some(b'?') => 1,
            Some(b'1') => 8,
            Some(b'u') => 10,
            _ => return Err(bad()),
        };
        let mut fields = record.splitn(n + 1, |&b| b == b' ');
        let header = fields
            .by_ref()
            .take(n)
            .map(std::str::from_utf8)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| bad())?;
        let name = path(fields.next().ok_or_else(bad)?)?;
        let file = files.entry(name.clone()).or_insert_with(|| WorkingFile {
            path: name.clone(),
            ..Default::default()
        });
        let status = |c: u8| (c != b'.').then_some(char::from(c));
        match header.as_slice() {
            ["?"] => {
                file.unstaged = Some('?');
                // Path treats "vendor" and "vendor/" as equal. A staged
                // deletion can have supplied the spelling without the slash.
                if name.as_os_str().as_encoded_bytes().ends_with(b"/") {
                    untracked_dirs.insert(name);
                }
            }
            ["1", xy, sub, mh, mi, mw, h, i] if xy.len() == 2 => {
                file.staged = status(xy.as_bytes()[0]);
                file.unstaged = status(xy.as_bytes()[1]).or(file.unstaged);
                file.submodule = sub.as_bytes().try_into().map_err(|_| bad())?;
                file.head = entry(mh, h);
                file.index = entry(mi, i);
                file.work_mode = (*mw).into();
            }
            ["u", _, _, _, ours, _, mw, _, id, _] => {
                file.unmerged = true;
                file.unstaged = Some('U');
                file.head = entry(ours, id);
                file.work_mode = (*mw).into();
                file.conflict = header.join(" ");
            }
            _ => return Err(bad()),
        }
    }
    for file in files.values_mut().filter(|f| f.unstaged.is_some()) {
        match fs::symlink_metadata(root.join(&file.path)) {
            Ok(meta) => {
                file.work_stamp = Some((meta.len(), meta.modified()?));
                if file.unstaged == Some('?') {
                    // With --untracked-files=all Git walks ordinary folders
                    // but reports an embedded repository as one directory.
                    file.work_mode = if meta.is_dir() && untracked_dirs.contains(&file.path) {
                        "untracked-repository"
                    } else {
                        untracked_mode(&meta)
                    }
                    .into();
                }
                let link = meta.is_symlink() && file.work_mode == "120000";
                if meta.is_file() || link {
                    let Fingerprints::Read(previous) = fingerprints else {
                        file.content = Content::Deferred;
                        continue;
                    };
                    // The status map and the previous snapshot are both
                    // sorted by Git path. Reuse an existing review on a
                    // background poll, never to authorize staging.
                    let cached = previous.and_then(|old| {
                        let prior = old.file_status(&file.path)?;
                        (prior.work_stamp == file.work_stamp
                            && prior.work_mode == file.work_mode
                            && matches!(
                                (prior.content, link),
                                (Content::File(_), false) | (Content::Link(_), true)
                            ))
                        .then_some(prior.content)
                    });
                    file.content = cached.unwrap_or_else(|| Content::read(root, &file.path, link));
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => (),
            Err(e) => return Err(e),
        }
    }
    Ok(files.into_values().collect())
}

fn working_hash(root: &Path, path: &Path) -> Result<[u8; 32]> {
    crate::file::check_status_file(root, path)?;
    work::file_hash(&root.join(path))
}

fn untracked_mode(meta: &fs::Metadata) -> &'static str {
    if !meta.is_file() {
        return "unsupported";
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Git records the owner's execute bit, even for a partial add.
        if meta.permissions().mode() & 0o100 != 0 {
            return "100755";
        }
    }
    "100644"
}

impl Repository {
    pub fn working_changes(&self) -> Result<WorkingChanges> {
        self.refresh_working_changes(None)
    }

    /// An automatic poll may keep the existing content review for unchanged
    /// paths. Explicit refreshes take a new review, even with identical times.
    pub fn refresh_working_changes(
        &self,
        previous: Option<&WorkingChanges>,
    ) -> Result<WorkingChanges> {
        let previous = previous.filter(|old| old.root == self.root);
        self.read_changes(Fingerprints::Read(previous), &RenameCache::default())
    }

    pub(crate) fn stash_status(&self) -> Result<WorkingChanges> {
        self.read_changes(Fingerprints::Skip, &RenameCache::default())
    }

    fn read_changes(
        &self,
        fingerprints: Fingerprints<'_>,
        renames: &RenameCache,
    ) -> Result<WorkingChanges> {
        self.check_head()?;
        let root = &self.root;
        let dir = git_path(root, &["--absolute-git-dir"])?;
        let operations = operation_markers(&dir)?;
        let (resolution_source, pending) =
            crate::resolve::resolution_source(self, &dir, &operations)?;
        let mut merge_parents = vec![];
        let mut merge_started = None;
        let mut merge_message = String::new();
        if operations.contains(&GitOperation::Merge) {
            let head = self.head.as_ref().ok_or_else(stale)?;
            merge_parents.push(head.clone());
            let marker = dir.join("MERGE_HEAD");
            merge_started = Some(marker.metadata()?.modified()?);
            let other = fs::read_to_string(marker)?;
            for id in other.lines() {
                if id.len() != head.len() || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(Error::other("Invalid merge parent."));
                }
                merge_parents.push(id.into());
            }
            if merge_parents.len() < 2 {
                return Err(stale());
            }
            // Let Git interpret the repository's comment prefix. Strip only
            // the generated template, never the text submitted by the user.
            let message = run(git(root)
                .args(["stripspace", "--strip-comments"])
                .stdin(fs::File::open(dir.join("MERGE_MSG"))?))?;
            merge_message = String::from_utf8(message)
                .map_err(Error::other)?
                .trim()
                .into();
        }
        // Porcelain v2 can include a stash count even with a clean checkout.
        // This snapshot needs only paths. The picker reads stashes separately.
        let status = run(git(root).args(filter_overrides(root)?).args([
            "-c",
            "status.showStash=false",
            "status",
            "--porcelain=v2",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ]))?;
        let files = parse_status(root, &status, fingerprints)?;
        let mut unstaged_merge_file = pending.as_ref().is_some_and(|item| {
            files.iter().any(|f| {
                f.unstaged.is_some_and(|code| {
                    code != '?' || item.paths.contains(&f.path) || f.staged.is_some()
                })
            })
        });
        if let Some(item) = &pending {
            merge_message = item.message.clone();
        }
        if !merge_parents.is_empty() {
            // An unstaged addition from the incoming tree becomes an
            // untracked file. Don't require staging unrelated scratch files.
            let untracked = files
                .iter()
                .filter(|f| f.unstaged == Some('?'))
                .map(|f| &f.path)
                .collect::<std::collections::BTreeSet<_>>();
            unstaged_merge_file = files.iter().any(|f| {
                f.unstaged.is_some_and(|s| s != '?') || (f.staged.is_some() && f.unstaged.is_some())
            });
            if !untracked.is_empty() {
                for parent in &merge_parents[1..] {
                    let paths = run(git(root).args([
                        "diff-tree",
                        "-r",
                        "--name-only",
                        "-z",
                        "--no-renames",
                        "--no-ext-diff",
                        "--no-textconv",
                        &merge_parents[0],
                        parent,
                        "--",
                    ]))?;
                    for raw in paths.split(|&v| v == 0).filter(|s| !s.is_empty()) {
                        unstaged_merge_file |= untracked.contains(&path(raw)?);
                    }
                }
            }
        }
        let mut rename_groups = vec![];
        if let [head, incoming] = merge_parents.as_slice()
            && ["u DD ", "u AU ", "u UA "]
                .iter()
                .all(|kind| files.iter().any(|f| f.conflict.starts_with(kind)))
        {
            // Inconclusive detection still leaves all paths available for
            // read-only inspection and external resolution.
            rename_groups = renames
                .groups(root, head, incoming)
                .unwrap_or_default()
                .iter()
                .filter(|paths| {
                    paths
                        .iter()
                        .zip(["u DD ", "u AU ", "u UA "])
                        .all(|(path, kind)| {
                            files
                                .iter()
                                .any(|f| &f.path == path && f.conflict.starts_with(kind))
                        })
                })
                .cloned()
                .collect();
        }
        // The stash marker can outlive the conflict until its retained
        // copy is dropped. It cannot authorize editing after resolution.
        let resolution_source = resolution_source.filter(|source| {
            *source != ResolutionSource::Stash || files.iter().any(|file| file.unmerged)
        });
        Ok(WorkingChanges {
            files,
            rename_groups,
            unstaged_merge_file,
            transplant: pending.as_ref().map(|p| p.op),
            transplant_source: pending.map(|p| p.id),
            operations: operations.into_iter().map(GitOperation::message).collect(),
            resolution_source,
            merge_parents,
            merge_started,
            merge_message,
            root: root.clone(),
            head: self.head.clone(),
            branch: self.branch.clone(),
        })
    }

    pub(crate) fn check_changes(&self, seen: &WorkingChanges) -> Result<()> {
        if self.refresh_working_changes(Some(seen))? != *seen {
            return Err(stale());
        }
        Ok(())
    }

    // Re-read only the requested working files, both under the index lock
    // before preparation and just before publishing the private index.
    fn check_stage(
        &self,
        index: &Index,
        seen: &WorkingChanges,
        side: ChangeSide,
        include: impl Fn(&Path) -> bool,
    ) -> Result<()> {
        if seen.root != self.root
            || self.read_changes(Fingerprints::Read(Some(seen)), &index.renames)? != *seen
        {
            return Err(stale());
        }
        if side == ChangeSide::Unstaged {
            for file in seen
                .files
                .iter()
                .filter(|f| f.unstaged.is_some() && include(&f.path))
            {
                if file.content != Content::None {
                    let link = matches!(file.content, Content::Link(_));
                    file.content
                        .check(Content::read(&self.root, &file.path, link))?;
                }
            }
        }
        Ok(())
    }

    fn changes_guard(&self, hooks: &[&str]) -> Result<WriteGuard> {
        if hooks.is_empty() {
            return WriteGuard::only(&self.root, &["post-index-change"]);
        }
        let head = self.head.as_deref().unwrap_or("HEAD");
        WriteGuard::new(&self.root, head, head, hooks)
    }
}

// Prepare changes in a private index while holding Git's conventional
// index.lock. A rejected operation drops the lock and leaves every staged
// entry intact. Only successful staging replaces the real index.
struct Index {
    guard: WriteGuard,
    renames: RenameCache,
    lock: tempfile::NamedTempFile,
    real: PathBuf,
    work: tempfile::TempDir,
}

pub(crate) fn lock_index(root: &Path) -> Result<(PathBuf, tempfile::NamedTempFile)> {
    let real = git_path(root, &["--path-format=absolute", "--git-path", "index"])?;
    let parent = real.parent().ok_or_else(stale)?;
    let lock = tempfile::Builder::new()
        .prefix("index.lock")
        .rand_bytes(0)
        .tempfile_in(parent)
        .map_err(|e| Error::other(format!("Could not lock the Git index. {e}")))?;
    Ok((real, lock))
}

// Git rechecks same-size edits whose timestamp ties the index. Giving a
// byte-for-byte copy a newer timestamp can make those edits look clean.
pub(crate) fn copy_index(source: &Path, mut output: &fs::File) -> Result<()> {
    let mut input = fs::File::open(source)?;
    let modified = input.metadata()?.modified()?;
    std::io::copy(&mut input, &mut output)?;
    output.set_modified(modified)
}

impl Index {
    fn new(root: &Path, guard: WriteGuard) -> Result<Self> {
        let (real, lock) = lock_index(root)?;
        let work = tempfile::tempdir()?;
        if real.try_exists()? {
            if !fs::symlink_metadata(&real)?.is_file() {
                return Err(stale());
            }
            copy_index(&real, &fs::File::create_new(work.path().join("index"))?)?;
        }
        Ok(Self {
            guard,
            renames: RenameCache::default(),
            lock,
            real,
            work,
        })
    }

    fn command(&self, root: &Path) -> Command {
        let mut cmd = self.guard.command(root);
        cmd.env("GIT_INDEX_FILE", self.work.path().join("index"))
            .args(["-c", "core.splitIndex=false"]);
        cmd
    }

    fn set(&self, root: &Path, path: &Path, entry: Option<&Entry>) -> Result<()> {
        let mut cmd = self.command(root);
        cmd.arg("update-index");
        if let Some(entry) = entry {
            cmd.args(["--add", "--cacheinfo", &entry.mode, &entry.id]);
        } else {
            cmd.args(["--force-remove", "--"]);
        }
        run(cmd.arg(path))?;
        Ok(())
    }

    // Git add preserves the unmerged executable bit with core.filemode=false.
    // Each literal name is a validated conflict in the index. --update keeps
    // Git from adding untracked children if a directory replaces the file.
    fn stage_text_resolutions(&self, root: &Path, paths: &[u8]) -> Result<()> {
        if !paths.is_empty() {
            run(self
                .command(root)
                .args([
                    "add",
                    "--update",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ])
                .stdin(input(paths)?))?;
        }
        Ok(())
    }

    fn install(self) -> Result<()> {
        copy_index(&self.work.path().join("index"), self.lock.as_file())?;
        self.lock.as_file().sync_all()?;
        self.lock.persist(&self.real).map_err(|e| e.error)?;
        Ok(())
    }
}

fn check_attributes(root: &Path, path: &Path) -> Result<()> {
    let attrs = run(git(root)
        .args(["check-attr", "-z", "filter", "--"])
        .arg(path))?;
    if !matches!(
        attrs.split(|&v| v == 0).nth(2),
        Some(b"unspecified" | b"unset")
    ) {
        return Err(Error::other(
            "This path uses a Git content filter. Review and stage it in Git.",
        ));
    }
    Ok(())
}

fn input(bytes: &[u8]) -> Result<fs::File> {
    let mut file = tempfile::tempfile()?;
    file.write_all(bytes)?;
    file.rewind()?;
    Ok(file)
}

fn names<'a>(files: impl Iterator<Item = &'a WorkingFile>) -> Vec<u8> {
    let mut names = Vec::new();
    for file in files {
        names.extend_from_slice(file.path.as_os_str().as_encoded_bytes());
        names.push(0);
    }
    names
}

fn entries<'a>(
    cmd: &mut Command,
    files: impl Iterator<Item = (&'a WorkingFile, Option<&'a Entry>)>,
) -> Result<()> {
    let mut data = Vec::new();
    for (file, entry) in files {
        if let Some(entry) = entry {
            write!(data, "{} {}\t", entry.mode, entry.id)?;
        } else {
            // Use the replaced entry's object format even on an unborn branch.
            let old = file
                .index
                .as_ref()
                .or(file.head.as_ref())
                .ok_or_else(stale)?;
            write!(data, "0 {}\t", "0".repeat(old.id.len()))?;
        }
        data.extend_from_slice(file.path.as_os_str().as_encoded_bytes());
        data.push(0);
    }
    if !data.is_empty() {
        run(cmd
            .args(["update-index", "-z", "--index-info"])
            .stdin(input(&data)?))?;
    }
    Ok(())
}

impl WorkingFile {
    fn nested_hint(&self) -> Option<&'static str> {
        if self.work_mode == "untracked-repository" {
            return Some(
                "Untracked repository. Review it separately before adding it as a submodule in Git.",
            );
        }
        if self.work_mode != "160000" && !self.index.as_ref().is_some_and(|e| e.mode == "160000") {
            return None;
        }
        Some(match self.submodule {
            [b'S', b'C', b'.', b'.'] => {
                "Different commit. Review and stage the pointer in the parent with Git."
            }
            [b'S', b'C', ..] => {
                "Different commit and local edits. Review edits inside first, then stage the pointer in the parent with Git."
            }
            [b'S', b'.', b'M', _] | [b'S', b'.', _, b'U'] => {
                "Local edits. Open this repository to review and commit them there."
            }
            _ => "Review this nested repository entry in the parent with Git.",
        })
    }

    fn check_stage(&self, side: ChangeSide) -> Result<()> {
        let hint = match self.nested_hint() {
            Some(_) if side == ChangeSide::Staged => {
                "Use Git in the parent repository to unstage this entry."
            }
            Some(hint) => hint,
            None if self.work_mode == "unsupported" => match side {
                ChangeSide::Staged => "Review and unstage this special file in Git.",
                ChangeSide::Unstaged => "Review and stage this special file in Git.",
            },
            None => return Ok(()),
        };
        Err(Error::other(format!("{} — {hint}", self.path.display())))
    }
}

fn below(path: &Path, folder: &Path) -> bool {
    path.parent()
        .is_some_and(|parent| parent.starts_with(folder))
}

/// A separate, explicit offer to stage only the parent paths. Keep the
/// original snapshot, including every exclusion, for both stale checks.
pub struct ParentStage {
    changes: Arc<WorkingChanges>,
    folder: Option<PathBuf>,
    excluded: BTreeMap<PathBuf, &'static str>,
    remaining: usize,
}

impl ParentStage {
    pub fn review(changes: &Arc<WorkingChanges>, folder: Option<&Path>) -> Option<Self> {
        // A saved competing rename occupies one row. If a folder splits it,
        // let the normal stage action explain why the group cannot proceed.
        if folder.is_some_and(|dir| changes.splits_rename(|p| below(p, dir))) {
            return None;
        }
        let mut excluded = BTreeMap::new();
        let mut remaining = 0;
        for file in changes.reviews(&[]) {
            if file.unstaged.is_none() || folder.is_some_and(|dir| !below(&file.path, dir)) {
                continue;
            }
            // Unresolved records must reach the normal saved-result checks.
            if !file.unmerged
                && let Some(hint) = file.nested_hint()
            {
                excluded.insert(file.path.clone(), hint);
            } else {
                remaining += 1;
            }
        }
        (!excluded.is_empty()).then(|| Self {
            changes: changes.clone(),
            folder: folder.map(Path::to_owned),
            excluded,
            remaining,
        })
    }

    pub fn excluded(&self) -> &BTreeMap<PathBuf, &'static str> {
        &self.excluded
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn remaining(&self) -> usize {
        self.remaining
    }
}

// Unlike --cacheinfo, --index-info implicitly replaces conflicting files
// and directories. A path blocking restoration of a HEAD file must itself
// differ from HEAD. Keep every such index entry outside the selection.
fn check_restores(changes: &WorkingChanges, files: &[&WorkingFile]) -> Result<()> {
    if files.iter().all(|f| f.index.is_some()) {
        return Ok(());
    }
    let mut kept = changes
        .files
        .iter()
        .filter(|f| f.index.is_some() || f.unmerged || f.unstaged == Some('A'))
        .map(|f| f.path.as_path())
        .collect::<BTreeSet<_>>();
    for file in files {
        kept.remove(file.path.as_path());
    }
    for file in files.iter().filter(|f| f.index.is_none()) {
        let path = file.path.as_path();
        if path.ancestors().skip(1).any(|p| kept.contains(p))
            || kept
                .range(path..)
                .next()
                .is_some_and(|p| p.starts_with(path))
        {
            return Err(Error::other(
                "Select the entire file and directory replacement to unstage it.",
            ));
        }
    }
    Ok(())
}

impl Repository {
    pub fn stage_file(
        &self,
        changes: &WorkingChanges,
        path: &Path,
        side: ChangeSide,
    ) -> Result<()> {
        self.stage(changes, path, side, None)
    }

    pub fn stage_selection(&self, diff: &WorkingDiff, selection: StageSelection) -> Result<()> {
        self.stage(
            &diff.changes,
            &diff.path,
            diff.side,
            Some((diff, selection)),
        )
    }

    /// Stage or unstage the entire reviewed group in a single index
    /// transaction. An obstruction on any path leaves every entry intact.
    pub fn stage_group(&self, changes: &WorkingChanges, side: ChangeSide) -> Result<()> {
        self.stage_matching(changes, side, |_| true)
    }

    /// Validate every selected name and side before staging any of them.
    /// The group writer checks the snapshot again under the real index lock.
    pub fn stage_files(
        &self,
        changes: &WorkingChanges,
        side: ChangeSide,
        paths: &[PathBuf],
    ) -> Result<()> {
        let selected = paths.iter().map(|p| p.as_os_str()).collect::<BTreeSet<_>>();
        if selected.is_empty() || selected.len() != paths.len() {
            return Err(Error::other(
                "Choose distinct files from one side of Changes.",
            ));
        }
        let mut count = 0;
        for file in changes
            .files
            .iter()
            .filter(|f| selected.contains(f.path.as_os_str()))
        {
            if file.unmerged {
                return Err(Error::other(
                    "Resolve conflicts separately before staging selected files.",
                ));
            }
            if match side {
                ChangeSide::Staged => file.staged.is_none(),
                ChangeSide::Unstaged => file.unstaged.is_none(),
            } {
                return Err(stale());
            }
            count += 1;
        }
        if count != paths.len() {
            return Err(stale());
        }
        self.stage_matching(changes, side, |p| selected.contains(p.as_os_str()))
    }

    /// Include only reviewed descendants on this side, even if a deleted
    /// file and its replacement directory have the same name.
    pub fn stage_folder(
        &self,
        changes: &WorkingChanges,
        folder: &Path,
        side: ChangeSide,
    ) -> Result<()> {
        if folder.as_os_str().is_empty() {
            return Err(Error::other("Choose a folder in Changes."));
        }
        self.stage_matching(changes, side, |path| below(path, folder))
    }

    /// Only for a confirmed group or folder review. Explicit file selections
    /// still require every requested path to be stageable.
    pub fn stage_parent(&self, review: &ParentStage) -> Result<()> {
        if review.remaining == 0 || review.folder().is_some_and(|p| p.as_os_str().is_empty()) {
            return Err(Error::other("No parent paths selected to stage."));
        }
        self.stage_matching(&review.changes, ChangeSide::Unstaged, |path| {
            review.folder().is_none_or(|dir| below(path, dir))
                && !review.excluded.contains_key(path)
        })
    }

    fn stage_matching(
        &self,
        changes: &WorkingChanges,
        side: ChangeSide,
        include: impl Fn(&Path) -> bool,
    ) -> Result<()> {
        self.check_head()?;
        let index = Index::new(&self.root, self.changes_guard(&[])?)?;
        self.check_stage(&index, changes, side, &include)?;
        let saved = if side == ChangeSide::Staged || changes.rename_groups.is_empty() {
            vec![]
        } else {
            if changes.splits_rename(&include) {
                return Err(Error::other(
                    "Stage the saved rename separately. It spans multiple folders.",
                ));
            }
            self.saved_resolutions()?
        };
        let (conflicts, mut files): (Vec<_>, Vec<_>) = changes
            .reviews(&saved)
            .filter(|file| include(&file.path))
            .filter(|file| match side {
                ChangeSide::Staged => file.staged.is_some(),
                ChangeSide::Unstaged => file.unstaged.is_some(),
            })
            .partition(|file| file.unmerged);
        if files.is_empty() && conflicts.is_empty() {
            return Err(Error::other("No changes in this group."));
        }
        let mut results = self.stage_results(
            &conflicts.iter().map(|file| file.path.as_path()).collect(),
            &index.renames,
        )?;
        // Validate the entire selection before any private writes.
        let mut text = Vec::new();
        let mut choices = Vec::new();
        for file in conflicts {
            let saved = results.remove(&file.path).ok_or_else(unsaved)?;
            if matches!(saved, Saved::Text) {
                text.push(file);
            } else {
                choices.push((file, saved));
            }
        }
        // A strict selection can contain several nested repositories. Report
        // every blocked path without dropping any of them from the request.
        let blocked = files
            .iter()
            .chain(&text)
            .filter_map(|file| file.check_stage(side).err().map(|e| e.to_string()))
            .collect::<Vec<_>>();
        if !blocked.is_empty() {
            return Err(Error::other(blocked.join("\n")));
        }
        // Remove the old side of a file/directory replacement first.
        // Use exact NUL-delimited names for these update-index batches.
        if side == ChangeSide::Staged {
            check_restores(changes, &files)?;
            files.sort_by_key(|file| file.head.is_some());
            entries(
                &mut index.command(&self.root),
                files.into_iter().map(|file| (file, file.head.as_ref())),
            )?;
        } else {
            files.sort_by_key(|file| file.work_mode != "000000");
            let paths = names(files.into_iter());
            crate::checkout::check_path_filters(&self.root, &paths, None)?;
            let resolved = names(text.into_iter());
            crate::checkout::check_path_filters(&self.root, &resolved, None)?;
            index.stage_text_resolutions(&self.root, &resolved)?;
            // Saved resolutions can name pinned blobs and multiple removals.
            for (file, saved) in choices {
                self.update_file(&index, changes, file, side, None, Some(saved))?;
            }
            if !paths.is_empty() {
                run(index
                    .command(&self.root)
                    .args(["update-index", "--add", "--remove", "-z", "--stdin"])
                    .stdin(input(&paths)?))?;
            }
        }
        self.check_stage(&index, changes, side, include)?;
        index.install()
    }

    fn stage(
        &self,
        changes: &WorkingChanges,
        path: &Path,
        side: ChangeSide,
        partial: Option<(&WorkingDiff, StageSelection)>,
    ) -> Result<()> {
        self.check_head()?;
        let root = &self.root;
        let index = Index::new(root, self.changes_guard(&[])?)?;
        self.check_stage(&index, changes, side, |p| p == path)?;
        let file = changes.file(path, side)?;
        let saved = if file.unmerged {
            Some(
                self.resolution_for_stage(path, &index.renames)?
                    .ok_or_else(unsaved)?,
            )
        } else {
            None
        };
        self.update_file(&index, changes, file, side, partial, saved)?;
        self.check_stage(&index, changes, side, |p| p == path)?;
        index.install()
    }

    fn update_file(
        &self,
        index: &Index,
        changes: &WorkingChanges,
        file: &WorkingFile,
        side: ChangeSide,
        partial: Option<(&WorkingDiff, StageSelection)>,
        saved: Option<Saved>,
    ) -> Result<()> {
        let path = &file.path;
        let root = &self.root;
        file.check_stage(side)?;
        if side == ChangeSide::Unstaged {
            check_attributes(root, path)?;
        }
        // A whole-file conflict choice is a pinned Git blob (or an explicit
        // deletion). Never feed it through a filter or a partial patch.
        if let Some(
            choice @ (crate::resolve::Saved::Blob(_)
            | crate::resolve::Saved::Deleted
            | crate::resolve::Saved::Rename { .. }),
        ) = saved
        {
            if partial.is_some() || side != ChangeSide::Unstaged {
                return Err(Error::other("Stage the whole saved result."));
            }
            let entry = match choice {
                crate::resolve::Saved::Rename { removed, id } => {
                    if changes.rename_paths(path).is_none() {
                        return Err(stale());
                    }
                    for old in removed {
                        index.set(root, &old, None)?;
                    }
                    Some(Entry {
                        mode: "100644".into(),
                        id,
                    })
                }
                crate::resolve::Saved::Blob(id) => Some(Entry {
                    mode: "100644".into(),
                    id,
                }),
                _ => None,
            };
            return index.set(root, path, entry.as_ref());
        }
        if let Some((reviewed, selection)) = partial {
            let current = self.working_diff(changes, path, side)?;
            if *reviewed != current {
                return Err(stale());
            }
            let text = current.selected(selection)?;
            let target = match side {
                ChangeSide::Staged => file.head.as_ref().map(|e| e.mode.as_str()),
                ChangeSide::Unstaged => {
                    (file.work_mode != "000000").then_some(file.work_mode.as_str())
                }
            };
            let entry = if text.is_empty() && target.is_none() {
                None
            } else {
                let mode = file
                    .index
                    .as_ref()
                    .map(|e| e.mode.as_str())
                    .or(target)
                    .ok_or_else(stale)?;
                let id = run(index
                    .command(root)
                    .args(["hash-object", "-w", "--stdin"])
                    .stdin(input(text.as_bytes())?))?;
                Some(Entry {
                    mode: mode.into(),
                    id: String::from_utf8(id).map_err(Error::other)?.trim().into(),
                })
            };
            index.set(root, path, entry.as_ref())?;
        } else if side == ChangeSide::Staged {
            index.set(root, path, file.head.as_ref())?;
        } else if file.unmerged {
            index.stage_text_resolutions(root, &names(std::iter::once(file)))?;
        } else {
            // update-index accepts an exact filename, never a recursive
            // pathspec if a directory replaced the selected file.
            run(index
                .command(root)
                .args(["update-index", "--add", "--remove", "--"])
                .arg(path))?;
        }
        Ok(())
    }

    pub fn commit_staged(
        &self,
        changes: &WorkingChanges,
        summary: &str,
        description: &str,
    ) -> Result<String> {
        self.commit_index(changes, summary, description, None)
    }

    pub(crate) fn commit_staged_signed(
        &self,
        changes: &WorkingChanges,
        summary: &str,
        description: &str,
        key: &str,
    ) -> Result<String> {
        self.commit_index(changes, summary, description, Some(key))
    }

    fn commit_index(
        &self,
        changes: &WorkingChanges,
        summary: &str,
        description: &str,
        key: Option<&str>,
    ) -> Result<String> {
        if summary.trim().is_empty()
            || summary.contains(['\n', '\r', '\0'])
            || description.contains('\0')
        {
            return Err(Error::other("Enter a one-line commit summary."));
        }
        self.check_head()?;
        let root = &self.root;
        if key.is_none()
            && lookup(root, &["config", "--bool", "--get", "commit.gpgSign"])?.as_deref()
                == Some("true")
        {
            return Err(Error::other(
                "This checkout requires signed commits. Use Repository tools → Sign commit.",
            ));
        }
        let guard = self.changes_guard(&[
            "pre-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
        ])?;
        let index = Index::new(root, guard)?;
        self.check_changes(changes)?;
        if let Some(reason) = changes.commit_blocker() {
            return Err(Error::other(reason));
        }
        if !changes.merge_parents.is_empty() || changes.transplant.is_some() {
            self.check_commit_results(&index.guard, &index.renames)?;
        }
        let message = format!("{}\n\n{}", summary.trim(), description);
        // Keep the reviewed index locked and give Git its own identical
        // copy. Let Git update the ref, reflog and merge metadata together.
        run(index
            .command(root)
            .args([
                "commit",
                &key.map_or_else(|| "--no-gpg-sign".to_owned(), |k| format!("--gpg-sign={k}")),
                "--no-edit",
                "--cleanup=whitespace",
                "--file=-",
            ])
            .stdin(input(message.as_bytes())?))?;
        let id = lookup(root, &["rev-parse", "--verify", "HEAD^{commit}"])?
            .ok_or_else(|| Error::other("Commit completed. Refresh to inspect the new tip."))?;
        if changes.transplant.is_some()
            && lookup(
                root,
                &[
                    "show",
                    "-s",
                    "--format=%P",
                    "--no-show-signature",
                    "--no-notes",
                    &id,
                ],
            )? != self.head
        {
            return Err(Error::other(
                "The commit parent changed. Review the refreshed history.",
            ));
        }
        // A commit hook can stage formatting edits in Git's private index.
        if index.guard.has_hook("pre-commit")
            || index.guard.has_hook("post-commit")
            || index.guard.has_hook("commit-msg")
            || index.guard.has_hook("prepare-commit-msg")
        {
            index.install().map_err(|e| {
                Error::other(format!(
                    "Commit completed but the updated index could not be installed. {e}"
                ))
            })?;
        }
        Ok(id)
    }
}
