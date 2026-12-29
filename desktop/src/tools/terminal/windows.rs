//! Each cmd.exe owns a private, hidden console. Ctrl+C is a console-wide
//! event, so send it from a short-lived process that joins just that console.
//! Never detach LuXoGit from a console inherited from its own launcher.
use std::{
    io::{self, Read, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command, Stdio},
};
use windows::Win32::{
    Foundation::{DuplicateHandle, HANDLE},
    System::{
        Console::{
            AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent,
            SetConsoleCtrlHandler,
        },
        JobObjects::*,
        Threading::{
            CREATE_NO_WINDOW, GetCurrentProcess, GetProcessId, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};

pub(crate) const INTERRUPT: &str = "--terminal-interrupt";

pub(crate) fn interrupt_console() -> io::Result<()> {
    let mut bytes = [0; size_of::<usize>()];
    io::stdin().read_exact(&mut bytes)?;
    let handle = HANDLE(usize::from_le_bytes(bytes) as _);
    if handle.is_invalid() {
        return Err(io::Error::other("Missing shell handle."));
    }
    // SAFETY: this helper runs in isolation. Attach resets its control
    // handlers, so install the ignore flag only after joining the console.
    unsafe {
        let pid = GetProcessId(handle);
        if pid == 0 {
            return Err(io::Error::last_os_error());
        }
        let _ = FreeConsole();
        AttachConsole(pid)?;
        SetConsoleCtrlHandler(None, true)?;
        GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0)?;
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn console_helper() {
    // The Rust test harness supplies its own main.
    match std::env::var("LUXOGIT_TEST_HELPER").as_deref() {
        Ok(INTERRUPT) => interrupt_console().unwrap(),
        // Wait inside a real child of cmd.exe. Signal readiness only once
        // it has started, without a cold PowerShell startup on CI.
        Ok("wait") => {
            println!("child-ready");
            io::stdout().flush().unwrap();
            std::thread::sleep(std::time::Duration::from_secs(40));
        }
        _ => {}
    }
}

pub(super) struct Console {
    // Keep the kill-on-close job alive as long as this tab owns the shell.
    _job: OwnedHandle,
}

impl Console {
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Self)> {
        // Closing the tab must also stop a command that's still running.
        // SAFETY: the unnamed job is owned exactly once. The limit buffer
        // remains alive for the call and both handles outlive assignment.
        let job = unsafe {
            let handle = CreateJobObjectW(None, None)?;
            let job = OwnedHandle::from_raw_handle(handle.0);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            job
        };
        let mut child = cmd
            .args(["/d", "/q", "/K", "chcp 65001 >nul"])
            // egui draws the only prompt and echoes each submitted line.
            .env("PROMPT", "$+")
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()?;
        if let Err(error) = unsafe {
            AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child.as_raw_handle()))
        } {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error.into());
        }
        Ok((child, Self { _job: job }))
    }

    pub fn interrupt(&self, child: &Child) -> io::Result<()> {
        // A running FOR loop and an idle prompt can have the same job
        // process count. Let cmd.exe handle Ctrl+C in its private console.
        let mut relay = Command::new(std::env::current_exe()?);
        #[cfg(not(test))]
        relay.arg(INTERRUPT);
        #[cfg(test)]
        relay
            .args(["--exact", "tools::terminal::windows::console_helper"])
            .env("LUXOGIT_TEST_HELPER", INTERRUPT);
        let mut relay = relay
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // Give the helper a query-only reference to *this* child. It never
        // accepts a process ID on the command line or from the environment.
        // SAFETY: both Child handles are live. The copy belongs to the
        // short-lived helper and is released when it exits.
        let mut handle = HANDLE::default();
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                HANDLE(child.as_raw_handle()),
                HANDLE(relay.as_raw_handle()),
                &mut handle,
                PROCESS_QUERY_LIMITED_INFORMATION.0,
                false,
                Default::default(),
            )?;
        }
        relay
            .stdin
            .take()
            .unwrap()
            .write_all(&(handle.0 as usize).to_le_bytes())?;
        if relay.wait()?.success() {
            Ok(())
        } else {
            Err(io::Error::other("Could not signal this shell's console."))
        }
    }
}
