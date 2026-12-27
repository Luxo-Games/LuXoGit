use luxogit_core::Repository;
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn git(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(root)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_NOSYSTEM", "1");
    cmd
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(
        git(root)
            .args(["init", "-q", "-b", "main"])
            .status()
            .unwrap()
            .success()
    );
    let mut import = git(root)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = import.stdin.take().unwrap();
    for n in 1..=610 {
        let subject = format!("Release {n}");
        let author = if n == 2 { "Zoë" } else { "Alex" };
        writeln!(input,"commit refs/heads/main\nmark :{n}\ncommitter {author} <test@example.org> 1600000000 +0000\ndata {}\n{subject}\n",subject.len()).unwrap();
    }
    writeln!(input,"commit refs/heads/topic/sandbox\ncommitter Sam <test@example.org> 1600000000 +0000\ndata 4\nFork\nfrom :2\n").unwrap();
    drop(input);
    assert!(import.wait().unwrap().success());
    dir
}

#[test]
fn scoped_history_and_search_cover_the_snapshot_beyond_the_first_page() {
    let dir = fixture();
    let repo = Repository::open(dir.path()).unwrap();
    let scope = Some("refs/heads/topic/sandbox");
    let mut scoped = repo.history_for(scope).unwrap();
    let rows = scoped.next_page(10).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.subject.as_str()).collect::<Vec<_>>(),
        ["Fork", "Release 2", "Release 1"]
    );
    assert!(repo.history_for(Some("--all")).is_err());
    let search = |scope, query: &str| {
        let mut hits = vec![];
        repo.search_history(scope, query, |page| {
            hits.extend(page.into_iter().map(|row| row.subject));
            true
        })
        .unwrap();
        hits
    };
    assert_eq!(search(None, "  ZOË "), ["Release 2"]);
    assert_eq!(search(None, "TOPIC/Sand"), ["Fork"]);
    assert_eq!(search(scope, "RELEASE"), ["Release 2", "Release 1"]);
    assert!(search(scope, "Release 610").is_empty());
    assert_eq!(search(None, &rows[0].id[..12].to_uppercase()), ["Fork"]);
    assert_eq!(search(None, "").len(), 611);
    assert!(
        git(dir.path())
            .args(["branch", "-f", "topic/sandbox", "HEAD"])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(search(scope, "Fork"), ["Fork"]);
}

#[test]
fn superseded_search_stops_even_when_no_page_matches() {
    let dir = fixture();
    let repo = Repository::open(dir.path()).unwrap();
    let mut pages = 0;
    repo.search_history(None, "no result", |matches| {
        pages += 1;
        assert!(matches.is_empty());
        false
    })
    .unwrap();
    assert_eq!(pages, 1);
}
