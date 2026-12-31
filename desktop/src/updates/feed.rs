//! Only the distribution directory compiled into this build can supply URLs.
//! The network and the on-disk cache go through exactly the same verifier.
use super::Channel;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::Deserialize;
use std::{
    io::{self, Error, Read},
    process::{Command, Stdio},
};

const LIMIT: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Platform {
    WindowsX64,
    LinuxX64,
    MacArm64,
}

impl Platform {
    pub fn detect(os: &str, arch: &str) -> Option<Self> {
        match (os, arch) {
            ("windows", "x86_64") => Some(Self::WindowsX64),
            ("linux", "x86_64") => Some(Self::LinuxX64),
            ("macos", "aarch64") => Some(Self::MacArm64),
            _ => None,
        }
    }

    pub fn current() -> Option<Self> {
        Self::detect(std::env::consts::OS, std::env::consts::ARCH)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WindowsX64 => "Windows x64",
            Self::LinuxX64 => "Linux x86-64",
            Self::MacArm64 => "macOS arm64",
        }
    }

    pub fn portable(self) -> bool {
        matches!(self, Self::WindowsX64 | Self::LinuxX64)
    }
}

#[derive(Clone)]
pub(super) struct Feed {
    pub platform: Platform,
    pub base: &'static str,
    pub key: VerifyingKey,
    pub installed: Version,
    pub default_channel: Channel,
}

#[derive(Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub(super) struct Release {
    schema: u32,
    channel: Channel,
    pub version: Version,
    pub published: i64,
    pub expires: i64,
    pub notes: String,
    win64: Archive,
    linux_x86_64: Archive,
    macos_arm64: Option<Archive>,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub(super) struct Archive {
    pub bytes: u64,
    pub sha256: String,
}

impl Archive {
    fn valid(&self) -> bool {
        self.bytes > 0
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|c| c.is_ascii_hexdigit())
    }
}

impl Release {
    // Schema 1 releases can predate Mac support. Never infer a download from
    // another platform, or from a filename supplied by the feed.
    pub fn archive(&self, platform: Platform) -> Option<(&Archive, &'static str)> {
        match platform {
            Platform::WindowsX64 => Some((&self.win64, "win64.zip")),
            Platform::LinuxX64 => Some((&self.linux_x86_64, "linux-x86_64.tar.gz")),
            Platform::MacArm64 => Some((self.macos_arm64.as_ref()?, "macos-arm64.dmg")),
        }
    }
}

impl Feed {
    pub fn configured() -> Option<Self> {
        let platform = Platform::current()?;
        let key = STANDARD.decode(option_env!("LUXOGIT_VERIFY_KEY")?).ok()?;
        Some(Self {
            platform,
            base: option_env!("LUXOGIT_FEED")?,
            key: VerifyingKey::from_bytes(&key.try_into().ok()?).ok()?,
            installed: Version::parse(option_env!("LUXOGIT_VERSION")?).ok()?,
            default_channel: match option_env!("LUXOGIT_DEFAULT_CHANNEL")? {
                "preview" => Channel::Preview,
                _ => Channel::Stable,
            },
        })
    }

    pub fn download<'a>(&self, release: &'a Release) -> Option<(&'a Archive, String)> {
        let (archive, suffix) = release.archive(self.platform)?;
        Some((
            archive,
            format!("{}LuXoGit-v{}-{suffix}", self.base, release.version),
        ))
    }

    pub fn check(&self, channel: Channel) -> io::Result<String> {
        let url = format!("{}{}.json", self.base, channel.name().to_ascii_lowercase());
        download(&url)
    }

    pub fn verify(&self, envelope: &str, channel: Channel, now: i64) -> io::Result<Release> {
        let invalid = || Error::other("Couldn’t verify the update information.");
        if envelope.len() > LIMIT as usize {
            return Err(invalid());
        }
        let signed: Envelope = serde_json::from_str(envelope).map_err(|_| invalid())?;
        let data = STANDARD.decode(signed.payload).map_err(|_| invalid())?;
        let signature = STANDARD.decode(signed.signature).map_err(|_| invalid())?;
        self.key
            .verify_strict(
                &data,
                &Signature::from_slice(&signature).map_err(|_| invalid())?,
            )
            .map_err(|_| invalid())?;
        let release: Release = serde_json::from_slice(&data).map_err(|_| invalid())?;
        if release.schema != 1
            || release.channel != channel
            || (channel == Channel::Stable && !release.version.pre.is_empty())
            || !release.version.build.is_empty()
            || release.version.to_string().len() > 79
            || release.notes.trim().is_empty()
            || release.notes.len() > 8192
            || !release.win64.valid()
            || !release.linux_x86_64.valid()
            || release
                .macos_arm64
                .as_ref()
                .is_some_and(|mac| channel != Channel::Preview || !mac.valid())
        {
            return Err(invalid());
        }
        if release.published > now.saturating_add(300)
            || release.published <= 0
            || release.expires <= now
            || release.expires <= release.published
            || release.expires - release.published > 90 * super::DAY
        {
            return Err(Error::other(
                "Update information is out of date. Check your clock or try again later.",
            ));
        }
        Ok(release)
    }
}

// Use an absolute system executable even when launched from an untrusted
// checkout. Ignore curlrc, prohibit redirects and cap chunked responses too.
pub(super) fn curl(url: &str, limit: u64, seconds: u32) -> io::Result<std::process::Child> {
    #[cfg(windows)]
    let mut command = {
        use std::{os::windows::process::CommandExt, path::PathBuf};
        let system =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32");
        if !system.is_absolute() {
            return Err(Error::other("Windows system directory unavailable."));
        }
        let mut cmd = Command::new(system.join("curl.exe"));
        cmd.current_dir(system).creation_flags(0x08000000);
        cmd
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut cmd = Command::new("/usr/bin/curl");
        cmd.current_dir("/");
        cmd
    };
    command
        .args([
            "--disable",
            "--silent",
            "--globoff",
            "--proto",
            "=https",
            "--connect-timeout",
            "6",
            "--max-time",
            &seconds.to_string(),
            "--max-filesize",
            &limit.to_string(),
            "--write-out",
            "%{http_code}",
            "--url",
            url,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| Error::other("Couldn’t start system curl to check for updates."))
}

fn download(url: &str) -> io::Result<String> {
    let failed =
        || Error::other("Couldn’t reach the update feed. Check your connection and try again.");
    let mut child = curl(url, LIMIT, 15)?;
    let mut data = Vec::new();
    if child
        .stdout
        .take()
        .unwrap()
        .take(LIMIT + 4)
        .read_to_end(&mut data)
        .is_err()
        || data.len() > LIMIT as usize + 3
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(failed());
    }
    if !child.wait()?.success() || !data.ends_with(b"200") {
        return Err(failed());
    }
    data.truncate(data.len() - 3);
    String::from_utf8(data).map_err(|_| failed())
}
