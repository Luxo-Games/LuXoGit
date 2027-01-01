//! Bound whole-file reads and keep the three versions distinct. The only
//! write target is a rechecked regular file inside this working tree.
use crate::{
    ChangeSide, Repository, WorkingChanges,
    git::{git, run},
    inspect::path,
};
use std::{
    fs,
    io::{Error, ErrorKind, Result, Write},
    path::{Component, Path, PathBuf},
    process::Command,
};

const LIMIT: u64 = 512 * 1024;

/// The working path at load time. Only a genuinely missing path can be
/// seeded from a read-only snapshot. Every write checks the path again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkingPath {
    File,
    Missing,
    Unavailable,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    path: PathBuf,
    text: String,
    editable: bool,
    working_path: WorkingPath,
    executable: bool,
    crlf: bool,
    root: PathBuf,
    head: Option<String>,
    branch: Option<String>,
}

fn invalid() -> Error {
    Error::other("Choose a regular file inside this working tree.")
}

fn changed() -> Error {
    Error::other("The file or checkout changed since it was loaded.")
}

fn large() -> Error {
    Error::other("This file exceeds the 512 KiB viewer limit.")
}

fn text(bytes: Vec<u8>) -> Result<String> {
    if bytes.len() as u64 > LIMIT {
        return Err(large());
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|s| !s.contains('\0'))
        .ok_or_else(|| Error::other("Binary or non-UTF-8 file. Use an external viewer."))
}

// Reject directory links and junctions too. Creating a missing version is
// explicit and never recreates a path inside .git or through a symlink.
pub(crate) fn checked(root: &Path, path: &Path, create: bool) -> Result<Option<fs::Metadata>> {
    // Keep the editor's portable path rules, including when a missing
    // version could later be created from a historical snapshot.
    if path.as_os_str().as_encoded_bytes().contains(&b':') {
        return Err(invalid());
    }
    regular_path(root, path, create)
}

/// A literal path reported by Git can contain a colon on Unix. This
/// read-only check never creates a directory or authorizes an editor write.
pub(crate) fn check_status_file(root: &Path, path: &Path) -> Result<()> {
    regular_path(root, path, false)?.ok_or_else(invalid)?;
    Ok(())
}

fn regular_path(root: &Path, path: &Path, create: bool) -> Result<Option<fs::Metadata>> {
    if path.as_os_str().is_empty() {
        return Err(invalid());
    }
    let mut full = root.to_path_buf();
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        if name.eq_ignore_ascii_case(".git") {
            return Err(invalid());
        }
        #[cfg(windows)]
        if name.to_string_lossy().contains(':')
            || name.to_string_lossy().ends_with([' ', '.'])
            || name.eq_ignore_ascii_case("git~1")
        {
            return Err(invalid());
        }
        full.push(name);
        let last = parts.peek().is_none();
        let meta = match full.symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if last {
                    return Ok(None);
                }
                if create {
                    fs::create_dir(&full)?;
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(invalid());
            }
        }
        if meta.is_symlink() || (last && !meta.is_file()) || (!last && !meta.is_dir()) {
            return Err(invalid());
        }
        if last {
            return Ok(Some(meta));
        }
    }
    Err(invalid())
}

#[derive(PartialEq, Eq)]
struct Blob {
    id: String,
    executable: bool,
}

/// A checked disk snapshot paired with an immutable historical version.
/// The UI must review these exact bytes before confirming the replacement.
pub struct FileRestore {
    disk: Snapshot,
    indexed: Option<Blob>,
    before: String,
    after: String,
}

impl FileRestore {
    pub fn before(&self) -> &str {
        &self.before
    }

    pub fn after(&self) -> &str {
        &self.after
    }

    pub fn apply(self, repo: &Repository) -> Result<()> {
        if self.before == self.after {
            return Err(Error::other(
                "This version already matches the working file.",
            ));
        }
        self.disk.write(repo, &self.after, Some(&self))
    }
}

fn entry(bytes: &[u8], file: &Path) -> Result<Option<Blob>> {
    let Some(record) = bytes.strip_suffix(&[0]) else {
        return if bytes.is_empty() {
            Ok(None)
        } else {
            Err(invalid())
        };
    };
    let tab = record
        .iter()
        .position(|&b| b == b'\t')
        .ok_or_else(invalid)?;
    let fields = std::str::from_utf8(&record[..tab])
        .map_err(Error::other)?
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    if record.contains(&0) {
        return Err(Error::other(
            "Resolve the conflict in Changes before editing this file.",
        ));
    }
    if path(&record[tab + 1..])?.as_os_str() != file.as_os_str() {
        return Err(invalid());
    }
    match fields.as_slice() {
        ["100644" | "100755", "blob", id] | ["100644" | "100755", id, "0"] => Ok(Some(Blob {
            id: (*id).into(),
            executable: fields[0] == "100755",
        })),
        _ => Err(invalid()),
    }
}

fn index(repo: &Repository, file: &Path) -> Result<Option<Blob>> {
    let bytes = run(git(&repo.root)
        .args(["ls-files", "-z", "--stage", "--"])
        .arg(file))?;
    entry(&bytes, file)
}

impl Repository {
    fn commit_blob(
        &self,
        id: &str,
        file: &Path,
        run: impl Fn(&mut Command) -> Result<Vec<u8>>,
    ) -> Result<Blob> {
        if !matches!(id.len(), 40 | 64) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let bytes = run(git(&self.root).args(["ls-tree", "-z", id, "--"]).arg(file))?;
        entry(&bytes, file)?
            .ok_or_else(|| Error::other("This path is absent from the selected commit."))
    }

    pub(crate) fn commit_text(&self, id: &str, file: &Path) -> Result<String> {
        self.commit_text_with(id, file, run)
    }

    pub(crate) fn commit_text_with(
        &self,
        id: &str,
        file: &Path,
        run: impl Fn(&mut Command) -> Result<Vec<u8>>,
    ) -> Result<String> {
        self.blob_text(&self.commit_blob(id, file, &run)?.id, run)
    }

    pub fn commit_file(&self, id: &str, file: &Path) -> Result<Snapshot> {
        self.snapshot(file, self.commit_blob(id, file, run)?)
    }

    pub fn preview_file_restore(&self, id: &str, file: &Path) -> Result<FileRestore> {
        let after = self.commit_text(id, file)?;
        let disk = self.work_file(file, None)?;
        let indexed = index(self, file)?;
        let before = if disk.crlf {
            disk.text.replace('\n', "\r\n")
        } else {
            disk.text.clone()
        };
        Ok(FileRestore {
            disk,
            indexed,
            before,
            after,
        })
    }

    pub fn change_file(
        &self,
        seen: &WorkingChanges,
        file: &Path,
        side: ChangeSide,
    ) -> Result<Snapshot> {
        let current = self.working_changes()?;
        if &current != seen
            || !current.files.iter().any(|f| {
                f.path.as_os_str() == file.as_os_str()
                    && !f.unmerged
                    && match side {
                        ChangeSide::Staged => f.staged.is_some(),
                        ChangeSide::Unstaged => f.unstaged.is_some(),
                    }
            })
        {
            return Err(changed());
        }
        match side {
            ChangeSide::Staged => {
                let blob = index(self, file)?
                    .ok_or_else(|| Error::other("This path is deleted in the index."))?;
                let snapshot = self.snapshot(file, blob)?;
                if &self.working_changes()? != seen {
                    return Err(changed());
                }
                Ok(snapshot)
            }
            ChangeSide::Unstaged => self.work_file(file, None),
        }
    }

    fn blob_text(&self, id: &str, run: impl Fn(&mut Command) -> Result<Vec<u8>>) -> Result<String> {
        let size = run(git(&self.root).args(["cat-file", "-s", id]))?;
        if String::from_utf8_lossy(&size)
            .trim()
            .parse::<u64>()
            .map_err(Error::other)?
            > LIMIT
        {
            return Err(large());
        }
        text(run(git(&self.root).args(["cat-file", "blob", id]))?)
    }

    fn snapshot(&self, file: &Path, blob: Blob) -> Result<Snapshot> {
        Ok(Snapshot {
            path: file.into(),
            text: self.blob_text(&blob.id, run)?,
            editable: false,
            executable: blob.executable,
            // Reading immutable Git content does not require an editable path.
            working_path: match checked(&self.root, file, false) {
                Ok(Some(_)) => WorkingPath::File,
                Ok(None) => WorkingPath::Missing,
                Err(_) => WorkingPath::Unavailable,
            },
            crlf: false,
            root: self.root.clone(),
            head: self.head.clone(),
            branch: self.branch.clone(),
        })
    }

    pub(crate) fn work_file(&self, file: &Path, seed: Option<&str>) -> Result<Snapshot> {
        self.check_head()?;
        let indexed = index(self, file)?;
        let meta = checked(&self.root, file, false)?;
        let mut contents = match &meta {
            Some(m) if m.len() > LIMIT => return Err(large()),
            Some(_) => text(fs::read(self.root.join(file))?)?,
            None => seed
                .ok_or_else(|| Error::other("This file is absent from the working copy."))?
                .to_owned(),
        };
        let crlf = contents.contains("\r\n");
        if crlf {
            let paired = contents.matches("\r\n").count();
            contents = contents.replace("\r\n", "\n");
            if contents.matches('\n').count() != paired {
                return Err(Error::other(
                    "Mixed line endings. Edit this file externally to preserve them.",
                ));
            }
        }
        Ok(Snapshot {
            path: file.into(),
            text: contents,
            editable: true,
            working_path: if meta.is_some() {
                WorkingPath::File
            } else {
                WorkingPath::Missing
            },
            executable: indexed.is_some_and(|blob| blob.executable),
            crlf,
            root: self.root.clone(),
            head: self.head.clone(),
            branch: self.branch.clone(),
        })
    }
}

impl Snapshot {
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn editable(&self) -> bool {
        self.editable
    }
    /// Working copies normalize newlines for editing. Read-only blobs keep
    /// their original bytes, so identify CRLF directly in those snapshots.
    pub fn crlf(&self) -> bool {
        self.crlf || (!self.editable && self.text.contains("\r\n"))
    }

    pub fn working_path(&self) -> WorkingPath {
        self.working_path
    }

    /// True for a regular working file. Use `working_path` to distinguish a
    /// missing file from an unavailable destination before offering creation.
    pub fn exists(&self) -> bool {
        self.working_path == WorkingPath::File
    }

    fn verify(&self, repo: &Repository) -> Result<()> {
        if self.root != repo.root || self.head != repo.head || self.branch != repo.branch {
            return Err(changed());
        }
        repo.check_head()
    }

    pub fn edit(&self, repo: &Repository) -> Result<Self> {
        self.verify(repo)?;
        let seed = match self.working_path {
            WorkingPath::File => None,
            WorkingPath::Missing => Some(self.text()),
            WorkingPath::Unavailable => return Err(invalid()),
        };
        let mut work = repo.work_file(&self.path, seed)?;
        if !work.exists() {
            work.executable = self.executable;
        }
        Ok(work)
    }

    pub fn save(&self, repo: &Repository, draft: &str) -> Result<Self> {
        if !self.editable || draft.contains('\0') {
            return Err(invalid());
        }
        let contents = if self.crlf {
            draft.replace('\n', "\r\n")
        } else {
            draft.to_owned()
        };
        self.write(repo, &contents, None)?;
        Ok(Self {
            text: draft.into(),
            working_path: WorkingPath::File,
            ..self.clone()
        })
    }

    fn write(
        &self,
        repo: &Repository,
        contents: &str,
        restore: Option<&FileRestore>,
    ) -> Result<()> {
        self.verify(repo)?;
        if contents.len() as u64 > LIMIT {
            return Err(large());
        }
        let full = self.root.join(&self.path);
        let meta = checked(
            &self.root,
            &self.path,
            self.working_path == WorkingPath::Missing,
        )?;
        if meta.is_some() != self.exists() {
            return Err(changed());
        }
        let mut temp = tempfile::NamedTempFile::new_in(full.parent().ok_or_else(invalid)?)?;
        temp.write_all(contents.as_bytes())?;
        if let Some(meta) = meta {
            if meta.permissions().readonly() {
                return Err(Error::other("This file is read-only."));
            }
            temp.as_file().set_permissions(meta.permissions())?;
        } else if self.executable {
            // Restore owner execution without widening the tempfile's read access.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                temp.as_file()
                    .set_permissions(fs::Permissions::from_mode(0o700))?;
            }
        }
        temp.as_file().sync_all()?;
        if let Some(review) = restore
            && index(repo, &self.path)? != review.indexed
        {
            return Err(Error::other("Staging changed since the comparison."));
        }
        let current = repo.work_file(&self.path, Some(&self.text))?;
        // After saving a single unterminated line the editor still knows
        // its preferred separator, but there is none on disk to compare.
        let changed_endings = self.crlf != current.crlf && self.text.contains('\n');
        if self.working_path != current.working_path
            || (self.exists() && (current.text != self.text || changed_endings))
        {
            return Err(changed());
        }
        if self.exists() {
            temp.persist(full).map_err(|e| e.error)?;
        } else {
            temp.persist_noclobber(full).map_err(|e| e.error)?;
        }
        Ok(())
    }
}
