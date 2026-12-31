#[path = "../notice_check.rs"]
mod notice_check;

use std::{fs, process::Command};

const CATALOG: &str = include_str!("../THIRD_PARTY_NOTICES.txt");
const CHECKSUM: &str = include_str!("../THIRD_PARTY_NOTICES.sha256");

#[test]
fn catalog_includes_the_reviewed_source_headers_and_jpeg_acknowledgment() {
    use sha2::{Digest, Sha256};

    let catalog = CATALOG.replace("\r\n", "\n");
    assert!(catalog.lines().any(|line| {
        line == "This software is based in part on the work of the Independent JPEG Group."
    }));
    for (id, path) in [
        ("bef8f808cf858384", "src/codecs/jpeg/transform.rs"),
        ("9aa540d518486b91", "src/mpsc/queue.rs"),
    ] {
        assert!(catalog.contains(&format!("[{id}] {path}\n")));
        let (_, notice) = catalog.split_once(&format!("\nNotice [{id}]\n")).unwrap();
        let (body, _) = notice.split_once("*/\n").unwrap();
        let digest = Sha256::digest(format!("{body}*/"));
        assert!(format!("{digest:x}").starts_with(id), "{path}");
    }
}

#[test]
fn both_egl_registry_files_reference_the_complete_khronos_notice() {
    use sha2::{Digest, Sha256};

    let catalog = CATALOG.replace("\r\n", "\n");
    let id = "bd2073fc0fcb2ae9";
    for path in ["api_egl/api/egl.xml", "api_angle/scripts/egl.xml"] {
        assert!(catalog.contains(&format!("[{id}] {path}\n")), "{path}");
    }
    let marker = format!("\nNotice [{id}]\n");
    assert_eq!(catalog.matches(&marker).count(), 1);
    let (_, notice) = catalog.split_once(&marker).unwrap();
    let body = notice.split("\n\nNotice [").next().unwrap().trim_end();
    let digest = Sha256::digest(body.as_bytes());
    assert!(format!("{digest:x}").starts_with(id));
}

#[test]
fn release_check_rejects_missing_notices_and_stale_lockfile() {
    let mut inputs = [
        include_str!("../../Cargo.lock"),
        include_str!("../../Cargo.toml"),
        include_str!("../../core/Cargo.toml"),
        include_str!("../Cargo.toml"),
        CATALOG,
    ]
    .map(|s| s.replace("\r\n", "\n"));
    notice_check::verify(&inputs, CHECKSUM).unwrap();
    let catalog = inputs[4].clone();
    for file in [
        "UFL.txt",
        "OFL.txt",
        "Hack-Regular.txt",
        "emoji-icon-font-mit-license.txt",
    ] {
        let line = catalog
            .lines()
            .find(|line| line.ends_with(&format!("(fonts/{file})")))
            .unwrap();
        inputs[4] = catalog.replacen(line, "", 1);
        assert_eq!(
            notice_check::verify(&inputs, CHECKSUM),
            Err("Missing default font notice")
        );
    }
    inputs[4] = catalog.replacen("Copyright 2011 Canonical Ltd.", "", 1);
    assert!(notice_check::verify(&inputs, CHECKSUM).is_err());
    inputs[4] = catalog.replacen("Package epaint_default_fonts 0.33.3", "", 1);
    assert!(notice_check::verify(&inputs, CHECKSUM).is_err());
    inputs[4] = catalog;
    inputs[0].push_str("\n[[package]]\n");
    assert!(notice_check::verify(&inputs, CHECKSUM).is_err());
}

#[test]
fn standalone_binary_exports_the_reviewed_catalog_without_overwriting_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notices with spaces.txt");
    let export = || {
        Command::new(env!("CARGO_BIN_EXE_luxogit"))
            .current_dir(dir.path())
            .arg("--third-party-notices")
            .arg(&file)
            .output()
            .unwrap()
    };
    let result = export();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(fs::read_to_string(&file).unwrap() == CATALOG.replace("\r\n", "\n"));
    fs::write(&file, "existing file").unwrap();
    assert!(!export().status.success());
    assert_eq!(fs::read_to_string(file).unwrap(), "existing file");
}
