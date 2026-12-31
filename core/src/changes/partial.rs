use super::*;
use crate::git::diagnostic;
use sha2::{Digest, Sha256};

const LIMIT: u64 = 512 * 1024;
const IMAGE_LIMIT: u64 = 12 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StageSelection {
    Hunk(usize),
    Line(usize),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkingLine {
    pub text: String,
    pub selection: Option<StageSelection>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkingDiff {
    pub path: PathBuf,
    pub side: ChangeSide,
    pub lines: Vec<WorkingLine>,
    pub notice: Option<String>,
    pub(super) changes: WorkingChanges,
    // Keep exact bytes for destructive rechecks, even if Git normalizes
    // two different working copies to the same blob.
    pub(super) disk: Option<Vec<u8>>,
    // Keep the working image only in disk, so the existing discard
    // checks revalidate exactly what the preview displayed.
    images: Option<[Option<Vec<u8>>; 2]>,
    pub(super) before: String,
    pub(super) after: String,
}

fn blob(root: &Path, id: &str, objects: Option<&Path>) -> Result<Vec<u8>> {
    let mut git = git(root);
    if let Some(dir) = objects {
        git.env("GIT_OBJECT_DIRECTORY", dir);
    }
    run(git.args(["cat-file", "blob", id]))
}

fn image_too_large() -> Error {
    Error::other("Image exceeds the 12 MiB preview limit. Use the whole-file action.")
}

fn read_entry(root: &Path, entry: Option<&Entry>, limit: u64) -> Result<Vec<u8>> {
    let Some(e) = entry else {
        return Ok(vec![]);
    };
    let size = lookup(root, &["cat-file", "-s", &e.id])?
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or_else(stale)?;
    if size > limit {
        if limit == IMAGE_LIMIT {
            return Err(image_too_large());
        }
        return Err(Error::other(
            "This file exceeds the 512 KiB partial staging limit.",
        ));
    }
    blob(root, &e.id, None)
}

// Automatic line conversion can depend on CRLF already present in the index.
// hash-object --path alone can normalize those bytes even when git add
// would retain them. Preview the exact path in a private, hook-free index.
fn convert_with_index(root: &Path, path: &Path, scratch: &Path) -> Result<Vec<u8>> {
    let real = git_path(root, &["--path-format=absolute", "--git-path", "index"])?;
    let index = scratch.join("index");
    copy_index(&real, &fs::File::create_new(&index)?)?;
    let objects = git_path(root, &["--path-format=absolute", "--git-path", "objects"])?;
    let alternate = std::env::join_paths([objects]).map_err(Error::other)?;
    let filters = filter_overrides(root)?;
    let command = || {
        let mut cmd = git(root);
        cmd.env("GIT_INDEX_FILE", &index)
            .env("GIT_OBJECT_DIRECTORY", scratch)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &alternate)
            .args(&filters)
            .args(["-c", "core.splitIndex=false", "-c"])
            .arg(format!("core.hooksPath={}", scratch.display()));
        cmd
    };
    run(command()
        .args(["update-index", "--add", "--remove", "--"])
        .arg(path))?;
    let mut name = std::ffi::OsString::from(":0:");
    name.push(path);
    run(command().args(["cat-file", "blob"]).arg(name))
}

// Keep temporary blobs outside the checkout's object store.
fn read_work(
    root: &Path,
    file: &WorkingFile,
    before: &[u8],
    disk: &mut Option<Vec<u8>>,
) -> Result<Vec<u8>> {
    if file.work_mode == "000000" {
        return Ok(vec![]);
    }
    let full = root.join(&file.path);
    let meta = crate::file::checked(root, &file.path, false)?.ok_or_else(stale)?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err(Error::other(
            "Partial staging needs a regular file up to 512 KiB.",
        ));
    }
    let scratch = tempfile::tempdir()?;
    let raw = fs::read(&full)?;
    file.content
        .check(Content::File(Sha256::digest(&raw).into()))?;
    if file.index.is_some() && before.windows(2).any(|line| line == b"\r\n") {
        let converted = convert_with_index(root, &file.path, scratch.path())?;
        if crate::file::checked(root, &file.path, false)?.is_none() || fs::read(&full)? != raw {
            return Err(stale());
        }
        *disk = Some(raw);
        return Ok(converted);
    }
    let id = run(git(root)
        .args(filter_overrides(root)?)
        .env("GIT_OBJECT_DIRECTORY", scratch.path())
        .args(["hash-object", "-w", "--path"])
        .arg(&file.path)
        .arg("--stdin")
        .stdin(input(&raw)?))?;
    *disk = Some(raw);
    blob(
        root,
        std::str::from_utf8(&id).map_err(Error::other)?.trim(),
        Some(scratch.path()),
    )
}

impl Repository {
    pub fn working_diff(
        &self,
        changes: &WorkingChanges,
        path: &Path,
        side: ChangeSide,
    ) -> Result<WorkingDiff> {
        self.check_changes(changes)?;
        let file = changes.file(path, side)?;
        let mut diff = WorkingDiff {
            path: path.into(),
            side,
            lines: vec![],
            notice: None,
            changes: changes.clone(),
            disk: None,
            images: None,
            before: String::new(),
            after: String::new(),
        };
        let old = if file.unmerged || side == ChangeSide::Staged {
            file.head.as_ref()
        } else {
            file.index.as_ref()
        };
        let new_mode = if side == ChangeSide::Staged {
            file.index.as_ref().map_or("000000", |e| e.mode.as_str())
        } else {
            &file.work_mode
        };
        let old_mode = old.map_or("000000", |e| e.mode.as_str());
        if ![old_mode, new_mode]
            .iter()
            .all(|m| matches!(*m, "100644" | "100755" | "000000"))
        {
            diff.notice = Some("Links, submodules and special files need review in Git.".into());
            return Ok(diff);
        }
        let editable = if file.unmerged {
            match self.resolution_state(path)? {
                Some(crate::resolve::Saved::Rename { removed, id }) => {
                    diff.notice = Some(format!(
                        "Stage the saved rename to keep {} · {} and remove {} and {} from the index.",
                        path.display(),
                        &id[..10],
                        removed[0].display(),
                        removed[1].display()
                    ));
                    return Ok(diff);
                }
                Some(crate::resolve::Saved::Deleted) => {
                    diff.notice =
                        Some("Saved deletion. Stage this file to confirm its removal.".into());
                    return Ok(diff);
                }
                Some(crate::resolve::Saved::Blob(id)) => {
                    diff.notice = Some(format!(
                        "Saved file · {}. Stage the whole file to confirm this version.",
                        &id[..10]
                    ));
                    return Ok(diff);
                }
                Some(crate::resolve::Saved::Text) => true,
                None => false,
            }
        } else {
            true
        };
        if !editable {
            diff.notice = Some("Resolve and save this conflict before staging.".into());
        }
        if side == ChangeSide::Unstaged {
            check_attributes(&self.root, path)?;
        }
        if !file.unmerged && crate::FileConflict::image_path(path) {
            let read = |entry: &Entry| read_entry(&self.root, Some(entry), IMAGE_LIMIT);
            let before = old.map(read).transpose()?;
            let staged = if side == ChangeSide::Staged {
                file.index.as_ref().map(read).transpose()?
            } else {
                if new_mode != "000000" {
                    use std::io::Read;
                    let meta = crate::file::checked(&self.root, path, false)?.ok_or_else(stale)?;
                    if meta.len() > IMAGE_LIMIT {
                        return Err(image_too_large());
                    }
                    let mut raw = Vec::new();
                    fs::File::open(self.root.join(path))?
                        .take(IMAGE_LIMIT + 1)
                        .read_to_end(&mut raw)?;
                    if raw.len() as u64 != meta.len() {
                        return Err(stale());
                    }
                    file.content
                        .check(Content::File(Sha256::digest(&raw).into()))?;
                    diff.disk = Some(raw);
                }
                None
            };
            self.check_changes(changes)?;
            diff.notice = Some("Image changes apply to the whole file.".into());
            diff.images = Some([before, staged]);
            return Ok(diff);
        }
        let before = read_entry(&self.root, old, LIMIT)?;
        let after = match side {
            ChangeSide::Staged => read_entry(&self.root, file.index.as_ref(), LIMIT)?,
            ChangeSide::Unstaged => read_work(&self.root, file, &before, &mut diff.disk)?,
        };
        if [&before, &after]
            .iter()
            .any(|b| b.contains(&0) || std::str::from_utf8(b).is_err())
        {
            diff.notice =
                Some("Binary or non-UTF-8 content. Review and stage the whole file.".into());
            return Ok(diff);
        }
        if before == after {
            diff.notice.get_or_insert_with(|| {
                format!("No text changes · mode {old_mode} → {new_mode}. Use the file action.")
            });
            return Ok(diff);
        }
        // Avoid user diff drivers, external helpers and path quoting in the
        // patch parser. Only Git's hunk ranges and +/- records are actionable.
        let temp = tempfile::tempdir()?;
        fs::write(temp.path().join("before"), &before)?;
        fs::write(temp.path().join("after"), &after)?;
        let out = git(temp.path())
            .env("LC_ALL", "C")
            .args([
                "-c",
                "core.autocrlf=false",
                // Rebuilding a selection requires a prefix on every context row.
                "-c",
                "diff.suppressBlankEmpty=false",
                "diff",
                "--no-index",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--text",
                "--unified=3",
                "--",
                "before",
                "after",
            ])
            .output()?;
        if out.status.code() != Some(1) {
            return Err(diagnostic(&out.stderr));
        }
        if out.stdout.len() as u64 > LIMIT {
            return Err(Error::other(
                "This patch exceeds the 512 KiB preview limit.",
            ));
        }
        let patch = std::str::from_utf8(&out.stdout).map_err(Error::other)?;
        for line in patch.lines().skip_while(|line| !line.starts_with("@@ ")) {
            let i = diff.lines.len();
            let selection = match line.as_bytes().first() {
                Some(b'@') if editable => Some(StageSelection::Hunk(i)),
                Some(b'+' | b'-') if editable => Some(StageSelection::Line(i)),
                _ => None,
            };
            diff.lines.push(WorkingLine {
                text: line.into(),
                selection,
            });
        }
        diff.before = String::from_utf8(before).map_err(Error::other)?;
        diff.after = String::from_utf8(after).map_err(Error::other)?;
        Ok(diff)
    }
}

fn start(range: Option<&str>, prefix: char) -> Result<usize> {
    let range = range
        .and_then(|s| s.strip_prefix(prefix))
        .ok_or_else(stale)?;
    let (line, count) = range.split_once(',').unwrap_or((range, "1"));
    let number: usize = line.parse().map_err(Error::other)?;
    number
        .checked_sub(usize::from(count != "0"))
        .ok_or_else(stale)
}

impl WorkingDiff {
    /// HEAD and index for staged images, index and raw disk for unstaged.
    /// Missing versions are distinct from an empty (invalid) image.
    pub fn image_sides(&self) -> Option<[Option<&[u8]>; 2]> {
        let [before, staged] = self.images.as_ref()?;
        Some([
            before.as_deref(),
            staged.as_deref().or(self.disk.as_deref()),
        ])
    }

    // Rebuild one hunk against the index side of the comparison. For a
    // replacement, retaining an unselected '-' keeps that original line
    // before any selected additions. Reversing uses the same coordinates.
    pub(super) fn selected(&self, selection: StageSelection) -> Result<String> {
        self.rebuild(selection, self.side == ChangeSide::Unstaged)
    }

    pub(super) fn rebuild(&self, selection: StageSelection, forward: bool) -> Result<String> {
        let index = match selection {
            StageSelection::Hunk(i) | StageSelection::Line(i) => i,
        };
        if self.lines.get(index).and_then(|l| l.selection) != Some(selection) {
            return Err(stale());
        }
        let hunk = self.lines[..=index]
            .iter()
            .rposition(|l| l.text.starts_with("@@ "))
            .ok_or_else(stale)?;
        let mut ranges = self.lines[hunk].text.split_ascii_whitespace().skip(1);
        let mut a = start(ranges.next(), '-')?;
        let mut b = start(ranges.next(), '+')?;
        let old: Vec<_> = self.before.split_inclusive('\n').collect();
        let new: Vec<_> = self.after.split_inclusive('\n').collect();
        let (source, begin) = if forward { (&old, a) } else { (&new, b) };
        let mut result = source.get(..begin).ok_or_else(stale)?.to_vec();
        for line in &self.lines[hunk + 1..] {
            let apply =
                selection == StageSelection::Hunk(hunk) || line.selection == Some(selection);
            let take_new = apply == forward;
            match line.text.as_bytes().first() {
                Some(b'@') => break,
                Some(b' ') => {
                    result.push(*old.get(a).ok_or_else(stale)?);
                    a += 1;
                    b += 1;
                }
                Some(b'-') => {
                    if !take_new {
                        result.push(*old.get(a).ok_or_else(stale)?);
                    }
                    a += 1;
                }
                Some(b'+') => {
                    if take_new {
                        result.push(*new.get(b).ok_or_else(stale)?);
                    }
                    b += 1;
                }
                Some(b'\\') => (), // No newline at end of file.
                _ => return Err(stale()),
            }
        }
        result.extend_from_slice(
            source
                .get(if forward { a } else { b }..)
                .ok_or_else(stale)?,
        );
        let mut text = String::new();
        for line in result {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(line);
        }
        Ok(text)
    }
}
