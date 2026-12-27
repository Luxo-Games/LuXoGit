use luxogit_core::{RefKind, Repository, graph::Layout};
use std::{fs, path::Path, process::Command};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=Folio Tester",
            "-c",
            "user.email=folio@example.org",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("Folio checkout ")
        .tempdir()
        .unwrap();
    git(dir.path(), &["init", "-b", "main"]);
    dir
}

fn commit(dir: &Path, path: &str, content: &str, subject: &str) -> String {
    fs::write(dir.join(path), content).unwrap();
    git(dir, &["add", "--", path]);
    git(dir, &["commit", "-m", subject]);
    git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn empty_then_root_and_non_repository() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Repository::open(dir.path()).is_err());
    let dir = fixture();
    let path = dir.path();
    let empty = Repository::open(path).unwrap();
    assert!(empty.head.is_none());
    assert_eq!(empty.branch.as_deref(), Some("refs/heads/main"));
    assert!(empty.history().unwrap().next_page(2).unwrap().is_empty());
    let root = commit(path, "hello world.txt", "welcome\n", "Café | first");
    let repo = Repository::open(path).unwrap();
    let commits = repo.history().unwrap().next_page(2).unwrap();
    assert_eq!(commits.len(), 1);
    let c = &commits[0];
    assert_eq!(c.id, root);
    assert_eq!(c.subject, "Café | first");
    assert_eq!(c.author, "Folio Tester");
    assert!(c.committed.contains('T'));
    assert!(c.parents.is_empty());
    let files = repo.changes(c, 0).unwrap();
    assert_eq!(files[0].status, 'A');
    assert_eq!(files[0].path, Path::new("hello world.txt"));
    assert!(repo.patch(c, 0, &files[0]).unwrap().contains("+welcome"));
}

#[test]
fn paged_fork_merge_and_inspection_are_read_only() {
    let dir = fixture();
    let p = dir.path();
    fs::create_dir(p.join("config")).unwrap();
    let root = commit(p, "config/base", "init\n", "Root");
    git(p, &["branch", "feature/share"]);
    let print = commit(p, "print", "print\n", "Print");
    git(p, &["switch", "feature/share"]);
    let share = commit(p, "config/share café.txt", "share\n", "Share");
    git(p, &["switch", "main"]);
    git(
        p,
        &["merge", "--no-ff", "-m", "Merge feature", "feature/share"],
    );
    let merge = git(p, &["rev-parse", "HEAD"]);
    git(p, &["tag", "-a", "v1", "-m", "version"]);
    git(p, &["remote", "add", "origin", "."]);
    git(p, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(p, &["branch", "-u", "origin/main"]);
    fs::write(p.join("print"), "staged\n").unwrap();
    git(p, &["add", "print"]);
    fs::write(p.join("print"), "working copy\n").unwrap();
    let snapshot = || {
        (
            git(p, &["show-ref", "--head"]),
            fs::read(p.join(".git/HEAD")).unwrap(),
            fs::read(p.join(".git/index")).unwrap(),
            fs::read(p.join("print")).unwrap(),
            fs::read(p.join("config/share café.txt")).unwrap(),
        )
    };
    let before = snapshot();
    let repo = Repository::open(&p.join("config")).unwrap();
    assert_eq!(repo.branch.as_deref(), Some("refs/heads/main"));
    assert_eq!(
        repo.refs[0].upstream.as_deref(),
        Some("refs/remotes/origin/main")
    );
    assert!(
        repo.refs
            .iter()
            .any(|r| r.kind == RefKind::Remote && r.tip == merge)
    );
    assert!(
        repo.refs
            .iter()
            .any(|r| r.kind == RefKind::Tag && r.tip == merge)
    );
    let mut history = repo.history().unwrap();
    let c = history.next_page(1).unwrap().pop().unwrap();
    assert_eq!(c.id, merge);
    assert_eq!(c.parents, [print, share]);
    let mut graph = Layout::default();
    assert_eq!(graph.push(&c.id, &c.parents).parents.as_slice(), [0, 1]);
    let page = history.next_page(10).unwrap();
    assert_eq!(page.len(), 3);
    assert_eq!(page[2].id, root);
    let rows: Vec<_> = page.iter().map(|c| graph.push(&c.id, &c.parents)).collect();
    assert_eq!(rows[2].joins.as_slice(), [1]);
    assert!(history.next_page(2).unwrap().is_empty());
    let files = repo.changes(&c, 0).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, Path::new("config/share café.txt"));
    assert!(repo.patch(&c, 0, &files[0]).unwrap().contains("+share"));
    let files = repo.changes(&c, 1).unwrap();
    assert_eq!(files[0].path, Path::new("print"));
    assert!(repo.patch(&c, 1, &files[0]).unwrap().contains("+print"));
    assert_eq!(before, snapshot());
}

#[test]
fn detached_and_unmerged_tips_are_pinned_until_refresh() {
    let dir = fixture();
    let p = dir.path();
    let root = commit(p, "file", "root", "Root");
    let main = commit(p, "other", "other", "Other");
    git(p, &["switch", "--detach", &root]);
    let detached = commit(p, "file", "new", "Detached");
    let repo = Repository::open(p).unwrap();
    assert_eq!(repo.branch, None);
    assert_eq!(repo.head.as_ref(), Some(&detached));
    git(p, &["switch", "main"]);
    let later = commit(p, "other", "later", "Later");
    let history = repo.history().unwrap().next_page(10).unwrap();
    let ids: Vec<_> = history.into_iter().map(|c| c.id).collect();
    assert!(ids.contains(&main) && ids.contains(&detached));
    assert_eq!(ids.last(), Some(&root));
    assert!(!ids.contains(&later));
}

#[test]
fn changes_keep_rename_paths_binary_markers_and_literal_names() {
    let dir = fixture();
    let p = dir.path();
    commit(p, "old name", "source\n", "Root");
    git(p, &["mv", "old name", "café file"]);
    fs::write(p.join("image.bin"), [0u8, 2, 4, 8]).unwrap();
    fs::write(p.join("file1"), "wrong match\n").unwrap();
    fs::write(p.join("file[1]"), "literal\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "New files"]);
    let repo = Repository::open(p).unwrap();
    let commit = repo.history().unwrap().next_page(1).unwrap().pop().unwrap();
    let files = repo.changes(&commit, 0).unwrap();
    let renamed = files.iter().find(|f| f.status == 'R').unwrap();
    assert_eq!(renamed.from.as_deref(), Some(Path::new("old name")));
    assert_eq!(renamed.path, Path::new("café file"));
    let patch = |name| {
        let file = files.iter().find(|f| f.path == Path::new(name)).unwrap();
        repo.patch(&commit, 0, file).unwrap()
    };
    assert!(patch("image.bin").contains("Binary files"));
    assert!(patch("file[1]").contains("+literal"));
    assert!(!patch("file[1]").contains("wrong match"));
}
