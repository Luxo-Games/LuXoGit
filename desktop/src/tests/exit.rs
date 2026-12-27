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
fn clean_workspaces_close_and_deleted_messages_do_not_prompt() {
    let mut ui = BranchUi::new();
    assert!(!ui.close_cancelled());
    ui.app.tabs[0].changes.open = true;
    ui.click("Summary");
    ui.frame(vec![Event::Text("Temporary".into())]);
    ui.key(Key::A, Modifiers::COMMAND);
    ui.key(Key::Backspace, Modifiers::NONE);
    ui.wait("Summary");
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
