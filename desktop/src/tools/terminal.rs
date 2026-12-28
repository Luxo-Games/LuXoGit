//! One local line-oriented shell per open worktree. No shell is started
//! until the user opens its panel. Keep output in memory only.
use super::*;
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
};

#[derive(Default)]
pub(super) struct Terminal {
    open: bool,
    input: String,
    output: String,
    child: Option<Child>,
    receiver: Option<Receiver<String>>,
    writer: Option<SyncSender<String>>,
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(mut shell) = self.child.take() {
            let _ = shell.kill();
            let _ = shell.wait();
        }
    }
}

impl Terminal {
    fn start(&mut self, ctx: &Context, root: &Path) -> io::Result<()> {
        #[cfg(windows)]
        let mut shell = {
            use std::os::windows::process::CommandExt;
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/d", "/q", "/K", "chcp 65001 >nul"])
                .creation_flags(0x08000000);
            cmd
        };
        #[cfg(not(windows))]
        let mut shell = Command::new("/bin/sh");
        let mut child = shell
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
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
        self.child = Some(child);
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
        if let Some(child) = &mut self.child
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
            ui.add(Label::new(format!("{}    ·    F5 to refresh Git", root.display())).truncate());
        });
        if !self.open {
            return;
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            self.command_row(ui);
            ui.vertical(|ui| {
                ScrollArea::both()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .min_scrolled_height(0.)
                    .show(ui, |ui| {
                        ui.add(
                            Label::new(RichText::new(&self.output).monospace().size(12.))
                                .extend()
                                .selectable(true),
                        );
                    });
            });
        });
    }

    fn command_row(&mut self, ui: &mut Ui) {
        if let Some(writer) = &self.writer {
            let edit = ui.add(
                TextEdit::singleline(&mut self.input)
                    .font(TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .hint_text("Run a shell command · Enter"),
            );
            if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                if writer.try_send(self.input.clone()).is_ok() {
                    self.output.push_str(&format!("> {}\n", self.input));
                    self.input.clear();
                } else {
                    self.output
                        .push_str("Shell input is busy. Your command is still in the input box.\n");
                }
                edit.request_focus();
            }
        } else if ui.button("Restart shell").clicked() {
            self.output.clear();
        }
    }
}

impl Workbench {
    pub fn has_terminal_session(&self) -> bool {
        self.terminals
            .values()
            .any(|term| term.child.is_some() || !term.input.is_empty())
    }

    pub fn terminal_open(&self, s: &Session) -> bool {
        self.terminals.get(&s.repo.root).is_some_and(|t| t.open)
    }
    pub fn toggle_terminal(&mut self, s: &Session) {
        let terminal = self.terminals.entry(s.repo.root.clone()).or_default();
        terminal.open = !terminal.open;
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
            let mut output = String::new();
            while !output.contains(expected) {
                output.push_str(
                    &term
                        .receiver
                        .as_ref()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(8))
                        .unwrap(),
                );
            }
            assert!(!output.contains(other));
        }
    }
}
