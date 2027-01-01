//! Git owns the sequencer. Only a validated list of verbs and full object IDs
//! reaches the sequence editor, never a free-form command or a commit subject.
use super::*;
use crate::{Checkout, Ref, Revision};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub enum Sequence {
    Interactive { base: String, todo: String },
    CherryPick(Vec<String>),
    Resume { rebase: bool, abort: bool },
    SkipEmptyPick,
    AmendStop(String),
    BisectStart { good: String, bad: String },
    Good,
    Bad,
    Skip,
    Reset,
}

pub(crate) const MARKER: &str = "luxogit-sequence";
const MAX_REBASE_COMMITS: usize = 256;

// Check the root, tip and full symbolic name together every time. Two
// branches and a detached checkout can all point to the same commit.
pub(super) fn check_checkout(repo: &Repository) -> Result<()> {
    let Some(head) = repo.head.as_deref() else {
        return repo.check_head();
    };
    let data = run(git(&repo.root).args([
        "rev-parse",
        "--show-toplevel",
        "--revs-only",
        "HEAD^{commit}",
        "--symbolic-full-name",
        "HEAD",
        "--",
    ]))?;
    // The top-level path may contain newlines and non-UTF-8 bytes. Only
    // the two trailing fields have a single-line representation.
    let mut fields = data
        .strip_suffix(b"\n")
        .ok_or_else(stale)?
        .rsplitn(3, |b| *b == b'\n');
    let (Some(branch), Some(tip), Some(root)) = (fields.next(), fields.next(), fields.next())
    else {
        return repo.check_head();
    };
    // Git can omit an ambiguous symbolic name, e.g. with a tag named HEAD.
    if branch != b"HEAD" && !branch.starts_with(b"refs/") {
        return repo.check_head();
    }
    if crate::inspect::path(root)? != repo.root {
        return Err(invalid("The worktree changed. Reopen this repository."));
    }
    if tip != head.as_bytes() || branch != repo.branch.as_deref().unwrap_or("HEAD").as_bytes() {
        return Err(invalid(
            "HEAD changed since the graph was loaded. Check the refreshed branch and try again.",
        ));
    }
    Ok(())
}

pub fn todo(repo: &Repository, base: &str) -> Result<String> {
    check_checkout(repo)?;
    let root = &repo.root;
    let base = commit(root, base)?;
    let head = repo.head.as_deref().ok_or_else(stale)?;
    let range = format!("{base}..{head}");
    if read(root, &["merge-base", &base, head])? != base
        || !read(
            root,
            &["rev-list", "--merges", "--max-count=1", &range, "--"],
        )?
        .is_empty()
    {
        return Err(invalid(
            "Choose an ancestor with a linear range of commits.",
        ));
    }
    // Git limits the walk before reversing it. Request one extra commit
    // so an oversized range cannot be mistaken for a complete plan.
    let list = read(
        root,
        &[
            "log",
            "--no-show-signature",
            "--no-notes",
            "--no-patch",
            &format!("--max-count={}", MAX_REBASE_COMMITS + 1),
            "--reverse",
            "--format=pick %H %s",
            &range,
            "--",
        ],
    )?;
    if list.is_empty() || list.lines().count() > MAX_REBASE_COMMITS {
        return Err(invalid("Select between one and 256 commits."));
    }
    Ok(list)
}

fn plan(original: &str, edited: &str) -> Result<String> {
    let mut remaining: BTreeSet<_> = original
        .lines()
        .filter_map(|line| line.split_ascii_whitespace().nth(1))
        .collect();
    let mut data = String::new();
    let mut prior = false;
    for line in edited.lines().filter(|l| !l.trim().is_empty()) {
        let mut words = line.split_ascii_whitespace();
        let verb = words.next().ok_or_else(stale)?;
        let id = words.next().ok_or_else(stale)?;
        if !matches!(
            verb,
            "pick" | "edit" | "drop" | "reword" | "squash" | "fixup"
        ) || !oid(id)
            || !remaining.remove(id)
        {
            return Err(invalid(
                "Use one supported action per original commit. Keep its full ID exactly once.",
            ));
        }
        if !prior && matches!(verb, "squash" | "fixup") {
            return Err(invalid("Keep a commit before a squash or fixup."));
        }
        prior |= verb != "drop";
        // A reword is an explicit stop. The message is supplied in the
        // Amend stopped commit review so it can also be edited after restart.
        let op = if verb == "reword" { "edit" } else { verb };
        data.push_str(&format!("{op} {id}\n"));
    }
    if !prior || !remaining.is_empty() {
        return Err(invalid(
            "Include every original commit, using drop for omissions. Keep at least one.",
        ));
    }
    Ok(data)
}

fn directory(repo: &Repository, rebase: bool) -> Result<PathBuf> {
    Ok(
        git_path(&repo.root, &["--absolute-git-dir"])?.join(if rebase {
            "rebase-merge"
        } else {
            "sequencer"
        }),
    )
}

struct Progress {
    original: String,
    summary: String,
    empty_pick: Option<String>,
}

// Resolving a binary conflict with our version can leave both the index and
// AUTO_MERGE equal to HEAD. Require a clean three-way forecast as well.
fn empty_pick(root: &Path, dir: &Path, original: &str, todo: &str) -> Result<Option<String>> {
    let git_dir = dir.parent().ok_or_else(stale)?;
    if !git_dir.join("CHERRY_PICK_HEAD").is_file() || !git_dir.join("AUTO_MERGE").is_file() {
        return Ok(None);
    }
    let pick = fs::read_to_string(git_dir.join("CHERRY_PICK_HEAD"))?;
    let pick = pick.trim_end();
    let refs = read(root, &["rev-parse", "HEAD", "HEAD^{tree}"])?;
    let (head, tree) = refs.split_once('\n').ok_or_else(stale)?;
    if !oid(pick)
        || fs::read_to_string(dir.join("abort-safety"))?.trim_end() != head
        || fs::read_to_string(git_dir.join("AUTO_MERGE"))?.trim_end() != tree
        || !run(git(root)
            .args(crate::review::filter_overrides(root)?)
            .args([
                "status",
                "--porcelain=v1",
                "--untracked-files=normal",
                "--ignore-submodules=none",
            ]))?
        .is_empty()
    {
        return Ok(None);
    }
    let picks: Vec<_> = original.split_ascii_whitespace().skip(1).collect();
    if !(2..=Sequence::MAX_PICKS).contains(&picks.len()) || !picks.iter().all(|id| oid(id)) {
        return Ok(None);
    }
    let Some(index) = picks.iter().position(|&id| id == pick) else {
        return Ok(None);
    };
    let mut remaining = git(root);
    remaining.args([
        "rev-list",
        "--no-walk=unsorted",
        "--parents",
        "--end-of-options",
    ]);
    let mut count = 0;
    for line in todo.lines().filter(|line| !line.trim().is_empty()) {
        let mut words = line.split_ascii_whitespace();
        let (Some("pick"), Some(short)) = (words.next(), words.next()) else {
            return Ok(None);
        };
        if short.len() < 4
            || !picks
                .get(index + count)
                .is_some_and(|id| id.starts_with(short))
        {
            return Ok(None);
        }
        remaining.arg(short);
        count += 1;
    }
    if count != picks.len() - index {
        return Ok(None);
    }
    let resolved = text(remaining.arg("--"))?;
    let ids = resolved
        .lines()
        .filter_map(|line| line.split_ascii_whitespace().next());
    if !ids.eq(picks[index..].iter().copied()) {
        return Ok(None);
    }
    let parents: Vec<_> = resolved
        .lines()
        .next()
        .ok_or_else(stale)?
        .split_ascii_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect();
    if crate::changes::ancestry_blocker(root, pick, &parents)?.is_some() {
        return Ok(None);
    }
    let base = crate::transplant::patch_parent(root, &parents, None)?;
    if !matches!(
        crate::review::forecast_patch(root, head, pick, Some(&base)),
        Ok((result, crate::Forecast::Clean, ..)) if result == tree
    ) {
        return Ok(None);
    }
    Ok(Some(pick.to_owned()))
}

fn progress(repo: &Repository, rebase: bool, abort: bool) -> Result<Progress> {
    let dir = directory(repo, rebase)?;
    let marker = dir.join(MARKER);
    if !marker.is_file() {
        return Err(invalid("No matching LuXoGit sequence is paused."));
    }
    let original = fs::read_to_string(marker)?;
    let left = fs::read_to_string(dir.join(if rebase { "git-rebase-todo" } else { "todo" }))?;
    for line in left
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        if !matches!(
            line.split_ascii_whitespace().next(),
            Some("pick" | "edit" | "drop" | "squash" | "fixup")
        ) {
            return Err(invalid(
                "The sequencer now contains other commands. Review it in Git.",
            ));
        }
    }
    let start = original
        .lines()
        .next()
        .filter(|id| oid(id))
        .ok_or_else(stale)?;
    let restore = dir.join(if rebase { "orig-head" } else { "head" });
    if fs::read_to_string(restore)?.trim_end() != start {
        return Err(stale());
    }
    let completed = read(
        &repo.root,
        &[
            "log",
            "--format=%h %s",
            "--reverse",
            &format!("{start}..HEAD"),
            "--",
        ],
    )?;
    let empty_pick = if rebase || abort {
        None
    } else {
        empty_pick(&repo.root, &dir, &original, &left)?
    };
    let summary = format!(
        "Original tip and plan\n{original}\nCreated since start\n{completed}\nRemaining\n{left}"
    );
    Ok(Progress {
        original,
        summary,
        empty_pick,
    })
}

fn no_local_edits(root: &Path) -> Result<()> {
    if !read(
        root,
        &["status", "--porcelain=v1", "--untracked-files=normal"],
    )?
    .is_empty()
    {
        return Err(invalid(
            "Save or move local edits before changing the bisect checkout.",
        ));
    }
    Ok(())
}

// Bisect can visit an intermediate tree whose added paths occur at neither
// endpoint. Check the entire candidate range before Git chooses the next one.
fn bisect_paths(root: &Path, head: &str, bad: &str, good: &[&str]) -> Result<()> {
    if good.is_empty() || !oid(bad) || !good.iter().all(|id| oid(id)) {
        return Err(invalid("Review the current bisect range in Git."));
    }
    if run(git(root).args([
        "ls-files",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
        "-z",
    ]))?
    .is_empty()
    {
        return Ok(());
    }
    for tip in good.iter().copied().chain([bad]) {
        crate::forward::check_ignored(root, head, tip, &mut git(root))?;
    }
    let additions = run(git(root)
        .args([
            "log",
            "--full-history",
            "-m",
            "--root",
            "--no-renames",
            "--no-show-signature",
            "--no-notes",
            "--format=",
            "--diff-filter=A",
            "--name-only",
            "-z",
            bad,
            "--not",
        ])
        .args(good)
        .arg("--"))?;
    crate::forward::check_ignored_additions(root, &additions)
}

fn review_picks(
    root: &Path,
    ids: &[String],
    summary: &mut String,
    payload: &mut Vec<u8>,
) -> Result<()> {
    let mut log = git(root);
    log.args([
        "log",
        "--no-walk=unsorted",
        "--no-patch",
        "--no-notes",
        "--no-show-signature",
        "--no-decorate",
        "--no-color",
        "-z",
        "--format=%H%x00%P%x00%s",
        "--end-of-options",
    ]);
    for value in ids {
        // Peel object IDs in this read so annotated tags resolve to commits
        // and missing objects or other types fail. Resolve expressions singly
        // so a range cannot change the traversal.
        if oid(value) {
            log.arg(format!("{value}^{{commit}}"));
        } else {
            log.arg(commit(root, value)?);
        }
    }

    // Git visits only the selected commits. It coalesces duplicate IDs
    // (including aliases), so require one complete record per selection.
    let data = run(log.arg("--"))?;
    if !data.ends_with(b"\0") {
        return Err(stale());
    }
    let mut fields = std::str::from_utf8(&data)
        .map_err(Error::other)?
        .split_terminator('\0');
    let duplicate = || invalid("Duplicate commit. Choose distinct non-merge commits.");
    let mut seen = BTreeSet::new();
    for _ in ids {
        let id = fields.next().ok_or_else(duplicate)?;
        let parents = fields.next().ok_or_else(stale)?;
        let subject = fields.next().ok_or_else(stale)?;
        if parents.split_ascii_whitespace().count() > 1 {
            return Err(invalid("Merge commit. Choose distinct non-merge commits."));
        }
        if !oid(id) || (!parents.is_empty() && !oid(parents)) {
            return Err(stale());
        }
        if parents.is_empty() {
            require_root_commit(root, id)?;
        }
        if !seen.insert(id) {
            return Err(duplicate());
        }
        summary.push_str(format!("{id} {subject}").trim_end());
        summary.push('\n');
        payload.extend_from_slice(id.as_bytes());
        payload.push(b'\n');
    }
    if fields.next().is_some() {
        return Err(stale());
    }
    Ok(())
}

impl Sequence {
    pub const MAX_PICKS: usize = 256;

    // The per-path checks below can outlive a change of clone depth. Use
    // the pinned IDs, including on Continue, and ask Git for apparent roots
    // in one walk without traversing their histories or resolving names.
    fn check_pick_boundaries(&self, root: &Path, data: &str) -> Result<()> {
        let picks = match self {
            Self::CherryPick(_) => data,
            Self::SkipEmptyPick
            | Self::Resume {
                rebase: false,
                abort: false,
            } => {
                // The saved marker starts with the original destination tip.
                data.split_once('\n').ok_or_else(stale)?.1
            }
            _ => return Ok(()),
        };
        let ids = picks.split_ascii_whitespace();
        if !(2..=Self::MAX_PICKS).contains(&ids.clone().count()) || !ids.clone().all(oid) {
            return Err(stale());
        }
        let roots = text(
            git(root)
                .args([
                    "rev-list",
                    "--no-walk=unsorted",
                    "--max-parents=0",
                    "--end-of-options",
                ])
                .args(ids)
                .arg("--"),
        )?;
        for id in roots.lines() {
            require_root_commit(root, id)?;
        }
        Ok(())
    }

    pub(super) fn review(&self, repo: &Repository, state: &mut State) -> Result<String> {
        use Sequence::*;
        let root = &repo.root;
        let head = repo.head.as_deref().ok_or_else(stale)?;
        match self {
            Interactive { base, todo: edited } => {
                clean(repo)?;
                if repo.branch.is_none() {
                    return Err(invalid("Check out a branch before rewriting it."));
                }
                let original = todo(repo, base)?;
                let checked = plan(&original, edited)?;
                let base = commit(root, base)?;
                state.payload = format!("{base}\n{checked}").into_bytes();
                let published = read(
                    root,
                    &["rev-list", &format!("{base}..{head}"), "--not", "--remotes"],
                )?;
                let warning = if published.lines().count() != original.lines().count() {
                    "Some commits are on remote-tracking branches. Rewriting them may disrupt collaborators.\n"
                } else {
                    ""
                };
                Ok(format!(
                    "{warning}Rewrite {head} after {base}\nBefore\n{original}\n\nProposed order\n{edited}\nEdit and reword pause. Use Amend stopped commit, then Continue."
                ))
            }
            CherryPick(ids) => {
                clean(repo)?;
                if !(2..=Self::MAX_PICKS).contains(&ids.len()) {
                    return Err(invalid("Choose 2–256 commits in replay order."));
                }
                let destination = repo
                    .branch
                    .as_deref()
                    .and_then(|b| b.strip_prefix("refs/heads/"))
                    .unwrap_or("detached HEAD");
                let mut summary =
                    format!("Cherry-pick onto {destination} at {head} in this order\n");
                review_picks(root, ids, &mut summary, &mut state.payload)?;
                Ok(summary)
            }
            Resume { .. } | AmendStop(_) | SkipEmptyPick => {
                let rebase = !matches!(self, Resume { rebase: false, .. } | SkipEmptyPick);
                let progress = progress(repo, rebase, matches!(self, Resume { abort: true, .. }))?;
                let status = progress.summary;
                state.payload = progress.original.into_bytes();
                let changes = repo.working_changes()?;
                if matches!(self, Resume { abort: false, .. }) {
                    if progress.empty_pick.is_some() {
                        return Err(invalid(
                            "This pick made no changes. Review Skip empty pick to continue, or Abort to restore the starting tip.",
                        ));
                    }
                    // Re-editing a staged result leaves an ordinary unstaged
                    // change. Git can otherwise continue with the older bytes.
                    let saved = repo.saved_resolutions()?;
                    if saved.iter().any(|path| {
                        changes
                            .file_status(path)
                            .is_some_and(|file| file.unstaged.is_some())
                    }) {
                        return Err(invalid(
                            "Resolve and stage all saved results before continuing.",
                        ));
                    }
                }
                let action = match self {
                    SkipEmptyPick => {
                        let pick = progress.empty_pick.filter(|_| {
                            changes.files.is_empty() && changes.resolution_source == Some(crate::ResolutionSource::CherryPickSequence)
                        }).ok_or_else(|| invalid("Skip requires a verified empty cherry-pick with a clean checkout."))?;
                        format!("Skip empty cherry-pick {pick}. It made no changes. Keep earlier picks and apply the remaining commits in order.")
                    }
                    Resume { abort: true, .. } => {
                        "Abort and restore the original checkout. Resolution edits and staged changes may be lost.".into()
                    }
                    AmendStop(msg) => {
                        if !directory(repo, true)?.join("amend").is_file() || msg.trim().is_empty() {
                            return Err(invalid(
                                "Pause at edit or reword and enter a replacement message.",
                            ));
                        }
                        format!("Amend the stopped commit with staged changes and this message\n{msg}")
                    }
                    _ => "Continue with staged resolutions.".into(),
                };
                state.changes = Some(changes);
                Ok(format!(
                    "{action}\n{status}\nCurrent paths\n{}",
                    read(root, &["status", "--short"])?
                ))
            }
            BisectStart { good, bad } => {
                clean(repo)?;
                let good = commit(root, good)?;
                let bad = commit(root, bad)?;
                if good == bad || read(root, &["merge-base", &good, &bad])? != good {
                    return Err(invalid(
                        "Choose an earlier good ancestor and a later bad commit.",
                    ));
                }
                bisect_paths(root, head, &bad, &[&good])?;
                state.payload = format!("{bad}\n{good}").into_bytes();
                Ok(format!(
                    "Start bisect from {head}\nGood   {good}\nBad   {bad}\nGit checks out a candidate for you to test."
                ))
            }
            Good | Bad | Skip | Reset => {
                no_local_edits(root)?;
                let log = read(root, &["bisect", "log"])?;
                let dir = git_path(root, &["--absolute-git-dir"])?;
                let start = fs::read_to_string(dir.join("BISECT_START"))?;
                let initial = commit(root, start.trim_end())?;
                if matches!(self, Reset) {
                    crate::forward::check_ignored(root, head, &initial, &mut git(root))?;
                } else {
                    let bad = commit(root, "refs/bisect/bad")?;
                    let good = read(
                        root,
                        &[
                            "for-each-ref",
                            "--format=%(objectname)",
                            "refs/bisect/good-*",
                        ],
                    )?;
                    bisect_paths(root, head, &bad, &good.lines().collect::<Vec<_>>())?;
                }
                Ok(format!("{self:?}   {head}\nReturn to {initial}\n{log}"))
            }
        }
    }

    fn check_destination(&self, repo: &Repository) -> Result<()> {
        if matches!(
            self,
            Self::CherryPick(_) | Self::Interactive { .. } | Self::BisectStart { .. }
        ) {
            clean(repo)?;
        }
        check_checkout(repo)
    }

    fn check_ignored_paths(&self, root: &Path, head: &str, data: &str) -> Result<()> {
        use Sequence::*;
        let mut lines = data.lines().filter(|line| !line.is_empty());
        let rebase = match self {
            Interactive { .. } => {
                let base = lines.next().ok_or_else(stale)?;
                crate::forward::check_ignored(root, head, base, &mut git(root))?;
                true
            }
            CherryPick(_) => false,
            Resume { abort: true, .. } => {
                // Abort restores the starting tree, even when a staged
                // deletion makes an ignored file invisible to a HEAD diff.
                let start = lines.next().filter(|id| oid(id)).ok_or_else(stale)?;
                let paths =
                    run(git(root).args(["ls-tree", "-r", "--name-only", "-z", start, "--"]))?;
                return crate::forward::check_ignored_additions(root, &paths);
            }
            Resume { .. } | SkipEmptyPick => {
                // The original tip and rebase base are not replay steps.
                lines.next().ok_or_else(stale)?;
                let rebase = matches!(self, Resume { rebase: true, .. });
                if rebase {
                    lines.next().ok_or_else(stale)?;
                }
                rebase
            }
            AmendStop(_) => return Ok(()),
            BisectStart { .. } | Good | Bad | Skip | Reset => {
                // The range check runs in the review and again after approval.
                for id in lines {
                    crate::forward::check_ignored(root, head, id, &mut git(root))?;
                }
                return Ok(());
            }
        };
        // Compare each kept commit with its own parent in a single walk.
        // Comparing snapshots to HEAD would include omitted work. Checking
        // only the final tree would miss temporary additions. A modification
        // can also write a new path when its original addition was omitted.
        let mut incoming = git(root);
        incoming.args([
            "log",
            "--no-walk=unsorted",
            "--root",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=none",
            "--no-show-signature",
            "--no-notes",
            "--format=",
            "--diff-filter=AMT",
            "--name-only",
            "-z",
            "--end-of-options",
        ]);
        let mut count = 0;
        for line in lines {
            let id = if rebase {
                let (verb, id) = line.split_once(' ').ok_or_else(stale)?;
                match verb {
                    "drop" => continue,
                    "pick" | "edit" | "squash" | "fixup" => id,
                    _ => return Err(stale()),
                }
            } else {
                line
            };
            count += 1;
            if !oid(id) || count > Self::MAX_PICKS {
                return Err(stale());
            }
            incoming.arg(id);
        }
        if count == 0 {
            return Err(stale());
        }
        let paths = run(incoming.arg("--"))?;
        crate::forward::check_ignored_additions(root, &paths)
    }

    pub(super) fn execute(&self, repo: &Repository, plan: &Plan) -> Result<String> {
        use Sequence::*;
        let state = &plan.state;
        let root = &repo.root;
        let head = repo.head.as_deref().ok_or_else(stale)?;
        let data = std::str::from_utf8(&state.payload).map_err(Error::other)?;
        let target = data.lines().next().unwrap_or(head);
        let guard = crate::replay::sequence_guard(root, head, target)?;
        plan.recheck(repo)?;
        self.check_ignored_paths(root, head, data)?;
        let mut cmd = guard.command(root);
        cmd.env("GIT_EDITOR", ":")
            .env("GIT_SEQUENCE_EDITOR", ":")
            .args([
                "-c",
                "rerere.enabled=false",
                "-c",
                "rebase.updateRefs=false",
                "-c",
                "rebase.autoStash=false",
                "-c",
                "rebase.abbreviateCommands=false",
                "-c",
                "rebase.instructionFormat=%s",
            ]);
        let mut input = None;
        match self {
            Interactive { .. } => {
                let (base, todo) = data.split_once('\n').ok_or_else(stale)?;
                let mut file = tempfile::NamedTempFile::new()?;
                file.write_all(todo.as_bytes())?;
                cmd.env("LUXOGIT_PLAN", file.path())
                    .env(
                        "GIT_SEQUENCE_EDITOR",
                        r#"sh -c 'cat "$LUXOGIT_PLAN" > "$1"' --"#,
                    )
                    .args([
                        "rebase",
                        "--interactive",
                        "--no-autostash",
                        "--no-update-refs",
                        "--no-rebase-merges",
                        base,
                    ]);
                input = Some(file);
            }
            CherryPick(_) => {
                cmd.args(["cherry-pick", "--no-edit", "--no-walk=unsorted"])
                    .args(data.lines());
            }
            SkipEmptyPick => {
                cmd.args(["cherry-pick", "--skip"]);
            }
            Resume { rebase, abort } => {
                cmd.args([
                    if *rebase { "rebase" } else { "cherry-pick" },
                    if *abort { "--abort" } else { "--continue" },
                ]);
            }
            AmendStop(message) => {
                cmd.args(["commit", "--amend", "-m", message]);
            }
            BisectStart { .. } => {
                cmd.args(["bisect", "start"]).args(data.lines());
            }
            Good | Bad | Skip | Reset => {
                cmd.args([
                    "bisect",
                    match self {
                        Good => "good",
                        Bad => "bad",
                        Skip => "skip",
                        _ => "reset",
                    },
                ]);
            }
        }
        // The review and ignored-path checks can take long enough
        // for another client to switch branches, even at the same tip.
        self.check_destination(repo)?;
        self.check_pick_boundaries(root, data)?;
        if matches!(self, SkipEmptyPick) {
            plan.recheck(repo)?;
        }
        let out = cmd.output()?;
        drop(input);
        let response = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let rebase = matches!(
            self,
            Interactive { .. } | Resume { rebase: true, .. } | AmendStop(_)
        );
        if rebase || matches!(self, CherryPick(_) | Resume { .. } | SkipEmptyPick) {
            let dir = directory(repo, rebase)?;
            if dir.is_dir() {
                if matches!(self, Interactive { .. } | CherryPick(_)) {
                    let mut marker = fs::File::create_new(dir.join(MARKER))?;
                    writeln!(marker, "{head}\n{data}")?;
                }
                let progress = progress(repo, rebase, false)?;
                if let Some(pick) = progress.empty_pick {
                    return Ok(format!(
                        "Paused. Cherry-pick {pick} made no changes. Review Skip empty pick to keep earlier picks and continue, or Abort to restore the starting tip.\n{}",
                        progress.summary
                    ));
                }
                return Ok(format!(
                    "Paused. Resolve and stage changes before continuing, or abort.\n{response}\n{}",
                    progress.summary
                ));
            }
        }
        if !out.status.success() {
            return Err(Error::other(response));
        }
        let current = read(root, &["log", "-1", "--format=%H %s"])?;
        let result = if matches!(
            self,
            Interactive { .. } | CherryPick(_) | SkipEmptyPick | Resume { abort: false, .. }
        ) {
            read(
                root,
                &[
                    "log",
                    "--max-count=256",
                    "--format=%h %s",
                    &format!("{head}..HEAD"),
                    "--",
                ],
            )?
        } else {
            String::new()
        };
        Ok(format!("{response}\nHEAD   {current}\n{result}"))
    }
}

#[derive(Clone, Debug)]
pub struct Flow {
    pub develop: String,
    pub production: String,
    pub prefix: String,
    pub name: String,
    pub release: bool,
    pub finish: bool,
}

fn local<'a>(repo: &'a Repository, name: &str) -> Result<&'a Ref> {
    let full = format!("refs/heads/{name}");
    let branch = repo
        .refs
        .iter()
        .find(|r| r.name == full)
        .ok_or_else(|| Error::other(format!("Missing local branch {name}.")))?;
    repo.check_local_snapshot(branch)?;
    Ok(branch)
}

fn integrate(repo: &Repository, from: &Ref, branch: &Ref) -> Result<Ref> {
    use crate::MergeStep;

    let source = Revision::Named(from.clone());
    let dest = Revision::Named(branch.clone());
    // Plan::recheck verified the original checkout after hook approval.
    // Only a switch needs a new checkout snapshot. Never adopt a new tip.
    let switched;
    let current = if repo.branch.as_ref() == Some(&branch.name) {
        repo
    } else {
        repo.checkout_checked(&Checkout::Branch(branch.clone()), Some(&source))?;
        switched = Repository::open(&repo.root)?;
        &switched
    };
    if current.root != repo.root
        || current.branch.as_ref() != Some(&branch.name)
        || current.head.as_ref() != Some(&branch.tip)
        || !current.refs.contains(from)
        || !current.refs.contains(branch)
    {
        return Err(stale());
    }

    let base = read(&repo.root, &["merge-base", &from.tip, &branch.tip])?;
    let mut result = branch.clone();
    if base == from.tip {
        current.check_head()?;
    } else if base == branch.tip {
        // The guarded fast-forward already rechecks ancestry, both refs,
        // the worktree and hooks, and performs a private-index dry run.
        current.merge_step(&source, &dest, MergeStep::FastForward)?;
        result.tip.clone_from(&from.tip);
    } else {
        if current.merge_if_clean(&source, &dest)? != Some(MergeStep::Merge) {
            return Err(invalid(
                "Compare the branches and review the merge in this checkout.",
            ));
        }
        // A late conflict can leave an in-progress merge. Never tag the old
        // destination as if the two-parent commit had been created.
        let line = read(
            &repo.root,
            &[
                "show",
                "-s",
                "--no-show-signature",
                "--no-notes",
                "--format=%H %P",
                "HEAD",
            ],
        )?;
        let (id, parents) = line.split_once(' ').ok_or_else(stale)?;
        if !oid(id) || parents != format!("{} {}", branch.tip, from.tip) {
            return Err(invalid("Check the merge result before continuing."));
        }
        result.tip = id.to_owned();
    }
    // Post-checkout and post-merge hooks can move the source or leave
    // edits even when Git reports success, including an up-to-date merge.
    clean(current)
        .and_then(|_| current.verify_local_tips(&[from, &result]))
        .map_err(|error| {
            Error::other(format!(
                "{} reached {}. {error}",
                branch.short(),
                result.tip
            ))
        })?;
    Ok(result)
}

fn stopped(step: &str, completed: &str, error: Error) -> Error {
    let context = format!("Git Flow stopped at {step}. {completed}");
    if let Some(owner) = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<crate::WorktreeInUse>())
    {
        return Error::other(owner.with_context(context));
    }
    Error::other(format!("{context}{error}"))
}

impl Flow {
    fn topic(&self) -> String {
        format!("{}{}", self.prefix, self.name)
    }

    pub(super) fn review(&self, repo: &Repository) -> Result<String> {
        clean(repo)?;
        one_line(&self.name)?;
        let topic = self.topic();
        let develop = local(repo, &self.develop)?;
        if !self.finish {
            repo.verify_local_tips(&[develop])?;
            repo.check_new_branch(&topic)?;
            reference(&repo.root, "heads", &topic)?;
            return Ok(format!(
                "Create and check out {topic} from {} at {}",
                self.develop, develop.tip
            ));
        }
        let from = local(repo, &topic)?;
        if topic == self.develop {
            return Err(invalid("Choose a distinct topic branch."));
        }
        let mut plan = format!("Keep {topic} at {}.\n", from.tip);
        let mut branches = vec![from, develop];
        if self.release {
            let production = local(repo, &self.production)?;
            branches.push(production);
            if production.name == from.name || production.name == develop.name {
                return Err(invalid(
                    "Choose distinct release, production and development branches.",
                ));
            }
            let tag = reference(&repo.root, "tags", &self.name)?;
            if lookup(&repo.root, &["rev-parse", "--verify", "-q", &tag])?.is_some() {
                return Err(invalid("That release tag already exists."));
            }
            plan.push_str(&format!(
                "Merge {topic} into {} at {} and tag the result {}.\n",
                self.production, production.tip, self.name
            ));
        }
        repo.verify_local_tips(&branches)?;
        Ok(format!(
            "{plan}Merge {topic} into {} at {}. Stay there. Each step requires a clean merge. Completed steps remain if a later step stops.",
            self.develop, develop.tip
        ))
    }

    pub(super) fn execute(&self, repo: &Repository) -> Result<String> {
        let topic = self.topic();
        if !self.finish {
            repo.checkout(&Checkout::Create {
                name: topic.clone(),
                at: Revision::Named(local(repo, &self.develop)?.clone()),
            })?;
            return Ok(format!("Created and checked out {topic}."));
        }
        let from = local(repo, &topic)?;
        let develop = local(repo, &self.develop)?;
        let mut completed = String::new();
        let release = if self.release {
            let production = integrate(repo, from, local(repo, &self.production)?)
                .map_err(|e| stopped(&self.production, "", e))?;
            completed = format!("Finished {} at {}. ", self.production, production.tip);
            let current = self
                .tag_release(repo, &production, from, develop)
                .map_err(|e| stopped(&format!("tag {}", self.name), &completed, e))?;
            completed.push_str(&format!("Created tag {}. ", self.name));
            current
                .verify_local_tips(&[&production, from, develop])
                .and_then(|_| clean(&current))
                .map_err(|e| stopped(&self.develop, &completed, e))?;
            Some((current, production))
        } else {
            None
        };
        let current = release.as_ref().map_or(repo, |(current, _)| current);
        integrate(current, from, develop).map_err(|e| stopped(&self.develop, &completed, e))?;
        if let Some((_, production)) = release {
            repo.verify_local_tips(&[&production])
                .and_then(|_| self.verify_tag(repo, &production))
                .map_err(|e| stopped("release verification", &completed, e))?;
        }
        Ok(format!(
            "{completed}Integrated {topic} and kept the source branch."
        ))
    }

    fn tag_release(
        &self,
        repo: &Repository,
        production: &Ref,
        from: &Ref,
        develop: &Ref,
    ) -> Result<Repository> {
        let current = Repository::open(&repo.root)?;
        if current.root != repo.root
            || current.branch.as_ref() != Some(&production.name)
            || current.head.as_ref() != Some(&production.tip)
            || ![production, from, develop]
                .iter()
                .all(|r| current.refs.contains(r))
        {
            return Err(stale());
        }
        Action::Tag {
            name: self.name.clone(),
            commit: production.tip.clone(),
            message: format!("Release {}", self.name),
        }
        .review(&current)?
        .apply(&current)?;
        self.verify_tag(&current, production)?;
        Ok(current)
    }

    fn verify_tag(&self, repo: &Repository, production: &Ref) -> Result<()> {
        if commit(&repo.root, &format!("refs/tags/{}", self.name))? != production.tip {
            return Err(invalid(
                "The release tag moved. Check the production branch and tag.",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sequence_repo(root: &Path) -> Result<()> {
        initialize(root, "main")?;
        for (key, value) in [
            ("user.name", "Example"),
            ("user.email", "tests@example.org"),
            ("commit.gpgSign", "false"),
            ("core.hooksPath", ".git/hooks"),
        ] {
            read(root, &["config", key, value])?;
        }
        read(root, &["commit", "--allow-empty", "-m", "base"])?;
        Ok(())
    }

    #[test]
    fn final_sequence_check_handles_ambiguous_names_and_detached_tips() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let name = if cfg!(unix) {
            "repo\nwith\nnewlines"
        } else {
            "repo"
        };
        let path = dir.path().join(name);
        fs::create_dir(&path)?;
        let root = path.as_path();
        sequence_repo(root)?;
        let repo = Repository::open(root)?;
        let head = repo.head.as_deref().unwrap();
        read(root, &["branch", "other", head])?;
        read(root, &["update-ref", "refs/tags/main", head])?;
        read(root, &["update-ref", "refs/tags/HEAD", head])?;
        Sequence::Good.check_destination(&repo)?;
        read(root, &["symbolic-ref", "HEAD", "refs/heads/other"])?;
        assert!(Sequence::Bad.check_destination(&repo).is_err());
        read(root, &["update-ref", "-d", "refs/tags/HEAD"])?;
        let attached = Repository::open(root)?;
        read(root, &["switch", "--detach", head])?;
        assert!(Sequence::Reset.check_destination(&attached).is_err());
        let detached = Repository::open(root)?;
        assert!(detached.branch.is_none());
        Sequence::Skip.check_destination(&detached)?;
        read(root, &["commit", "--allow-empty", "-m", "moved"])?;
        assert!(Sequence::Good.check_destination(&detached).is_err());
        assert_eq!(read(root, &["log", "-1", "--format=%s"])?, "moved");
        Ok(())
    }

    #[test]
    fn final_sequence_check_rejects_a_vanished_nested_checkout_at_the_same_tip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        sequence_repo(root)?;
        read(root, &["switch", "--detach"])?;
        read(root, &["worktree", "add", "--detach", "nested", "HEAD"])?;
        let nested = root.join("nested");
        let repo = Repository::open(&nested)?;
        Sequence::Reset.check_destination(&repo)?;
        fs::rename(nested.join(".git"), root.join("saved-gitlink"))?;
        let parent = Repository::open(&nested)?;
        assert_eq!((&parent.branch, &parent.head), (&repo.branch, &repo.head));
        assert_ne!(parent.root, repo.root);
        let error = Sequence::Reset.check_destination(&repo).unwrap_err();
        assert!(error.to_string().contains("worktree changed"), "{error}");
        Ok(())
    }

    #[test]
    fn final_sequence_check_keeps_index_worktree_and_untracked_edits_separate() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        sequence_repo(root)?;
        let base = read(root, &["rev-parse", "HEAD"])?;
        let tracked = root.join("file");
        fs::write(&tracked, "original")?;
        read(root, &["add", "file"])?;
        read(root, &["commit", "-m", "add file"])?;
        let repo = Repository::open(root)?;
        let actions = [
            Sequence::Interactive {
                base: base.clone(),
                todo: format!("pick {}", repo.head.as_deref().unwrap()),
            },
            Sequence::BisectStart {
                good: base,
                bad: "HEAD".into(),
            },
        ];
        for action in &actions {
            let plan = Action::Sequence(action.clone()).review(&repo)?;
            plan.recheck(&repo)?;
            action.check_destination(&repo)?;
        }
        let blocked = |reason: &str| {
            for action in &actions {
                let err = action.check_destination(&repo).unwrap_err();
                assert_eq!(
                    err.to_string(),
                    format!("A clean checkout is required. {reason}")
                );
            }
        };
        fs::write(&tracked, "edited")?;
        blocked("Unstaged changes");
        read(root, &["add", "file"])?;
        blocked("Staged changes");
        let index = fs::read(root.join(".git/index"))?;
        fs::write(&tracked, "newer")?;
        fs::write(root.join("scratch"), "local")?;
        blocked("Staged changes, Unstaged changes, Untracked files");
        assert_eq!(fs::read(root.join(".git/index"))?, index);
        assert_eq!(fs::read_to_string(tracked)?, "newer");
        assert_eq!(fs::read_to_string(root.join("scratch"))?, "local");
        Ok(())
    }

    #[test]
    fn final_pick_check_rejects_late_edits_and_a_switch_at_the_same_tip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        sequence_repo(root)?;
        read(root, &["switch", "-c", "topic"])?;
        for file in ["first", "second"] {
            fs::write(root.join(file), file)?;
            read(root, &["add", file])?;
            read(root, &["commit", "-m", file])?;
        }
        read(root, &["switch", "main"])?;
        let repo = Repository::open(root)?;
        let picks = Sequence::CherryPick(vec!["topic~".into(), "topic".into()]);
        let plan = Action::Sequence(picks.clone()).review(&repo)?;
        let resolved = read(root, &["rev-parse", "topic~", "topic"])?;
        assert_eq!(plan.state.payload, format!("{resolved}\n").as_bytes());
        plan.recheck(&repo)?;
        picks.check_destination(&repo)?;
        picks.check_pick_boundaries(root, &resolved)?;
        let shallow = root.join(".git/shallow");
        fs::write(
            &shallow,
            format!("{}\n", resolved.lines().next_back().unwrap()),
        )?;
        let err = picks.check_pick_boundaries(root, &resolved).unwrap_err();
        assert!(err.to_string().contains("--deepen"), "{err}");
        let marker = format!("{}\n{resolved}\n\n", repo.head.as_deref().unwrap());
        let resume = Sequence::Resume {
            rebase: false,
            abort: false,
        };
        let err = resume.check_pick_boundaries(root, &marker).unwrap_err();
        assert!(err.to_string().contains("--deepen"), "{err}");
        fs::remove_file(shallow)?;

        fs::write(root.join("first"), "local edit")?;
        let err = picks.check_destination(&repo).unwrap_err();
        assert!(err.to_string().contains("Untracked files"), "{err}");
        assert_eq!(fs::read_to_string(root.join("first"))?, "local edit");
        fs::remove_file(root.join("first"))?;

        read(root, &["switch", "-c", "other"])?;
        assert_eq!(
            read(root, &["rev-parse", "HEAD"])?,
            repo.head.as_deref().unwrap()
        );
        let err = picks.check_destination(&repo).unwrap_err();
        assert!(err.to_string().contains("HEAD changed"), "{err}");
        Ok(())
    }
}
