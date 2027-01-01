use super::{CommitMessage, Protection};
use crate::Job;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui::{Context, TopBottomPanel};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

#[derive(serde::Serialize, serde::Deserialize)]
struct Envelope {
    encrypted_v1: String,
}

pub(super) struct DraftFile {
    pub path: PathBuf,
    protection: Arc<Protection>,
}

fn lock(dir: &Path) -> io::Result<fs::File> {
    fs::create_dir_all(dir)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("write.lock"))?;
    fs2::FileExt::try_lock_exclusive(&file)?;
    Ok(file)
}

fn draft_path(dir: &Path, root: &Path) -> PathBuf {
    let hash = Sha256::digest(root.as_os_str().as_encoded_bytes());
    dir.join(format!("{hash:x}.json"))
}

impl DraftFile {
    pub fn new(dir: &Path, root: &Path, protection: Arc<Protection>) -> Self {
        Self {
            path: draft_path(dir, root),
            protection,
        }
    }

    pub fn lock(&self) -> io::Result<fs::File> {
        lock(self.path.parent().unwrap())
    }

    // Bind the protected body to this worktree even if two files are swapped.
    fn binding(&self) -> String {
        format!(
            "LuXoGit commit drafts v1/{}",
            self.path.file_name().unwrap().to_string_lossy()
        )
    }

    pub fn read(&self) -> io::Result<Vec<CommitMessage>> {
        let bytes = match fs::read(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            result => result?,
        };
        let record: Envelope = serde_json::from_slice(&bytes).map_err(|_| {
            io::Error::other("Unrecognized draft file. Its contents were preserved.")
        })?;
        let body = STANDARD
            .decode(record.encrypted_v1)
            .map_err(io::Error::other)?;
        let json = Zeroizing::new(self.protection.unseal(self.binding().as_bytes(), &body)?);
        Ok(serde_json::from_slice(&json)?)
    }

    pub fn write(&self, drafts: &[CommitMessage]) -> io::Result<()> {
        let json = Zeroizing::new(serde_json::to_vec(drafts)?);
        let body = self.protection.seal(self.binding().as_bytes(), &json)?;
        let mut tmp = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
        serde_json::to_writer(
            &mut tmp,
            &Envelope {
                encrypted_v1: STANDARD.encode(body),
            },
        )?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.path)?;
        Ok(())
    }
}

fn candidates(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        result => result?,
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|s| s == "json")
            && path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
            && entry.file_type()?.is_file()
        {
            paths.push(path);
        }
    }
    Ok(paths)
}

struct Prepared {
    key: Arc<Protection>,
    skipped: bool,
}

// Upgrade even worktrees that were closed before the update. Keep each
// original intact until its encrypted replacement has been synced.
fn prepare(dir: &Path, needed: bool) -> io::Result<Option<Prepared>> {
    if !needed && candidates(dir)?.is_empty() {
        return Ok(None);
    }
    let _lock = lock(dir)?;
    let mut existing = false;
    let mut legacy = vec![];
    let mut skipped = false;
    for path in candidates(dir)? {
        let mut start = [0];
        if fs::File::open(&path)
            .and_then(|mut file| file.read_exact(&mut start))
            .is_err()
        {
            skipped = true;
            continue;
        }
        match start[0] {
            b'[' => legacy.push(path),
            b'{' => existing = true,
            _ => skipped = true,
        }
    }
    let protection = Arc::new(Protection::open(dir, existing)?);
    let upgrade = |path| -> io::Result<()> {
        let bytes = Zeroizing::new(fs::read(&path)?);
        let drafts: Vec<CommitMessage> = serde_json::from_slice(&bytes)?;
        DraftFile {
            path,
            protection: protection.clone(),
        }
        .write(&drafts)
    };
    for path in legacy {
        skipped |= upgrade(path).is_err();
    }
    Ok(Some(Prepared {
        key: protection,
        skipped,
    }))
}

#[derive(Default)]
pub(crate) struct DraftStore {
    checked: bool,
    job: Option<Job<Option<Prepared>>>,
    protection: Option<Arc<Protection>>,
    error: Option<String>,
    skipped: bool,
}

impl DraftStore {
    // Deliver the same failure as a denied Keychain lookup on relaunch.
    // Retry goes through normal preparation with the isolated test provider.
    #[cfg(test)]
    pub(crate) fn deny_keychain_once(&mut self, ctx: &Context) {
        assert!(self.job.is_none() && self.protection.is_none());
        self.job = Some(Job::spawn(ctx, || Err(super::macos::denied_existing_key())));
    }

    // Closed tabs only need a marker. Opening the worktree verifies the contents.
    pub(crate) fn has_saved(dir: &Path, root: &Path) -> bool {
        draft_path(dir, root).is_file()
    }

    pub(crate) fn ready(&self) -> bool {
        self.protection.is_some()
    }

    pub(super) fn poll(
        &mut self,
        ctx: &Context,
        dir: &Path,
        needed: bool,
        opened: bool,
    ) -> Option<Arc<Protection>> {
        if self.skipped {
            TopBottomPanel::top("older drafts").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(crate::theme::AMBER, "Some older drafts could not be encrypted. Check the original files in commit-drafts.");
                    if ui.button("Dismiss").clicked() {
                        self.skipped = false;
                    }
                });
            });
        }
        if let Some(error) = &self.error {
            let retry = TopBottomPanel::top("draft protection").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(crate::theme::AMBER, format!("Commit draft protection unavailable. {error} Older drafts may still be in plain text."));
                    ui.button("Retry").clicked()
                }).inner
            }).inner;
            if retry {
                *self = Self::default();
                ctx.request_repaint();
            }
            return None;
        }
        if opened {
            self.checked = false;
        }
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            match result {
                Ok(Some(prepared)) => {
                    self.protection = Some(prepared.key);
                    self.skipped = prepared.skipped;
                }
                Ok(None) => {}
                Err(error) => self.error = Some(error.to_string()),
            }
            ctx.request_repaint();
        }
        if self.protection.is_none()
            && self.error.is_none()
            && self.job.is_none()
            && (!self.checked || needed)
        {
            let dir = dir.to_owned();
            self.checked = true;
            self.job = Some(Job::spawn(ctx, move || prepare(&dir, needed)));
        }
        self.protection.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message() -> CommitMessage {
        CommitMessage {
            summary: "Private summary".into(),
            description: "Confidential line one\nSecond line".into(),
            context: "private-branch · 12345678".into(),
            ..Default::default()
        }
    }

    fn protected(dir: &Path) -> Arc<Protection> {
        prepare(dir, true).unwrap().unwrap().key
    }

    #[test]
    fn unavailable_protection_keeps_plaintext_migration_and_new_writes_pending() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let legacy = serde_json::to_vec(&[message()]).unwrap();
        let old = path.join(format!("{:x}.json", Sha256::digest(b"older")));
        fs::write(&old, &legacy).unwrap();
        let guard = lock(path).unwrap();
        assert!(prepare(path, true).is_err());
        assert_eq!(fs::read(&old).unwrap(), legacy);
        assert_eq!(candidates(path).unwrap(), std::slice::from_ref(&old));
        drop(guard);
        let key = protected(path);
        assert!(
            DraftFile::new(path, Path::new("older"), key)
                .read()
                .unwrap()
                == [message()]
        );
        assert_ne!(fs::read(old).unwrap(), legacy);
    }

    #[test]
    fn protected_drafts_reopen_and_reject_swaps_and_modified_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let original = DraftFile::new(path, Path::new("one"), protected(path));
        original.write(&[message()]).unwrap();
        let bytes = fs::read(&original.path).unwrap();
        let record: Envelope = serde_json::from_slice(&bytes).unwrap();
        let mut body = STANDARD.decode(record.encrypted_v1).unwrap();
        for text in ["Private summary", "Confidential line", "private-branch"] {
            for data in [&bytes, &body] {
                assert!(!data.windows(text.len()).any(|part| part == text.as_bytes()));
            }
        }
        let restored = DraftFile::new(path, Path::new("one"), protected(path));
        assert!(restored.read().unwrap() == [message()]);
        let other = DraftFile::new(path, Path::new("two"), protected(path));
        fs::copy(&original.path, &other.path).unwrap();
        assert!(other.read().is_err());
        restored.write(&[message()]).unwrap();
        assert_ne!(bytes, fs::read(&original.path).unwrap());
        let middle = body.len() / 2;
        body[middle] ^= 0x40;
        let corrupt = serde_json::to_vec(&Envelope {
            encrypted_v1: STANDARD.encode(body),
        })
        .unwrap();
        fs::write(&original.path, &corrupt).unwrap();
        assert!(restored.read().is_err());
        assert_eq!(fs::read(&original.path).unwrap(), corrupt);
    }

    #[test]
    fn migrate_closed_worktrees_even_if_another_old_draft_is_damaged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        assert!(prepare(path, false).unwrap().is_none());
        let legacy = serde_json::to_vec(&[message()]).unwrap();
        let old = |root: &str| path.join(format!("{:x}.json", Sha256::digest(root.as_bytes())));
        fs::write(old("closed"), &legacy).unwrap();
        fs::write(old("broken"), b"[{").unwrap();
        fs::write(old("empty"), b"").unwrap();
        fs::write(path.join("unrelated.json"), &legacy).unwrap();
        let prepared = prepare(path, false).unwrap().unwrap();
        assert!(prepared.skipped);
        assert_ne!(fs::read(old("closed")).unwrap(), legacy);
        let file = DraftFile::new(path, Path::new("closed"), prepared.key);
        assert!(file.read().unwrap() == [message()]);
        assert_eq!(fs::read(old("broken")).unwrap(), b"[{");
        assert!(fs::read(old("empty")).unwrap().is_empty());
        assert_eq!(fs::read(path.join("unrelated.json")).unwrap(), legacy);
        let fresh = DraftFile::new(path, Path::new("new"), protected(path));
        fresh.write(&[message()]).unwrap();
        assert!(fresh.read().unwrap() == [message()]);
    }

    #[test]
    fn opening_a_worktree_after_an_empty_scan_finds_another_windows_saved_draft() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let mut store = DraftStore::default();
        let ctx = Context::default();
        let mut update = |opened| {
            let mut opened = opened;
            let start = std::time::Instant::now();
            loop {
                let result = store.poll(&ctx, path, false, opened);
                opened = false;
                if store.job.is_none() {
                    assert!(store.error.is_none());
                    break result;
                }
                assert!(start.elapsed().as_secs() < 15);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        assert!(update(false).is_none());
        let root = Path::new("reopened");
        DraftFile::new(path, root, protected(path))
            .write(&[message()])
            .unwrap();
        let file = DraftFile::new(path, root, update(true).unwrap());
        assert!(file.read().unwrap() == [message()]);
    }
}
