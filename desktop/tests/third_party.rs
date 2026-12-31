#[path = "../notice_check.rs"]
mod notice_check;

use std::{fs, process::Command};

const CATALOG: &str = include_str!("../THIRD_PARTY_NOTICES.txt");
const CHECKSUM: &str = include_str!("../THIRD_PARTY_NOTICES.sha256");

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
