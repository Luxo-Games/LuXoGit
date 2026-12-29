use super::diagnostic;
use std::{
    io::{self, Error, Read, Result},
    process::{Child, Command, Stdio},
    thread,
};

const STDERR_LIMIT: u64 = 16 * 1024;

// Keep the initial Git diagnostic, then drain any remaining warnings so
// a full stderr pipe cannot block the producer before it writes stdout.
fn diagnostics(mut stderr: impl Read) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    stderr.by_ref().take(STDERR_LIMIT).read_to_end(&mut bytes)?;
    if io::copy(&mut stderr, &mut io::sink())? != 0 {
        bytes.extend_from_slice(b"\n...");
    }
    Ok(bytes)
}

pub(crate) fn run_bounded(
    cmd: &mut Command,
    limit: u64,
    too_large: &'static str,
) -> Result<Vec<u8>> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(crate::dependency::launch_error)?;
    collect(&mut child, limit, too_large)
}

fn collect(child: &mut Child, limit: u64, too_large: &'static str) -> Result<Vec<u8>> {
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    thread::scope(|scope| {
        let result = thread::Builder::new()
            .spawn_scoped(scope, move || diagnostics(stderr))
            .and_then(|errors| {
                let bytes = limited_bytes(stdout, limit, too_large)?;
                let status = child.wait()?;
                let stderr = errors
                    .join()
                    .map_err(|_| Error::other("Could not read the Git diagnostic."))??;
                if !status.success() {
                    return Err(diagnostic(&stderr));
                }
                Ok(bytes)
            });
        // On overflow or a reader failure, stop Git before the scope joins
        // the stderr reader. It may still be waiting for Git to close its pipe.
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    })
}

fn limited_bytes(stdout: impl Read, limit: u64, too_large: &'static str) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    stdout.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(Error::other(too_large));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, io::Write};

    #[test]
    fn reads_only_one_byte_past_the_limit() {
        let mut input = io::Cursor::new([0; 4096]);
        assert!(limited_bytes(&mut input, 1024, "too large").is_err());
        assert_eq!(input.position(), 1025);
    }

    #[test]
    fn stops_and_reaps_the_producer_while_draining_bounded_diagnostics() {
        const MODE: &str = "LUXOGIT_TEST_OUTPUT_MODE";
        const CHILD_ARGS: [&str; 3] = [
            "--exact",
            "git::output::tests::stops_and_reaps_the_producer_while_draining_bounded_diagnostics",
            "--nocapture",
        ];
        if let Ok(mode @ ("overflow" | "fail")) = env::var(MODE).as_deref()
            && env::args_os().skip(1).eq(CHILD_ARGS)
        {
            // Write more than a pipe can hold before sending any patch data.
            let mut err = io::stderr().lock();
            err.write_all(b"fatal: cannot read patch\n").unwrap();
            io::copy(&mut io::repeat(b'e').take(1024 * 1024), &mut err).unwrap();
            if mode == "fail" {
                std::process::exit(1);
            }
            let mut data = io::repeat(b'x').take(64 * 1024 * 1024);
            io::copy(&mut data, &mut io::stdout().lock()).unwrap();
            std::process::exit(0);
        }

        for mode in ["overflow", "fail"] {
            let mut child = Command::new(env::current_exe().unwrap())
                .args(CHILD_ARGS)
                .env(MODE, mode)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let error = collect(&mut child, 64 * 1024, "too large")
                .unwrap_err()
                .to_string();
            let status = child.try_wait().unwrap().expect("producer still running");
            if mode == "overflow" {
                assert_eq!(error, "too large");
                assert!(!status.success(), "producer sent all 64 MiB");
            } else {
                assert_eq!(status.code(), Some(1));
                assert!(error.starts_with("fatal: cannot read patch"));
                assert!(error.ends_with("..."));
                assert!(error.len() <= STDERR_LIMIT as usize + 4);
            }
        }
    }
}
