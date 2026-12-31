//! Optional follow-up to a manual fetch of one remote's branches.
use super::{Config, Routes, valid_branch};
use crate::{
    MergeStep, Ref, RefKind, Repository, Revision,
    checkout::WriteGuard,
    git::{git, lookup, lookup_command, run},
    hosting::Connection,
    inspect::path,
    review::git_path,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Error, Result, Seek, Write},
    path::Path,
    process::{Command, Stdio},
};

#[derive(Default, Debug)]
pub struct FetchSummary {
    pub updated: usize,
    pub current: Option<(String, String)>,
    pub diverged: usize,
    pub in_use: usize,
    pub skipped: usize,
    pub warning: Option<String>,
}

// Fetch --porcelain emits a one-byte flag (a space for a fast-forward),
// followed by the old ID, new ID and full destination ref.
fn fetched_tips(output: &[u8]) -> Result<HashMap<&str, &str>> {
    let invalid = || Error::other("Could not verify the fetched branches.");
    let mut tips = HashMap::new();
    for line in std::str::from_utf8(output).map_err(|_| invalid())?.lines() {
        let [b' ' | b'=' | b'+' | b'*', b' ', ..] = line.as_bytes() else {
            return Err(invalid());
        };
        let (_, rest) = line[2..].split_once(' ').ok_or_else(invalid)?;
        let (id, name) = rest.split_once(' ').ok_or_else(invalid)?;
        if !matches!(id.len(), 40 | 64)
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || tips.insert(name, id).is_some()
        {
            return Err(invalid());
        }
    }
    Ok(tips)
}

// git() disables replacement refs. Ignore legacy grafts in both the
// batched reachability walk and the individual comparison fallback.
fn history(root: &Path) -> Command {
    let mut cmd = git(root);
    cmd.env(
        "GIT_GRAFT_FILE",
        if cfg!(windows) { "NUL" } else { "/dev/null" },
    );
    cmd
}

// Only an exact object ID in the result proves ancestry. Names can move
// between loading the snapshot and this walk. Feed only the relevant
// local refs on stdin, independent of the platform command-line limit.
fn merged_ids<'a>(
    root: &Path,
    tip: &str,
    branches: impl Iterator<Item = &'a Ref>,
) -> Result<HashSet<String>> {
    let mut names = tempfile::tempfile()?;
    for local in branches {
        writeln!(names, "{}", local.name)?;
    }
    names.rewind()?;
    let raw = run(history(root)
        .args([
            "for-each-ref",
            "--merged",
            tip,
            "--format=%(objectname)",
            "--stdin",
        ])
        .stdin(Stdio::from(names)))?;
    Ok(String::from_utf8(raw)
        .map_err(Error::other)?
        .lines()
        .map(str::to_owned)
        .collect())
}

impl Routes {
    pub fn fetch_and_fast_forward(
        &self,
        repo: &Repository,
        name: &str,
        account: Option<&str>,
        connection: Option<&Connection>,
        include_current: bool,
    ) -> Result<FetchSummary> {
        let output = self.fetch_refs(repo, name, account, None, connection, true)?;
        let mut summary = FetchSummary::default();
        if let Err(error) = self.advance(repo, name, &output, include_current, &mut summary) {
            summary.warning = Some(format!("Fetched {name}. Fast-forward stopped. {error}"));
        }
        Ok(summary)
    }

    fn advance(
        &self,
        repo: &Repository,
        name: &str,
        output: &[u8],
        include_current: bool,
        summary: &mut FetchSummary,
    ) -> Result<()> {
        let fetched = fetched_tips(output)?;
        if lookup(&repo.root, &["rev-parse", "--is-shallow-repository"])?.as_deref()
            != Some("false")
        {
            return Err(Error::other(
                "Automatic fast-forwards require a complete history.",
            ));
        }
        let prefix = format!("refs/remotes/{name}/");
        let mut groups: HashMap<_, HashMap<_, Vec<_>>> = HashMap::new();
        for local in repo.refs.iter().filter(|r| r.kind == RefKind::Local) {
            let Some(upstream) = local.upstream.as_deref() else {
                continue;
            };
            let Some(branch) = upstream.strip_prefix(&prefix).filter(|b| valid_branch(b)) else {
                continue;
            };
            let Some(&tip) = fetched.get(upstream) else {
                summary.skipped += 1;
                continue;
            };
            if local.tip == tip || !valid_branch(local.short()) {
                continue;
            }
            groups
                .entry(tip)
                .or_default()
                .entry(local.tip.as_str())
                .or_default()
                .push((local, upstream, branch, tip));
        }
        let mut candidates = Vec::new();
        for (tip, pairs) in groups {
            let merged = if pairs.len() > 1 {
                merged_ids(&repo.root, tip, pairs.values().map(|group| group[0].0))?
            } else {
                HashSet::new()
            };
            for (id, group) in pairs {
                // A missing result can mean ahead, diverged or a ref that
                // moved. Compare the pinned pair just as for a single tip.
                if !merged.contains(id) {
                    let base = lookup_command(history(&repo.root).args(["merge-base", id, tip]))?;
                    if base.as_deref() != Some(id) {
                        if base.as_deref() != Some(tip) {
                            summary.diverged += group.len();
                        }
                        continue;
                    }
                }
                candidates.extend(group);
            }
        }
        if candidates.is_empty() {
            return Ok(());
        }
        let guard = WriteGuard::only(&repo.root, &["reference-transaction"])?;
        self.verify(repo, false)?;
        let fresh = Repository::open(&repo.root)?;
        let refs: HashMap<_, _> = fresh.refs.iter().map(|r| (r.name.as_str(), r)).collect();
        let config = Config::read(&repo.root)?;
        let mut inactive = Vec::new();
        let mut current = None;
        for (local, upstream, branch, tip) in candidates {
            let Some(&source) = refs.get(upstream) else {
                summary.skipped += 1;
                continue;
            };
            let key = format!("branch.{}", local.short());
            if refs.get(local.name.as_str()) != Some(&local)
                || source.tip != tip
                || config.values(&format!("{key}.remote")) != [name]
                || config.values(&format!("{key}.merge")) != [format!("refs/heads/{branch}")]
            {
                summary.skipped += 1;
            } else if Some(&local.name) == repo.branch.as_ref() {
                if include_current {
                    current = Some((local, source));
                } else {
                    summary.skipped += 1;
                }
            } else {
                inactive.push((local, source));
            }
        }
        if !inactive.is_empty() {
            repo.check_head()?;
            let busy = occupied(&repo.root, repo.branch.as_deref())?;
            let total = inactive.len();
            inactive.retain(|(local, _)| !busy.contains(&local.name));
            summary.in_use = total - inactive.len();
            update_inactive(repo, &guard, &inactive)?;
            summary.updated += inactive.len();
        }
        if let Some((local, source)) = current {
            // Only the normal, guarded --ff-only path may write files. A
            // blocked checkout must not undo successful inactive updates.
            self.verify(&fresh, false)?;
            if occupied(&fresh.root, fresh.branch.as_deref())?.contains(&local.name) {
                summary.in_use += 1;
                return Ok(());
            }
            if let Err(error) = fresh.merge_step(
                &Revision::Named(source.clone()),
                &Revision::Named(local.clone()),
                MergeStep::FastForward,
            ) {
                summary.skipped += 1;
                summary.warning =
                    Some(format!("Could not fast-forward {}. {error}", local.short()));
                return Ok(());
            }
            summary.current = Some((local.tip.clone(), source.tip.clone()));
            summary.updated += 1;
        }
        Ok(())
    }
}

fn occupied(root: &Path, mut current: Option<&str>) -> Result<HashSet<String>> {
    let raw = run(git(root).args(["worktree", "list", "--porcelain", "-z"]))?;
    let mut busy = HashSet::new();
    let mut folder = None;
    for field in raw.split(|b| *b == 0) {
        if let Some(dir) = field.strip_prefix(b"worktree ") {
            folder = Some(path(dir)?);
        } else if field == b"detached" {
            // Rebase and bisect temporarily detach HEAD but still own the
            // original branch. Rebase --update-refs can reserve others too.
            let dir = folder
                .take()
                .ok_or_else(|| Error::other("Missing worktree path."))?;
            let admin = git_path(&dir, &["--absolute-git-dir"])?;
            for marker in [
                "rebase-merge/head-name",
                "rebase-apply/head-name",
                "rebase-merge/update-refs",
                "BISECT_START",
            ] {
                let file = admin.join(marker);
                if file.try_exists()? {
                    for line in fs::read_to_string(file)?.lines() {
                        if line.starts_with("refs/heads/") {
                            busy.insert(line.to_owned());
                        } else if marker == "BISECT_START" {
                            busy.insert(format!("refs/heads/{line}"));
                        }
                    }
                }
            }
        } else if let Some(name) = field.strip_prefix(b"branch ") {
            let name = std::str::from_utf8(name).map_err(Error::other)?;
            // A forced second checkout of the current branch also blocks it.
            if current == Some(name) {
                current = None;
            } else {
                busy.insert(name.to_owned());
            }
        }
    }
    if current.is_some() {
        return Err(Error::other(
            "The current worktree changed. Refresh and retry.",
        ));
    }
    Ok(busy)
}

fn update_inactive(repo: &Repository, guard: &WriteGuard, updates: &[(&Ref, &Ref)]) -> Result<()> {
    if updates.is_empty() {
        return Ok(());
    }
    // Lock each upstream once and compare both ends in one transaction.
    // A racing commit or fetch must never be overwritten.
    let mut input = tempfile::tempfile()?;
    let mut verified = HashSet::new();
    for (local, source) in updates {
        if verified.insert(&source.name) {
            writeln!(input, "verify {} {}", source.name, source.tip)?;
        }
        writeln!(input, "update {} {} {}", local.name, source.tip, local.tip)?;
    }
    input.rewind()?;
    run(guard
        .command(&repo.root)
        .args([
            "update-ref",
            "--no-deref",
            "-m",
            "fetch: fast-forward",
            "--stdin",
        ])
        .stdin(Stdio::from(input)))?;
    Ok(())
}

#[test]
fn advance_rechecks_both_tips_tracking_and_worktree_ownership_after_classification() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("repo");
    fs::create_dir(&root)?;
    let checkout = root.clone();
    let run_git = move |args: &[&str]| -> Result<()> {
        run(git(&checkout)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
            .args(args))?;
        Ok(())
    };
    run_git(&["init", "-b", "main"])?;
    run_git(&["remote", "add", "origin", "."])?;
    let id = |name| lookup(&root, &["rev-parse", name]).map(Option::unwrap);
    run_git(&["commit", "--allow-empty", "-m", "base"])?;
    let base = id("HEAD")?;
    run_git(&["update-ref", "refs/remotes/origin/trunk", "HEAD"])?;
    run_git(&["update-ref", "refs/remotes/origin/other", "HEAD"])?;
    for branch in ["ready", "moved", "untracked", "busy"] {
        run_git(&["branch", "--track", branch, "origin/trunk"])?;
    }
    run_git(&["branch", "--track", "stale", "origin/other"])?;
    run_git(&["commit", "--allow-empty", "-m", "middle"])?;
    let middle = id("HEAD")?;
    // Two distinct local tips exercise the batched walk across both upstreams.
    run_git(&["update-ref", "refs/heads/ready", "HEAD"])?;
    run_git(&["commit", "--allow-empty", "-m", "incoming"])?;
    let tip = id("HEAD")?;
    let mut fetched = String::new();
    for source in ["refs/remotes/origin/trunk", "refs/remotes/origin/other"] {
        run_git(&["update-ref", source, "HEAD"])?;
        fetched.push_str(&format!("  {base} {tip} {source}\n"));
    }

    // Reviewing the write hook pauses advance after all five branches have
    // qualified, so intervening edits require no timing or background process.
    let hooks = root.join(".git/hooks");
    fs::create_dir_all(&hooks)?;
    run_git(&["config", "core.hooksPath", hooks.to_str().unwrap()])?;
    let hook = hooks.join("reference-transaction");
    fs::write(&hook, "#!/bin/sh\nexit 0\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))?;
    }
    let repo = Repository::open(&root)?;
    let routes = Routes::read(&repo)?;
    let mut summary = FetchSummary::default();
    let (result, warnings) = crate::with_hook_permissions(
        move |hook| {
            assert_eq!(hook.name, "reference-transaction");
            run_git(&["update-ref", "refs/heads/moved", "HEAD~1"])?;
            run_git(&["update-ref", "refs/remotes/origin/other", "HEAD~1"])?;
            run_git(&["branch", "--unset-upstream", "untracked"])?;
            run_git(&["worktree", "add", "../linked", "busy"])
        },
        || routes.advance(&repo, "origin", fetched.as_bytes(), false, &mut summary),
    );
    result?;
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        (summary.updated, summary.skipped, summary.in_use),
        (1, 3, 1)
    );
    assert_eq!(id("ready")?, tip);
    assert_eq!(id("moved")?, middle);
    assert_eq!(id("origin/other")?, middle);
    for branch in ["stale", "untracked", "busy"] {
        assert_eq!(id(branch)?, base, "{branch}");
    }
    Ok(())
}
