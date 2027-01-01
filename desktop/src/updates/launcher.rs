//! The original executable remains the launcher. Each installation gets a
//! private version store keyed by its absolute path, never by the launch cwd.
//! The incumbent stays alive (and owns the restart gate) during trial startup.
use super::{Release, package};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File},
    io::{self, Error, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};
use tempfile::{NamedTempFile, TempDir};

pub(crate) const PROBE: &str = "--luxogit-restore-update";
const PROFILE_V2: &str = "--profile-v2";
const LAUNCHER: &str = "LUXOGIT_ORIGINAL_LAUNCHER";
const TIMEOUT: Duration = Duration::from_secs(120);

pub(super) struct Staged {
    pub dir: TempDir,
    pub hashes: Vec<String>,
    pub release: Release,
}

pub(super) fn stage(root: &Path, version: &Version) -> io::Result<TempDir> {
    fs::create_dir_all(root)?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.prefix(&format!("v{version}-")).tempdir_in(root)
}

fn atomic(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let mut tmp = NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(&serde_json::to_vec(value)?)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
struct Slot {
    version: Version,
    folder: String,
    hashes: Vec<String>,
}

impl Slot {
    fn program(&self, root: &Path) -> Option<PathBuf> {
        if !self.folder.starts_with(&format!("v{}-", self.version))
            || !self
                .folder
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
        {
            return None;
        }
        let dir = root.join(&self.folder);
        (dir.symlink_metadata().ok()?.is_dir()
            && package::intact(&dir, &self.hashes, cfg!(windows)))
        .then(|| dir.join(package::PROGRAM))
    }
}

#[derive(Serialize, Deserialize)]
struct Pointer {
    current: Slot,
    previous: Option<Slot>,
}

impl Pointer {
    fn programs(&self, root: &Path, installed: &Version) -> impl Iterator<Item = PathBuf> {
        std::iter::once(&self.current)
            .chain(&self.previous)
            .filter(move |slot| slot.version > *installed)
            .filter_map(move |slot| slot.program(root))
    }
}

fn read_pointer(root: &Path) -> Option<Pointer> {
    serde_json::from_slice(&fs::read(root.join("current.json")).ok()?).ok()
}

fn lock_file(dir: &Path, name: &str) -> io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(name))
}

pub(super) struct Runtime {
    pub root: PathBuf,
    gate: File,
    instances: File,
    pub probe: Option<Probe>,
}

impl Runtime {
    pub(super) fn register(store: &Path, root: PathBuf, probe: Option<Probe>) -> io::Result<Self> {
        fs::create_dir_all(store)?;
        let gate = lock_file(store, "restart.lock")?;
        if probe.is_none() {
            gate.try_lock_shared().map_err(|_| {
                Error::new(
                    io::ErrorKind::WouldBlock,
                    "LuXoGit is restarting. Try again shortly.",
                )
            })?;
        }
        let instances = lock_file(store, "instances.lock")?;
        instances.try_lock_shared().map_err(|_| {
            Error::new(
                io::ErrorKind::WouldBlock,
                "Another instance is installing an update.",
            )
        })?;
        if probe.is_none() {
            gate.unlock()?;
        }
        Ok(Self {
            root,
            gate,
            instances,
            probe,
        })
    }

    /// None means the stable launcher successfully forwarded the launch.
    pub fn start(profile: &Path, installed: &Version, probe: bool) -> io::Result<Option<Self>> {
        let launcher = env::current_exe()?;
        let exe = launcher.canonicalize()?;
        let store = profile.join("versions");
        fs::create_dir_all(&store)?;
        let store = store.canonicalize()?;
        let dir = exe.parent().unwrap();
        let parent = dir.parent().filter(|p| p.parent() == Some(&store));
        if let Some(root) = parent {
            let trial = probe.then(|| Probe {
                dir: dir.to_owned(),
                legacy_profile: env::args_os().nth(2).as_deref() != Some(PROFILE_V2.as_ref()),
                started: Instant::now(),
                painted: false,
                ready: false,
            });
            return Self::register(&store, root.to_owned(), trial).map(Some);
        }
        if probe {
            return Err(Error::other("Invalid trial location."));
        }
        let root = store.join(package::digest(exe.as_os_str().as_encoded_bytes()));
        let runtime = Self::register(&store, root, None)?;
        if let Some(pointer) = read_pointer(&runtime.root) {
            for program in pointer.programs(&runtime.root, installed) {
                if Command::new(program)
                    .env(LAUNCHER, &launcher)
                    .args(env::args_os().skip(1))
                    .spawn()
                    .is_ok()
                {
                    return Ok(None);
                }
            }
        }
        Ok(Some(runtime))
    }

    // Do not upgrade a held shared lock in place. The gate excludes new
    // registrations throughout the check, session save and startup handshake.
    pub fn exclusive(&self) -> io::Result<Guard> {
        let gate = self.gate.try_clone()?;
        gate.try_lock()
            .map_err(|_| Error::other("Another restart is in progress."))?;
        let guard = Guard(gate);
        self.instances.unlock()?;
        let alone = self.instances.try_lock().is_ok();
        if alone {
            self.instances.unlock()?;
        }
        self.instances
            .try_lock_shared()
            .map_err(|_| Error::other("Couldn’t protect the active session."))?;
        if !alone {
            return Err(Error::other("Close other LuXoGit windows and try again."));
        }
        Ok(guard)
    }
}

pub(super) struct Guard(File);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(super) struct Trial {
    _guard: Guard,
    child: Child,
    started: Instant,
    expected: String,
    pointer: Pointer,
    staged: Option<Staged>,
}

impl Trial {
    pub fn begin(guard: Guard, staged: Staged, root: &Path, expected: String) -> io::Result<Self> {
        let current = Slot {
            folder: staged
                .dir
                .path()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            version: staged.release.version.clone(),
            hashes: staged.hashes.clone(),
        };
        let program = current
            .program(root)
            .ok_or_else(|| Error::other("Staged files changed. Download again."))?;
        let previous = read_pointer(root).map(|p| p.current);
        let mut command = Command::new(program);
        let exe = env::current_exe()?;
        if matches_launcher(root, &exe) {
            command.env(LAUNCHER, exe);
        }
        let child = command
            .args([PROBE, PROFILE_V2])
            .current_dir(staged.dir.path())
            .spawn()?;
        Ok(Self {
            _guard: guard,
            child,
            started: Instant::now(),
            expected,
            pointer: Pointer { current, previous },
            staged: Some(staged),
        })
    }

    pub fn poll(&mut self) -> io::Result<bool> {
        if self.child.try_wait()?.is_some() || self.started.elapsed() > TIMEOUT {
            return Err(Error::other(
                "The new version failed to start or restore the session.",
            ));
        }
        let dir = self.staged.as_ref().unwrap().dir.path();
        let data = match fs::read(dir.join("ready.json")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            other => other?,
        };
        if serde_json::from_slice::<String>(&data)? != self.expected {
            return Err(Error::other(
                "The new version could not restore the same settings and tabs.",
            ));
        }
        // Only this atomic commit lets the candidate leave read-only mode.
        atomic(&dir.parent().unwrap().join("current.json"), &self.pointer)?;
        let _ = self.staged.take().unwrap().dir.keep();
        Ok(true)
    }
}

fn matches_launcher(root: &Path, path: &Path) -> bool {
    path.is_absolute()
        && path.is_file()
        && path
            .canonicalize()
            .is_ok_and(|exe| root.ends_with(package::digest(exe.as_os_str().as_encoded_bytes())))
}

impl super::Updates {
    // A version folder can be retired. Only link to the original executable
    // whose canonical path identifies this installation, even on older launchers.
    pub(crate) fn shortcut_target(
        &self,
        ctx: &eframe::egui::Context,
    ) -> io::Result<Option<PathBuf>> {
        let exe = env::current_exe()?;
        let Some(file) = &self.file else {
            return Ok(Some(exe));
        };
        let Ok(store) = file.with_file_name("versions").canonicalize() else {
            return Ok(Some(exe));
        };
        let real = exe.canonicalize()?;
        let Some(root) = real
            .ancestors()
            .nth(2)
            .filter(|p| p.parent() == Some(&store))
        else {
            return Ok(Some(exe));
        };
        if let Some(path) = env::var_os(LAUNCHER).map(PathBuf::from)
            && matches_launcher(root, &path)
        {
            return Ok(Some(path));
        }
        let Some(folder) = crate::folders::pick(ctx, "Choose the original LuXoGit folder", None)
        else {
            return Ok(None);
        };
        let path = folder.join(package::PROGRAM);
        if !matches_launcher(root, &path) {
            return Err(Error::other(
                "Choose the original folder you extracted for this installation.",
            ));
        }
        Ok(Some(path))
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        if self.staged.is_some() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub(super) struct Probe {
    dir: PathBuf,
    pub legacy_profile: bool,
    started: Instant,
    painted: bool,
    ready: bool,
}

impl Probe {
    pub fn poll(&mut self, restored: Option<String>) -> io::Result<bool> {
        if !self.painted {
            self.painted = true;
            return Ok(false);
        }
        if !self.ready
            && let Some(fingerprint) = restored
        {
            atomic(&self.dir.join("ready.json"), &fingerprint)?;
            self.ready = true;
        }
        let root = self.dir.parent().unwrap();
        if self.ready && read_pointer(root).is_some_and(|p| root.join(p.current.folder) == self.dir)
        {
            return Ok(true);
        }
        if self.started.elapsed() > TIMEOUT + Duration::from_secs(10) {
            return Err(Error::other(
                "The original window did not confirm the update.",
            ));
        }
        Ok(false)
    }
}

#[cfg(test)]
mod packaged;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Stdio, thread};

    #[test]
    fn shortcut_must_match_the_original_portable_installation() {
        let temp = tempfile::tempdir().unwrap();
        let launcher = temp.path().join(package::PROGRAM);
        fs::write(&launcher, "launcher").unwrap();
        let root = temp.path().join(package::digest(
            launcher
                .canonicalize()
                .unwrap()
                .as_os_str()
                .as_encoded_bytes(),
        ));
        fs::create_dir(&root).unwrap();
        let version = root.join(package::PROGRAM);
        fs::write(&version, "version").unwrap();
        assert!(matches_launcher(&root, &launcher));
        assert!(!matches_launcher(&root, &version));
        fs::remove_file(&launcher).unwrap();
        assert!(!matches_launcher(&root, &launcher));
    }

    #[test]
    fn exclusive_restart_blocks_peers_and_releases_after_failure() {
        let dir = tempfile::tempdir().unwrap();
        let launch = || Runtime::register(dir.path(), dir.path().join("install"), None);
        let first = launch().unwrap();
        let second = launch().unwrap();
        assert!(first.exclusive().is_err());
        assert!(second.exclusive().is_err());
        drop(second);
        let guard = first.exclusive().unwrap();
        assert!(launch().is_err());
        drop(guard);
        assert!(launch().is_ok());
        assert!(first.exclusive().is_ok());
    }

    // A real subprocess exercises the file protocol on both OSes without
    // opening a user window, reading real preferences or launching Git.
    #[test]
    fn trial_child() {
        let Ok(mode) = env::var("LUXOGIT_TEST_TRIAL") else {
            return;
        };
        let dir = env::current_dir().unwrap();
        if mode == "crash" {
            return;
        }
        let mut probe = Probe {
            dir,
            legacy_profile: false,
            started: Instant::now(),
            painted: false,
            ready: false,
        };
        assert!(!probe.poll(Some(mode.clone())).unwrap());
        assert!(!probe.dir.join("ready.json").exists());
        while !probe.poll(Some(mode.clone())).unwrap() {
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn only_a_matching_live_trial_can_switch_the_pointer() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("versions");
        let runtime = Runtime::register(tmp.path(), root.clone(), None).unwrap();
        fs::create_dir(&root).unwrap();
        let old = Slot {
            version: Version::new(0, 1, 0),
            folder: "v0.1.0-old".into(),
            hashes: vec![],
        };
        atomic(
            &root.join("current.json"),
            &Pointer {
                current: old.clone(),
                previous: None,
            },
        )
        .unwrap();
        for mode in ["crash", "timeout", "wrong", "matches"] {
            let release = super::super::tests::example().release.unwrap();
            let dir = stage(&root, &release.version).unwrap();
            let path = dir.path().to_owned();
            let child = Command::new(env::current_exe().unwrap())
                .args(["--exact", "updates::launcher::tests::trial_child"])
                .current_dir(&path)
                .env("LUXOGIT_TEST_TRIAL", mode)
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let current = Slot {
                folder: path.file_name().unwrap().to_string_lossy().into(),
                version: release.version.clone(),
                hashes: vec![],
            };
            let mut trial = Trial {
                _guard: runtime.exclusive().unwrap(),
                child,
                expected: "matches".into(),
                pointer: Pointer {
                    current,
                    previous: Some(old.clone()),
                },
                staged: Some(Staged {
                    dir,
                    release,
                    hashes: vec![],
                }),
                started: Instant::now(),
            };
            if mode == "timeout" {
                trial.started -= TIMEOUT;
            }
            let start = Instant::now();
            let outcome = loop {
                match trial.poll() {
                    Ok(false) => {
                        assert!(start.elapsed() < Duration::from_secs(15));
                        thread::sleep(Duration::from_millis(20));
                    }
                    result => break result,
                }
            };
            let pointer = read_pointer(&root).unwrap();
            if mode == "matches" {
                assert!(outcome.unwrap());
                assert_eq!(root.join(pointer.current.folder), path);
                assert_eq!(pointer.previous.unwrap().folder, old.folder);
                assert!(trial.child.wait().unwrap().success());
                assert!(path.exists());
            } else {
                assert!(outcome.is_err());
                drop(trial);
                assert_eq!(pointer.current.folder, old.folder);
                assert!(!path.exists());
            }
        }
    }
}
