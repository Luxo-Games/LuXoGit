use super::*;

#[test]
fn no_unmerged_paths_leaves_normal_changes_open() {
    let mut ui = BranchUi::new();
    let tab = &mut ui.app.tabs[0];
    std::fs::write(tab.repo.root.join("notes.txt"), "unstaged").unwrap();
    tab.changes.open_conflict();
    ui.wait("Unstaged   1");
    assert!(ui.app.tabs[0].changes.editor.is_none());
}

#[test]
fn paused_operation_skips_binary_paths_and_never_reopens_a_saved_resolution() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| assert!(git(&root).args(args).status().unwrap().success());
    for branch in ["feature/share", "main"] {
        run(&["switch", "-q", branch]);
        std::fs::write(root.join("a.bin"), format!("\0{branch}")).unwrap();
        std::fs::write(
            root.join("toolbar.toml"),
            format!("{branch}\nshared\n{branch} tools\n"),
        )
        .unwrap();
        run(&["add", "a.bin", "toolbar.toml"]);
        run(&["commit", "-qm", "Add binary"]);
    }
    let merge = git(&root)
        .args(["merge", "feature/share"])
        .output()
        .unwrap();
    assert_eq!(merge.status.code(), Some(1));
    let unmerged = || {
        git(&root)
            .args(["ls-files", "-u", "-z"])
            .output()
            .unwrap()
            .stdout
    };
    let before = unmerged();
    let binary = std::fs::read(root.join("a.bin")).unwrap();

    ui.app.tabs[0] = Session::open(root.clone()).unwrap();
    ui.app.tabs[0].changes.open_conflict();
    ui.wait("Save result");
    assert_eq!(
        ui.app.tabs[0].changes.editor.as_ref().unwrap().path(),
        Path::new("toolbar.toml")
    );
    ui.wait("1 / 2");
    ui.click("Next");
    ui.wait("2 / 2");
    ui.key(Key::F7, Modifiers::SHIFT);
    ui.wait("1 / 2");
    assert!(!ui.app.tabs[0].changes.editor.as_ref().unwrap().dirty());
    ui.click("Save result");
    ui.wait("Edit result");
    assert!(ui.app.tabs[0].changes.editor.is_none());
    assert_eq!(unmerged(), before);

    // A repeat operation notification may still see both paths in the index.
    // The saved one must never displace the outstanding binary conflict.
    ui.size = vec2(760., 480.);
    ui.app.tabs[0].changes.open_conflict();
    ui.wait("Could not open a text conflict");
    assert!(!ui.labels.iter().any(|(label, _)| label == "Save result"));
    ui.click("Copy path");
    assert_eq!(
        ui.copied,
        Some(root.join("a.bin").to_string_lossy().into_owned())
    );
    ui.click("Back to Changes");
    ui.wait("Resolve");
    assert!(ui.app.tabs[0].changes.editor.is_none());
    ui.click("Resolve");
    ui.wait("Could not open a text conflict");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("Resolve");
    assert_eq!(std::fs::read(root.join("a.bin")).unwrap(), binary);
    assert_eq!(unmerged(), before);
}
