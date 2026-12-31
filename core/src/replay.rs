//! Execute only a reviewed linear replay. Git owns the sequencer; the
//! small marker in its directory identifies sessions this client started.
use crate::{
    Checkout, MergeStep, RebaseKind, Repository, Revision,
    checkout::WriteGuard,
    forward::{check_ignored, check_ignored_additions},
    git::{diagnostic, git, lookup, run},
    review::{GitOperation, git_path, operation_markers, worktree_blockers},
};
use std::{
    fs,
    io::{Error, Result, Seek, Write},
    path::Path,
    process::Command,
};

pub(crate) const MARKER: &str = "luxogit-replay";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebaseAction {
    Checkout,
    Start,
    Continue,
    Skip,
    Abort,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayState {
    pub branch: String,
    pub original: String,
    pub onto: String,
    pub patch: String,
    pub current: usize,
    pub total: usize,
    /// Git stopped a pick with --empty=stop instead of reporting conflicts.
    pub empty_stop: bool,
    head: String,
    target: String,
    todo: String,
}

fn stale() -> Error {
    Error::other(
        "The replay changed or uses unsupported commands. Refresh Changes and inspect the rebase in Git.",
    )
}

pub(crate) fn guard(root: &Path, head: &str, tip: &str) -> Result<WriteGuard> {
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
        || lookup(root, &["config", "--bool", "--get", "commit.gpgSign"])?.as_deref()
            == Some("true")
    {
        return Err(Error::other(
            "Signed commits or custom merge drivers require a rebase outside LuXoGit.",
        ));
    }
    check_ignored(root, head, tip, &mut git(root))?;
    let guard = WriteGuard::new(
        root,
        head,
        tip,
        &[
            "pre-rebase",
            "post-rewrite",
            "post-checkout",
            "pre-commit",
            "post-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-merge",
            "pre-merge-commit",
        ],
    )?;
    // An ignored file can appear at an incoming path while hook approval is pending.
    check_ignored(root, head, tip, &mut git(root))?;
    Ok(guard)
}

fn command(guard: &WriteGuard, root: &Path) -> Command {
    let mut cmd = guard.command(root);
    cmd.env("GIT_EDITOR", ":")
        .env("GIT_SEQUENCE_EDITOR", ":")
        .args([
            "-c",
            "rerere.enabled=false",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "rebase.instructionFormat=%s",
            "-c",
            "rebase.abbreviateCommands=false",
            "-c",
            "merge.conflictStyle=merge",
            "rebase",
        ]);
    cmd
}

fn read(dir: &Path, name: &str) -> Result<String> {
    let file = dir.join(name);
    let meta = file.symlink_metadata()?;
    if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
        return Err(stale());
    }
    Ok(fs::read_to_string(file)?.trim_end().to_owned())
}

fn valid(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

// A build may have produced ignored files while the user resolved a conflict.
// Check each remaining pick against its original parent. Comparing just the
// two tips misses a file added and removed again during the replay.
fn check_remaining_additions(root: &Path, todo: &str) -> Result<()> {
    if todo.is_empty() {
        return Ok(());
    }
    let mut ids = tempfile::tempfile()?;
    for line in todo.lines().filter(|line| !line.trim().is_empty()) {
        // replay_state has verified this list against the original commits.
        let id = line.split_whitespace().nth(1).ok_or_else(stale)?;
        writeln!(ids, "{id}")?;
    }
    ids.rewind()?;
    let additions = run(git(root)
        .args([
            "diff-tree",
            "--stdin",
            "-r",
            "--no-commit-id",
            "--diff-filter=A",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--name-only",
            "-z",
        ])
        .stdin(ids))?;
    check_ignored_additions(root, &additions)
}

impl Repository {
    pub fn replay_state(&self) -> Result<Option<ReplayState>> {
        let root = &self.root;
        let git_dir = git_path(root, &["--absolute-git-dir"])?;
        let dir = git_dir.join("rebase-merge");
        if !dir.join(MARKER).try_exists()? {
            return Ok(None);
        }
        self.check_head()?;
        if self.branch.is_some() || !dir.symlink_metadata()?.is_dir() {
            return Err(stale());
        }
        let marker = read(&dir, MARKER)?;
        let mut fields = marker.lines();
        let branch = fields.next().ok_or_else(stale)?.to_owned();
        let original = fields.next().ok_or_else(stale)?.to_owned();
        let target = fields.next().ok_or_else(stale)?.to_owned();
        let onto = fields.next().ok_or_else(stale)?.to_owned();
        let patch = read(&dir, "stopped-sha")?;
        // A nonempty commit can become empty against an upstream squash.
        // In that case Git also pins the stopped pick in CHERRY_PICK_HEAD.
        // Never treat a separate cherry-pick or a conflicted index as this stop.
        let empty_stop = match operation_markers(&git_dir)?.as_slice() {
            [GitOperation::Rebase] => false,
            [GitOperation::Rebase, GitOperation::CherryPick]
                if read(&git_dir, "CHERRY_PICK_HEAD")? == patch
                    && run(git(root).args(["ls-files", "-u", "-z"]))?.is_empty() =>
            {
                true
            }
            _ => return Err(stale()),
        };
        let current = read(&dir, "msgnum")?
            .parse::<usize>()
            .map_err(|_| stale())?;
        let total = read(&dir, "end")?.parse::<usize>().map_err(|_| stale())?;
        let head = self.head.clone().ok_or_else(stale)?;
        if ![&original, &onto, &patch].iter().all(|id| valid(id))
            || !branch.starts_with("refs/heads/")
            || !(target.starts_with("refs/heads/") || target.starts_with("refs/remotes/"))
            || branch != read(&dir, "head-name")?
            || original != read(&dir, "orig-head")?
            || onto != read(&dir, "onto")?
            || current == 0
            || current > total
            || lookup(root, &["rev-parse", "--verify", "-q", "REBASE_HEAD"])?.as_ref()
                != Some(&patch)
            || lookup(root, &["rev-parse", "--verify", "-q", &branch])?.as_ref() != Some(&original)
            || lookup(root, &["merge-base", "--is-ancestor", &onto, &head])?.is_none()
        {
            return Err(stale());
        }
        for file in [
            "autostash",
            "update-refs",
            "amend",
            "gpg_sign_opt",
            "message-squash",
            "message-fixup",
            "strategy_opts",
        ] {
            if dir.join(file).try_exists()? {
                return Err(stale());
            }
        }
        if dir.join("strategy").try_exists()? && read(&dir, "strategy")? != "ort" {
            return Err(stale());
        }
        let todo = read(&dir, "git-rebase-todo")?;
        let remaining = todo
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>();
        if remaining.len() != total - current {
            return Err(stale());
        }
        for line in remaining {
            let mut fields = line.split_whitespace();
            if fields.next() != Some("pick") || !fields.next().is_some_and(valid) {
                return Err(stale());
            }
        }
        // Check the stopped and pending commit IDs against the same
        // linear, non-equivalent patches used by the preview.
        let expected = run(git(root).args([
            "rev-list",
            "--reverse",
            "--cherry-pick",
            "--right-only",
            &format!("{onto}...{original}"),
            "--",
        ]))?;
        let ids = String::from_utf8(expected).map_err(Error::other)?;
        let ids = ids.lines().collect::<Vec<_>>();
        if ids.len() != total
            || ids[current - 1] != patch
            || !todo
                .lines()
                .filter_map(|line| line.split_whitespace().nth(1))
                .eq(ids[current..].iter().copied())
        {
            return Err(stale());
        }
        Ok(Some(ReplayState {
            branch,
            original,
            onto,
            patch,
            current,
            total,
            empty_stop,
            head,
            target,
            todo,
        }))
    }

    pub fn start_rebase(
        &self,
        source: &Revision,
        target: &Revision,
        action: RebaseAction,
    ) -> Result<()> {
        let (Revision::Named(branch), Revision::Named(base)) = (source, target) else {
            return Err(stale());
        };
        if !source.can_rebase_onto(target)
            || ![branch, base].iter().all(|r| {
                self.refs.iter().any(|known| {
                    known.kind == r.kind
                        && known.name == r.name
                        && known.tip == r.tip
                        && known.upstream == r.upstream
                })
            })
        {
            return Err(stale());
        }
        self.check_head()?;
        let root = &self.root;
        let blockers = worktree_blockers(root)?;
        if !blockers.is_empty() {
            return Err(Error::other(blockers.join(" · ")));
        }
        let plan = self.rebase_preview(source, target, 32)?;
        if !matches!(plan.kind, RebaseKind::Replay | RebaseKind::FastForward)
            || plan.unavailable.is_some()
        {
            return Err(stale());
        }
        if action == RebaseAction::Checkout && self.branch.as_ref() != Some(&branch.name) {
            return self.checkout_checked(&Checkout::Branch(branch.clone()), Some(target));
        }
        if action != RebaseAction::Start
            || self.branch.as_ref() != Some(&branch.name)
            || self.head.as_ref() != Some(&branch.tip)
        {
            return Err(stale());
        }
        if plan.kind == RebaseKind::FastForward {
            return self.merge_step(target, source, MergeStep::FastForward);
        }
        let guard = guard(root, &branch.tip, &base.tip)?;
        // An intermediate patch can introduce a file absent at both tips.
        // Check all such additions before Git switches away from the source.
        let additions = run(git(root).args([
            "log",
            "--no-show-signature",
            "--no-notes",
            "--format=",
            "--diff-filter=A",
            "--no-renames",
            "--name-only",
            "-z",
            &format!("{}..{}", base.tip, branch.tip),
            "--",
        ]))?;
        check_ignored_additions(root, &additions)?;
        self.check_head()?;
        self.verify_pair(source, target)?;
        if !worktree_blockers(root)?.is_empty() {
            return Err(stale());
        }
        let mut cmd = command(&guard, root);
        cmd.args([
            "--merge",
            "--strategy=ort",
            "--no-autostash",
            "--no-update-refs",
            "--no-rebase-merges",
            "--no-autosquash",
            "--no-fork-point",
            "--no-gpg-sign",
            "--empty=stop",
            "--no-stat",
            "--",
            &base.tip,
        ]);
        observe(
            root,
            &mut cmd,
            &branch.name,
            &branch.tip,
            &base.name,
            &base.tip,
            action,
        )
    }

    pub fn resume_rebase(&self, state: &ReplayState, action: RebaseAction) -> Result<()> {
        let option = match action {
            RebaseAction::Continue => "--continue",
            RebaseAction::Abort => "--abort",
            RebaseAction::Skip => "--skip",
            _ => return Err(stale()),
        };
        let root = &self.root;
        let verify = || -> Result<()> {
            if self.replay_state()?.as_ref() != Some(state) {
                return Err(stale());
            }
            // A fetch can move the target ref without changing the saved replay state.
            if action != RebaseAction::Abort
                && lookup(root, &["rev-parse", "--verify", "-q", &state.target])?.as_ref()
                    != Some(&state.onto)
            {
                return Err(Error::other(
                    "The reviewed base moved. Inspect this rebase in Git or abort it.",
                ));
            }
            Ok(())
        };
        let changes = self.working_changes()?;
        verify()?;
        let guard = guard(root, &state.head, &state.original)?;
        if changes.files.iter().any(|f| f.unstaged == Some('?')) {
            return Err(Error::other(
                "Move untracked files before resuming the rebase.",
            ));
        }
        if action == RebaseAction::Continue {
            if changes
                .files
                .iter()
                .any(|f| f.unmerged || f.unstaged.is_some())
            {
                return Err(Error::other(
                    "Resolve and stage all changes before continuing.",
                ));
            }
            if !changes.files.iter().any(|f| f.staged.is_some()) {
                return Err(Error::other(
                    "The patch is empty. Review before choosing Skip commit.",
                ));
            }
            for path in self.saved_resolutions()? {
                if !self.resolution_saved(&path)? {
                    return Err(Error::other(
                        "A resolution changed after saving. Review the file again.",
                    ));
                }
            }
        }
        verify()?;
        if action != RebaseAction::Abort {
            check_remaining_additions(root, &state.todo)?;
        }
        // Hook approval can take time. Skip and Abort discard tracked work,
        // so do not reuse fingerprints from before approval, even with the
        // same modification time and length.
        if self.working_changes()? != changes {
            return Err(Error::other(
                "Changes were edited. Review them before resuming the rebase.",
            ));
        }
        observe(
            root,
            command(&guard, root).arg(option),
            &state.branch,
            &state.original,
            &state.target,
            &state.onto,
            action,
        )
    }
}

fn observe(
    root: &Path,
    cmd: &mut Command,
    branch: &str,
    original: &str,
    target: &str,
    onto: &str,
    action: RebaseAction,
) -> Result<()> {
    let out = cmd.output()?;
    let dir = git_path(root, &["--absolute-git-dir"])?.join("rebase-merge");
    if !out.status.success() {
        if action != RebaseAction::Abort
            && dir.try_exists()?
            && dir.join("stopped-sha").try_exists()?
            && read(&dir, "head-name")? == branch
            && read(&dir, "orig-head")? == original
            && read(&dir, "onto")? == onto
        {
            if action == RebaseAction::Start {
                let mut file = fs::File::create_new(dir.join(MARKER))?;
                writeln!(file, "{branch}\n{original}\n{target}\n{onto}")?;
            }
            if let Some(state) = Repository::open(root)?.replay_state()? {
                let paused = if state.empty_stop {
                    // A failed commit or hook with staged changes is still an error.
                    lookup(
                        root,
                        &[
                            "diff-index",
                            "--cached",
                            "--quiet",
                            "--ignore-submodules=none",
                            "HEAD",
                            "--",
                        ],
                    )?
                    .is_some()
                } else {
                    !run(git(root).args(["ls-files", "-u", "-z"]))?.is_empty()
                };
                if paused {
                    return Ok(());
                }
            }
        }
        return Err(diagnostic(&out.stderr));
    }
    if dir.try_exists()?
        || lookup(root, &["symbolic-ref", "-q", "HEAD"])?.as_deref() != Some(branch)
    {
        return Err(stale());
    }
    if action == RebaseAction::Abort {
        if lookup(root, &["rev-parse", "--verify", "HEAD"])?.as_deref() != Some(original) {
            return Err(stale());
        }
    } else if lookup(root, &["rev-parse", "--verify", target])?.as_deref() != Some(onto)
        || lookup(root, &["merge-base", "--is-ancestor", onto, "HEAD"])?.is_none()
    {
        return Err(stale());
    }
    Ok(())
}
