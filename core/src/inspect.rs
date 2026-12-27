use crate::{
    Commit, Repository,
    git::{git, run},
};
use std::{
    io::{Error, Read, Result},
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Debug, Clone)]
pub struct Change {
    pub status: char,
    pub path: PathBuf,
    pub from: Option<PathBuf>,
}

fn path(bytes: &[u8]) -> Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        Ok(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        Ok(PathBuf::from(std::str::from_utf8(bytes).map_err(|_| {
            Error::other("A filename cannot be represented on this platform.")
        })?))
    }
}

impl Repository {
    fn comparison(&self, commit: &Commit, parent: usize) -> Result<Command> {
        let mut cmd = git(&self.root);
        cmd.args([
            "diff-tree",
            "-r",
            "--no-commit-id",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--ignore-submodules=none",
            "-M",
        ]);
        if commit.parents.is_empty() && parent == 0 {
            cmd.arg("--root");
        } else {
            cmd.arg(
                commit
                    .parents
                    .get(parent)
                    .ok_or_else(|| Error::other("Missing parent."))?,
            );
        }
        cmd.arg(&commit.id);
        Ok(cmd)
    }

    pub fn changes(&self, commit: &Commit, parent: usize) -> Result<Vec<Change>> {
        let bytes = run(self
            .comparison(commit, parent)?
            .args(["--name-status", "-z", "--"]))?;
        let mut fields = bytes.split(|&b| b == 0);
        let mut changes = vec![];
        while let Some(status) = fields.next() {
            let Some(&status) = status.first() else { break };
            let mut next = || {
                path(
                    fields
                        .next()
                        .ok_or_else(|| Error::other("Incomplete file record."))?,
                )
            };
            let from = matches!(status, b'R' | b'C').then(&mut next).transpose()?;
            changes.push(Change {
                status: char::from(status),
                path: next()?,
                from,
            });
        }
        Ok(changes)
    }

    pub fn patch(&self, commit: &Commit, parent: usize, file: &Change) -> Result<String> {
        const LIMIT: u64 = 512 * 1024;
        let mut cmd = self.comparison(commit, parent)?;
        cmd.args(["-p", "--"]).args(&file.from).arg(&file.path);
        let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let mut data = vec![];
        let read = child
            .stdout
            .take()
            .unwrap()
            .take(LIMIT + 1)
            .read_to_end(&mut data);
        if read.is_err() || data.len() as u64 > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            read?;
            return Err(Error::other(
                "This patch exceeds the 512 KiB preview limit.",
            ));
        }
        if !child.wait()?.success() {
            return Err(Error::other(
                "Git could not read this patch. Try refreshing the repository.",
            ));
        }
        Ok(String::from_utf8_lossy(&data).into_owned())
    }
}
