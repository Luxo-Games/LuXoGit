use super::*;

impl BranchUi {
    pub(super) fn close_cancelled(&mut self) -> bool {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .events
            .push(ViewportEvent::Close);
        let output = self.ctx.run(input, |ctx| self.app.update(ctx, 0.));
        output.viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::CancelClose)
    }
}

#[test]
fn terminal_tab_close_protects_hidden_input_directory_and_history() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let id = Id::new("worktree tab").with(&root);
    std::fs::create_dir(root.join("sub")).unwrap();
    ui.app.tools.toggle_terminal(&ui.app.tabs[0]);
    ui.wait(">");
    ui.frame(vec![Event::Text("cd sub".into())]);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.frame(vec![Event::Text("unfinished".into())]);
    ui.click("Hide");
    for action in 0..3 {
        ui.frame(vec![]);
        let body = ui.ctx.read_response(id).unwrap().rect;
        match action {
            0 => ui.click_at(
                ui.ctx
                    .read_response(id.with("Close"))
                    .unwrap()
                    .rect
                    .center(),
            ),
            1 => {
                for pressed in [true, false] {
                    ui.frame(vec![
                        Event::PointerMoved(body.center()),
                        Event::PointerButton {
                            pos: body.center(),
                            button: PointerButton::Middle,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ]);
                }
            }
            _ => {
                ui.ctx.memory_mut(|m| m.request_focus(id));
                ui.key(Key::Delete, Modifiers::NONE);
            }
        }
        ui.wait("End this terminal session?");
        ui.wait(&root.display().to_string());
        assert!(!ui.labels.iter().any(|(s, _)| s.contains("unfinished")));
        ui.click("Cancel");
        assert_eq!(ui.app.tabs.len(), 1);
        assert!(ui.app.tools.terminal_active(&root));
    }
    ui.frame(vec![]);
    ui.ctx.memory_mut(|m| m.request_focus(id));
    ui.key(Key::Delete, Modifiers::NONE);
    ui.click("Return to terminal");
    ui.wait("unfinished");
    let prompt = Id::new("terminal command").with(&root);
    assert!(
        ui.ctx.memory(|m| m.has_focus(prompt)),
        "return focus {:?}",
        ui.ctx.memory(|m| m.focused())
    );
    ui.key(Key::ArrowUp, Modifiers::NONE);
    ui.wait("cd sub");
    assert!(
        ui.ctx.memory(|m| m.has_focus(prompt)),
        "history focus {:?}",
        ui.ctx.memory(|m| m.focused())
    );
    ui.key(Key::ArrowDown, Modifiers::NONE);
    ui.wait("unfinished");
    ui.key(Key::A, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("echo ok > proof.txt".into())]);
    ui.key(Key::Enter, Modifiers::NONE);
    let start = Instant::now();
    while !root.join("sub/proof.txt").exists() {
        assert!(start.elapsed() < Duration::from_secs(8));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    ui.ctx.memory_mut(|m| m.request_focus(id));
    ui.key(Key::Delete, Modifiers::NONE);
    ui.click("End session and close");
    assert!(ui.app.tabs.is_empty());
    assert!(!ui.app.tools.has_terminal_session());
    ui.wait("Recently closed");
    ui.key(Key::T, Modifiers::CTRL | Modifiers::SHIFT);
    ui.wait("Working Changes");
    assert!(!ui.app.tools.has_terminal_session());
    assert!(!ui.close_cancelled());
}

#[test]
fn terminal_quit_review_is_scoped_and_defers_shutdown_until_after_draft_review() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let second = tempfile::tempdir().unwrap();
    fixture(second.path());
    ui.app
        .tabs
        .push(Session::open(second.path().into()).unwrap());
    let other = ui.app.tabs[1].repo.root.clone();
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Commit draft".into())]);
    ui.app.tools.toggle_terminal(&ui.app.tabs[0]);
    ui.wait(">");
    let long = if cfg!(windows) {
        "powershell.exe -NoProfile -NonInteractive -Command Start-Sleep 20"
    } else {
        "sleep 20"
    };
    ui.frame(vec![Event::Text(long.into())]);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.frame(vec![Event::Text("first input".into())]);
    ui.click("Hide");
    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&other)));
    ui.key(Key::Delete, Modifiers::NONE);
    assert_eq!(ui.app.tabs.len(), 1);
    assert!(ui.app.tools.terminal_active(&root));
    ui.key(Key::T, Modifiers::CTRL | Modifiers::SHIFT);
    let start = Instant::now();
    while ui.app.opening.is_some() {
        assert!(start.elapsed() < Duration::from_secs(15));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(8));
    }
    assert_eq!(ui.app.active, 1);
    ui.app.tools.toggle_terminal(&ui.app.tabs[1]);
    ui.wait(">");
    ui.frame(vec![Event::Text("second input".into())]);
    assert!(ui.close_cancelled());
    ui.wait("End terminal sessions?");
    for path in [&root, &other] {
        ui.wait(&path.display().to_string());
    }
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| s.contains("input") && !s.contains("unsent input") || s.contains(long))
    );
    ui.click("Cancel");
    ui.wait("second input");
    assert!(ui.close_cancelled());
    ui.click("Return to terminal");
    assert_eq!(ui.app.active, 0);
    ui.wait("first input");
    assert!(ui.close_cancelled());
    ui.click("End sessions and quit");
    ui.click("Keep working");
    ui.wait("first input");
    assert!(ui.app.tools.terminal_active(&other));
    assert!(ui.close_cancelled());
    ui.click("End sessions and quit");
    ui.click("Discard and quit");
    assert!(ui.app.exit == crate::exit::State::Approved);
}

#[test]
fn keyboard_tab_labels_distinguish_message_file_edits_and_disk_changes() {
    let mut ui = BranchUi::new();
    let base = tempfile::tempdir().unwrap();
    let parent = &ui.app.tabs[0].repo.root;
    let mut tabs = vec![];
    for name in ["draft", "editor", "changed"] {
        let dir = base.path().join(name).join("long-similar-worktree-name");
        assert!(
            git(parent)
                .args(["worktree", "add", "-q", "-b", name])
                .arg(&dir)
                .arg("HEAD")
                .status()
                .unwrap()
                .success()
        );
        if name != "draft" {
            std::fs::write(dir.join("toolbar.toml"), "On disk\n").unwrap();
        }
        tabs.push(Session::open(dir).unwrap());
    }
    ui.app.tabs = tabs;
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Do not disclose".into())]);
    ui.wait("Do not disclose");
    ui.app.active = 1;
    ui.click("1 file · 0 staged");
    let row = ui.wait("toolbar.toml");
    ui.click_at(row);
    ui.click_at(row);
    ui.click("Full file");
    ui.click("On disk\n");
    ui.frame(vec![Event::Text("Unwritten".into())]);
    ui.wait("Unsaved edits");
    let start = Instant::now();
    while ui.app.tabs[2].changes.counts().is_none() {
        assert!(start.elapsed() < Duration::from_secs(8));
        ui.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    ui.size = vec2(760., 480.);
    ui.key(Key::H, Modifiers::COMMAND | Modifiers::SHIFT);
    ui.frame(vec![]);
    let screen = Rect::from_min_size(Pos2::ZERO, ui.size);
    for (index, state) in [
        "Commit draft",
        "Unsaved edits · Working changes",
        "Working changes",
    ]
    .into_iter()
    .enumerate()
    {
        let id = Id::new("worktree tab").with(&ui.app.tabs[index].repo.root);
        let output = ui.ctx.run(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                ctx.memory_mut(|m| m.request_focus(id));
                ui.app.update(ctx, 0.);
            },
        );
        let labels: Vec<_> = output
            .platform_output
            .events
            .into_iter()
            .filter_map(|event| {
                if let eframe::egui::output::OutputEvent::FocusGained(info) = event {
                    info.label
                } else {
                    None
                }
            })
            .collect();
        assert!(
            labels.iter().any(|label| label.ends_with(state)),
            "{labels:?}"
        );
        assert!(!labels.iter().any(|label| label.contains("Do not disclose")));
        let close = ui.ctx.read_response(id.with("Close")).unwrap().rect;
        assert!(screen.contains_rect(close));
        assert!(ui.ctx.read_response(id).unwrap().rect.right() < close.left());
    }
    assert!(ui.close_cancelled());
    ui.wait("Review 2 unsaved drafts");
}

#[test]
fn clean_workspaces_close_and_deleted_messages_do_not_prompt() {
    let mut ui = BranchUi::new();
    assert!(!ui.close_cancelled());
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Temporary".into())]);
    assert!(ui.app.tabs[0].changes.has_commit_draft());
    ui.key(Key::A, Modifiers::COMMAND);
    ui.key(Key::Backspace, Modifiers::NONE);
    ui.wait("Summary");
    assert!(!ui.app.tabs[0].changes.has_commit_draft());
    assert!(!ui.close_cancelled());
}

#[test]
fn review_closed_message_copy_and_explicitly_discard() {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    ui.app.tabs[0].changes.open = true;
    ui.click("Description (optional)");
    ui.frame(vec![Event::Text("Remember the test".into())]);
    ui.wait("Remember the test");
    ui.app.tabs[0].changes.open = false;
    ui.ctx
        .memory_mut(|m| m.request_focus(Id::new("worktree tab").with(&root)));
    ui.key(Key::Delete, Modifiers::NONE);
    assert!(ui.app.tabs.is_empty());
    ui.size = vec2(760., 480.);
    ui.wait("Commit draft");
    assert!(
        !ui.labels
            .iter()
            .any(|(s, _)| s.contains("Remember the test"))
    );
    assert!(ui.close_cancelled());
    ui.wait("Review 1 unsaved draft");
    assert!(ui.close_cancelled());
    ui.click("Copy");
    assert_eq!(ui.copied.take().as_deref(), Some("Remember the test"));
    ui.click("Reopen");
    ui.size = vec2(1280., 720.);
    ui.wait("Remember the test");
    assert_eq!(ui.app.tabs[0].repo.root, root);
    // Reopen and Review both resume typing in the last edited field.
    ui.key(Key::End, Modifiers::COMMAND);
    ui.frame(vec![Event::Text("!".into())]);
    ui.wait("Remember the test!");
    assert!(ui.close_cancelled());
    ui.click("Review");
    ui.wait("Remember the test!");
    ui.key(Key::End, Modifiers::COMMAND);
    ui.key(Key::Backspace, Modifiers::NONE);
    ui.wait("Remember the test");
    assert!(ui.close_cancelled());
    ui.click("Keep working");
    ui.wait("Remember the test");
    assert!(ui.close_cancelled());
    ui.click("Discard and quit");
    assert!(ui.app.exit == crate::exit::State::Approved);
    // Glow sends one more close request after ViewportCommand::Close.
    assert!(!ui.close_cancelled());
}
