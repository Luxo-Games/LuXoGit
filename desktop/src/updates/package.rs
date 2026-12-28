//! Treat the archive as a source of bytes, never as filesystem instructions.
//! Only compiled-in paths are created inside a fresh, private version folder.
use super::feed::Archive;
use flate2::read::GzDecoder;
use semver::Version;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Cursor, Error, Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const WINDOWS: &[&str] = &["LuXoGit.exe"];
const LINUX: &[&str] = &[
    "luxogit",
    "libexec/gcm/git-credential-manager",
    "libexec/gcm/libHarfBuzzSharp.so",
    "libexec/gcm/libmsalruntime.so",
    "libexec/gcm/libSkiaSharp.so",
    "libexec/gcm/LICENSE",
    "libexec/gcm/NOTICE",
    "libexec/gcm/VERSION",
];
pub(super) const MAX_DOWNLOAD: u64 = 128 << 20;
const MAX_EXPANDED: u64 = 384 << 20;
pub(super) const PROGRAM: &str = if cfg!(windows) { WINDOWS[0] } else { LINUX[0] };

fn invalid() -> Error {
    Error::other("The package is damaged or incompatible with this installation.")
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn check_space(available: u64, needed: u64) -> io::Result<()> {
    if available < needed.saturating_add(8 << 20) {
        return Err(Error::other(
            "Insufficient disk space. Free some space and retry.",
        ));
    }
    Ok(())
}

pub(super) fn verify(data: &[u8], expected: &Archive) -> io::Result<()> {
    if data.len() as u64 != expected.bytes || !digest(data).eq_ignore_ascii_case(&expected.sha256) {
        return Err(Error::other(
            "Download size or SHA-256 did not match the signed release.",
        ));
    }
    Ok(())
}

fn compatible(data: &[u8], windows: bool) -> bool {
    if windows {
        if data.get(..2) != Some(b"MZ") || data.len() < 64 {
            return false;
        }
        let offset = u32::from_le_bytes(data[60..64].try_into().unwrap()) as usize;
        data.get(offset..offset + 6) == Some(b"PE\0\0\x64\x86")
            && data.get(offset + 24..offset + 26) == Some(b"\x0b\x02")
    } else {
        data.get(..6) == Some(b"\x7fELF\x02\x01") && data.get(18..20) == Some(b"\x3e\0")
    }
}

fn files(windows: bool) -> &'static [&'static str] {
    if windows { WINDOWS } else { LINUX }
}

// Order follows the fixed file list, never a path read from a pointer file.
pub(super) fn intact(dir: &Path, hashes: &[String], windows: bool) -> bool {
    let names = files(windows);
    hashes.len() == names.len()
        && names.iter().zip(hashes).all(|(name, hash)| {
            let path = dir.join(name);
            let Ok(meta) = path.symlink_metadata() else {
                return false;
            };
            if !meta.is_file() || meta.len() > MAX_EXPANDED {
                return false;
            }
            let Ok(mut file) = File::open(path) else {
                return false;
            };
            let mut sha = Sha256::new();
            io::copy(&mut file, &mut sha).is_ok() && format!("{:x}", sha.finalize()) == *hash
        })
}

pub(super) fn extract(
    data: &[u8],
    windows: bool,
    version: &Version,
    dir: &Path,
    cancel: &AtomicBool,
) -> io::Result<Vec<String>> {
    let names = files(windows);
    let mut hashes = vec![String::new(); names.len()];
    let mut remaining = MAX_EXPANDED;
    let mut write = |name: &str, size: u64, input: &mut dyn Read| -> io::Result<()> {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::other("Download cancelled."));
        }
        remaining = remaining.checked_sub(size).ok_or_else(invalid)?;
        if name.contains(['\\', ':', '\0']) || name.split('/').any(|p| matches!(p, "" | "." | ".."))
        {
            return Err(invalid());
        }
        if name.starts_with("SampleRepository/")
            || matches!(
                name,
                "README.txt" | "CHANGELOG.txt" | "setup.cmd" | "setup.sh"
            )
        {
            return Ok(());
        }
        let index = names.iter().position(|&n| n == name).ok_or_else(invalid)?;
        if !hashes[index].is_empty() || size == 0 {
            return Err(invalid());
        }
        check_space(fs2::available_space(dir)?, size)?;
        let dest = dir.join(names[index]);
        fs::create_dir_all(dest.parent().unwrap())?;
        let mut out = File::create_new(&dest)?;
        let mut sha = Sha256::new();
        let mut buf = [0; 65536];
        let mut read = 0;
        let mut header = Vec::new();
        loop {
            let count = input.read(&mut buf)?;
            if count == 0 {
                break;
            }
            read += count as u64;
            if read > size || cancel.load(Ordering::Relaxed) {
                return Err(invalid());
            }
            if index == 0 && header.len() < buf.len() {
                header.extend_from_slice(&buf[..count]);
            }
            out.write_all(&buf[..count])?;
            sha.update(&buf[..count]);
        }
        if read != size || (index == 0 && !compatible(&header, windows)) {
            return Err(invalid());
        }
        #[cfg(unix)]
        if index <= 1 {
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(fs::Permissions::from_mode(0o700))?;
        }
        out.sync_all()?;
        hashes[index] = format!("{:x}", sha.finalize());
        Ok(())
    };
    if windows {
        let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
        if zip.len() > 4096 {
            return Err(invalid());
        }
        for i in 0..zip.len() {
            let mut item = zip.by_index(i)?;
            if item.is_symlink() || item.enclosed_name().is_none() {
                return Err(invalid());
            }
            if !item.is_dir() {
                let name = item.name().to_owned();
                write(&name, item.size(), &mut item)?;
            }
        }
    } else {
        let prefix = format!("LuXoGit-v{version}-linux-x86_64/");
        let mut tar = tar::Archive::new(GzDecoder::new(data).take(MAX_EXPANDED + (8 << 20)));
        for (i, entry) in tar.entries()?.enumerate() {
            let mut item = entry?;
            if i >= 4096 || !item.header().entry_type().is_file() {
                return Err(invalid());
            }
            let path = item.path_bytes().into_owned();
            let name = std::str::from_utf8(&path)
                .ok()
                .and_then(|s| s.strip_prefix(&prefix))
                .ok_or_else(invalid)?;
            write(name, item.size(), &mut item)?;
        }
    }
    if hashes.iter().any(String::is_empty) {
        return Err(invalid());
    }
    Ok(hashes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn zip(names: &[&str], executable: bool) -> Vec<u8> {
        let mut file = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mut body = vec![0; 128];
        if executable {
            body[..2].copy_from_slice(b"MZ");
            body[60] = 64;
            body[64..70].copy_from_slice(b"PE\0\0\x64\x86");
            body[88..90].copy_from_slice(b"\x0b\x02");
        }
        for name in names {
            file.start_file(*name, SimpleFileOptions::default())
                .unwrap();
            file.write_all(&body).unwrap();
        }
        file.finish().unwrap().into_inner()
    }

    fn linux(names: &[&str], link: bool) -> Vec<u8> {
        use flate2::{Compression, write::GzEncoder};
        let mut archive = tar::Builder::new(GzEncoder::new(vec![], Compression::default()));
        for name in names {
            let mut h = tar::Header::new_gnu();
            let mut body = [0; 32];
            body[..6].copy_from_slice(b"\x7fELF\x02\x01");
            body[18] = 62;
            if link {
                h.set_entry_type(tar::EntryType::Symlink);
                h.set_link_name("../../outside").unwrap();
            }
            h.set_size(body.len() as u64);
            h.set_mode(0o777);
            archive
                .append_data(
                    &mut h,
                    format!("LuXoGit-v1.2.3-linux-x86_64/{name}"),
                    &body[..],
                )
                .unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn only_runtime_files_are_written_and_tampering_is_detected() {
        for windows in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let sample = dir.path().join("SampleRepository");
            fs::create_dir(&sample).unwrap();
            fs::write(sample.join("my-file"), "kept").unwrap();
            let mut names = files(windows).to_vec();
            names.extend(["SampleRepository/my-file", "README.txt"]);
            let data = if windows {
                zip(&names, true)
            } else {
                linux(&names, false)
            };
            let hashes = extract(
                &data,
                windows,
                &Version::new(1, 2, 3),
                dir.path(),
                &AtomicBool::new(false),
            )
            .unwrap();
            assert!(intact(dir.path(), &hashes, windows));
            assert_eq!(fs::read_to_string(sample.join("my-file")).unwrap(), "kept");
            assert!(!dir.path().join("README.txt").exists());
            #[cfg(unix)]
            if !windows {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(dir.path().join(LINUX[1]))
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o700
                );
            }
            fs::write(dir.path().join(names[0]), b"modified").unwrap();
            assert!(!intact(dir.path(), &hashes, windows));
        }
    }

    #[test]
    fn rejects_escape_links_duplicates_missing_helpers_wrong_arch_and_interruption() {
        let tmp = tempfile::tempdir().unwrap();
        let version = Version::new(1, 2, 3);
        for (data, windows, cancel) in [
            (zip(&["../outside"], true), true, false),
            (zip(&["LuXoGit.exe", "malicious.dll"], true), true, false),
            (zip(WINDOWS, false), true, false),
            (zip(WINDOWS, true), true, true),
            (linux(&["luxogit"], false), false, false),
            (linux(&["luxogit", "luxogit"], false), false, false),
            (linux(LINUX, true), false, false),
            (linux(LINUX, false), false, true),
        ] {
            let dir = tempfile::tempdir_in(tmp.path()).unwrap();
            assert!(
                extract(
                    &data,
                    windows,
                    &version,
                    dir.path(),
                    &AtomicBool::new(cancel)
                )
                .is_err()
            );
        }
        assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
    }
}
