use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Error, Read, Result, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{Arc, atomic::AtomicBool},
    thread::{self, JoinHandle},
};

mod output;
pub(super) use output::run_bounded;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RefKind {
    Local,
    Remote,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    pub name: String,
    pub kind: RefKind,
    pub tip: String,
    pub upstream: Option<String>,
}

impl Ref {
    pub fn short(&self) -> &str {
        self.name.splitn(3, '/').nth(2).unwrap_or(&self.name)
    }
}

#[derive(Debug)]
pub struct Repository {
    pub root: PathBuf,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub refs: Vec<Ref>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub authored: String,
    pub committer: String,
    pub committed: String,
    pub subject: String,
}

// Git and its standalone credential helper must not inherit a checkout
// selected by the process that launched LuXoGit.
pub(super) fn git_process(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

pub(super) fn git(dir: &Path) -> Command {
    #[cfg(target_os = "macos")]
    let mut cmd = crate::dependency::macos::git_command();
    #[cfg(not(target_os = "macos"))]
    let mut cmd = git_process("git");
    // Keep every preview, ancestry walk and write on the same stored graph.
    // --no-replace-objects alone still honors legacy info/grafts.
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env(
            "GIT_GRAFT_FILE",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args([
            "--no-pager",
            "--no-optional-locks",
            "--no-lazy-fetch",
            "--no-replace-objects",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "advice.graftFileDeprecated=false",
        ])
        .arg("-C")
        .arg(dir)
        .stdin(Stdio::null());
    cmd
}

pub(super) fn diagnostic(stderr: &[u8]) -> Error {
    if crate::dependency::unsupported_git(stderr) {
        return Error::other(crate::dependency::OLD_GIT);
    }
    let msg = String::from_utf8_lossy(stderr);
    if msg.trim().is_empty() {
        Error::other("Git could not read this history.")
    } else {
        Error::other(msg.trim().to_owned())
    }
}

pub(super) fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let out = cmd.output().map_err(crate::dependency::launch_error)?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(diagnostic(&out.stderr))
    }
}

pub(super) fn lookup(dir: &Path, args: &[&str]) -> Result<Option<String>> {
    let out = git(dir)
        .args(args)
        .output()
        .map_err(crate::dependency::launch_error)?;
    match out.status.code() {
        Some(0) => Ok(Some(
            String::from_utf8_lossy(&out.stdout).trim_end().to_owned(),
        )),
        Some(1) => Ok(None),
        _ => Err(diagnostic(&out.stderr)),
    }
}

impl Repository {
    pub fn open(dir: &Path) -> Result<Self> {
        Self::open_with_root(dir, |_| {})
    }

    /// Report the discovered checkout before reading HEAD or any references.
    /// Observers can establish whether their watch covers the entire snapshot.
    pub fn open_with_root(dir: &Path, discovered: impl FnOnce(&Path)) -> Result<Self> {
        let path = run(git(dir).args(["rev-parse", "--show-toplevel"]))?;
        let path = path.strip_suffix(b"\n").unwrap_or(&path);
        #[cfg(unix)]
        let root = {
            use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
            PathBuf::from(OsStr::from_bytes(path))
        };
        #[cfg(not(unix))]
        let root = PathBuf::from(
            std::str::from_utf8(path)
                .map_err(Error::other)?
                .trim_end_matches('\r'),
        );
        discovered(&root);
        // Reading thousands of loose refs is expensive on Windows. The two
        // disjoint namespaces and HEAD can be read independently. Join all
        // three before pinning the tips for the single topological walk.
        let list = |names: &[&str]| {
            run(git(&root).args([
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(objecttype)%00%(*objectname)%00%(*objecttype)%00%(upstream)%00%(symref)",
        ]).args(names))
        };
        let (branch, head, local, other) = thread::scope(|scope| -> Result<_> {
            let local = scope.spawn(|| list(&["refs/heads"]));
            let other = scope.spawn(|| list(&["refs/remotes", "refs/tags"]));
            let branch = lookup(&root, &["symbolic-ref", "-q", "HEAD"])?;
            let head = lookup(&root, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])?;
            let stopped = |_| Error::other("Reference reader stopped.");
            Ok((
                branch,
                head,
                local.join().map_err(stopped)??,
                other.join().map_err(stopped)??,
            ))
        })?;
        let mut refs = vec![];
        let local = String::from_utf8_lossy(&local);
        let other = String::from_utf8_lossy(&other);
        for line in local.lines().chain(other.lines()) {
            let fields: Vec<_> = line.split('\0').collect();
            let [name, id, kind, peeled, peeled_kind, upstream, symref] = fields[..] else {
                return Err(Error::other("Unexpected Git reference record."));
            };
            if !symref.is_empty() {
                continue; // e.g. origin/HEAD aliases origin/main
            }
            let tip = match (kind, peeled_kind) {
                ("commit", _) => id,
                ("tag", "commit") => peeled,
                _ => continue,
            };
            let kind = if name.starts_with("refs/heads/") {
                RefKind::Local
            } else if name.starts_with("refs/remotes/") {
                RefKind::Remote
            } else {
                RefKind::Tag
            };
            refs.push(Ref {
                name: name.into(),
                tip: tip.into(),
                kind,
                upstream: (!upstream.is_empty()).then(|| upstream.into()),
            });
        }
        refs.sort_by_key(|r| (r.kind, Some(&r.name) != branch.as_ref()));
        Ok(Self {
            root,
            head,
            branch,
            refs,
        })
    }

    /// Pin the tips observed at open time, including an otherwise unreachable
    /// detached HEAD. A single walk keeps page order stable across ref changes.
    pub fn history(&self) -> Result<History> {
        self.history_for(None)
    }

    /// The scope is a full local branch name from this snapshot. Pin its
    /// observed commit just like the unfiltered history walk.
    pub fn history_for(&self, scope: Option<&str>) -> Result<History> {
        self.graph_history(scope, &[])
    }

    /// Keep a stash's base reachable even after its original branch was
    /// deleted. Never walk the stash's index or untracked-file snapshots.
    pub fn graph_history(
        &self,
        scope: Option<&str>,
        stashes: &[crate::stash::Entry],
    ) -> Result<History> {
        let tips = self.graph_tips(scope, stashes)?;
        if tips.0.is_empty() {
            return Ok(History { stream: None, tips });
        }
        let mut child = self
            .history_command(&Default::default())?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stderr = child.stderr.take().unwrap();
        let errors = thread::spawn(move || {
            let mut buf = vec![];
            stderr.read_to_end(&mut buf).map(|_| buf)
        });
        let reader = BufReader::new(child.stdout.take().unwrap());
        let mut stream = Stream {
            child,
            reader,
            errors: Some(errors),
        };
        stream.child.stdin.take().unwrap().write_all(&tips.0)?;
        Ok(History {
            stream: Some(stream),
            tips,
        })
    }

    fn graph_tips(
        &self,
        scope: Option<&str>,
        stashes: &[crate::stash::Entry],
    ) -> Result<GraphTips> {
        let mut tips = Vec::new();
        if let Some(name) = scope {
            let branch = self
                .refs
                .iter()
                .find(|r| r.kind == RefKind::Local && r.name == name)
                .ok_or_else(|| Error::other("Choose a local branch from the current history."))?;
            writeln!(tips, "{}", branch.tip)?;
        } else {
            let mut seen = HashSet::new();
            for tip in self
                .head
                .iter()
                .map(String::as_str)
                .chain(self.refs.iter().map(|r| r.tip.as_str()))
                .chain(stashes.iter().map(|s| s.base()))
            {
                if seen.insert(tip) {
                    writeln!(tips, "{tip}")?;
                }
            }
        }
        Ok(GraphTips(tips.into()))
    }

    fn history_command(&self, filter: &crate::explore::Filters) -> Result<Command> {
        let mut command = git(&self.root);
        command.arg("log");
        // Find filters match the specified path even with log.follow set.
        // The separate File history walk explicitly follows renames.
        if filter.path.is_some() {
            command.arg("--no-follow");
        }
        filter.configure(&mut command)?;
        command
            .args([
                "--topo-order",
                "--stdin",
                "-z",
                "--no-color",
                "--no-decorate",
                "--no-notes",
                "--no-show-signature",
                "--encoding=UTF-8",
                "--format=%H%x00%P%x00%an%x00%aI%x00%cn%x00%cI%x00%s",
                "--",
            ])
            .args(&filter.path);
        Ok(command)
    }
}

impl Repository {
    /// Stream matches without materializing another graph. Report empty pages
    /// too so a dismissed or superseded search stops even on a rare query.
    pub fn search_history(
        &self,
        scope: Option<&str>,
        text: &str,
        emit: impl FnMut(Vec<Commit>) -> bool,
    ) -> Result<()> {
        self.search_filtered(scope, text, &Default::default(), emit)
    }

    pub fn search_filtered(
        &self,
        scope: Option<&str>,
        text: &str,
        filter: &crate::explore::Filters,
        emit: impl FnMut(Vec<Commit>) -> bool,
    ) -> Result<()> {
        let stashes = if scope.is_none() {
            self.stashes()?
        } else {
            Vec::new()
        };
        self.search_graph(self.graph_tips(scope, &stashes)?, text, filter, emit)
    }

    /// Reuse the displayed walk's exact tips, including stash bases on
    /// unloaded pages. Do not reread the stash reflog on each keystroke.
    pub fn search_graph(
        &self,
        graph: GraphTips,
        text: &str,
        filter: &crate::explore::Filters,
        emit: impl FnMut(Vec<Commit>) -> bool,
    ) -> Result<()> {
        self.search_graph_cancellable(graph, text, filter, &AtomicBool::new(false), emit)
    }

    /// Cancel even if a filtered Git walk hasn't produced a single record.
    pub fn search_graph_cancellable(
        &self,
        graph: GraphTips,
        text: &str,
        filter: &crate::explore::Filters,
        cancel: &AtomicBool,
        mut emit: impl FnMut(Vec<Commit>) -> bool,
    ) -> Result<()> {
        use crate::inspect::read;

        read::active(cancel)?;
        let command = self.history_command(filter)?;
        if graph.0.is_empty() {
            emit(Vec::new());
            return Ok(());
        }
        let query = text.trim().to_lowercase();
        let tips: HashSet<_> = self
            .refs
            .iter()
            .filter(|r| r.short().to_lowercase().contains(&query))
            .map(|r| r.tip.as_str())
            .collect();
        let mut incomplete = None;
        let last = read::stream(command, cancel, |mut input, reader| {
            input.write_all(&graph.0)?;
            drop(input);
            loop {
                let mut page = History::read_page(reader, 512)?;
                read::active(cancel)?;
                let last = page.len() < 512;
                page.retain(|row| {
                    row.id.contains(&query)
                        || tips.contains(row.id.as_str())
                        || row.subject.to_lowercase().contains(&query)
                        || row.author.to_lowercase().contains(&query)
                });
                // -G with --root can match unchanged text at a shallow
                // boundary. Verify only apparent roots, before emitting any
                // hits, and keep genuine matches elsewhere in the walk.
                if !filter.patch.is_empty() {
                    for i in (0..page.len()).rev() {
                        let row = &page[i];
                        if row.parents.is_empty()
                            && let Some(reason) =
                                crate::changes::root_blocker(&self.root, &row.id, |cmd| {
                                    read::run(cmd, cancel)
                                })?
                        {
                            incomplete =
                                Some(format!("Patch search skipped {}. {reason}", &row.id[..8]));
                            page.remove(i);
                        }
                    }
                }
                if last {
                    return Ok(Some(page));
                }
                if !emit(page) {
                    return Ok(None);
                }
            }
        })?;
        if let Some(page) = last {
            emit(page);
            if let Some(reason) = incomplete {
                return Err(Error::other(reason));
            }
        }
        Ok(())
    }
}

struct Stream {
    child: Child,
    reader: BufReader<ChildStdout>,
    errors: Option<JoinHandle<Result<Vec<u8>>>>,
}

/// Pinned log input shared by the graph and its filtered searches.
#[derive(Clone, Default)]
pub struct GraphTips(Arc<[u8]>);

pub struct History {
    stream: Option<Stream>,
    tips: GraphTips,
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl History {
    pub fn tips(&self) -> GraphTips {
        self.tips.clone()
    }

    pub fn next_page(&mut self, limit: usize) -> Result<Vec<Commit>> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok(Vec::new());
        };
        let commits = Self::read_page(&mut stream.reader, limit)?;
        if commits.len() < limit {
            let mut stream = self.stream.take().unwrap();
            let status = stream.child.wait()?;
            if !status.success() {
                return Err(diagnostic(&stream.errors.take().unwrap().join().unwrap()?));
            }
        }
        Ok(commits)
    }

    fn read_page(reader: &mut (impl BufRead + ?Sized), limit: usize) -> Result<Vec<Commit>> {
        let mut commits = vec![];
        let mut buf = Vec::new();
        for _ in 0..limit {
            let mut fields = [const { String::new() }; 7];
            for (i, field) in fields.iter_mut().enumerate() {
                buf.clear();
                let n = reader.read_until(0, &mut buf)?;
                if n == 0 && i == 0 {
                    return Ok(commits);
                }
                if buf.pop() != Some(0) {
                    return Err(Error::other("Incomplete Git log record."));
                }
                *field = String::from_utf8_lossy(&buf).into_owned();
            }
            let [id, parents, author, authored, committer, committed, subject] = fields;
            // Most commits have one parent. Move the parsed ID directly
            // into a one-element allocation instead of cloning it into a
            // growing Vec with spare capacity on every row.
            let parents = if parents.is_empty() {
                vec![]
            } else if parents.contains(' ') {
                parents
                    .split_ascii_whitespace()
                    .map(str::to_owned)
                    .collect()
            } else {
                vec![parents]
            };
            if !matches!(id.len(), 40 | 64)
                || std::iter::once(&id)
                    .chain(&parents)
                    .any(|oid| oid.len() != id.len() || !oid.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err(Error::other("Invalid object ID in Git history."));
            }
            commits.push(Commit {
                id,
                parents,
                author,
                authored,
                committer,
                committed,
                subject,
            });
        }
        Ok(commits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::ErrorKind,
        sync::{atomic::Ordering, mpsc},
        time::Duration,
    };

    #[test]
    fn cancellation_reaps_a_filtered_log_stalled_before_its_first_page() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        assert!(
            git(root)
                .args(["init", "-q", "-b", "main"])
                .status()?
                .success()
        );
        let repo = Repository::open(root)?;
        let command = repo.history_command(&crate::explore::Filters {
            patch: "no matches".into(),
            ..Default::default()
        })?;
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (ready, input) = mpsc::channel();
        let (send, done) = mpsc::channel();
        let worker = thread::spawn(move || {
            let result = crate::inspect::read::stream(command, &flag, |writer, stdout| {
                // Git log --stdin cannot start the walk until we release the
                // input pipe. Exercise the same blocked page read as Find.
                ready.send(writer).unwrap();
                History::read_page(stdout, 512).map(Some)
            });
            send.send(result).unwrap();
        });
        let timeout = Duration::from_secs(8);
        let mut writer = input.recv_timeout(timeout).unwrap();
        assert!(matches!(
            done.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        cancel.store(true, Ordering::Relaxed);
        let result = done.recv_timeout(timeout);
        let stopped = writer.write_all(b"HEAD\n").is_err();
        drop(writer);
        worker.join().unwrap();
        assert_eq!(result.unwrap().unwrap_err().kind(), ErrorKind::Interrupted);
        assert!(stopped, "a Git process still owns the input pipe");
        Ok(())
    }

    #[test]
    fn active_search_reports_git_errors_before_emitting_the_final_page() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        assert!(
            git(root)
                .args(["init", "-q", "-b", "main"])
                .status()?
                .success()
        );
        let repo = Repository::open(root)?;
        let tips = GraphTips(Arc::from(&b"refs/heads/absent\n"[..]));
        let error = repo
            .search_graph(tips, "", &Default::default(), |_| {
                panic!("published the last page of a failed search")
            })
            .unwrap_err();
        assert!(error.to_string().contains("absent"), "{error}");
        Ok(())
    }
}
