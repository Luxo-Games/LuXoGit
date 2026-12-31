use rustix::{fd::OwnedFd, process, pty, termios::tcgetpgrp};
#[cfg(target_os = "linux")]
use std::io::Write;
use std::{
    fs::File,
    io,
    os::unix::process::CommandExt,
    process::{Child, Command},
};

pub(super) struct Console {
    master: File,
}

#[cfg(target_os = "linux")]
fn open_terminal() -> io::Result<(OwnedFd, OwnedFd)> {
    use pty::OpenptFlags;
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
    let master = pty::openpt(flags)?;
    pty::grantpt(&master)?;
    pty::unlockpt(&master)?;
    let tty = pty::ioctl_tiocgptpeer(&master, flags)?;
    Ok((master, tty))
}

#[cfg(target_os = "macos")]
fn open_terminal() -> io::Result<(OwnedFd, OwnedFd)> {
    use rustix::fs::{Mode, OFlags, open};
    // Open Darwin's PTY multiplexer directly so CLOEXEC is atomic.
    // Darwin uses the peer device name instead of Linux's TIOCGPTPEER.
    let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
    let master = open("/dev/ptmx", flags, Mode::empty())?;
    pty::grantpt(&master)?;
    pty::unlockpt(&master)?;
    let name = pty::ptsname(&master, Vec::new())?;
    let tty = open(name.as_c_str(), flags, Mode::empty())?;
    Ok((master, tty))
}

impl Console {
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Self)> {
        let (master, tty) = open_terminal()?;
        // Apple's Bash 3.2 initializes job control from descriptor 2.
        // Let it keep that terminal open and read stderr from the master.
        // Input and stdout stay on pipes, avoiding readline and input echo.
        #[cfg(target_os = "macos")]
        let errors = {
            cmd.stderr(tty.try_clone()?);
            master.try_clone()?
        };
        let console = Self {
            master: master.into(),
        };
        // Give each shell its own controlling tty and foreground group.
        #[cfg(target_os = "macos")]
        cmd.args(["--noprofile", "--norc", "--noediting"])
            .env_remove("BASH_ENV")
            .env("BASH_SILENCE_DEPRECATION_WARNING", "1");
        #[cfg(target_os = "linux")]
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
        #[cfg(target_os = "macos")]
        {
            let mut child = cmd.spawn()?;
            child.stderr = Some(errors.into());
            Ok((child, console))
        }
        #[cfg(target_os = "linux")]
        Ok((cmd.spawn()?, console))
    }

    pub fn interrupt(&self, shell: &Child) -> io::Result<()> {
        // setsid made sh its own group leader. Interrupting sh while it
        // reads the pipe can discard the next command. Only send SIGINT
        // once job control has handed the terminal to a foreground job.
        match tcgetpgrp(&self.master) {
            Ok(group) if group == process::Pid::from_child(shell) => Ok(()),
            Err(rustix::io::Errno::OPNOTSUPP) => Ok(()), // No foreground group yet.
            #[cfg(target_os = "linux")]
            Ok(_) => (&self.master).write_all(b"\x03"),
            #[cfg(target_os = "macos")]
            Ok(_) => self.signal_foreground(process::Signal::INT),
            Err(error) => Err(error.into()),
        }
    }

    #[cfg(target_os = "macos")]
    fn signal_foreground(&self, signal: process::Signal) -> io::Result<()> {
        use rustix::ioctl::{self, IntegerSetter, Opcode, opcode};
        // Darwin <sys/ttycom.h>. Let the kernel select this PTY's current
        // group, so a stale process ID cannot signal another session.
        const TIOCSIG: Opcode = opcode::none(b't', 95);
        // SAFETY: Darwin's TIOCSIG on a PTY master takes the signal number
        // as an integer argument and accesses no userspace memory.
        unsafe {
            let request = IntegerSetter::<TIOCSIG>::new_usize(signal.as_raw() as usize);
            ioctl::ioctl(&self.master, request)?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
impl Drop for Console {
    fn drop(&mut self) {
        // Notify the foreground job before Terminal terminates the shell.
        // The stderr reader still owns a copy of the master.
        let _ = self.signal_foreground(process::Signal::HUP);
    }
}
