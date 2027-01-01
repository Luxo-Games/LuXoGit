//! One local line-oriented shell per open worktree. No shell is started
//! until the user opens its panel. Keep output in memory only.
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(windows)]
pub(super) mod windows;
use super::*;
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use unix::Console;
#[cfg(windows)]
use windows::Console;

// Preserve the plain line shell on other platforms.
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
struct Console;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl Console {
    fn spawn(cmd: &mut Command) -> io::Result<(Child, Self)> {
        Ok((cmd.spawn()?, Self))
    }

    fn interrupt(&self, _: &Child) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

fn interrupt_requested(events: &[Event], macos: bool) -> bool {
    // On Mac egui-winit translates Command+C into Copy. Control+C
    // arrives separately as a key press, even with no selection.
    if macos {
        events.iter().any(|event| {
            matches!(
                event,
                Event::Key {
                    key: Key::C,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::CTRL,
                    ..
                }
            )
        })
    } else {
        events.contains(&Event::Copy)
    }
}

#[derive(Default)]
pub(super) struct Terminal {
    open: bool,
    focus_prompt: bool,
    input: String,
    output: String,
    history: History,
    child: Option<(Child, Console)>,
    receiver: Option<Receiver<String>>,
    writer: Option<SyncSender<String>>,
}

#[derive(Default)]
struct History {
    lines: Vec<String>,
    browsing: Option<(usize, String)>,
}

impl History {
    fn recall(&mut self, input: &mut String, older: bool) {
        if self.lines.is_empty() {
            return;
        }
        if older {
            let (index, _) = self
                .browsing
                .get_or_insert_with(|| (self.lines.len(), input.clone()));
            *index = index.saturating_sub(1);
            input.clone_from(&self.lines[*index]);
        } else if let Some((index, draft)) = &mut self.browsing {
            *index += 1;
            if let Some(line) = self.lines.get(*index) {
                input.clone_from(line);
            } else {
                *input = std::mem::take(draft);
                self.browsing = None;
            }
        }
    }

    fn record(&mut self, line: String) {
        self.browsing = None;
        if !line.trim().is_empty() {
            if self.lines.len() == 500 {
                self.lines.remove(0);
            }
            self.lines.push(line);
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some((mut shell, console)) = self.child.take() {
            drop(console);
            let _ = shell.kill();
            let _ = shell.wait();
        }
    }
}

impl Terminal {
    fn active(&self) -> bool {
        self.child.is_some() || !self.input.is_empty()
    }

    fn start(&mut self, ctx: &Context, root: &Path) -> io::Result<()> {
        let mut shell = Command::new(if cfg!(windows) {
            "cmd.exe"
        } else if cfg!(target_os = "macos") {
            "/bin/bash"
        } else {
            "/bin/sh"
        });
        #[cfg(all(windows, test))]
        shell.env("LUXOGIT_TEST_EXE", std::env::current_exe()?);
        #[cfg(target_os = "macos")]
        shell.env("PATH", luxogit_core::dependency::macos::tool_path());
        shell
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (mut child, console) = Console::spawn(&mut shell)?;
        text_edit::TextEditState::default().store(ctx, Id::new("terminal command").with(root));
        self.focus_prompt = true;
        let (send, recv) = mpsc::sync_channel(128);
        let (writer, lines) = mpsc::sync_channel::<String>(8);
        let mut stdin = child.stdin.take().unwrap();
        let errors = send.clone();
        let notify = ctx.clone();
        std::thread::spawn(move || {
            for line in lines {
                if let Err(e) = writeln!(stdin, "{line}") {
                    let _ = errors.send(format!("Could not send input to the shell. {e}\n"));
                    notify.request_repaint();
                    break;
                }
            }
        });
        self.writer = Some(writer);
        let spawn = |mut pipe: Box<dyn Read + Send>| {
            let ctx = ctx.clone();
            let send = send.clone();
            std::thread::spawn(move || {
                let mut bytes = [0; 4096];
                while let Ok(n) = pipe.read(&mut bytes) {
                    if n == 0
                        || send
                            .send(String::from_utf8_lossy(&bytes[..n]).into_owned())
                            .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        };
        spawn(Box::new(child.stdout.take().unwrap()));
        spawn(Box::new(child.stderr.take().unwrap()));
        self.receiver = Some(recv);
        self.child = Some((child, console));
        Ok(())
    }

    fn show(&mut self, ui: &mut Ui, root: &Path) {
        if self.child.is_none()
            && self.output.is_empty()
            && let Err(e) = self.start(ui.ctx(), root)
        {
            self.output = e.to_string();
        }
        if let Some(pipe) = &self.receiver {
            for line in pipe.try_iter().take(128) {
                self.output.push_str(&line);
            }
            if self.output.len() > 256 * 1024 {
                self.output.drain(
                    ..self
                        .output
                        .ceil_char_boundary(self.output.len() - 192 * 1024),
                );
            }
        }
        if let Some((child, _)) = &mut self.child
            && let Ok(Some(exit)) = child.try_wait()
        {
            self.output.push_str(&format!("\n{exit}\n"));
            self.child = None;
            self.writer = None;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Terminal").color(TEAL).strong());
            if ui.button("Hide").clicked() {
                self.open = false;
            }
            if ui.button("End session").clicked() {
                *self = Default::default();
            }
            ui.add(
                Label::new(format!(
                    "{}    ·    Git refreshes automatically    ·    F5 to refresh now",
                    root.display()
                ))
                .truncate(),
            );
        });
        if !self.open {
            return;
        }
        ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let transcript = self.output.trim_matches(['\r', '\n']);
                if !transcript.is_empty() {
                    let output = ui.add(
                        Label::new(RichText::new(transcript).monospace())
                            .wrap()
                            .selectable(true),
                    );
                    if output.dragged() || output.clicked() {
                        ui.memory_mut(|m| {
                            m.surrender_focus(Id::new("terminal command").with(root))
                        });
                    }
                }
                ui.horizontal(|ui| self.command_row(ui, root));
            });
    }

    fn command_row(&mut self, ui: &mut Ui, root: &Path) {
        let Some(writer) = &self.writer else {
            if ui.button("Restart shell").clicked() {
                self.output.clear();
                self.history = History::default();
            }
            return;
        };
        let id = Id::new("terminal command").with(root);
        ui.spacing_mut().item_spacing.x = 0.;
        let prompt = ui.add(
            Label::new(RichText::new(">").monospace().color(TEAL))
                .selectable(false)
                .sense(Sense::click()),
        );
        let prompt_focused = ui.is_enabled() && ui.memory(|m| m.has_focus(id));
        if prompt_focused {
            for key in [Key::ArrowUp, Key::ArrowDown] {
                if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                    // A newly reopened prompt can still have an arrow-key
                    // focus move queued from the modal on the previous frame.
                    ui.memory_mut(|m| m.move_focus(FocusDirection::None));
                    self.history.recall(&mut self.input, key == Key::ArrowUp);
                    // A recalled command starts with the caret at the end.
                    text_edit::TextEditState::default().store(ui.ctx(), id);
                }
            }
        }
        let edit = TextEdit::singleline(&mut self.input)
            .id(id)
            .font(TextStyle::Monospace)
            .frame(false)
            .return_key(None)
            .desired_width(f32::INFINITY)
            .show(ui);
        // Request after registration. Otherwise the click that opened the
        // panel counts as clicking outside the new editor and clears focus.
        if ui.is_enabled() && (self.focus_prompt || prompt.clicked()) {
            edit.response.request_focus();
            edit.response.scroll_to_me(Some(Align::BOTTOM));
            self.focus_prompt = false;
        }
        if !ui.is_enabled() || !edit.response.has_focus() {
            return;
        }
        // Only platforms that reuse Copy as interrupt need an empty
        // selection. On Mac a selected draft must not block Control+C.
        if prompt_focused
            && ui.input(|i| interrupt_requested(&i.events, cfg!(target_os = "macos")))
            && (cfg!(target_os = "macos")
                || (edit.cursor_range.is_some_and(|range| range.is_empty())
                    && !ui
                        .ctx()
                        .plugin::<text_selection::LabelSelectionState>()
                        .lock()
                        .has_selection()))
            && let Some((child, console)) = &self.child
            && let Err(error) = console.interrupt(child)
        {
            self.output
                .push_str(&format!("Could not interrupt command. {error}\n"));
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            if writer.try_send(self.input.clone()).is_ok() {
                if !self.output.is_empty() && !self.output.ends_with('\n') {
                    self.output.push('\n');
                }
                self.output.push_str(&format!("> {}\n", self.input));
                self.history.record(std::mem::take(&mut self.input));
                text_edit::TextEditState::default().store(ui.ctx(), id);
            } else {
                self.output
                    .push_str("Shell input is busy. Your command is still in the input box.\n");
            }
            edit.response.scroll_to_me(Some(Align::BOTTOM));
            ui.ctx().request_repaint();
        }
    }
}

impl Workbench {
    pub fn has_terminal_session(&self) -> bool {
        self.terminals.values().any(Terminal::active)
    }

    pub fn terminal_active(&self, root: &Path) -> bool {
        self.terminals.get(root).is_some_and(Terminal::active)
    }

    pub fn review_terminal(&mut self, root: &Path) {
        if let Some(terminal) = self.terminals.get_mut(root) {
            terminal.open = true;
            terminal.focus_prompt = true;
        }
    }

    pub fn terminal_open(&self, s: &Session) -> bool {
        self.terminals.get(&s.repo.root).is_some_and(|t| t.open)
    }
    pub fn toggle_terminal(&mut self, s: &Session) {
        let terminal = self.terminals.entry(s.repo.root.clone()).or_default();
        terminal.open = !terminal.open;
        terminal.focus_prompt = terminal.open;
    }
    pub fn terminal(&mut self, ctx: &Context, session: &Session, disabled: bool) {
        if let Some(term) = self.terminals.get_mut(&session.repo.root)
            && term.open
        {
            TopBottomPanel::bottom(Id::new("terminal").with(&session.repo.root))
                .resizable(true)
                .default_height(200.)
                .min_height(108.)
                .max_height(ctx.content_rect().height() * 0.55)
                .show(ctx, |ui| {
                    // egui remembers the content height, even on the frame we hide it.
                    ui.set_min_height(ui.available_height());
                    ui.add_enabled_ui(!disabled, |ui| term.show(ui, &session.repo.root));
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const LONG_COMMAND: &str = r#"set "LUXOGIT_TEST_HELPER=wait" && "%LUXOGIT_TEST_EXE%" --exact tools::terminal::windows::console_helper --nocapture"#;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    const LONG_COMMAND: &str = "sh -c 'echo child-ready; sleep 40'";

    fn c_key(modifiers: Modifiers, pressed: bool, repeat: bool) -> Event {
        Event::Key {
            key: Key::C,
            physical_key: None,
            pressed,
            repeat,
            modifiers,
        }
    }

    #[test]
    fn mac_interrupt_requires_an_unmodified_control_c_press_and_never_uses_copy() {
        let control = c_key(Modifiers::CTRL, true, false);
        assert!(interrupt_requested(std::slice::from_ref(&control), true));
        assert!(!interrupt_requested(&[control], false));
        assert!(interrupt_requested(&[Event::Copy], false));
        assert!(!interrupt_requested(
            &[
                Event::Copy,
                c_key(Modifiers::COMMAND | Modifiers::MAC_CMD, true, false),
                c_key(Modifiers::COMMAND | Modifiers::CTRL, true, false),
                c_key(Modifiers::CTRL | Modifiers::SHIFT, true, false),
                c_key(Modifiers::CTRL | Modifiers::ALT, true, false),
                c_key(Modifiers::CTRL, true, true),
                c_key(Modifiers::CTRL, false, false),
                c_key(Modifiers::NONE, true, false),
            ],
            true
        ));
    }

    fn wait_for(term: &Terminal, needle: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut output = String::new();
        while !output.contains(needle) {
            output.push_str(
                &term
                    .receiver
                    .as_ref()
                    .unwrap()
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or_else(|_| panic!("missing {needle} in {output:?}")),
            );
        }
        output
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn copy_selection_then_interrupt_from_focused_prompt() {
        let ctx = Context::default();
        let root = tempfile::tempdir().unwrap();
        let mut term = Terminal::default();
        term.open = true;
        term.start(&ctx, root.path()).unwrap();
        term.writer
            .as_ref()
            .unwrap()
            .send(LONG_COMMAND.into())
            .unwrap();
        wait_for(&term, "child-ready");
        term.output = "read only output\n".into();

        let frame = |term: &mut Terminal, events: Vec<Event>| {
            ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| term.show(ui, root.path()));
                },
            )
        };
        let pointer = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        frame(&mut term, vec![]);
        let output = frame(&mut term, vec![]);
        let caret = output.platform_output.ime.unwrap().cursor_rect;
        let text = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with("read only output") => Some(t),
                _ => None,
            })
            .unwrap();
        let start = text.pos + vec2(1., 5.);
        let end = text.pos + vec2(text.galley.size().x - 1., 5.);
        frame(&mut term, pointer(start, true));
        frame(&mut term, vec![Event::PointerMoved(end)]);
        frame(&mut term, pointer(end, false));
        let copied = frame(&mut term, vec![Event::Copy]);
        assert!(copied.platform_output.commands.iter().any(|command| {
            matches!(command, OutputCommand::CopyText(text) if text == "read only output")
        }));
        frame(&mut term, vec![Event::Text("ignored".into())]);
        assert!(term.output.starts_with("read only output") && term.input.is_empty());
        let interrupt = || {
            if cfg!(target_os = "macos") {
                vec![
                    c_key(Modifiers::CTRL, true, false),
                    c_key(Modifiers::CTRL, false, false),
                ]
            } else {
                vec![Event::Copy]
            }
        };
        frame(&mut term, interrupt());
        term.writer
            .as_ref()
            .unwrap()
            .send("echo resumed".into())
            .unwrap();
        assert_still_running(&term, "resumed");

        frame(&mut term, pointer(caret.center(), true));
        frame(&mut term, pointer(caret.center(), false));
        frame(&mut term, vec![Event::Text("draft".into())]);
        assert_eq!(term.input, "draft");
        if cfg!(target_os = "macos") {
            frame(&mut term, vec![Event::Copy]);
            assert_still_running(&term, "resumed");
        }
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(&mut term, vec![key(Key::A, Modifiers::COMMAND)]);
        let copied = frame(&mut term, vec![Event::Copy]);
        assert!(copied.platform_output.commands.iter().any(|command| {
            matches!(command, OutputCommand::CopyText(text) if text == "draft")
        }));
        assert_still_running(&term, "resumed");
        if !cfg!(target_os = "macos") {
            // These platforms use the same shortcut for Copy and interrupt.
            frame(&mut term, vec![key(Key::ArrowRight, Modifiers::NONE)]);
        }
        frame(&mut term, interrupt());
        wait_for(&term, "resumed");
        assert_eq!(term.input, "draft");
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn assert_still_running(term: &Terminal, needle: &str) {
        let deadline = Instant::now() + Duration::from_millis(350);
        while let Ok(line) = term
            .receiver
            .as_ref()
            .unwrap()
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            assert!(!line.contains(needle));
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn interrupt_keeps_shell_state_and_leaves_other_tab_running() {
        let ctx = Context::default();
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let folder = root.path().join("in-subfolder");
        std::fs::create_dir(&folder).unwrap();
        for dir in [&root, &other] {
            assert!(
                crate::tests::git(dir.path())
                    .args(["init", "-q"])
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(folder.join("active.txt"), "test").unwrap();
        let mut a = Terminal::default();
        let mut b = Terminal::default();
        let send =
            |term: &Terminal, line: &str| term.writer.as_ref().unwrap().send(line.into()).unwrap();
        let interrupt = |term: &Terminal| {
            let (child, console) = term.child.as_ref().unwrap();
            console.interrupt(child).unwrap();
        };
        a.start(&ctx, root.path()).unwrap();
        b.start(&ctx, other.path()).unwrap();
        send(&a, "cd in-subfolder");
        send(
            &a,
            if cfg!(windows) {
                "set LX_TOKEN=retained"
            } else {
                "LX_TOKEN=retained"
            },
        );
        for term in [&a, &b] {
            send(term, LONG_COMMAND);
            wait_for(term, "child-ready");
        }
        interrupt(&a);
        send(&a, "git status --short --untracked-files=all");
        send(
            &a,
            if cfg!(windows) {
                "echo %LX_TOKEN%"
            } else {
                "echo $LX_TOKEN"
            },
        );
        let output = wait_for(&a, "retained");
        assert_eq!(output.matches("?? active.txt").count(), 1, "{output:?}");
        // Do not wait between an idle Ctrl+C and the following line.
        // Each echo is a shell builtin, so the shell owns the terminal.
        for i in 0..8 {
            let marker = format!("idle-ok-{i}");
            interrupt(&a);
            send(&a, &format!("echo {marker}"));
            wait_for(&a, &marker);
        }
        send(&b, "echo stopped");
        assert_still_running(&b, "stopped");
        interrupt(&b);
        wait_for(&b, "stopped");
    }

    #[cfg(windows)]
    #[test]
    fn interrupt_stops_a_builtin_without_a_child_process() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("inside")).unwrap();
        let mut term = Terminal::default();
        term.start(&Context::default(), root.path()).unwrap();
        let send = |line: &str| term.writer.as_ref().unwrap().send(line.into()).unwrap();
        send("cd inside");
        send("set LX_TOKEN=retained");
        // FOR and IF run entirely in cmd.exe. Print once from the loop
        // so we know it has started and can't fill the output pipe.
        send("for /l %i in (1,1,1000000000) do @if %i==1 echo builtin-running");
        wait_for(&term, "builtin-running");
        send("echo %CD%-%LX_TOKEN%");
        assert_still_running(&term, "inside-retained");
        let (child, console) = term.child.as_ref().unwrap();
        console.interrupt(child).unwrap();
        wait_for(&term, "inside-retained");
    }

    #[test]
    fn line_shells_keep_separate_working_folders() {
        let ctx = Context::default();
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("folder-one");
        let b = tmp.path().join("folder-two");
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        let mut first = Terminal::default();
        let mut second = Terminal::default();
        first.start(&ctx, &a).unwrap();
        second.start(&ctx, &b).unwrap();
        for (term, expected, other) in [
            (&first, "folder-one", "folder-two"),
            (&second, "folder-two", "folder-one"),
        ] {
            term.writer
                .as_ref()
                .unwrap()
                .send(if cfg!(windows) {
                    "cd".into()
                } else {
                    "pwd".into()
                })
                .unwrap();
            let output = wait_for(term, expected);
            assert!(!output.contains(other));
        }
    }
}
