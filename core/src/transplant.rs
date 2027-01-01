//! Single-commit cherry-picks, reverts and one-parent squash merges. Git has no
//! SQUASH_HEAD. Bind our pending operation to the lifetime of SQUASH_MSG
//! (or CHERRY_PICK_HEAD) and remember the paths eligible for an abort.
use crate::{
    Checkout, Diff, Forecast, Ref, RefKind, Repository, Revision, WorkingChanges,
    checkout::WriteGuard,
    git::{diagnostic, git, lookup, run},
    inspect::path,
    review::{forecast_patch, git_path, worktree_blockers},
};
use std::{
    fs,
    io::{Error, Result, Write},
    path::{Path, PathBuf},
};

const MARKER: &str = "LUXOGIT_TRANSPLANT";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transplant {
    Squash,
    /// Mainline parent number (1-based), required only for a merge commit.
    CherryPick(Option<usize>),
    /// For merge commits, choose the 1-based parent whose changes to keep.
    Revert(Option<usize>),
}

#[derive(Debug)]
pub struct TransplantPlan {
    pub parents: Vec<String>,
    pub diff: Option<Diff>,
    pub message: String,
    pub forecast: Forecast,
    pub blockers: Vec<String>,
    pub checkout: bool,
}

fn stale() -> Error {
    Error::other("The patch or destination changed. Review the operation again.")
}

fn valid(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}

// Use the same comparison tree for the preview and whole-file conflicts.
// Callers verify that an empty parent list represents a true root first.
pub(crate) fn patch_parent(
    root: &Path,
    parents: &[String],
    mainline: Option<usize>,
) -> Result<String> {
    match (parents, mainline) {
        ([], None) => Ok(String::from_utf8(run(git(root).args([
            "hash-object",
            "-t",
            "tree",
            "--stdin",
        ]))?)
        .map_err(Error::other)?
        .trim()
        .to_owned()),
        ([single], None) => Ok(single.clone()),
        ([_, _, ..], Some(n)) if n > 0 && n <= parents.len() => Ok(parents[n - 1].clone()),
        _ => Err(stale()),
    }
}

impl Transplant {
    fn file(self) -> &'static str {
        match self {
            Self::Squash => "SQUASH_MSG",
            Self::CherryPick(_) => "CHERRY_PICK_HEAD",
            Self::Revert(_) => "REVERT_HEAD",
        }
    }
}

fn guard(root: &Path, source: &str, dest: &Ref, op: Transplant) -> Result<WriteGuard> {
    if lookup(root, &["config", "--bool", "--get", "commit.gpgSign"])?.as_deref() == Some("true")
        || lookup(
            root,
            &["config", "--bool", "--get", "merge.verifySignatures"],
        )?
        .as_deref()
            == Some("true")
        || lookup(
            root,
            &[
                "config",
                "--name-only",
                "--get-regexp",
                r"^merge\..*\.driver$",
            ],
        )?
        .is_some()
        || (op == Transplant::Squash
            && lookup(
                root,
                &[
                    "config",
                    "--get",
                    &format!("branch.{}.mergeOptions", dest.short()),
                ],
            )?
            .is_some())
    {
        return Err(Error::other(
            "Custom merge options or signing requirements need an external Git operation.",
        ));
    }
    WriteGuard::new(
        root,
        &dest.tip,
        source,
        &[
            "pre-commit",
            "post-commit",
            "prepare-commit-msg",
            "commit-msg",
            "pre-merge-commit",
            "post-merge",
            "post-rewrite",
            "post-checkout",
        ],
    )
}

impl Repository {
    pub fn transplant_preview(
        &self,
        source: &Revision,
        target: &Revision,
        op: Transplant,
    ) -> Result<TransplantPlan> {
        self.plan_transplant(source, target, op)
            .map(|(plan, _)| plan)
    }

    fn plan_transplant(
        &self,
        source: &Revision,
        target: &Revision,
        op: Transplant,
    ) -> Result<(TransplantPlan, Vec<u8>)> {
        let Revision::Named(dest) = target else {
            return Err(stale());
        };
        let known = |r: &Ref| {
            self.refs
                .iter()
                .any(|seen| seen.name == r.name && seen.tip == r.tip && seen.kind == r.kind)
        };
        if !target.local() || !known(dest) || !dest.name.starts_with("refs/heads/") {
            return Err(stale());
        }
        self.check_head()?;
        self.verify_pair(source, target)?;
        let root = &self.root;
        let id = source.id();
        let checkout = self.branch.as_ref() != Some(&dest.name);
        let revert = matches!(op, Transplant::Revert(_));
        let mut blockers = worktree_blockers(root)?;
        let mut parents = vec![];
        let message;
        let base = match (op, source) {
            (Transplant::Squash, Revision::Named(r))
                if r.kind == RefKind::Local && known(r) && r.name != dest.name =>
            {
                message = format!("Squash merge {} into {}", r.short(), dest.short());
                let bases =
                    lookup(root, &["merge-base", "--all", &dest.tip, id])?.unwrap_or_default();
                if bases.lines().count() != 1 || !valid(&bases) {
                    blockers.push("A squash preview needs a single verified common base.".into());
                    None
                } else {
                    if bases == id {
                        blockers.push("Already up to date.".into());
                    }
                    Some(bases)
                }
            }
            (Transplant::CherryPick(parent) | Transplant::Revert(parent), Revision::Commit(_)) => {
                let selected = lookup(
                    root,
                    &["rev-parse", "--verify", "-q", &format!("{id}^{{commit}}")],
                )?;
                if selected.as_deref() != Some(id) {
                    return Err(stale());
                }
                let description = run(git(root).args([
                    "show",
                    "-s",
                    "--no-color",
                    "--no-show-signature",
                    "--no-notes",
                    "--format=%P%x00%B",
                    id,
                    "--",
                ]))?;
                let description = String::from_utf8_lossy(&description);
                let (list, body) = description.split_once('\0').ok_or_else(stale)?;
                message = if revert {
                    format!(
                        "Revert \"{}\"\n\nThis reverts commit {id}.",
                        body.lines().next().unwrap_or_default()
                    )
                } else {
                    body.trim().to_owned()
                };
                parents = list.split_whitespace().map(str::to_owned).collect();
                if let Some(reason) = crate::changes::ancestry_blocker(root, id, &parents)? {
                    blockers.push(reason);
                    None
                } else if parents.len() > 1 && parent.is_none() {
                    blockers.push("Choose the parent to compare against.".into());
                    None
                } else {
                    Some(patch_parent(root, &parents, parent)?)
                }
            }
            _ => return Err(stale()),
        };
        // Reverting applies the original commit → chosen parent patch.
        // The commit itself becomes the three-way merge base.
        let diff = base.as_ref().map(|base| {
            if revert {
                Diff::between(id, base)
            } else {
                Diff::between(base, id)
            }
        });
        let mut additions = vec![];
        let forecast = if let Some(base) = base {
            let (incoming, from) = if revert {
                (base.as_str(), Some(id))
            } else if op == Transplant::Squash {
                (id, None)
            } else {
                (id, Some(base.as_str()))
            };
            match forecast_patch(root, &dest.tip, incoming, from) {
                Ok((tree, forecast, paths)) => {
                    additions = paths;
                    // A tentative conflict tree can retain our blob (e.g.
                    // for binary files). The user must still choose a side.
                    if matches!(forecast, Forecast::Clean)
                        && lookup(
                            root,
                            &["rev-parse", "--verify", &format!("{}^{{tree}}", dest.tip)],
                        )? == Some(tree)
                        && blockers.is_empty()
                    {
                        blockers.push("This patch makes no changes on the target.".into());
                    }
                    forecast
                }
                Err(error) => {
                    blockers.push("Refresh the preview after resolving the obstruction.".into());
                    Forecast::Unavailable(error.to_string())
                }
            }
        } else {
            Forecast::NotNeeded
        };
        if !checkout && let Err(error) = crate::hooks::preview(|| guard(root, id, dest, op)) {
            blockers.push(error.to_string());
        }
        self.verify_pair(source, target)?;
        Ok((
            TransplantPlan {
                parents,
                diff,
                message,
                forecast,
                blockers,
                checkout,
            },
            additions,
        ))
    }

    pub fn transplant(
        &self,
        source: &Revision,
        target: &Revision,
        op: Transplant,
        checkout: bool,
    ) -> Result<()> {
        let (plan, additions) = self.plan_transplant(source, target, op)?;
        if !plan.blockers.is_empty() {
            return Err(Error::other(plan.blockers.join(" · ")));
        }
        let Revision::Named(dest) = target else {
            return Err(stale());
        };
        if plan.checkout != checkout {
            return Err(stale());
        }
        if checkout {
            return self.checkout_checked(&Checkout::Branch(dest.clone()), Some(source));
        }
        let root = &self.root;
        let dir = git_path(root, &["--absolute-git-dir"])?;
        let id = source.id();
        let guard = guard(root, id, dest, op)?;
        let mut command = guard.command(root);
        command.args([
            "-c",
            "rerere.enabled=false",
            "-c",
            "merge.conflictStyle=merge",
            "-c",
            "commit.gpgSign=false",
        ]);
        match op {
            Transplant::Squash => {
                command.args([
                    "merge",
                    "--strategy=ort",
                    "--squash",
                    "--no-commit",
                    "--ff",
                    "--no-overwrite-ignore",
                    "--no-autostash",
                    "--no-edit",
                    "--no-stat",
                    "--no-progress",
                    "--",
                    &format!("{id}^{{commit}}"),
                ]);
            }
            Transplant::CherryPick(parent) | Transplant::Revert(parent) => {
                command.args([
                    if matches!(op, Transplant::Revert(_)) {
                        "revert"
                    } else {
                        "cherry-pick"
                    },
                    "--strategy=ort",
                    "--no-edit",
                    "--no-gpg-sign",
                ]);
                if let Some(n) = parent {
                    command.args(["--mainline", &n.to_string()]);
                }
                command.arg(id);
            }
        }
        if self.head.as_ref() != Some(&dest.tip) || !worktree_blockers(root)?.is_empty() {
            return Err(stale());
        }
        self.check_head()?;
        self.verify_pair(source, target)?;
        // A hook review can outlive a change to the shallow boundary even
        // when neither commit ID has moved.
        if op != Transplant::Squash
            && lookup(
                root,
                &[
                    "show",
                    "-s",
                    "--no-show-signature",
                    "--no-notes",
                    "--format=%P",
                    id,
                    "--",
                ],
            )?
            .as_deref()
                != Some(&plan.parents.join(" "))
        {
            return Err(Error::other(
                "Commit ancestry changed. Deepen the clone if needed and refresh the preview.",
            ));
        }
        crate::forward::check_ignored_additions(root, &additions)?;
        let out = command.output()?;
        if out.status.success() && op != Transplant::Squash {
            if lookup(root, &["symbolic-ref", "-q", "HEAD"])?.as_ref() != Some(&dest.name)
                || lookup(
                    root,
                    &[
                        "show",
                        "-s",
                        "--format=%P",
                        "--no-show-signature",
                        "--no-notes",
                        "HEAD",
                    ],
                )?
                .as_ref()
                    != Some(&dest.tip)
            {
                return Err(stale());
            }
            return Ok(());
        }
        if !out.status.success()
            && (out.status.code() != Some(1)
                || !dir.join(op.file()).try_exists()?
                || run(git(root).args(["ls-files", "-u", "-z"]))?.is_empty())
        {
            return Err(diagnostic(if out.stderr.is_empty() {
                &out.stdout
            } else {
                &out.stderr
            }));
        }
        self.check_head()?;
        let stamp = stamp(&dir.join(op.file()))?;
        let paths = run(git(root).args([
            "diff",
            "--name-only",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "-z",
            "HEAD",
            "--",
        ]))?;
        let mut marker = tempfile::NamedTempFile::new_in(&dir)?;
        let number = match op {
            Transplant::Squash => 0,
            Transplant::CherryPick(n) | Transplant::Revert(n) => n.unwrap_or(0),
        };
        write!(
            marker,
            "{id}\0{}\0{}\0{}\0{stamp}\0{number}\0{}\0",
            dest.tip,
            dest.name,
            op.file(),
            plan.message
        )?;
        marker.write_all(&paths)?;
        marker.persist(dir.join(MARKER)).map_err(|e| e.error)?;
        source.verify(root)
    }

    pub fn abort_transplant(&self, reviewed: &WorkingChanges) -> Result<()> {
        let pending = pending(self)?.ok_or_else(stale)?;
        let dest = self
            .refs
            .iter()
            .find(|r| Some(&r.name) == self.branch.as_ref())
            .ok_or_else(stale)?;
        let root = &self.root;
        let guard = guard(root, &pending.id, dest, pending.op)?;
        if reviewed
            .files
            .iter()
            .any(|f| f.staged.is_some() && !pending.paths.contains(&f.path))
        {
            return Err(Error::other(
                "Unstage unrelated files before aborting this operation.",
            ));
        }
        if *reviewed != self.working_changes()? || reviewed.transplant != Some(pending.op) {
            return Err(stale());
        }
        self.check_head()?;
        let mut cmd = guard.command(root);
        cmd.args(["-c", "rerere.enabled=false"]);
        match pending.op {
            Transplant::CherryPick(_) => cmd.args(["cherry-pick", "--abort"]),
            Transplant::Revert(_) => cmd.args(["revert", "--abort"]),
            Transplant::Squash => cmd.args(["reset", "--merge", "HEAD"]),
        };
        run(&mut cmd)?;
        self.check_head()?;
        if pending_file_active(root)? {
            return Err(stale());
        }
        Ok(())
    }
}

fn stamp(file: &Path) -> Result<u128> {
    let meta = file.symlink_metadata()?;
    if !meta.is_file() {
        return Err(stale());
    }
    Ok(meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(Error::other)?
        .as_nanos())
}

pub(crate) struct Pending {
    pub op: Transplant,
    pub id: String,
    pub message: String,
    pub paths: std::collections::BTreeSet<PathBuf>,
}

fn pending_file_active(root: &Path) -> Result<bool> {
    let dir = git_path(root, &["--absolute-git-dir"])?;
    Ok(dir.join("SQUASH_MSG").try_exists()?
        || dir.join("CHERRY_PICK_HEAD").try_exists()?
        || dir.join("REVERT_HEAD").try_exists()?)
}

pub(crate) fn pending(repo: &Repository) -> Result<Option<Pending>> {
    let dir = git_path(&repo.root, &["--absolute-git-dir"])?;
    let file = dir.join(MARKER);
    if !file.try_exists()?
        || (!dir.join("SQUASH_MSG").try_exists()?
            && !dir.join("CHERRY_PICK_HEAD").try_exists()?
            && !dir.join("REVERT_HEAD").try_exists()?)
    {
        return Ok(None);
    }
    let meta = file.symlink_metadata()?;
    if !meta.is_file() || meta.len() > 16 * 1024 * 1024 {
        return Err(stale());
    }
    let bytes = fs::read(file)?;
    let mut fields = bytes.split(|b| *b == 0);
    let mut field = || std::str::from_utf8(fields.next().ok_or_else(stale)?).map_err(Error::other);
    let id = field()?;
    let head = field()?;
    let branch = field()?;
    let kind = field()?;
    let time = field()?.parse::<u128>().map_err(|_| stale())?;
    let parent = field()?.parse::<usize>().map_err(|_| stale())?;
    let message = field()?.to_owned();
    let op = match kind {
        "SQUASH_MSG" => Transplant::Squash,
        "CHERRY_PICK_HEAD" => Transplant::CherryPick((parent != 0).then_some(parent)),
        "REVERT_HEAD" => Transplant::Revert((parent != 0).then_some(parent)),
        _ => return Err(stale()),
    };
    let active = dir.join(kind);
    if !valid(id)
        || !active.try_exists()?
        || stamp(&active)? != time
        || Some(head) != repo.head.as_deref()
        || Some(branch) != repo.branch.as_deref()
        || (kind != "SQUASH_MSG" && fs::read_to_string(active)?.trim() != id)
    {
        return Ok(None);
    }
    let paths = fields
        .filter(|b| !b.is_empty())
        .map(path)
        .collect::<Result<std::collections::BTreeSet<_>>>()?;
    Ok(Some(Pending {
        op,
        id: id.to_owned(),
        message,
        paths,
    }))
}
