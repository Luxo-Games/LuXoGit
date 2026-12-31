//! Stable Rust cannot yet pass a job list to Command::spawn. Start inspector
//! Git processes inside their private kill-on-close job in CreateProcessW.
//! Even abrupt shutdown between process creation and return cannot strand Git.
use std::{
    env,
    ffi::OsStr,
    fs::File,
    io::{Error, ErrorKind, PipeReader, Result, pipe},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::ExitStatusExt,
    },
    process::{Command, ExitStatus},
};
use windows::{
    Win32::{
        Foundation::{
            HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        System::{JobObjects::*, Threading::*},
    },
    core::{PCWSTR, PWSTR},
};

pub(super) struct Running {
    pub(super) child: Child,
    job: Option<OwnedHandle>,
}

pub(super) struct Child {
    pub(super) stdout: Option<PipeReader>,
    pub(super) stderr: Option<PipeReader>,
    process: OwnedHandle,
}

impl Child {
    pub(super) fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        let handle = HANDLE(self.process.as_raw_handle());
        // SAFETY: the process handle and the exit code buffer live through both calls.
        unsafe {
            match WaitForSingleObject(handle, 0) {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    GetExitCodeProcess(handle, &mut code)?;
                    Ok(Some(ExitStatus::from_raw(code)))
                }
                _ => Err(Error::last_os_error()),
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Kill the entire tree before joining the pipe readers, even if the
        // launcher exited and another git.exe still owns an output handle.
        drop(self.job.take());
        // SAFETY: this worker owns the process handle until after this wait.
        unsafe { WaitForSingleObject(HANDLE(self.child.process.as_raw_handle()), INFINITE) };
    }
}

// One quoted argument using the Windows CRT rules. A run of backslashes
// doubles only before a quote (including the closing quote).
fn argument(line: &mut Vec<u16>, value: &OsStr) -> Result<()> {
    line.push(b'"' as u16);
    let mut slashes = 0;
    for ch in value.encode_wide() {
        if ch == 0 {
            return Err(Error::new(ErrorKind::InvalidInput, "NUL in Git argument."));
        }
        if ch == b'"' as u16 {
            line.extend(std::iter::repeat_n(b'\\' as u16, slashes + 1));
        }
        line.push(ch);
        slashes = if ch == b'\\' as u16 { slashes + 1 } else { 0 };
    }
    line.extend(std::iter::repeat_n(b'\\' as u16, slashes));
    line.push(b'"' as u16);
    Ok(())
}

// All callers use git::git, which selects the checkout via -C and clears
// inherited repository variables. Build the child environment without
// touching the environment shared by other concurrent Git jobs.
fn environment(cmd: &Command) -> Vec<u16> {
    let mut vars: Vec<_> = env::vars_os().collect();
    for (name, value) in cmd.get_envs() {
        vars.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
        if let Some(value) = value {
            vars.push((name.to_owned(), value.to_owned()));
        }
    }
    vars.sort_by_cached_key(|(name, _)| name.to_ascii_uppercase());
    let mut block = Vec::new();
    for (name, value) in vars {
        block.extend(name.encode_wide());
        block.push(b'=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

pub(super) fn spawn(cmd: &Command, input: Option<PipeReader>, errors: bool) -> Result<Running> {
    launch(cmd, input, errors, PROCESS_CREATION_FLAGS(0))
}

fn launch(
    cmd: &Command,
    input: Option<PipeReader>,
    errors: bool,
    flags: PROCESS_CREATION_FLAGS,
) -> Result<Running> {
    if cmd.get_program() != "git" || cmd.get_current_dir().is_some() {
        return Err(Error::other("Expected an inspector Git command."));
    }
    // Pass an explicit application name. Never search the checkout for Git.
    let path = env::var_os("PATH").unwrap_or_default();
    let exe = env::split_paths(&path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join("git.exe"))
        .find(|path| path.is_file())
        .ok_or_else(|| Error::from(ErrorKind::NotFound))?;
    let mut line = Vec::new();
    argument(&mut line, exe.as_os_str())?;
    for arg in cmd.get_args() {
        line.push(b' ' as u16);
        argument(&mut line, arg)?;
    }
    line.push(0);
    let exe: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
    let env = environment(cmd);
    let null = File::options().read(true).write(true).open("NUL")?;
    let (stdout, out) = pipe()?;
    let (stderr, err) = errors.then(pipe).transpose()?.unzip();
    let stdin = HANDLE(
        input
            .as_ref()
            .map_or_else(|| null.as_raw_handle(), AsRawHandle::as_raw_handle),
    );
    let out_handle = HANDLE(out.as_raw_handle());
    let error = HANDLE(
        err.as_ref()
            .map_or_else(|| null.as_raw_handle(), AsRawHandle::as_raw_handle),
    );
    let handles = [stdin, out_handle, error];
    let handles = &handles[..if error == stdin { 2 } else { 3 }];

    // SAFETY: each returned kernel handle has one owner. The attribute list
    // and all values it references live through CreateProcessW. Only the
    // child-side pipe ends and NUL can be inherited, never the job itself.
    unsafe {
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
        let mut bytes = 0;
        let _ = InitializeProcThreadAttributeList(None, 2, None, &mut bytes);
        if bytes == 0 {
            return Err(Error::last_os_error());
        }
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
        InitializeProcThreadAttributeList(Some(list), 2, None, &mut bytes)?;
        struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
        impl Drop for Attributes {
            fn drop(&mut self) {
                // SAFETY: initialized above, destroyed before storage is freed.
                unsafe { DeleteProcThreadAttributeList(self.0) };
            }
        }
        let _attributes = Attributes(list);
        for (attr, values) in [
            (
                PROC_THREAD_ATTRIBUTE_JOB_LIST,
                std::slice::from_ref(&handle),
            ),
            (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles),
        ] {
            UpdateProcThreadAttribute(
                list,
                0,
                attr as usize,
                Some(values.as_ptr().cast()),
                size_of_val(values),
                None,
                None,
            )?;
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of_val(&startup) as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = stdin;
        startup.StartupInfo.hStdOutput = out_handle;
        startup.StartupInfo.hStdError = error;
        startup.lpAttributeList = list;
        let mut info = PROCESS_INFORMATION::default();
        // Other Command launches can be concurrent. Make only these owned
        // endpoints inheritable, and only around the system call itself.
        for &h in handles {
            SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        }
        let created = CreateProcessW(
            PCWSTR(exe.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | flags,
            Some(env.as_ptr().cast()),
            PCWSTR::null(),
            (&raw const startup).cast(),
            &mut info,
        );
        drop((input, out, err, null));
        created?;
        drop(OwnedHandle::from_raw_handle(info.hThread.0));
        Ok(Running {
            child: Child {
                process: OwnedHandle::from_raw_handle(info.hProcess.0),
                stdout: Some(stdout),
                stderr,
            },
            job: Some(job),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::git;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        os::windows::process::CommandExt,
        process::Stdio,
        sync::atomic::AtomicBool,
    };

    #[test]
    fn inspector_arguments_match_command() -> Result<()> {
        let dir = tempfile::Builder::new()
            .prefix("linked café's copy ")
            .tempdir()?;
        let mut cmd = git(dir.path());
        cmd.args([
            "rev-parse",
            "--sq-quote",
            "",
            "two words",
            "café",
            r#"x\"y"#,
            r#"a\\"b"#,
            r"trailing slash\",
        ]);
        let expected = cmd.output()?;
        assert!(expected.status.success());
        let actual = super::super::run(&mut cmd, &AtomicBool::new(false))?;
        assert_eq!(actual, expected.stdout);
        Ok(())
    }

    #[test]
    fn parent_exit_during_inspector_launch_reaps_suspended_git() -> Result<()> {
        const HELPER: &str = "LUXOGIT_TEST_INSPECTOR_PARENT";
        if env::var_os(HELPER).is_some() {
            let root = env::current_dir()?;
            // The supervisor poisoned the inherited GIT_DIR. A real description
            // read must still use the checkout selected by git::git.
            let repo = crate::Repository::open(&root)?;
            let id = repo.head.as_deref().unwrap();
            assert_eq!(repo.commit_description(id)?, "message");
            // Hold the launcher's first thread at the earliest observable
            // point. Nothing can run, including a helper that cleans itself up.
            let mut cmd = git(&root);
            cmd.args([
                "log",
                "-1",
                "--no-patch",
                "--format=%b",
                "--end-of-options",
                id,
                "--",
            ]);
            let running = launch(&cmd, None, false, CREATE_SUSPENDED)?;
            // SAFETY: running retains this process until abrupt termination.
            let pid = unsafe { GetProcessId(HANDLE(running.child.process.as_raw_handle())) };
            println!("\ninspector={pid}");
            std::io::stdout().flush()?;
            std::io::stdin().read_exact(&mut [0])?;
            std::process::exit(0); // Deliberately skip Running::drop.
        }

        let dir = tempfile::Builder::new()
            .prefix("inspector café ")
            .tempdir()?;
        assert!(git(dir.path()).args(["init", "-q"]).status()?.success());
        assert!(
            git(dir.path())
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgSign=false",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "subject",
                    "-m",
                    "message",
                ])
                .status()?
                .success()
        );
        let mut parent = Command::new(env::current_exe()?)
            .args(["--exact", "inspect::read::win::tests::parent_exit_during_inspector_launch_reaps_suspended_git", "--nocapture"])
            .creation_flags(CREATE_NO_WINDOW.0)
            .current_dir(dir.path())
            .env(HELPER, "1")
            .env("git_dir", dir.path().join("missing"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut output = BufReader::new(parent.stdout.take().unwrap());
        let pid = output
            .by_ref()
            .lines()
            .map_while(Result::ok)
            .find_map(|line| line.strip_prefix("inspector=")?.parse::<u32>().ok())
            .expect("test parent did not report a Git process");
        // SAFETY: acquire a stable handle while the helper still owns the
        // live child. Only terminate this test child if the assertion fails.
        unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid)?;
            let _child = OwnedHandle::from_raw_handle(handle.0);
            parent.stdin.take().unwrap().write_all(b"x")?;
            assert!(parent.wait()?.success());
            let state = WaitForSingleObject(handle, 5000);
            if state == WAIT_TIMEOUT {
                TerminateProcess(handle, 1)?;
            }
            assert_eq!(state, WAIT_OBJECT_0, "orphaned Git process");
        }
        let mut tail = Vec::new();
        output.read_to_end(&mut tail)?;
        Ok(())
    }
}
