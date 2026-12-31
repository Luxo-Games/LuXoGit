use super::*;
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) fn git(dir: &Path) -> Command {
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
    setup(&ctx);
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

struct BranchUi {
    ctx: Context,
    app: App,
    size: Vec2,
    labels: Vec<(String, Pos2)>,
    copied: Option<String>,
    opened_url: Option<String>,
    _dir: tempfile::TempDir,
}

#[test]
fn reset_pane_sizes_keeps_the_repository_view_and_graph_spacing() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760., 480.);
    let prefs: workspace::Preferences = serde_json::from_str(
        r#"{
        "sidebar_width":282, "beside_width":410, "files_width":410,
        "tree":false, "collapse_folders":true, "sidebar":false, "dock":"below",
        "file_order":{"column":"status","descending":true}
    }"#,
    )
    .unwrap();
    ui.app.tabs[0].workspace.prefs = prefs;
    ui.app.settings.view.row = 31.;
    ui.click_icon("Layout");
    let at = ui.wait("Reset pane sizes");
    assert!(at.y < ui.size.y - 5.);
    ui.click_at(at);
    let expected: workspace::Preferences = serde_json::from_str(
        r#"{
        "tree":false, "collapse_folders":true, "sidebar":false, "dock":"below",
        "file_order":{"column":"status","descending":true}
    }"#,
    )
    .unwrap();
    assert_eq!(ui.app.tabs[0].workspace.prefs, expected);
    assert_eq!(ui.app.settings.view.row, 31.);
    assert_eq!(
        ui.app
            .settings
            .view
            .workspaces
            .get(&ui.app.tabs[0].repo.root),
        Some(&expected)
    );
}

#[test]
fn welcome_keeps_both_actions_available_above_the_fold_after_a_failed_open() {
    let mut ui = BranchUi::new();
    ui.app.tabs.clear();
    ui.app.error = Some(format!(
        "Could not open repository\n{}",
        "Error details ".repeat(120)
    ));
    ui.size = vec2(760., 480.);
    let open = ui.wait("Open repository…");
    let clone = ui.wait("Clone repository…");
    assert!(open.x < clone.x && open.y == clone.y);
    assert!(ui.wait("Cloning settings…").y < ui.size.y - 10.);
    ui.click_at(clone);
    assert!(ui.app.clone.busy());
}

#[test]
fn keyboard_tabs_follow_worktrees_and_resume_after_closing() {
    let mut ui = BranchUi::new();
    let other = tempfile::tempdir().unwrap();
    fixture(other.path());
    let mut session = Session::open(other.path().into()).unwrap();
    session.select(&ui.ctx, 3, false);
    let path = session.repo.root.clone();
    ui.app.tabs.push(session);
    let label = path.file_name().unwrap().to_string_lossy();
    let point = ui.wait(&label);
    ui.pointer(point, true);
    ui.pointer(point, false);
    assert_eq!(ui.app.active, 1);
    ui.key(Key::ArrowLeft, Modifiers::SHIFT);
    assert_eq!(ui.app.active, 0);
    assert_eq!(ui.app.tabs[0].repo.root, path);
    ui.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(ui.app.active, 1);
    ui.key(Key::Home, Modifiers::NONE);
    assert_eq!(ui.app.active, 0);
    ui.key(Key::Delete, Modifiers::NONE);
    assert_eq!(ui.app.tabs.len(), 1);
    assert!(ui.app.closed.iter().any(|s| s.root() == path));
    ui.app.open(&ui.ctx, path.clone());
    ui.wait(&label);
    assert_eq!(ui.app.tabs[ui.app.active].selected, Some(3));
}

impl BranchUi {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| assert!(git(dir.path()).args(args).status().unwrap().success());
        run(&["init", "-q", "-b", "main"]);
        let commit = |message: &str| {
            std::fs::write(dir.path().join("toolbar.toml"), format!("{message}\n")).unwrap();
            run(&["add", "toolbar.toml"]);
            run(&["commit", "-qm", message]);
        };
        commit("Start");
        run(&["switch", "-qc", "feature/share"]);
        commit("Share");
        run(&["switch", "-q", "main"]);
        commit("Print");
        let ctx = Context::default();
        setup(&ctx);
        let mut settings = Settings::default();
        settings.transient = true;
        let app = App {
            accounts: Default::default(),
            clone: Default::default(),
            logo: ctx.load_texture(
                "cup",
                ColorImage::from_rgba_unmultiplied([128, 128], &cup().rgba),
                TextureOptions::LINEAR,
            ),
            tabs: vec![Session::open(dir.path().into()).unwrap()],
            active: 0,
            closed: Default::default(),
            resume: Default::default(),
            exit: Default::default(),
            updates: Default::default(),
            setup: Default::default(),
            opening: None,
            operation: None,
            watch: None,
            tools: Default::default(),
            error: None,
            settings,
        };
        let mut ui = Self {
            ctx,
            app,
            size: vec2(1280.0, 720.0),
            labels: vec![],
            copied: None,
            opened_url: None,
            _dir: dir,
        };
        ui.frame(vec![]);
        ui.frame(vec![]);
        ui
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            modifiers: events
                .iter()
                .find_map(|e| match e {
                    Event::PointerButton { modifiers, .. } => Some(*modifiers),
                    _ => None,
                })
                .unwrap_or_default(),
            events,
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| self.app.update(ctx, 0.0));
        for command in output.platform_output.commands {
            match command {
                OutputCommand::CopyText(text) => self.copied = Some(text),
                OutputCommand::OpenUrl(link) => self.opened_url = Some(link.url),
                _ => (),
            }
        }
        self.labels = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => {
                    // A scrolled row can have its text center behind the
                    // pager. Aim at the visible part, keeping the anchor
                    // offset for right-aligned galleys.
                    let rect = t.galley.rect.translate(t.pos.to_vec2());
                    let visible = rect.intersect(s.clip_rect);
                    let point = if visible.is_positive() && !visible.contains(rect.center()) {
                        visible.center()
                    } else {
                        rect.center()
                    };
                    Some((t.galley.text().to_owned(), point))
                }
                _ => None,
            })
            .collect();
    }

    fn wait(&mut self, text: &str) -> Pos2 {
        // Preview and staging jobs launch several Git processes on busy runners.
        self.wait_with_timeout(text, Duration::from_secs(15))
    }

    fn wait_with_timeout(&mut self, text: &str, timeout: Duration) -> Pos2 {
        let start = Instant::now();
        loop {
            self.frame(vec![]);
            if let Some((_, pos)) = self.labels.iter().find(|(t, _)| t == text) {
                return *pos;
            }
            assert!(
                start.elapsed() < timeout,
                "Missing {text} after {timeout:?} in {:?}",
                self.labels
            );
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn pill(&self, name: &str) -> Pos2 {
        let tab = &self.app.tabs[0];
        let r = tab.repo.refs.iter().find(|r| r.short() == name).unwrap();
        let row = (0..tab.entries.len())
            .find(|&i| tab.entries[i].commit.id == r.tip)
            .unwrap();
        self.ctx
            .read_response(tab.row_id(row).with(&r.name))
            .unwrap()
            .rect
            .center()
    }

    fn pointer(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
    }

    fn wait_for_branch(&mut self, branch: &str) {
        let start = Instant::now();
        let name = format!("refs/heads/{branch}");
        loop {
            self.frame(vec![]);
            if self.app.tabs[self.app.active].repo.branch.as_ref() == Some(&name) {
                self.wait(branch);
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "Did not switch to {branch}"
            );
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn icon(&mut self, name: &str) -> Pos2 {
        self.frame(vec![]);
        self.ctx
            .data(|d| d.get_temp(icons::test_id(name)))
            .unwrap_or_else(|| panic!("Missing icon {name}"))
    }

    fn click_icon(&mut self, name: &str) {
        let pos = self.icon(name);
        self.click_at(pos);
    }

    fn click(&mut self, text: &str) {
        let pos = self.wait(text);
        self.pointer(pos, true);
        self.pointer(pos, false);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.pointer(from, true);
        self.frame(vec![Event::PointerMoved(to)]);
        assert!(self.app.tabs[0].branches.dragging());
        self.pointer(to, false);
    }
}

#[test]
fn changes_panel_stages_one_line_and_keeps_unstaged_work_on_commit() {
    let mut ui = BranchUi::new();
    let path = ui.app.tabs[0].repo.root.clone();
    for (field, value) in [("user.name", "Test"), ("user.email", "test@example.org")] {
        assert!(
            git(&path)
                .args(["config", field, value])
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(path.join("toolbar.toml"), "Print\nShare\nExport\n").unwrap();
    ui.app.tabs[0] = Session::open(path.clone()).unwrap();
    ui.click("1 file · 0 staged");
    ui.click("toolbar.toml");
    ui.click("+Share");
    ui.wait("Partial");
    ui.wait("+Export");
    ui.click("Show staged");
    ui.wait("+Share");
    ui.click("Show unstaged");
    ui.wait("+Export");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.wait("1 file · 1 staged");
    ui.click("Summary");
    ui.frame(vec![Event::Text("Add Share".into())]);
    ui.key(Key::Enter, Modifiers::COMMAND);
    ui.wait("Add Share");
    let started = Instant::now();
    while ui.app.operation.is_some() {
        assert!(started.elapsed() < Duration::from_secs(12));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(12));
    }
    let output = git(&path)
        .args(["show", "HEAD:toolbar.toml"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "Print\nShare\n"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("toolbar.toml")).unwrap(),
        "Print\nShare\nExport\n"
    );
    ui.wait("1 file · 0 staged");
}

#[test]
fn changes_panel_separates_save_stage_and_finish_after_a_merge() {
    let mut ui = BranchUi::new();
    let path = ui.app.tabs[0].repo.root.clone();
    for (field, value) in [("user.name", "Test"), ("user.email", "test@example.org")] {
        assert!(
            git(&path)
                .args(["config", field, value])
                .status()
                .unwrap()
                .success()
        );
    }
    let target = ui.app.tabs[0].repo.head.clone().unwrap();
    let incoming = ui.app.tabs[0]
        .repo
        .refs
        .iter()
        .find(|r| r.short() == "feature/share")
        .unwrap()
        .tip
        .clone();
    ui.drag(ui.pill("feature/share"), ui.pill("main"));
    ui.click("Merge feature/share into main");
    ui.click("Start merge");
    ui.click("Save result");
    ui.wait("Edit result");
    assert!(
        !git(&path)
            .args(["ls-files", "-u"])
            .output()
            .unwrap()
            .stdout
            .is_empty()
    );
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("Unstaged   0");
    assert!(
        git(&path)
            .args(["ls-files", "-u"])
            .output()
            .unwrap()
            .stdout
            .is_empty()
    );
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&target));
    ui.click("Finish merge");
    let started = Instant::now();
    while ui.app.operation.is_some() {
        assert!(started.elapsed() < Duration::from_secs(12));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(12));
    }
    let out = git(&path)
        .args(["show", "--format=%P", "-s", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("{target} {incoming}")
    );
}

#[test]
fn branch_gestures_review_real_files_and_keep_the_graph_intact() {
    let mut ui = BranchUi::new();
    let head = ui.app.tabs[0].repo.head.clone();
    let source = ui.pill("feature/share");
    let target = ui.pill("main");
    ui.drag(source, target);
    ui.wait("Compare branches");
    assert!(ui.app.tabs[0].branches.review.is_none());
    ui.click("Merge feature/share into main");
    ui.wait("1 predicted conflict");
    ui.wait("Two-parent merge");
    ui.wait("1 file changed");
    ui.wait("! Conflict");
    ui.click("Conflicts (1)");
    ui.wait("toolbar.toml");
    ui.click("Incoming files");
    ui.click("toolbar.toml");
    ui.wait("-Start");
    ui.wait("+Share");
    ui.wait("+1");
    ui.wait("-1");
    ui.click("‹ Back to history diagram");
    ui.wait("Proposed history");
    ui.click("Show diff");
    ui.wait("+Share");
    ui.click("Compare");
    ui.wait("Branches have diverged");
    ui.click("toolbar.toml");
    ui.wait("-Print");
    ui.wait("+Share");
    ui.click("Swap sides");
    ui.click("toolbar.toml");
    ui.wait("-Share");
    ui.wait("+Print");
    ui.click("Commits");
    ui.wait("1 only on main");
    ui.wait("1 only on feature/share");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.tabs[0].branches.review.is_none());
    assert_eq!(ui.app.tabs[0].selected, None);
    assert_eq!(ui.app.tabs[0].repo.head, head);
    ui.drag(source, target + vec2(160.0, 0.0));
    ui.wait("Tip diff");
    assert!(
        ui.labels
            .iter()
            .any(|(t, _)| t.starts_with("Compare Commit "))
    );
}

#[test]
#[ignore = "requires Difftastic 0.72.0"]
fn structural_review_follows_merge_base_and_swap_sides() {
    let mut ui = BranchUi::new();
    let path = ui._dir.path();
    let run = |args: &[&str]| assert!(git(path).args(args).status().unwrap().success());
    let commit = |value: &str| {
        std::fs::write(path.join("toolbar.toml"), format!("item = \"{value}\"\n")).unwrap();
        run(&["commit", "-qam", value]);
    };
    commit("Open");
    run(&["switch", "-qc", "alternate"]);
    commit("Share");
    run(&["switch", "-q", "main"]);
    commit("Print");
    ui.app.tabs[0] = Session::open(path.into()).unwrap();
    let head = ui.app.tabs[0].repo.head.clone();
    ui.frame(vec![]);
    ui.frame(vec![]);
    ui.drag(ui.pill("alternate"), ui.pill("main"));
    ui.click("Merge alternate into main");
    ui.wait("1 predicted conflict");
    ui.click("Incoming files");
    ui.click("toolbar.toml");
    ui.click("Structural");
    ui.wait("TOML");
    ui.wait("item = \"Open\"");
    ui.wait("item = \"Share\"");
    ui.click("Compare");
    ui.click("toolbar.toml");
    ui.wait("TOML");
    let print = ui.wait("item = \"Print\"");
    let share = ui.wait("item = \"Share\"");
    assert!(print.x < share.x || print.y < share.y);
    ui.click("Swap sides");
    ui.click("toolbar.toml");
    ui.wait("TOML");
    let print = ui.wait("item = \"Print\"");
    let share = ui.wait("item = \"Share\"");
    assert!(share.x < print.x || share.y < print.y);
    assert_eq!(ui.app.tabs[0].repo.head, head);
}

#[test]
fn sidebar_cancel_keyboard_and_narrow_toolbar() {
    let mut ui = BranchUi::new();
    let sidebar = |name: &str| {
        ui.labels
            .iter()
            .find(|(t, pos)| t == name && pos.x < 200.0 && pos.y > 100.0)
            .unwrap()
            .1
    };
    let (a, b) = (sidebar("feature/share"), sidebar("main"));
    ui.pointer(a, true);
    ui.frame(vec![Event::PointerMoved(b)]);
    let copies = |ui: &BranchUi| {
        ui.labels
            .iter()
            .filter(|(t, _)| t == "feature/share")
            .count()
    };
    let dragging = copies(&ui);
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(copies(&ui) + 1, dragging);
    ui.pointer(b, false);
    assert!(!ui.app.tabs[0].branches.busy());
    ui.drag(a, b);
    ui.wait("Merge feature/share into main");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.key(Key::F10, Modifiers::SHIFT);
    ui.wait("Merge feature/share into main");
    ui.key(Key::ArrowDown, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("Compare main → feature/share");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.size = vec2(760.0, 480.0);
    ui.frame(vec![]);
    ui.click_icon("Branches");
    ui.click("Branch actions…");
    ui.click("Merge feature/share into main");
    ui.wait("toolbar.toml");
    for title in ["Close", "Conflicts (1)", "toolbar.toml"] {
        let pos = ui.wait(title);
        assert!(pos.x < ui.size.x && pos.y < ui.size.y, "{title} at {pos:?}");
    }
}

#[test]
fn same_branch_is_a_no_op_and_toolbar_drop_revalidates_both_tips() {
    let mut ui = BranchUi::new();
    let source = ui.pill("feature/share");
    ui.drag(source, source + vec2(15.0, 0.0));
    assert!(!ui.app.tabs[0].branches.busy());
    assert!(ui.app.tabs[0].branches.review.is_none());
    let head_button = ui
        .labels
        .iter()
        .find(|(t, p)| t == "main" && p.y < 90.0)
        .unwrap()
        .1;
    ui.drag(source, head_button);
    ui.wait("Merge feature/share into main");
    let path = &ui.app.tabs[0].repo.root;
    assert!(
        git(path)
            .args(["branch", "-f", "feature/share", "main"])
            .status()
            .unwrap()
            .success()
    );
    ui.click("Merge feature/share into main");
    ui.wait("refs/heads/feature/share moved or was removed. Refresh the repository and choose the branches again.");
    assert!(
        !ui.labels
            .iter()
            .any(|(t, _)| t.contains("predicted conflict"))
    );
    assert_eq!(ui.app.tabs[0].selected, None);
}

#[test]
fn drag_feedback_tracks_the_drop_and_stays_clear_of_dense_rows() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760.0, 480.0);
    ui.app.settings.view.row = 20.0;
    ui.frame(vec![]);
    ui.frame(vec![]);
    let source = ui.pill("feature/share");
    let target = ui.pill("main");
    ui.pointer(source, true);
    ui.frame(vec![Event::PointerMoved(target)]);
    let hint = ui.wait("Release for branch actions");
    assert!(hint.y < target.y.min(source.y) - 10.0);
    // Both positions hit the same branch. The label must follow the mouse
    // independently of the drop rectangle and the underlying graph.
    let ghost = |ui: &BranchUi| {
        ui.labels
            .iter()
            .find(|(t, pos)| t == "feature/share" && pos.y < target.y && pos.x > target.x)
            .map(|(_, pos)| *pos)
    };
    let before = ghost(&ui).unwrap();
    assert!(before.y > hint.y && before.distance(target) < 110.0);
    let motion = vec2(16.0, 3.0);
    ui.frame(vec![Event::PointerMoved(target + motion)]);
    let after = ghost(&ui).unwrap();
    assert!((after - before - motion).length() < 1.0);

    // The pointer is close to the right edge, on the subject row.
    let row = pos2(ui.size.x - 26.0, source.y + 20.0);
    ui.frame(vec![Event::PointerMoved(row)]);
    let hint = ui.wait("Release to compare");
    assert!(hint.x < row.x && hint.y > row.y + 10.0);

    let outside = pos2(ui.size.x - 5.0, ui.size.y - 5.0);
    ui.frame(vec![Event::PointerMoved(outside)]);
    let hint = ui.wait("Drop on a branch or commit");
    assert!(hint.x < outside.x && hint.y < outside.y);
    let near_edge = |ui: &BranchUi| {
        ui.labels.iter().any(|(t, p)| {
            t == "feature/share"
                && p.x < outside.x
                && p.y < outside.y
                && p.distance(outside) < 100.0
        })
    };
    assert!(near_edge(&ui));
    ui.pointer(outside, false);
    assert!(!near_edge(&ui));
    assert!(!ui.app.tabs[0].branches.busy());
    assert!(ui.app.tabs[0].branches.review.is_none());
    assert_eq!(ui.app.tabs[0].selected, None);
}

#[test]
fn drag_to_preview_rebase_and_inspect_the_original_commit() {
    let mut ui = BranchUi::new();
    let source = ui.pill("feature/share");
    let target = ui.pill("main");
    let head = ui.app.tabs[0].repo.head.clone();
    ui.drag(source, target);
    ui.click("Rebase feature/share onto main…");
    ui.wait("Rebase feature/share onto main");
    ui.wait("Predicted conflict at step 1");
    ui.wait("toolbar.toml");
    ui.wait("feature/share is not checked out");
    ui.click("Swap sides");
    ui.wait("Rebase main onto feature/share");
    ui.wait("Print");
    ui.click("Compare");
    ui.wait("Compare feature/share → main");
    ui.click("Rebase preview");
    ui.wait("Proposed replay");
    ui.click("Print");
    let tab = &ui.app.tabs[0];
    assert!(tab.branches.review.is_none());
    assert_eq!(
        Some(&tab.entries[tab.selected.unwrap()].commit.id),
        head.as_ref()
    );
    assert_eq!(tab.repo.head, head);
}

#[test]
fn rebase_show_more_checks_the_next_page_and_recheck_restarts_at_32() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let mut import = git(&root)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = import.stdin.take().unwrap();
    for i in 1..=33 {
        let subject = format!("Pick {i}");
        writeln!(input, "commit refs/heads/topic\ncommitter Test <test@example.org> 1700000000 +0000\ndata {}\n{subject}", subject.len()).unwrap();
        if i == 1 {
            writeln!(input, "from refs/heads/main~1").unwrap();
        }
        let file = if i == 33 {
            "toolbar.toml".into()
        } else {
            format!("file-{i}")
        };
        writeln!(input, "M 100644 inline {file}\ndata 3\nabc\n").unwrap();
    }
    drop(input);
    assert!(import.wait().unwrap().success());
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.size = vec2(1280.0, 2500.0);
    ui.frame(vec![]);
    ui.frame(vec![]);
    ui.drag(ui.pill("topic"), ui.pill("main"));
    ui.click("Rebase topic onto main…");
    ui.wait("Checked 32 of 33 candidates");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Pick 33"));
    ui.click("Show more commits");
    ui.wait("Predicted conflict at step 33");
    ui.wait("Pick 33");
    ui.wait("toolbar.toml");
    ui.click("Recheck");
    ui.wait("Checked 32 of 33 candidates");
    ui.click("Close");
    assert!(ui.app.tabs[0].branches.review.is_none());
}

#[test]
fn keyboard_rebase_rechecks_moved_tips_in_a_narrow_window() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760.0, 480.0);
    ui.frame(vec![]);
    ui.frame(vec![]);
    let source = ui.pill("feature/share");
    let target = ui.pill("main");
    ui.drag(source, target);
    ui.wait("Rebase feature/share onto main…");
    ui.key(Key::ArrowUp, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait("Rebase feature/share onto main");
    for label in [
        "Current history",
        "Proposed replay",
        "Predicted conflict at step 1",
        "toolbar.toml",
    ] {
        let pos = ui.wait(label);
        assert!(pos.x < ui.size.x && pos.y < ui.size.y, "{label} at {pos:?}");
    }
    let repo = &ui.app.tabs[0].repo;
    assert!(
        git(&repo.root)
            .args(["branch", "-f", "feature/share", "main"])
            .status()
            .unwrap()
            .success()
    );
    ui.click("Recheck");
    ui.wait("refs/heads/feature/share moved or was removed. Refresh the repository and choose the branches again.");
    assert!(!ui.labels.iter().any(|(t, _)| t == "Proposed replay"));
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.tabs[0].branches.review.is_none());
}

impl BranchUi {
    fn click_at(&mut self, pos: Pos2) {
        self.pointer(pos, true);
        self.pointer(pos, false);
    }

    #[track_caller]
    fn wait_for_operation(&mut self, action: &'static str) {
        self.wait_for_operation_with_timeout(action, Duration::from_secs(12));
    }

    #[track_caller]
    fn wait_for_operation_with_timeout(&mut self, action: &'static str, timeout: Duration) {
        if self.app.operation.is_none() {
            self.operation_failed(action, "worktree operation never observed");
        }
        let start = Instant::now();
        while self.app.operation.is_some() {
            if start.elapsed() >= timeout {
                self.operation_failed(action, "worktree operation timed out");
            }
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(12));
        }
        self.frame(vec![]);
    }

    #[track_caller]
    fn operation_failed(&self, action: &'static str, reason: &str) -> ! {
        // Labels and errors can contain user input. Report only fixed steps and flags.
        let pending = self
            .app
            .tabs
            .get(self.app.active)
            .is_some_and(|tab| tab.branches.request.is_some());
        let active = self.app.operation.is_some();
        let modal = self.ctx.memory(|m| m.top_modal_layer().is_some());
        let error = self.app.error.is_some();
        panic!(
            "{action} — {reason} (pending={pending}, active={active}, modal={modal}, error={error})"
        );
    }

    fn sidebar_label(&self, name: &str) -> Pos2 {
        self.labels
            .iter()
            .find(|(t, p)| t == name && p.x < 200.0 && p.y > 100.0 && p.y < 300.0)
            .unwrap()
            .1
    }
}

#[test]
fn operation_diagnostics_distinguish_missed_and_stalled_actions() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut ui = BranchUi::new();
    ui.app.error = Some("private error details".into());
    let missed = catch_unwind(AssertUnwindSafe(|| {
        ui.wait_for_operation("Ctrl+Enter after Abort merge");
    }))
    .unwrap_err();
    let missed = missed.downcast_ref::<String>().unwrap();
    assert_eq!(
        missed,
        "Ctrl+Enter after Abort merge — worktree operation never observed (pending=false, active=false, modal=false, error=true)"
    );

    ui.app.error = None;
    let source = ui.pill("feature/share");
    ui.click_at(source);
    ui.click_at(source);
    // Completion is only polled on the next frame, even when Git finishes immediately.
    let stalled = catch_unwind(AssertUnwindSafe(|| {
        ui.wait_for_operation_with_timeout("Checkout branch", Duration::ZERO);
    }))
    .unwrap_err();
    ui.wait_for_operation("Checkout branch");
    let stalled = stalled.downcast_ref::<String>().unwrap();
    assert_eq!(
        stalled,
        "Checkout branch — worktree operation timed out (pending=false, active=true, modal=false, error=false)"
    );
}

#[test]
fn graph_and_sidebar_double_click_switch_once_and_update_the_worktree() {
    let mut ui = BranchUi::new();
    let source = ui.pill("feature/share");
    ui.click_at(source);
    ui.frame(vec![]);
    assert_eq!(source, ui.pill("feature/share"));
    assert!(!ui.app.tabs[0].showing_details());
    ui.click_at(source);
    ui.wait_for_operation("Checkout branch from graph");
    assert!(ui.app.error.is_none(), "{:?}", ui.app.error);
    ui.wait_for_branch("feature/share");
    let file = ui._dir.path().join("toolbar.toml");
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "Share");
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/feature/share")
    );
    let target = ui.sidebar_label("main");
    ui.click_at(target);
    ui.click_at(target);
    ui.wait_for_operation("Checkout branch from sidebar");
    assert!(ui.app.error.is_none(), "{:?}", ui.app.error);
    ui.wait_for_branch("main");
    assert_eq!(std::fs::read_to_string(file).unwrap().trim(), "Print");
    let log = git(ui._dir.path())
        .args(["reflog", "--format=%gs", "HEAD"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&log.stdout);
    // Initial setup switched into each of the branches once.
    assert_eq!(
        log.matches("moving from main to feature/share").count(),
        2,
        "{log}"
    );
    assert_eq!(
        log.matches("moving from feature/share to main").count(),
        2,
        "{log}"
    );
}

#[test]
fn a_single_click_inspects_and_a_drag_or_different_click_cancels_checkout() {
    let mut ui = BranchUi::new();
    let (a, b) = (ui.pill("feature/share"), ui.pill("main"));
    ui.click_at(a);
    ui.drag(a, b);
    ui.wait("Rebase feature/share onto main…");
    assert!(!ui.labels.iter().any(|(s, _)| s.starts_with("Checkout ")));
    ui.key(Key::Escape, Modifiers::NONE);
    ui.frame(vec![]);
    ui.click_at(a);
    ui.click_at(b);
    assert!(ui.app.operation.is_none());
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
    ui.key(Key::Escape, Modifiers::NONE);
    ui.frame(vec![]);
    ui.frame(vec![]);
    let source = ui.pill("feature/share");
    ui.click_at(source);
    ui.wait("toolbar.toml");
    assert!(ui.app.tabs[0].showing_details());
    assert!(ui.app.operation.is_none());
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
}

#[test]
fn checkout_refusal_leaves_edits_and_refreshes_the_original_tab() {
    let mut ui = BranchUi::new();
    let file = ui._dir.path().join("toolbar.toml");
    std::fs::write(&file, "keep this edit").unwrap();
    ui.size = vec2(760.0, 480.0);
    ui.frame(vec![]);
    ui.frame(vec![]);
    let source = ui.pill("feature/share");
    ui.click_at(source);
    ui.frame(vec![]);
    assert_eq!(source, ui.pill("feature/share"));
    ui.click_at(source);
    ui.wait_for_operation("Checkout branch with local edits");
    let err = ui.app.tabs[0].branches.checkout_blocker.as_deref().unwrap();
    assert!(
        err.contains("feature/share") && err.contains("toolbar.toml"),
        "{err}"
    );
    let title = ui.wait("Could not check out feature/share");
    let reason = ui
        .labels
        .iter()
        .find(|(t, _)| t.contains("toolbar.toml"))
        .unwrap();
    // At 760 px the sidebar collapses. Compare with the graph's branch label.
    assert!(reason.1.y > title.y && reason.1.y < ui.pill("main").y);
    assert_eq!(std::fs::read_to_string(file).unwrap(), "keep this edit");
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
    assert!(ui.app.tabs[0].branches.review.is_none());
    assert!(ui.app.tabs[0].branches.worktree.is_none());
    ui.wait("Stash…");
    ui.click("View changes");
    assert!(ui.app.tabs[0].changes.open);
    assert!(ui.app.tabs[0].branches.checkout_blocker.is_none());
}

#[test]
fn keyboard_checkout_switches_the_focused_branch() {
    let mut ui = BranchUi::new();
    let tab = &ui.app.tabs[0];
    let row = (0..tab.entries.len())
        .find(|&i| tab.entries[i].commit.subject == "Share")
        .unwrap();
    let id = tab.row_id(row).with("refs/heads/feature/share");
    ui.ctx.memory_mut(|m| m.request_focus(id));
    ui.key(Key::F10, Modifiers::SHIFT);
    ui.wait("Checkout feature/share");
    ui.wait("Squash merge feature/share into main…");
    // Move from Merge back through the navigation group to Checkout.
    for _ in 0..4 {
        ui.key(Key::ArrowUp, Modifiers::NONE);
    }
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for_operation("Checkout branch with Enter");
    ui.wait_for_branch("feature/share");
}

impl BranchUi {
    fn context(&mut self, pos: Pos2) {
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }

    fn commit_id(&self, subject: &str) -> String {
        let tab = &self.app.tabs[0];
        (0..tab.entries.len())
            .map(|i| &tab.entries[i].commit)
            .find(|c| c.subject == subject)
            .unwrap()
            .id
            .clone()
    }
}

#[test]
fn commit_menu_keeps_selection_until_confirm_and_can_rescue_detached_head() {
    let mut ui = BranchUi::new();
    let share = ui.commit_id("Share");
    let before = ui.app.tabs[0].repo.head.clone();
    ui.click("Print");
    ui.wait("toolbar.toml");
    let selection = ui.app.tabs[0].selected;
    let other = ui.wait("Share");
    ui.context(other);
    ui.wait("Checkout feature/share");
    ui.click("Checkout commit…");
    ui.wait(&format!("Detached HEAD at {}", &share[..8]));
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(!ui.app.tabs[0].branches.busy());
    assert_eq!(ui.app.tabs[0].selected, selection);
    assert_eq!(ui.app.tabs[0].repo.head, before);
    assert!(ui.app.operation.is_none());
    ui.frame(vec![]);
    ui.context(other);
    ui.click("Checkout commit…");
    ui.click("Checkout commit");
    ui.wait_for_operation("Checkout commit");
    assert!(ui.app.error.is_none(), "{:?}", ui.app.error);
    assert!(ui.app.tabs[0].repo.branch.is_none());
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&share));
    assert_eq!(
        std::fs::read_to_string(ui._dir.path().join("toolbar.toml"))
            .unwrap()
            .trim(),
        "Share"
    );
    ui.size = vec2(760.0, 480.0);
    ui.frame(vec![]);
    ui.wait(&format!("Detached HEAD · {}", &share[..8]));
    assert!(ui.wait("Create branch here").x < ui.size.x);
    assert!(ui.icon("Plus").x < ui.size.x);
    ui.click("Create branch here");
    ui.wait("Local branch name");
    ui.frame(vec![Event::Text("main".into())]);
    ui.wait("A local branch already has this name.");
    ui.click("Create and switch");
    assert!(ui.app.operation.is_none());
    ui.key(Key::Escape, Modifiers::NONE);
    ui.frame(vec![]);
    ui.click("Create branch here");
    ui.wait("Local branch name");
    ui.frame(vec![Event::Text("saved/share".into())]);
    ui.click("Create and switch");
    ui.wait_for_operation("Create and switch");
    ui.wait_for_branch("saved/share");
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&share));
    assert!(ui.app.tabs[0].repo.branch.is_some());
    assert!(
        ui.labels
            .iter()
            .any(|(label, p)| label == "saved/share" && p.y < 80.)
    );
}

#[test]
fn commit_menu_lists_every_local_tip_and_checks_out_the_chosen_name() {
    let mut ui = BranchUi::new();
    let p = ui._dir.path();
    assert!(
        git(p)
            .args(["branch", "alias", "feature/share"])
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(p.into()).unwrap();
    let pos = ui.wait("Share");
    ui.context(pos);
    ui.wait("Checkout feature/share");
    ui.click("Checkout alias");
    ui.wait_for_operation("Checkout alias");
    ui.wait_for_branch("alias");
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/alias")
    );
}

#[test]
fn commit_keyboard_menu_can_compare_copy_and_create_at_a_non_tip() {
    let mut ui = BranchUi::new();
    let root = ui.commit_id("Start");
    let row = ui.wait("Start");
    ui.context(row);
    ui.click("Copy commit ID");
    assert_eq!(ui.copied, Some(root.clone()));
    ui.frame(vec![]);
    ui.key(Key::F10, Modifiers::SHIFT);
    ui.wait("Commit actions");
    ui.click("Compare with HEAD");
    ui.wait("Tip diff");
    ui.click("toolbar.toml");
    ui.wait("+Start");
    ui.wait("-Print");
    ui.key(Key::Escape, Modifiers::NONE);
    ui.frame(vec![]);
    ui.context(row);
    ui.click("New branch here…");
    ui.wait("Local branch name");
    ui.frame(vec![Event::Text("feature/root".into())]);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for_operation("Create branch with Enter");
    ui.wait_for_branch("feature/root");
    assert_eq!(ui.app.tabs[0].repo.head, Some(root));
}

#[test]
fn detached_marker_keeps_the_branch_at_its_tip_clickable_in_a_narrow_graph() {
    let mut ui = BranchUi::new();
    ui.size = vec2(760.0, 480.0);
    ui.frame(vec![]);
    let row = ui.wait("Print");
    let tip = ui.commit_id("Print");
    ui.context(row);
    ui.click("Checkout commit…");
    ui.click("Checkout commit");
    ui.wait_for_operation("Checkout commit");
    ui.wait("HEAD");
    assert!(ui.app.tabs[0].repo.branch.is_none());
    let pill = ui.pill("main");
    ui.click_at(pill);
    ui.click_at(pill);
    ui.wait_for_operation("Checkout branch from graph");
    ui.wait_for_branch("main");
    assert_eq!(ui.app.tabs[0].repo.head, Some(tip));
}

#[test]
fn double_clicking_a_tag_requires_confirmation_and_rechecks_its_tip() {
    let mut ui = BranchUi::new();
    let p = ui._dir.path();
    let base = ui.commit_id("Start");
    assert!(
        git(p)
            .args(["tag", "v1", &base])
            .status()
            .unwrap()
            .success()
    );
    ui.app.tabs[0] = Session::open(p.into()).unwrap();
    ui.frame(vec![]);
    let tag = ui.pill("v1");
    ui.click_at(tag);
    ui.click_at(tag);
    ui.wait("Tag v1");
    assert!(ui.app.operation.is_none());
    ui.click("Cancel");
    ui.frame(vec![]);
    assert!(!ui.app.tabs[0].branches.busy());
    ui.click_at(tag);
    ui.click_at(tag);
    ui.wait("Tag v1");
    assert!(
        git(ui._dir.path())
            .args(["tag", "-f", "v1", "main"])
            .status()
            .unwrap()
            .success()
    );
    ui.click("Checkout commit");
    ui.wait_for_operation("Checkout commit");
    assert!(
        ui.app.tabs[0]
            .branches
            .checkout_blocker
            .as_deref()
            .unwrap()
            .contains("refs/tags/v1 moved")
    );
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
}

impl BranchUi {
    fn forward(active_target: bool) -> Self {
        Self::forward_with_preference(active_target, true)
    }

    fn forward_with_preference(active_target: bool, always_preview: bool) -> Self {
        let mut ui = Self::new();
        ui.app.settings.view.always_preview_merges = always_preview;
        let p = ui._dir.path();
        let run = |args: &[&str]| assert!(git(p).args(args).status().unwrap().success());
        run(&["switch", "-q", "feature/share"]);
        run(&["branch", "-f", "main", "HEAD~1"]);
        if active_target {
            run(&["switch", "-q", "main"]);
        }
        ui.app.tabs[0] = Session::open(p.into()).unwrap();
        ui.size = vec2(760.0, 480.0);
        ui.frame(vec![]);
        ui.frame(vec![]);
        let (source, target) = (ui.pill("feature/share"), ui.pill("main"));
        ui.drag(source, target);
        ui.click(if always_preview || !active_target {
            "Merge feature/share into main…"
        } else {
            "Merge feature/share into main"
        });
        ui
    }
}

#[test]
fn forward_preview_checkout_and_confirmation_are_separate_actions() {
    let mut ui = BranchUi::forward_with_preference(false, false);
    let from = ui.commit_id("Start");
    let to = ui.commit_id("Share");
    ui.wait("Checkout main");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Fast-forward main"));
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/feature/share")
    );
    ui.click("Checkout main");
    ui.wait_for_operation("Checkout main");
    ui.wait("Fast-forward main");
    assert_eq!(
        ui.app.tabs[0].repo.branch.as_deref(),
        Some("refs/heads/main")
    );
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&from));
    let file = ui._dir.path().join("toolbar.toml");
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "Start");
    ui.click("Fast-forward main");
    ui.wait_for_operation("Fast-forward main");
    ui.wait(&format!(
        "Fast-forwarded main   {} → {}",
        &from[..8],
        &to[..8]
    ));
    let tab = &ui.app.tabs[0];
    assert!(tab.branches.review.is_none());
    assert_eq!(tab.entries[tab.selected.unwrap()].commit.id, to);
    assert_eq!(tab.repo.head.as_ref(), Some(&to));
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "Share");
    ui.click("Dismiss");
    assert!(ui.app.tabs[0].branches.receipt.is_none());
}

#[test]
fn forward_preview_refuses_late_edits_and_rebinds_only_on_refresh() {
    let mut ui = BranchUi::forward(true);
    let from = ui.commit_id("Start");
    ui.wait("Fast-forward main");
    let file = ui._dir.path().join("toolbar.toml");
    std::fs::write(&file, "work in progress").unwrap();
    ui.click("Fast-forward main");
    ui.wait_for_operation("Fast-forward main");
    ui.wait("Unstaged changes");
    assert!(ui.app.tabs[0].branches.receipt.is_none());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "work in progress");
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&from));
    ui.click("Refresh preview");
    ui.wait_for_operation("Refresh preview");
    ui.wait("Fast-forward");
    ui.wait("Unstaged changes");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Fast-forward main"));
    std::fs::write(&file, "Start\n").unwrap();
    ui.click("Recheck");
    ui.wait("Fast-forward main");
    assert!(
        git(ui._dir.path())
            .args(["branch", "-f", "feature/share", "main"])
            .status()
            .unwrap()
            .success()
    );
    ui.click("Fast-forward main");
    ui.wait_for_operation("Fast-forward main");
    ui.wait("Refresh preview");
    assert!(
        ui.labels
            .iter()
            .any(|(s, _)| s.contains("feature/share moved"))
    );
    ui.click("Refresh preview");
    ui.wait_for_operation("Refresh preview");
    ui.wait("Already up to date");
    assert!(!ui.labels.iter().any(|(s, _)| s == "Fast-forward main"));
    ui.click("Close");
    assert!(ui.app.tabs[0].branches.review.is_none());
    assert_eq!(ui.app.tabs[0].repo.head.as_ref(), Some(&from));
}

#[test]
fn forward_preview_cancels_without_moving_the_target() {
    let mut ui = BranchUi::forward(true);
    let before = ui.commit_id("Start");
    ui.wait("Fast-forward main");
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.operation.is_none());
    assert!(ui.app.tabs[0].branches.review.is_none());
    assert_eq!(
        Session::open(ui._dir.path().into()).unwrap().repo.head,
        Some(before)
    );
}
mod abort_review;
mod accessibility;
#[path = "accounts/tests.rs"]
mod account_forms;
mod branch_admin;
mod commit_receipt;
mod compact;
mod conflict_entry;
mod conflict_images;
mod exit;
mod file_history;
mod inspection;
mod integration;
mod layout_preview;
mod navigation;
mod profile_storage;
mod pull;
mod repository_tools;
mod restart;
mod setup;
mod staging_keys;
mod sync_restore;
#[path = "tabs/tests.rs"]
mod tab_navigation;
mod timeline;
mod tracking;
mod updates;
mod viewer;
mod watch;
mod workflows;
mod worktrees;
