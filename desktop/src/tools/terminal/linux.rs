use rustix::{
    process,
    pty::{self, OpenptFlags},
    termios::tcgetpgrp,
};
use std::{
    fs::File,
    io::{self, Write},
    os::unix::process::CommandExt,
    process::{Child, Command},
};

pub(super) struct Console(File);

impl Console {
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Self)> {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        let master = pty::openpt(flags)?;
        pty::grantpt(&master)?;
        pty::unlockpt(&master)?;
        let tty = pty::ioctl_tiocgptpeer(&master, flags)?;
        // Keep the line protocol on pipes. Give sh its own controlling tty
        // for job control only, so the kernel targets the foreground group.
        // Bash's readline would echo piped commands a second time.
        if std::fs::canonicalize(cmd.get_program()).is_ok_and(|p| p.ends_with("bash")) {
            cmd.arg("--noediting");
        }
        cmd.arg("-im")
            .env_remove("ENV")
            .env("HISTFILE", "/dev/null")
            .env("PS1", "")
            .env("PS2", "");
        // SAFETY: the post-fork closure only issues setsid and ioctl. tty
        // belongs to the closure and is closed at exec.
        unsafe {
            cmd.pre_exec(move || {
                process::setsid()?;
                process::ioctl_tiocsctty(&tty)?;
                Ok(())
            });
        }
        Ok((cmd.spawn()?, Self(master.into())))
    }

    pub fn interrupt(&self, shell: &Child) -> io::Result<()> {
        // setsid made sh its own group leader. Interrupting sh while it
        // reads the pipe can discard the next command. Only send VINTR
        // once job control has handed the terminal to a foreground job.
        match tcgetpgrp(&self.0) {
            Ok(group) if group == process::Pid::from_child(shell) => Ok(()),
            Err(rustix::io::Errno::OPNOTSUPP) => Ok(()), // No foreground group yet.
            Ok(_) => (&self.0).write_all(b"\x03"),
            Err(error) => Err(error.into()),
        }
    }
}
