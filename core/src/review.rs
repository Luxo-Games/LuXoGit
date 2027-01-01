//! Branch reviews always use pinned objects. A forecast never updates a ref,
//! the index, the working tree or the repository's object database.
use crate::{
    MergeStep, Ref, RefKind, Repository, WorktreeInUse,
    git::{diagnostic, git, lookup, run},
    inspect::path,
};
use std::{
    io::{Error, Result},
    path::{Path, PathBuf},
    process::Command,
};

mod rebase;
pub(crate) use rebase::replay_ids;
pub use rebase::{RebaseKind, RebasePlan, RebasePreview, ReplayStep, StepStatus};

#[derive(Clone, Debug)]
pub enum Revision {
    Named(Ref),
    Commit(String),
}

impl Revision {
    pub fn id(&self) -> &str {
        match self {
            Self::Named(r) => &r.tip,
            Self::Commit(id) => id,
        }
    }

    pub fn local(&self) -> bool {
        matches!(self, Self::Named(r) if r.kind == RefKind::Local)
    }

    /// A remote may supply the read-only base of a pull, never the branch
    /// being rewritten. Do not infer the upstream from a matching short name.
    pub fn can_rebase_onto(&self, target: &Self) -> bool {
        matches!((self, target), (Self::Named(branch), Self::Named(base))
            if branch.kind == RefKind::Local && branch.name != base.name
            && (base.kind == RefKind::Local
                || (base.kind == RefKind::Remote && branch.upstream.as_ref() == Some(&base.name))))
    }

    pub(crate) fn verify(&self, root: &Path) -> Result<()> {
        if !valid_id(self.id()) {
            return Err(Error::other("Expected a full commit ID."));
        }
        if let Self::Named(r) = self {
            let name = format!("{}^{{commit}}", r.name);
            let current = lookup(
                root,
                &["rev-parse", "--verify", "-q", "--end-of-options", &name],
            )?;
            if current.as_deref() != Some(&r.tip) {
                return Err(Error::other(format!(
                    "{} moved or was removed. Refresh the repository and choose the branches again.",
                    r.name
                )));
            }
        }
        Ok(())
    }
}

fn valid_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug)]
pub struct Side {
    pub count: usize,
    /// Full commit IDs and subjects, newest first. Bound the initial read
    /// independently of the size of the graph loaded by the UI.
    pub commits: Vec<(String, String)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MergeKind {
    UpToDate,
    FastForward,
    TwoParents,
    NoSharedBase,
}

#[derive(Debug)]
pub enum Forecast {
    NotNeeded,
    Clean,
    Conflicts(Vec<PathBuf>),
    Unavailable(String),
}

#[derive(Debug)]
pub struct MergePlan {
    pub kind: MergeKind,
    pub forecast: Forecast,
    pub blockers: Vec<String>,
    pub step: Option<MergeStep>,
    /// An inactive destination can already have its own checkout. Only a
    /// fresh review in that worktree can offer a write step.
    pub target_worktree: Option<WorktreeInUse>,
}

#[derive(Debug)]
pub struct Review {
    pub incoming: Side,
    pub current: Side,
    pub bases: Vec<String>,
    pub plan: Option<MergePlan>,
}

impl Repository {
    pub fn verify_pair(&self, source: &Revision, target: &Revision) -> Result<()> {
        source.verify(&self.root)?;
        target.verify(&self.root)
    }

    /// Read only the requested rows from one side of a pinned comparison.
    /// The caller already has both totals and the merge plan from review().
    pub fn review_commits(
        &self,
        tip: &Revision,
        other: &Revision,
        offset: usize,
        count: usize,
    ) -> Result<Vec<(String, String)>> {
        self.verify_pair(tip, other)?;
        let rows = Self::comparison_rows(git(&self.root), tip.id(), other.id(), offset, count)?;
        self.verify_pair(tip, other)?;
        Ok(rows)
    }

    pub(crate) fn comparison_rows(
        mut command: Command,
        tip: &str,
        other: &str,
        offset: usize,
        count: usize,
    ) -> Result<Vec<(String, String)>> {
        if count == 0 {
            return Ok(vec![]);
        }
        let bytes = run(command.args([
            "log",
            "--topo-order",
            "--no-color",
            "--no-notes",
            "--no-show-signature",
            "--no-decorate",
            "--encoding=UTF-8",
            "--format=%H%x00%s",
            "-z",
            &format!("--skip={offset}"),
            &format!("--max-count={count}"),
            tip,
            &format!("^{other}"),
            "--",
        ]))?;
        let text = String::from_utf8_lossy(&bytes);
        let mut fields = text.split_terminator('\0');
        let mut rows = vec![];
        while let Some(id) = fields.next() {
            let Some(subject) = fields.next().filter(|_| valid_id(id)) else {
                return Err(Error::other("Incomplete comparison history."));
            };
            rows.push((id.to_owned(), subject.to_owned()));
        }
        if rows.len() != count {
            return Err(Error::other(
                "Comparison history changed. Refresh the preview.",
            ));
        }
        Ok(rows)
    }

    pub fn review(
        &self,
        source: &Revision,
        target: &Revision,
        merge: bool,
        limit: usize,
    ) -> Result<Review> {
        self.verify_pair(source, target)?;
        let (a, b) = (source.id(), target.id());
        let bases: Vec<String> = lookup(&self.root, &["merge-base", "--all", a, b])?
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        if bases.iter().any(|id| !valid_id(id)) {
            return Err(Error::other("Invalid merge base."));
        }
        let counts = run(git(&self.root).args([
            "rev-list",
            "--left-right",
            "--count",
            &format!("{a}...{b}"),
            "--",
        ]))?;
        let counts = String::from_utf8_lossy(&counts);
        let mut counts = counts.split_ascii_whitespace();
        let mut side = |tip: &str, other: &str| -> Result<Side> {
            let count = counts
                .next()
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| Error::other("Missing commit count."))?;
            let commits = Self::comparison_rows(git(&self.root), tip, other, 0, limit.min(count))?;
            Ok(Side { count, commits })
        };
        let incoming = side(a, b)?;
        let current = side(b, a)?;
        let plan = if merge {
            let (Revision::Named(_), Revision::Named(dest)) = (source, target) else {
                return Err(Error::other("A merge preview requires named refs."));
            };
            if !target.local() {
                return Err(Error::other("Choose a local destination branch."));
            }
            let (kind, forecast) = if bases.is_empty() {
                (MergeKind::NoSharedBase, Forecast::NotNeeded)
            } else if incoming.count == 0 {
                (MergeKind::UpToDate, Forecast::NotNeeded)
            } else if current.count == 0 {
                (MergeKind::FastForward, Forecast::NotNeeded)
            } else {
                let forecast = forecast(&self.root, b, a)
                    .unwrap_or_else(|e| Forecast::Unavailable(e.to_string()));
                (MergeKind::TwoParents, forecast)
            };
            let actionable = kind == MergeKind::FastForward
                || (kind == MergeKind::TwoParents && !matches!(forecast, Forecast::Unavailable(_)));
            let inactive = self.branch.as_ref() != Some(&dest.name);
            let target_worktree = if actionable && inactive {
                WorktreeInUse::find(&self.root, dest)
            } else {
                None
            };
            let (blockers, step) =
                if target_worktree.is_some() || (inactive && kind == MergeKind::UpToDate) {
                    // Changes in the source checkout don't block a review elsewhere.
                    Ok((vec![], None))
                } else if actionable {
                    self.forward_plan(source, dest, kind == MergeKind::TwoParents)
                } else {
                    blockers(&self.root, dest).map(|reasons| (reasons, None))
                }
                .unwrap_or_else(|e| (vec![format!("Could not check the worktree. {e}")], None));
            Some(MergePlan {
                kind,
                forecast,
                blockers,
                step,
                target_worktree,
            })
        } else {
            None
        };
        self.verify_pair(source, target)?;
        Ok(Review {
            incoming,
            current,
            bases,
            plan,
        })
    }
}

pub(crate) fn git_path(root: &Path, args: &[&str]) -> Result<PathBuf> {
    let bytes = run(git(root).arg("rev-parse").args(args))?;
    path(bytes.strip_suffix(b"\n").unwrap_or(&bytes))
}

// Even a status check can invoke a clean filter on a modified file. Use
// command-local overrides, leaving required filters free to report failure.
pub(crate) fn filter_overrides(root: &Path) -> Result<Vec<String>> {
    let mut args = Vec::new();
    if let Some(keys) = lookup(
        root,
        &[
            "config",
            "--null",
            "--name-only",
            "--get-regexp",
            r"^filter\..*\.(process|clean|smudge)$",
        ],
    )? {
        for key in keys.split_terminator('\0') {
            if key.contains(['=', '\n', '\u{fffd}']) {
                return Err(Error::other("Unsupported Git filter name."));
            }
            args.extend(["-c".into(), format!("{key}=")]);
        }
    }
    Ok(args)
}

pub(crate) fn forecast(root: &Path, target: &str, source: &str) -> Result<Forecast> {
    forecast_patch(root, target, source, None).map(|(_, status, _)| status)
}

pub(crate) fn forecast_patch(
    root: &Path,
    target: &str,
    source: &str,
    base: Option<&str>,
) -> Result<(String, Forecast, Vec<u8>)> {
    let preview = TreePreview::new(root)?;
    let (tree, forecast) = preview.merge(target, source, base)?;
    // The merge tree includes rename and file/directory collision paths
    // which do not necessarily exist on the incoming branch.
    let mut command = git(root);
    command
        .env("GIT_OBJECT_DIRECTORY", preview.temp.path())
        .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &preview.objects);
    // Keep the NUL-delimited paths for a final check after hook approval.
    // The temporary merged tree itself disappears when this preview drops.
    let additions = crate::forward::check_ignored(root, target, &tree, &mut command)?;
    Ok((tree, forecast, additions))
}

/// Keep intermediate trees available for successive replay steps. The
/// checkout's objects are an alternate, never the destination of a write.
struct TreePreview<'a> {
    root: &'a Path,
    temp: tempfile::TempDir,
    objects: std::ffi::OsString,
    overrides: Vec<String>,
}

impl<'a> TreePreview<'a> {
    fn new(root: &'a Path) -> Result<Self> {
        // A configured custom driver can execute arbitrary programs during a
        // merge, even when Git is only asked for a tree.
        if lookup(
            root,
            &[
                "config",
                "--name-only",
                "--get-regexp",
                r"^merge\..*\.driver$",
            ],
        )?
        .is_some()
        {
            return Err(Error::other(
                "Custom merge drivers are unsupported in read-only previews.",
            ));
        }
        let objects = git_path(root, &["--path-format=absolute", "--git-path", "objects"])?;
        Ok(Self {
            root,
            temp: tempfile::tempdir()?,
            objects: std::env::join_paths([objects]).map_err(Error::other)?,
            overrides: filter_overrides(root)?,
        })
    }

    fn merge(&self, target: &str, source: &str, base: Option<&str>) -> Result<(String, Forecast)> {
        let out = git(self.root)
            .args(&self.overrides)
            .env("GIT_OBJECT_DIRECTORY", self.temp.path())
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.objects)
            .args([
                "merge-tree",
                "--write-tree",
                "--name-only",
                "-z",
                "--no-messages",
            ])
            .args(base.map(|id| format!("--merge-base={id}")))
            .args([target, source])
            .output()?;
        if !matches!(out.status.code(), Some(0 | 1)) {
            return Err(diagnostic(&out.stderr));
        }
        let mut fields = out.stdout.split(|&b| b == 0);
        let tree = fields
            .next()
            .and_then(|s| std::str::from_utf8(s).ok())
            .filter(|s| valid_id(s))
            .ok_or_else(|| Error::other("Missing merge tree ID."))?;
        let paths = fields
            .take_while(|p| !p.is_empty())
            .map(path)
            .collect::<Result<Vec<_>>>()?;
        match (out.status.success(), paths.is_empty()) {
            (true, true) => Ok((tree.to_owned(), Forecast::Clean)),
            (false, false) => Ok((tree.to_owned(), Forecast::Conflicts(paths))),
            _ => Err(Error::other("Git did not identify the conflicting paths.")),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GitOperation {
    Rebase,
    Apply,
    Merge,
    Squash,
    CherryPick,
    Revert,
    Bisect,
    Sequencer,
}

impl GitOperation {
    pub(crate) fn message(self) -> String {
        let name = match self {
            Self::Rebase => "Rebase",
            Self::Apply => "Rebase or apply",
            Self::Merge => "Merge",
            Self::Squash => "Squash merge",
            Self::CherryPick => "Cherry-pick",
            Self::Revert => "Revert",
            Self::Bisect => "Bisect",
            Self::Sequencer => "Sequencer",
        };
        format!("{name} in progress")
    }
}

pub(crate) fn operation_markers(dir: &Path) -> Result<Vec<GitOperation>> {
    use GitOperation::*;
    let mut active = vec![];
    for (marker, operation) in [
        ("rebase-merge", Rebase),
        ("rebase-apply", Apply),
        ("MERGE_HEAD", Merge),
        ("SQUASH_MSG", Squash),
        ("CHERRY_PICK_HEAD", CherryPick),
        ("REVERT_HEAD", Revert),
        ("BISECT_LOG", Bisect),
        ("sequencer", Sequencer),
    ] {
        if dir.join(marker).try_exists()? {
            active.push(operation);
        }
    }
    Ok(active)
}

pub(crate) fn active_operations(root: &Path) -> Result<Vec<String>> {
    let dir = git_path(root, &["--absolute-git-dir"])?;
    Ok(operation_markers(&dir)?
        .into_iter()
        .map(GitOperation::message)
        .collect())
}

fn blockers(root: &Path, dest: &Ref) -> Result<Vec<String>> {
    let mut reasons = vec![];
    match lookup(root, &["symbolic-ref", "-q", "HEAD"])? {
        None => reasons.push("Detached HEAD".into()),
        Some(name) if name != dest.name => {
            reasons.push(format!("{} is not checked out", dest.short()))
        }
        _ => {}
    }
    reasons.extend(worktree_blockers(root)?);
    Ok(reasons)
}

/// Status can silently omit working edits. Check each flagged path in the
/// caller's index, returning whether any flags remain to protect.
pub(crate) fn check_hidden_entries(
    cmd: &mut Command,
    check: impl Fn(PathBuf, &str) -> Result<()>,
) -> Result<bool> {
    let mut found = false;
    for record in run(cmd.args(["ls-files", "-v", "-z"]))?.split(|&b| b == 0) {
        let flag = match record.first() {
            Some(b'h') => "assume-unchanged",
            Some(b'S') => "skip-worktree",
            Some(b's') => "assume-unchanged and skip-worktree",
            _ => continue,
        };
        let [_, b' ', name @ ..] = record else {
            return Err(Error::other("Invalid index flag record."));
        };
        check(path(name)?, flag)?;
        found = true;
    }
    Ok(found)
}

pub(crate) fn worktree_blockers(root: &Path) -> Result<Vec<String>> {
    let mut reasons = active_operations(root)?;
    let status = run(git(root).args(filter_overrides(root)?).args([
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=normal",
        "--ignore-submodules=none",
    ]))?;
    let mut entries = status.split(|&b| b == 0);
    let (mut staged, mut unstaged, mut untracked) = (false, false, false);
    while let Some(entry) = entries.next() {
        match entry {
            [] => break,
            [b'?', b'?', ..] => untracked = true,
            [x, y, b' ', ..] => {
                staged |= *x != b' ';
                unstaged |= *y != b' ';
                if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
                    entries.next();
                }
            }
            _ => return Err(Error::other("Invalid status record.")),
        }
    }
    for (found, reason) in [
        (staged, "Staged changes"),
        (unstaged, "Unstaged changes"),
        (untracked, "Untracked files"),
    ] {
        if found {
            reasons.push(reason.into());
        }
    }
    Ok(reasons)
}
