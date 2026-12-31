use crate::{dates::Dates, workspace::Preferences};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    Bezier,
    #[default]
    #[serde(other)]
    Rounded,
}

impl Curve {
    pub fn title(self) -> &'static str {
        match self {
            Self::Rounded => "Rounded 90°",
            Self::Bezier => "S-shaped Bézier",
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    Name,
    Avatar,
    #[default]
    #[serde(other)]
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    Subject,
    Author,
    Id,
    Date,
    Committer,
}

impl Column {
    pub fn title(self) -> &'static str {
        match self {
            Self::Subject => "Subject",
            Self::Author => "Author",
            Self::Id => "Commit ID",
            Self::Date => "Date",
            Self::Committer => "Committer",
        }
    }

    pub fn limits(self) -> std::ops::RangeInclusive<u16> {
        match self {
            Self::Subject => 0..=0,
            Self::Author => 84..=260,
            Self::Id => 76..=155,
            Self::Date => 88..=240,
            Self::Committer => 84..=240,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub id: Column,
    pub visible: bool,
    pub width: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Columns {
    pub order: Vec<Spec>,
    pub author: Author,
    pub dates: Dates,
}

impl Default for Columns {
    fn default() -> Self {
        use Column::*;
        let order = [
            (Subject, 0),
            (Author, 121),
            (Id, 80),
            (Date, 92),
            (Committer, 100),
        ]
        .into_iter()
        .map(|(id, width)| Spec {
            id,
            width,
            visible: id != Committer,
        })
        .collect();
        Self {
            order,
            author: Default::default(),
            dates: Dates::default(),
        }
    }
}

impl Columns {
    pub fn index(&self, id: Column) -> usize {
        self.order
            .iter()
            .position(|spec| spec.id == id)
            .expect("complete column set")
    }

    pub fn move_to(&mut self, from: usize, to: usize) {
        let item = self.order.remove(from);
        self.order.insert(to, item);
    }

    fn normalize(&mut self) {
        let defaults = Self::default();
        for default in defaults.order {
            if self.order.iter().filter(|s| s.id == default.id).count() != 1 {
                self.order = Self::default().order;
                break;
            }
            let index = self.index(default.id);
            let spec = &mut self.order[index];
            if !spec.id.limits().contains(&spec.width) {
                spec.width = default.width;
            }
            if spec.id == Column::Subject {
                spec.visible = true;
            }
        }
        if self.dates.days == 0 {
            self.dates.days = 7;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullPreference {
    Merge,
    Rebase,
    #[default]
    #[serde(other)]
    Ask,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub zoom: u16,
    pub high_contrast: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub owner_images: crate::history::owners::Images,
    pub fetch_immediately: bool,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub fast_forward_on_fetch: BTreeSet<PathBuf>,
    pub pull_immediately: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pull_preferences: BTreeMap<PathBuf, PullPreference>,
    pub push_immediately: bool,
    pub always_preview_merges: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(
        default,
        deserialize_with = "crate::hooks::deserialize",
        alias = "checkout_hooks"
    )]
    pub git_hooks: crate::hooks::Policies,
    pub accounts: crate::accounts::Accounts,
    pub clone_parent: Option<PathBuf>,
    pub columns: Columns,
    pub curve: Curve,
    pub share_stash_lines: bool,
    pub row: f32,
    pub lane: f32,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<PathBuf, Preferences>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fetch_schedules: BTreeMap<PathBuf, crate::tools::Schedule>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub actions: BTreeMap<String, crate::tools::SavedCommand>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub flow: BTreeMap<PathBuf, crate::tools::FlowSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_tool: Option<String>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            zoom: 100,
            high_contrast: false,
            owner_images: Default::default(),
            fetch_immediately: true,
            fast_forward_on_fetch: BTreeSet::new(),
            pull_immediately: true,
            pull_preferences: BTreeMap::new(),
            push_immediately: true,
            always_preview_merges: false,
            git_hooks: Default::default(),
            accounts: Default::default(),
            clone_parent: None,
            columns: Columns::default(),
            curve: Curve::Rounded,
            share_stash_lines: false,
            row: 24.0,
            lane: 29.0,
            workspaces: BTreeMap::new(),
            fetch_schedules: BTreeMap::new(),
            actions: BTreeMap::new(),
            flow: BTreeMap::new(),
            diff_tool: None,
            merge_tool: None,
        }
    }
}

pub fn path() -> Option<PathBuf> {
    config_dir(|key| env::var_os(key).map(PathBuf::from))
        .map(|dir| dir.join("LuXoGit").join("graph.json"))
}

fn config_dir(get: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    // Keep macOS state independent of the app location and of Terminal's XDG
    // settings. Pre-Preview development profiles are left intact for import.
    if cfg!(target_os = "macos") {
        return get("HOME")
            .filter(|home| home.is_absolute())
            .map(|home| home.join("Library/Application Support"));
    }
    #[cfg(windows)]
    if let Some(dir) = get("LOCALAPPDATA").filter(|p| p.is_absolute()) {
        return Some(dir);
    }
    get("XDG_CONFIG_HOME")
        .filter(|p| p.is_absolute())
        .or_else(|| {
            get("HOME")
                .filter(|p| p.is_absolute())
                .map(|home| home.join(".config"))
        })
}

impl Profile {
    #[cfg(test)]
    pub fn load(path: &Path) -> io::Result<Self> {
        let data = match fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            result => result?,
        };
        Self::decode(&data)
    }

    pub fn decode(data: &[u8]) -> io::Result<Self> {
        let mut profile: Self = serde_json::from_slice(data)?;
        profile.columns.normalize();
        if !(80..=200).contains(&profile.zoom) {
            profile.zoom = 100;
        }
        if !(20.0..=56.0).contains(&profile.row) {
            profile.row = 24.0;
        }
        if !(14.0..=56.0).contains(&profile.lane) {
            profile.lane = 29.0;
        }
        Ok(profile)
    }

    #[cfg(test)]
    pub fn save(&self, path: &Path) -> io::Result<()> {
        save_json(path, self)
    }
}

/// The exact revision read by this window, before any normalization.
#[derive(Default, PartialEq)]
pub(super) enum Source {
    #[default]
    Missing,
    Bytes(Vec<u8>),
    Unavailable,
}

impl Source {
    pub(super) fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(data) => Ok(Self::Bytes(data)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::Missing),
            Err(e) => Err(e),
        }
    }

    /// Settings and session saves lock a stable sibling through the comparison
    /// and atomic replacement. A clean restart can request just the comparison.
    pub(super) fn save(
        &self,
        path: &Path,
        value: Option<&impl Serialize>,
        backup_prefix: Option<&str>,
        changed: &'static str,
    ) -> io::Result<Option<Self>> {
        let dir = path
            .parent()
            .ok_or_else(|| io::Error::other("Missing profile folder."))?;
        fs::create_dir_all(dir)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.try_lock()?;
        if Self::read(path)? != *self {
            return Err(io::Error::other(changed));
        }
        let Some(value) = value else { return Ok(None) };
        let bytes = serde_json::to_vec_pretty(value)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        if let (Some(prefix), Self::Bytes(original)) = (backup_prefix, self) {
            let mut backup = tempfile::Builder::new()
                .prefix(prefix)
                .suffix(".json")
                .tempfile_in(dir)?;
            backup.write_all(original)?;
            backup.as_file().sync_all()?;
            backup.keep()?;
        }
        if *self == Self::Missing {
            tmp.persist_noclobber(path)?;
        } else {
            tmp.persist(path)?;
        }
        Ok(Some(Self::Bytes(bytes)))
    }
}

pub(super) fn save_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::{Mode, Pattern};

    #[cfg(target_os = "macos")]
    #[test]
    fn finder_and_terminal_use_the_same_application_support_folder() {
        let dir = |home: &str, xdg: Option<&str>| {
            config_dir(|key| match key {
                "HOME" => Some(home.into()),
                "XDG_CONFIG_HOME" => xdg.map(PathBuf::from),
                _ => None,
            })
        };
        let expected = Some(PathBuf::from(
            "/Users/Renée Test/Library/Application Support",
        ));
        assert_eq!(dir("/Users/Renée Test", None), expected);
        assert_eq!(dir("/Users/Renée Test", Some("/legacy")), expected);
        for home in ["", "relative"] {
            assert_eq!(dir(home, Some("/legacy")), None);
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn xdg_config_uses_only_absolute_paths() {
        let dir = |xdg: &str| {
            config_dir(|key| match key {
                "LOCALAPPDATA" => Some("/windows".into()),
                "XDG_CONFIG_HOME" => Some(xdg.into()),
                "HOME" => Some("/home/tester".into()),
                _ => None,
            })
        };
        assert_eq!(dir("/settings"), Some("/settings".into()));
        for value in ["", "relative"] {
            assert_eq!(dir(value), Some("/home/tester/.config".into()));
        }
    }

    #[test]
    fn profile_round_trip_reset_and_invalid_values() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("prefs/graph.json");
        let mut p = Profile::load(&file).unwrap();
        assert_eq!(p, Profile::default());
        p.columns.move_to(1, 0);
        p.columns.order[0].width = 163;
        p.columns.order[2].visible = false;
        p.columns.author = Author::Name;
        p.columns.dates.mode = Mode::Relative;
        p.columns.dates.days = 3;
        p.columns.dates.pattern = Pattern::parse("yyyy-MM-dd").unwrap();
        p.curve = Curve::Bezier;
        p.share_stash_lines = true;
        p.lane = 48.0;
        p.row = 32.0;
        p.high_contrast = true;
        p.zoom = 125;
        p.save(&file).unwrap();
        assert_eq!(Profile::load(&file).unwrap(), p);
        p.columns = Columns::default();
        p.save(&file).unwrap();
        assert_eq!(Profile::load(&file).unwrap(), p);
        fs::write(
            &file,
            r#"{"zoom":900,"curve":"bad","lane":50,"columns":{"dates":{"pattern":"zz","days":0}}}"#,
        )
        .unwrap();
        let loaded = Profile::load(&file).unwrap();
        assert_eq!(loaded.zoom, 100);
        assert!(!loaded.high_contrast);
        assert_eq!(loaded.lane, 50.0);
        assert_eq!(loaded.curve, Curve::Rounded);
        assert!(!loaded.share_stash_lines);
        assert_eq!(loaded.columns.dates, Dates::default());
    }
}
