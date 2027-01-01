use luxogit_core::{Diff, Repository, Revision, explore::Filters};
use std::{fs, path::Path, process::Command};

struct Fixture(tempfile::TempDir);

impl Fixture {
    fn new() -> Self {
        let f = Self(tempfile::tempdir().unwrap());
        f.git(&["init", "-b", "main"]);
        f
    }

    fn command(&self) -> Command {
        let mut command = Command::new("git");
        command
            .current_dir(self.0.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .args([
                "-c",
                "user.name=Folio",
                "-c",
                "user.email=folio@example.org",
                "-c",
                "core.autocrlf=false",
            ]);
        command
    }

    fn git(&self, args: &[&str]) -> String {
        let result = self.command().args(args).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    }

    fn write(&self, file: &str, data: impl AsRef<[u8]>) {
        fs::write(self.0.path().join(file), data).unwrap();
    }

    fn commit(&self, subject: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", subject]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn repo(&self) -> Repository {
        Repository::open(self.0.path()).unwrap()
    }
}

fn search_ids(
    repo: &Repository,
    text: &str,
    patch: &str,
    path: Option<&Path>,
) -> (Vec<String>, std::io::Result<()>) {
    let mut hits = vec![];
    let filter = Filters {
        patch: patch.into(),
        path: path.map(Path::to_owned),
        ..Default::default()
    };
    let result = repo.search_filtered(None, text, &filter, |page| {
        hits.extend(page.into_iter().map(|row| row.id));
        true
    });
    (hits, result)
}

#[test]
fn browse_lists_missing_blobs_and_submodules_without_fetching() {
    let f = Fixture::new();
    f.write("same.txt", "available\n");
    let base = f.commit("seed");
    f.write("toolbar", "old\n");
    f.git(&["add", "toolbar"]);
    f.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{base},lib"),
    ]);
    f.git(&["commit", "-qm", "snapshot"]);
    let snapshot = f.git(&["rev-parse", "HEAD"]);
    let old = f.git(&["rev-parse", "HEAD:toolbar"]);
    f.write("toolbar", "new\n");
    f.git(&["commit", "-qm", "edit", "--", "toolbar"]);
    f.git(&["config", "uploadpack.allowFilter", "true"]);
    f.git(&["clone", "--no-local", "--filter=blob:none", ".", "partial"]);
    let repo = Repository::open(&f.0.path().join("partial")).unwrap();
    let missing = || {
        let out = f
            .command()
            .args(["-C", "partial", "--no-lazy-fetch", "cat-file", "-e", &old])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
    };
    missing();
    let files = repo.tracked_files(&snapshot).unwrap();
    assert_eq!(files.len(), 3);
    let [lib, same, toolbar] = files.as_slice() else {
        unreachable!()
    };
    assert_eq!(lib.path, Path::new("lib"));
    assert!(lib.is_submodule());
    assert_eq!(lib.size, None);
    assert_eq!(same.size, Some(10));
    assert_eq!(
        repo.snapshot_bytes(&snapshot, &same.path).unwrap(),
        b"available\n"
    );
    assert_eq!(toolbar.path, Path::new("toolbar"));
    assert_eq!(toolbar.mode, "100644");
    assert_eq!(toolbar.id, old);
    assert!(!toolbar.is_submodule());
    assert_eq!(toolbar.size, None);
    let err = repo.snapshot_bytes(&snapshot, &toolbar.path).unwrap_err();
    assert!(err.to_string().contains("unavailable locally"), "{err}");
    missing();
}

#[test]
fn blame_distinguishes_disjoint_shallow_runs_from_a_genuine_root() {
    let f = Fixture::new();
    f.write("toolbar", "first\nmiddle\nlast\n");
    let root = f.commit("original");
    f.write("other", "unrelated\n");
    let boundary = f.commit("unrelated");
    f.write("toolbar", "first\nedited\nlast\n");
    let tip = f.commit("edit");
    f.git(&["clone", "--no-local", "--depth=2", ".", "shallow"]);
    f.git(&["-C", "shallow", "config", "blame.showRoot", "true"]);
    let repo = Repository::open(&f.0.path().join("shallow")).unwrap();
    let file = Path::new("toolbar");
    for (id, shallow) in [(&boundary, true), (&root, false)] {
        if !shallow {
            f.git(&["-C", "shallow", "fetch", "--deepen=1"]);
        }
        let (text, runs) = repo.file_blame(&tip, file).unwrap();
        assert_eq!(text, "first\nedited\nlast\n");
        assert_eq!(runs.len(), 3);
        for i in [0, 2] {
            assert_eq!(runs[i].id, *id);
            assert_eq!(runs[i].shallow, shallow);
        }
        assert_eq!(runs[1].id, tip);
        assert!(!runs[1].shallow);
        assert_eq!(runs[1].summary, "edit");
        let diff = repo.file_diff(&runs[0].id, &runs[0].path);
        if shallow {
            assert!(diff.unwrap_err().to_string().contains("--deepen"));
        } else {
            let (diff, change) = diff.unwrap();
            assert!(diff.patch(&repo, &change).unwrap().contains("+first"));
        }
    }
}

#[test]
fn shallow_boundary_is_not_a_root_for_comparisons_file_history_or_patch_search() {
    let f = Fixture::new();
    f.write("a", "permanent\n");
    f.write("b", "old\n");
    let root = f.commit("original");
    f.write("b", "new\n");
    let tip = f.commit("update-b");
    f.git(&["clone", "--no-local", "--depth=1", ".", "shallow"]);
    let repo = Repository::open(&f.0.path().join("shallow")).unwrap();
    let file = Path::new("a");
    let patch_search = || search_ids(&repo, "", "permanent", None);
    let boundary = repo.history().unwrap().next_page(2).unwrap().remove(0);
    assert_eq!(boundary.id, tip);
    assert!(boundary.parents.is_empty());
    assert_eq!(repo.tracked_files(&tip).unwrap().len(), 2);
    assert_eq!(repo.snapshot_bytes(&tip, file).unwrap(), b"permanent\n");
    let range = Diff::for_commit(&boundary, 0).unwrap();
    let (hits, search) = patch_search();
    assert!(hits.is_empty());
    for error in [
        repo.changes(&boundary, 0).unwrap_err(),
        repo.file_history(&tip, file).unwrap_err(),
        repo.file_diff(&tip, file).unwrap_err(),
        search.unwrap_err(),
        range.line_counts(&repo).unwrap_err(),
    ] {
        assert!(error.to_string().contains("--deepen"), "{error}");
    }

    f.git(&["-C", "shallow", "fetch", "--deepen=1"]);
    let commits = repo.history().unwrap().next_page(3).unwrap();
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[1].id, root);
    let changed = repo.changes(&commits[0], 0).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].status, 'M');
    assert_eq!(changed[0].path, Path::new("b"));
    let (range, change) = repo.file_diff(&tip, Path::new("b")).unwrap();
    assert!(range.patch(&repo, &change).unwrap().contains("-old\n+new"));
    let additions = repo.changes(&commits[1], 0).unwrap();
    assert_eq!(additions.len(), 2);
    assert!(additions.iter().all(|change| change.status == 'A'));
    let history = repo.file_history(&tip, file).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, root);
    let (hits, search) = patch_search();
    search.unwrap();
    assert_eq!(hits, std::slice::from_ref(&root));
    assert!(repo.file_diff(&tip, file).is_err());
    let (range, change) = repo.file_diff(&root, file).unwrap();
    assert_eq!(change.status, 'A');
    assert!(range.patch(&repo, &change).unwrap().contains("+permanent"));
}

#[test]
fn shallow_history_retains_verified_file_and_patch_matches_and_metadata() {
    let f = Fixture::new();
    f.write("a", "permanent\n");
    let root = f.commit("original");
    f.write("b", "new\n");
    let boundary = f.commit("boundary");
    f.write("a", "edited\n");
    let tip = f.commit("edit");
    f.git(&["clone", "--no-local", "--depth=2", ".", "shallow"]);
    let repo = Repository::open(&f.0.path().join("shallow")).unwrap();
    let a = Path::new("a");
    let history = repo.file_history_with_warning(&tip, a).unwrap();
    assert!(history.warning.unwrap().contains("--deepen"));
    assert_eq!(history.revisions.len(), 1);
    assert_eq!(history.revisions[0].id, tip);
    assert_eq!(history.revisions[0].change.status, 'M');
    let (hits, status) = search_ids(&repo, "boundary", "", None);
    status.unwrap();
    assert_eq!(hits, [boundary]);
    let (hits, status) = search_ids(&repo, "", "edited", None);
    status.unwrap();
    assert_eq!(hits, std::slice::from_ref(&tip));
    for path in [None, Some(a)] {
        let (hits, status) = search_ids(&repo, "", "permanent", path);
        assert!(status.unwrap_err().to_string().contains("--deepen"));
        assert_eq!(hits, std::slice::from_ref(&tip));
    }

    f.git(&["-C", "shallow", "fetch", "--deepen=1"]);
    let history = repo.file_history_with_warning(&tip, a).unwrap();
    assert!(history.warning.is_none());
    assert_eq!(history.revisions.len(), 2);
    let (hits, status) = search_ids(&repo, "", "permanent", Some(a));
    status.unwrap();
    assert_eq!(hits, [tip, root]);
}

#[test]
fn file_history_patches_follow_a_rename_away_from_a_reused_name() {
    let f = Fixture::new();
    f.write("f", "base\n");
    f.write("other", "unrelated one\n");
    let root = f.commit("Root");
    f.git(&["mv", "f", "g"]);
    f.write("other", "unrelated two\n");
    let moved = f.commit("Move");
    f.write("f", "new\n");
    let reused = f.commit("Reuse");
    let repo = f.repo();
    for (name, expected) in [
        ("f", vec![&reused, &moved, &root]),
        ("g", vec![&moved, &root]),
    ] {
        let rows = repo.file_history(&reused, Path::new(name)).unwrap();
        assert_eq!(rows.iter().map(|r| &r.id).collect::<Vec<_>>(), expected);
        for row in rows {
            let (diff, change) = repo.file_diff(&row.id, &row.change.path).unwrap();
            let (patch, _) = diff.inspect_patch(&repo, &change).unwrap();
            assert_eq!(patch.matches("diff --git ").count(), 1);
            assert!(!patch.contains("unrelated"));
            if row.id == moved {
                assert_eq!(change.status, 'R');
                assert_eq!(change.from.as_deref(), Some(Path::new("f")));
                assert_eq!(change.path, Path::new("g"));
                assert!(patch.contains("rename from f") && patch.contains("rename to g"));
            } else {
                assert!(patch.contains(if row.id == root { "+base" } else { "+new" }));
            }
        }
    }

    f.git(&["rm", "f"]);
    f.write("other", "unrelated three\n");
    let removed = f.commit("Remove");
    let (diff, change) = repo.file_diff(&removed, Path::new("f")).unwrap();
    assert_eq!(change.status, 'D');
    let patch = diff.patch(&repo, &change).unwrap();
    assert!(patch.contains("-new"));
    assert_eq!(patch.matches("diff --git ").count(), 1);
}

#[test]
fn file_history_and_patches_exclude_former_directory_contents() {
    let f = Fixture::new();
    let name = "nested [1]";
    let file = Path::new(name);
    fs::create_dir(f.0.path().join(file)).unwrap();
    f.write("nested [1]/a", [0, 1, 2]);
    f.write("nested [1]/b", "unrelated text\n");
    f.commit("Directory");
    f.git(&["mv", name, "old"]);
    f.write(name, "single file\n");
    let added = f.commit("File");
    f.git(&["rm", name]);
    f.git(&["mv", "old", name]);
    f.git(&["add", "-A"]);
    let output = tempfile::tempdir().unwrap();
    let patch = output.path().join("single.patch");
    let export = |commit| luxogit_core::tools::Action::Export {
        path: patch.clone(),
        commit,
        file: name.into(),
    };
    assert!(export(None).review(&f.repo()).is_err());
    let removed = f.commit("Directory again");
    let repo = f.repo();
    for (id, status, line) in [
        (&added, 'A', "+single file"),
        (&removed, 'D', "-single file"),
    ] {
        let (diff, change) = repo.file_diff(id, file).unwrap();
        assert_eq!(change.status, status);
        let (text, size) = diff.inspect_patch(&repo, &change).unwrap();
        assert_eq!(size, None);
        assert!(text.contains(line));
        assert_eq!(text.matches("diff --git ").count(), 1);
        assert_eq!(text, diff.patch(&repo, &change).unwrap());
        assert!(export(Some(id.clone())).review(&repo).is_err());
    }
    assert!(!patch.exists());
    let at_add = repo.file_history(&added, file).unwrap();
    assert_eq!(at_add.len(), 1);
    assert_eq!(at_add[0].id, added);
    let history = repo.file_history(&removed, file).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].id, removed);
    assert_eq!(history[1].id, added);
    assert!(history.iter().all(|r| r.change.path == file));
}

#[test]
fn simultaneous_renames_do_not_leak_a_second_path_or_lose_the_original_name() {
    let f = Fixture::new();
    fs::create_dir(f.0.path().join("b")).unwrap();
    f.write("a", "file\n");
    f.write("b/inner", "child\n");
    let first = f.commit("Root");
    f.git(&["mv", "a", "temp"]);
    f.git(&["mv", "b", "a"]);
    f.git(&["mv", "temp", "b"]);
    let swap = f.commit("Swap");
    let repo = f.repo();
    let file = Path::new("b");
    let history = repo.file_history(&swap, file).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].change.from.as_deref(), Some(Path::new("a")));
    assert_eq!(history[1].id, first);
    let (diff, change) = repo.file_diff(&swap, file).unwrap();
    let patch = diff.patch(&repo, &change).unwrap();
    assert!(patch.contains("rename from a") && patch.contains("rename to b"));
    assert!(!patch.contains("inner"));

    let output = tempfile::tempdir().unwrap();
    let patch = output.path().join("single.patch");
    let export = |id, file: &str| luxogit_core::tools::Action::Export {
        path: patch.clone(),
        commit: Some(id),
        file: file.into(),
    };
    assert!(export(swap, "a/inner").review(&repo).is_err());
    assert!(!patch.exists());
    export(first, "./b/inner")
        .review(&repo)
        .unwrap()
        .apply(&repo)
        .unwrap();
    let data = fs::read_to_string(patch).unwrap();
    assert!(data.starts_with("diff --git a/b/inner b/b/inner"));
    assert_eq!(data.matches("diff --git ").count(), 1);
    assert!(!data.contains('\0'));
}

#[test]
fn nested_rename_patches_keep_the_selected_sibling_in_both_directions() {
    for (name, binary) in [("dir", false), ("dir [1]", true)] {
        let f = Fixture::new();
        let a = format!("{name}/a");
        let b = format!("{name}/b");
        let prefix = if binary { "\0" } else { "" };
        let contents = |last: &str| format!("{prefix}same0\nsame1\nsame2\nsame3\n{last}\n");
        let directory = || {
            fs::create_dir(f.0.path().join(name)).unwrap();
            f.write(&a, contents("abcde"));
            f.write(&b, contents("fghij"));
        };
        directory();
        f.commit("Two similar files");
        // The full comparison pairs a with c. A comparison that includes
        // both siblings but omits c would incorrectly choose a over b.
        f.git(&["--literal-pathspecs", "rm", "-r", "--", name]);
        f.write("c", contents("abcde"));
        f.write(name, contents("klmno"));
        let collapsed = f.commit("Directory to file");
        f.git(&["--literal-pathspecs", "rm", "--", name, "c"]);
        directory();
        let expanded = f.commit("File to directory");

        let repo = f.repo();
        for (id, from, to, removed, added) in [
            (&collapsed, b.as_str(), name, "fghij", "klmno"),
            (&expanded, name, b.as_str(), "klmno", "fghij"),
        ] {
            let (diff, change) = repo.file_diff(id, Path::new(to)).unwrap();
            assert_eq!(change.from.as_deref(), Some(Path::new(from)));
            let (patch, size) = diff.inspect_patch(&repo, &change).unwrap();
            assert_eq!(patch, diff.patch(&repo, &change).unwrap());
            assert_eq!(patch.matches("diff --git ").count(), 1);
            assert!(patch.contains(&format!("rename from {from}\n")));
            assert!(patch.contains(&format!("rename to {to}\n")));
            if binary {
                assert_eq!(size, Some(contents(added).len() as u64));
            } else {
                assert_eq!(size, None);
                assert!(patch.contains(&format!("-{removed}\n+{added}\n")));
                assert!(!patch.contains("abcde"));
            }
        }
    }
}

#[test]
fn identical_child_content_does_not_turn_an_addition_into_a_rename() {
    let f = Fixture::new();
    fs::create_dir(f.0.path().join("foo")).unwrap();
    f.write("foo/a", "duplicate\n");
    f.commit("Root");
    f.git(&["mv", "foo", "b"]);
    f.write("foo", "duplicate\n");
    let tip = f.commit("Replace");
    let repo = f.repo();
    let file = Path::new("foo");
    let history = repo.file_history(&tip, file).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].change.status, 'A');
    let (diff, change) = repo.file_diff(&tip, file).unwrap();
    assert!(diff.patch(&repo, &change).unwrap().contains("+duplicate"));
}

#[test]
fn file_history_always_includes_the_root_patch_even_with_log_show_root_disabled() {
    let f = Fixture::new();
    f.write("unchanged", "first\n");
    f.write("old", "original\n");
    let root = f.commit("Root");
    f.write("old", "edited\n");
    let edit = f.commit("Edit");
    f.git(&["mv", "old", "new"]);
    let tip = f.commit("Rename");

    for disable_root in [false, true] {
        if disable_root {
            f.git(&["config", "log.showRoot", "false"]);
        }
        let repo = f.repo();
        let unchanged = repo.file_history(&tip, Path::new("unchanged")).unwrap();
        assert_eq!(unchanged.len(), 1);
        let renamed = repo.file_history(&tip, Path::new("new")).unwrap();
        assert_eq!(renamed.len(), 3);
        assert_eq!(renamed[0].id, tip);
        assert_eq!(renamed[0].change.from.as_deref(), Some(Path::new("old")));
        assert_eq!(renamed[1].id, edit);
        assert_eq!(renamed[1].change.status, 'M');
        for (row, name, line) in [
            (&unchanged[0], "unchanged", "+first"),
            (&renamed[2], "old", "+original"),
        ] {
            assert_eq!(row.id, root);
            assert_eq!(row.change.status, 'A');
            assert_eq!(row.change.path, Path::new(name));
            let (diff, change) = repo.file_diff(&row.id, &row.change.path).unwrap();
            let patch = diff.patch(&repo, &change).unwrap();
            assert!(patch.contains(line));
            assert_eq!(patch.matches("diff --git ").count(), 1);
        }
    }
}

#[test]
fn unchanged_tree_rename_and_blame_use_historical_paths_after_deletion() {
    let f = Fixture::new();
    let before = "café [1].txt";
    let after = "menu [1].txt";
    f.write(before, "alpha\nbeta\ngamma\ndelta\n");
    let base = f.commit("Root");
    f.write("untouched", "held");
    f.commit("Between");
    f.git(&["mv", before, after]);
    f.write(after, "alpha\nBETA\ngamma\ndelta\n");
    let renamed = f.commit("Rename");
    f.git(&["rm", after]);
    let tip = f.commit("Removed");
    f.write(after, "working copy");
    let repo = f.repo();
    let files = repo.tracked_files(&renamed).unwrap();
    assert_eq!(files.len(), 2);
    assert!(
        files
            .iter()
            .any(|e| e.path == Path::new("untouched") && e.size == Some(4))
    );
    let old = Path::new(before);
    let new = Path::new(after);
    let history = repo.file_history(&renamed, new).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].change.from.as_deref(), Some(old));
    assert_eq!(history[1].id, base);
    assert_eq!(history[1].change.path, old);
    let (text, blame) = repo.file_blame(&renamed, new).unwrap();
    assert_eq!(text, "alpha\nBETA\ngamma\ndelta\n");
    assert_eq!(blame[0].id, base);
    assert_eq!(blame[0].path, old);
    assert_eq!(blame[1].id, renamed);
    assert_eq!(blame[1].author, "Folio");
    assert_eq!(blame[2].first, 3);
    assert_eq!(blame[2].count, 2);
    let (diff, change) = repo.file_diff(&blame[0].id, &blame[0].path).unwrap();
    assert!(diff.patch(&repo, &change).unwrap().contains("+beta"));
    assert_eq!(f.git(&["rev-parse", "HEAD"]), tip);
    assert_eq!(
        fs::read_to_string(f.0.path().join(after)).unwrap(),
        "working copy"
    );
    assert!(repo.tracked_files("--all").is_err());
    assert!(repo.file_history("HEAD", old).is_err());
}

#[test]
fn binary_sides_are_immutable_and_size_bounded() {
    let f = Fixture::new();
    let file = Path::new("icon.png");
    f.write("icon.png", [0, 1, 2]);
    let a = f.commit("Add");
    f.write("icon.png", [0, 3, 4]);
    let b = f.commit("Edit");
    f.write("icon.png", vec![0; 12 * 1024 * 1024 + 1]);
    let c = f.commit("Large");
    let repo = f.repo();
    let (diff, change) = repo.file_diff(&b, file).unwrap();
    let [old, new] = diff.binary_sides(&repo, &change);
    assert_eq!(old.unwrap().unwrap(), [0, 1, 2]);
    assert_eq!(new.unwrap().unwrap(), [0, 3, 4]);
    let (diff, change) = repo.file_diff(&a, file).unwrap();
    assert!(diff.binary_sides(&repo, &change)[0].is_none());
    assert!(
        repo.snapshot_bytes(&c, file)
            .unwrap_err()
            .to_string()
            .contains("12 MiB")
    );
}

#[test]
fn history_search_includes_only_reachable_stash_bases_once() {
    let f = Fixture::new();
    f.write("file", "base\n");
    f.commit("Root");
    f.git(&["switch", "--detach"]);
    f.write("file", "detached\n");
    let base = f.commit("Stash-only base");
    f.write("file", "saved\n");
    f.write("extra", "untracked\n");
    f.git(&["stash", "push", "-u"]);
    f.git(&["switch", "main"]);
    let repo = f.repo();
    let graph = repo.graph_history(None, &repo.stashes().unwrap()).unwrap();
    let hits = |repo: &Repository, scope: Option<&str>, query: &str| {
        let mut ids = Vec::new();
        repo.search_history(scope, query, |page| {
            ids.extend(page.into_iter().map(|row| row.id));
            true
        })
        .unwrap();
        ids
    };
    for query in [&base[..], "Stash-only base"] {
        assert_eq!(hits(&repo, None, query), [base.as_str()]);
        assert!(hits(&repo, Some("refs/heads/main"), query).is_empty());
    }
    for snapshot in ["stash", "stash^2", "stash^3"] {
        let id = f.git(&["rev-parse", snapshot]);
        assert!(hits(&repo, None, &id).is_empty());
    }
    f.git(&["branch", "also-reachable", &base]);
    assert_eq!(hits(&f.repo(), None, &base), [base.as_str()]);
    f.git(&["branch", "-D", "also-reachable"]);
    f.git(&["stash", "drop"]);
    let mut pinned = Vec::new();
    repo.search_graph(graph.tips(), &base, &Filters::default(), |page| {
        pinned.extend(page.into_iter().map(|row| row.id));
        true
    })
    .unwrap();
    assert_eq!(pinned, [base.as_str()]);
    assert!(hits(&f.repo(), None, &base).is_empty());
}

#[test]
fn reflog_recovery_pins_the_reviewed_tip_across_later_moves() {
    let f = Fixture::new();
    f.write("file", "before");
    let base = f.commit("Root");
    f.write("file", "after");
    let lost = f.commit("Lost");
    f.git(&["reset", "--hard", &base]);
    let log = f.repo().head_reflog().unwrap();
    assert!(log[0].action.contains("reset"));
    assert_eq!(log[1].id, lost);
    f.write("file", "later");
    let head = f.commit("Later");
    let repo = f.repo();
    repo.create_branch("recover", &Revision::Commit(log[1].id.clone()))
        .unwrap();
    assert_eq!(f.git(&["rev-parse", "recover"]), lost);
    assert_eq!(f.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(f.git(&["branch", "--show-current"]), "main");
    assert_eq!(f.git(&["status", "--porcelain"]), "");
    f.git(&["reflog", "expire", "--expire=all", "--all"]);
    assert!(repo.head_reflog().unwrap().is_empty());
}

#[test]
fn merge_resolution_appears_once_in_history_and_patch_search() {
    let f = Fixture::new();
    f.write("readme", "base\n");
    f.commit("Base");
    f.git(&["branch", "topic"]);
    f.write("readme", "main version\n");
    let main = f.commit("Main");
    f.git(&["switch", "topic"]);
    f.write("readme", "discarded topic line\n");
    let topic = f.commit("Topic");
    let merge = f
        .command()
        .args(["merge", "--no-commit", "main"])
        .output()
        .unwrap();
    assert_eq!(merge.status.code(), Some(1));
    f.write("readme", "unique resolution\n");
    let tip = f.commit("Resolve");
    let repo = f.repo();
    let file = Path::new("readme");
    let history = repo.file_history(&tip, file).unwrap();
    assert_eq!(history.iter().filter(|r| r.id == tip).count(), 1);
    let (diff, change) = repo.file_diff(&tip, file).unwrap();
    let patch = diff.patch(&repo, &change).unwrap();
    assert!(patch.contains("+unique resolution") && patch.contains("-discarded topic line"));
    for path in [None, Some(file.to_owned())] {
        for (needle, expected) in [
            ("unique resolution", vec![&tip]),
            ("discarded topic line", vec![&tip, &topic]),
            ("main version", vec![&main]),
        ] {
            let filter = Filters {
                path: path.clone(),
                patch: needle.into(),
                ..Default::default()
            };
            let mut ids = Vec::new();
            repo.search_filtered(None, "", &filter, |page| {
                ids.extend(page.into_iter().map(|row| row.id));
                true
            })
            .unwrap();
            assert_eq!(ids.iter().collect::<Vec<_>>(), expected, "{filter:?}");
        }
    }
}

#[test]
fn find_keeps_literal_paths_across_renames_regardless_of_log_follow() {
    let f = Fixture::new();
    // Keep rename detection in the unrestricted patch query deterministic.
    f.git(&["config", "diff.renames", "true"]);
    f.write("before.txt", "only-before\ntwo\nthree\n");
    let base = f.commit("base");
    f.git(&["mv", "before.txt", "after.txt"]);
    let moved = f.commit("move");
    f.write("after.txt", "current\ntwo\nthree\n");
    let current = f.commit("current");
    for follow in ["false", "true"] {
        f.git(&["config", "log.follow", follow]);
        let repo = f.repo();
        let find = |name: Option<&str>, patch: &str| {
            let (hits, status) = search_ids(&repo, "", patch, name.map(Path::new));
            status.unwrap();
            hits
        };
        for patch in ["", "only-before"] {
            assert_eq!(
                find(Some("after.txt"), patch),
                [current.clone(), moved.clone()]
            );
            assert_eq!(
                find(Some("before.txt"), patch),
                [moved.clone(), base.clone()]
            );
        }
        assert_eq!(
            find(None, ""),
            [current.clone(), moved.clone(), base.clone()]
        );
        assert_eq!(find(None, "only-before"), [current.clone(), base.clone()]);
        let history = repo.file_history(&current, Path::new("after.txt")).unwrap();
        assert_eq!(
            history.iter().map(|r| &r.id).collect::<Vec<_>>(),
            [&current, &moved, &base]
        );
        assert_eq!(history[2].change.path, Path::new("before.txt"));
    }
}

#[test]
fn advanced_search_combines_literal_patch_path_and_commit_dates() {
    let f = Fixture::new();
    let needle = "[a].*";
    f.write("menu [1]", "[a].*\n");
    let add = f.commit("Root");
    f.write("menu [1]", "ordinary\n");
    let remove = f.commit("Remove");
    f.write("menu [1]", "ordinary\naXY\n");
    f.commit(needle);
    f.write("other", needle);
    f.commit("Elsewhere");
    let secs: i64 = f.git(&["log", "-1", "--format=%ct"]).parse().unwrap();
    let repo = f.repo();
    let mut filter = Filters {
        path: Some("menu [1]".into()),
        patch: needle.into(),
        since: Some(secs - 120),
        until: Some(secs),
    };
    let search = |filter: &Filters, text| {
        let mut ids = Vec::new();
        repo.search_filtered(Some("refs/heads/main"), text, filter, |hits| {
            ids.extend(hits.into_iter().map(|c| c.id));
            true
        })
        .unwrap();
        ids
    };
    assert_eq!(search(&filter, ""), [remove.clone(), add]);
    assert_eq!(search(&filter, "remove"), [remove]);
    filter.until = Some(secs - 90);
    assert!(search(&filter, "").is_empty());
    filter.since = Some(secs);
    assert!(repo.search_filtered(None, "", &filter, |_| true).is_err());
}
