use super::*;
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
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
        ]);
    cmd
}

pub(super) fn fixture(dir: &Path) {
    assert!(
        git(dir)
            .args(["init", "-q", "-b", "main"])
            .status()
            .unwrap()
            .success()
    );
    let mut import = git(dir)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = import.stdin.take().unwrap();
    // root, two siblings and a merge followed by 255 descendants
    for i in 1..=259 {
        let branch = if i == 3 { "side" } else { "main" };
        let subject = format!("Revision {i}");
        writeln!(stdin, "commit refs/heads/{branch}\nmark :{i}").unwrap();
        if i == 4 {
            writeln!(stdin, "author Leo Rossi <leo@example.org> 1600000000 +0200").unwrap();
        }
        writeln!(
            stdin,
            "committer Folio <test@example.org> {} +0000",
            1700000000 + i
        )
        .unwrap();
        writeln!(stdin, "data {}\n{subject}", subject.len()).unwrap();
        match i {
            1 => {}
            3 => writeln!(stdin, "from :1").unwrap(),
            4 => writeln!(stdin, "from :2\nmerge :3").unwrap(),
            _ => writeln!(stdin, "from :{}", i - 1).unwrap(),
        }
        if i == 4 {
            let patch: String = (0..180)
                .map(|i| format!("toolbar entry {i:03}\n"))
                .collect();
            writeln!(
                stdin,
                "M 100644 inline config/toolbar.toml\ndata {}\n{patch}",
                patch.len()
            )
            .unwrap();
            writeln!(stdin, "M 100644 inline config/other.toml\ndata 3\nabc").unwrap();
        }
        writeln!(stdin).unwrap();
    }
    drop(stdin);
    assert!(import.wait().unwrap().success());
}

fn wait_for_page(s: &mut Session, ctx: &Context) {
    let start = Instant::now();
    while s.loading() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
        s.poll(ctx);
    }
    assert!(s.warning.is_none());
}

#[test]
fn branch_jump_across_merge_boundary_and_refresh() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let ctx = Context::default();
    let mut tab = Session::open(dir.path().into()).unwrap();
    assert_eq!(tab.entries.len(), 256);
    let first_page = std::ptr::from_ref(&tab.entries[0]);
    assert!(tab.entries.get(256).is_none());
    assert!(tab.inspector.is_none());
    let merge = &tab.entries[255];
    assert_eq!(merge.commit.subject, "Revision 4");
    assert_eq!(merge.commit.author, "Leo Rossi");
    assert_eq!(merge.commit.committer, "Folio");
    let timestamp = merge.timestamp.as_ref().unwrap();
    assert_eq!(timestamp.timestamp(), 1700000004);
    assert_eq!(
        dates::Dates::default().label(Some(timestamp), 1700007204),
        "2 hours ago"
    );
    assert_eq!(merge.row.parents.as_slice(), [0, 1]);
    let tip = merge.commit.parents[1].clone();
    tab.seek(&ctx, tip.clone(), true);
    wait_for_page(&mut tab, &ctx);
    assert_eq!(tab.entries.len(), 259);
    assert_eq!(first_page, std::ptr::from_ref(&tab.entries[0]));
    assert_eq!(tab.entries[255].commit.subject, "Revision 4");
    assert_eq!(tab.entries[258].commit.subject, "Revision 1");
    assert!(tab.entries.get(259).is_none());
    let selected = tab.selected.unwrap();
    assert_eq!(tab.entries[selected].commit.id, tip);
    assert_eq!(tab.entries[selected].row.lane, 1);
    assert_eq!(tab.entries[258].row.joins.as_slice(), [1]);
    assert!(!tab.more());
    assert!(tab.inspector.is_some());
    tab.top = 235.5;

    assert!(
        git(dir.path())
            .args(["commit", "-q", "--allow-empty", "-m", "New tip"])
            .status()
            .unwrap()
            .success()
    );
    let mut refreshed = Session::open(dir.path().into()).unwrap();
    refreshed.restore(&ctx, &mut tab);
    wait_for_page(&mut refreshed, &ctx);
    assert_eq!(refreshed.selected, Some(selected + 1));
    assert_eq!(refreshed.top, 236.5);
    assert!(refreshed.inspector.is_some());
}

#[test]
fn cancel_distant_jump_keeps_selection_and_the_loaded_page() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let ctx = Context::default();
    let mut tab = Session::open(dir.path().into()).unwrap();
    let deep = tab.entries[255].commit.parents[1].clone();
    tab.select(&ctx, 7, false);
    tab.seek(&ctx, deep.clone(), true);
    assert!(tab.seeking() && tab.loading());
    tab.cancel_jump();
    wait_for_page(&mut tab, &ctx);
    assert_eq!(tab.selected, Some(7));
    assert!(!tab.seeking() && !tab.showing_details());
    tab.seek(&ctx, deep.clone(), false);
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, deep);
}

#[test]
fn wheel_moves_visible_rows_in_the_receiving_frame_only_over_the_graph() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let ctx = Context::default();
    let mut tab = Session::open(dir.path().into()).unwrap();
    let row = tab.row_id(8);
    let mut settings = Settings::default();
    let mut redraw = |pos: Pos2, delta: f32| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 660.0))),
            events: vec![
                Event::PointerMoved(pos),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0.0, delta),
                    modifiers: Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut y = 0.0;
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| workspace::show(ui, &mut tab, &mut settings));
            y = ctx.read_response(row).unwrap().rect.top();
        });
        y
    };
    let point = pos2(550.0, 180.0);
    let y = redraw(point, 0.0);
    assert_eq!(redraw(point, -6.0), y - 6.0);
    assert_eq!(redraw(point, 0.0), y - 6.0);
    assert_eq!(redraw(pos2(80.0, 180.0), -6.0), y - 6.0);
    assert_eq!(redraw(point, 6.0), y);
}
