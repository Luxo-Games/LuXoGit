//! Branch edits never check out files. Keep the intended integration target
//! independent of the upstream used by Git's own normal deletion check.
use crate::{
    Ref, RefKind, Repository, Revision, Side, WorktreeInUse,
    checkout::WriteGuard,
    git::{git, run},
    review::{active_operations, git_path},
    sync::valid_branch,
};
use std::{
    collections::HashMap,
    io::{Error, Result},
    path::PathBuf,
};

mod remote;
pub use remote::RemoteAccess;

pub struct DeletionReview {
    pub outside: Side,
    pub occupied: Option<WorktreeInUse>,
}

pub struct Candidate {
    pub branch: Ref,
    pub blocked: Option<&'static str>,
}

fn changed(branch: &Ref) -> Error {
    Error::other(format!(
        "{} moved, disappeared or changed tracking. Review the refreshed branches again.",
        branch.short()
    ))
}

impl Repository {
    /// The index and HEAD belong to a worktree, while refs may live elsewhere.
    pub fn git_directory(&self) -> Result<PathBuf> {
        git_path(&self.root, &["--absolute-git-dir"])
    }

    pub fn common_directory(&self) -> Result<PathBuf> {
        git_path(&self.root, &["--path-format=absolute", "--git-common-dir"])
    }

    pub(crate) fn check_local_snapshot(&self, branch: &Ref) -> Result<()> {
        if branch.kind != RefKind::Local
            || !branch.name.starts_with("refs/heads/")
            || !valid_branch(branch.short())
            || !self.refs.iter().any(|r| {
                r.kind == RefKind::Local
                    && r.name == branch.name
                    && r.tip == branch.tip
                    && r.upstream == branch.upstream
            })
        {
            return Err(Error::other(
                "Choose a local branch from the current history.",
            ));
        }
        Ok(())
    }

    fn branch_guard(&self, branch: &Ref) -> Result<WriteGuard> {
        self.check_local_snapshot(branch)?;
        self.check_head()?;
        let pending = active_operations(&self.root)?;
        if !pending.is_empty() {
            return Err(Error::other(format!(
                "Finish or abort the current operation first. {}",
                pending.join(", ")
            )));
        }
        WriteGuard::only(&self.root, &["reference-transaction"])
    }

    // Include the symbolic-ref and ownership markers so that replacing the
    // ref with an alias to the same commit cannot pass a confirmation.
    fn verify_local(&self, branch: &Ref, check_owner: bool) -> Result<()> {
        self.check_local_snapshot(branch)?;
        let record = run(git(&self.root).args([
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(upstream)%00%(symref)%00%(if)%(worktreepath)%(then)busy%(end)",
            "--", &branch.name
        ]))?;
        let prefix = format!(
            "{}\0{}\0{}\0\0",
            branch.name,
            branch.tip,
            branch.upstream.as_deref().unwrap_or_default()
        );
        match record.strip_prefix(prefix.as_bytes()) {
            Some(b"\n") => Ok(()),
            Some(b"busy\n") if !check_owner => Ok(()),
            Some(b"busy\n") => {
                if let Some(owner) = WorktreeInUse::find(&self.root, branch) {
                    return Err(Error::other(owner));
                }
                Err(Error::other(format!(
                    "{} is checked out in a worktree.",
                    branch.short()
                )))
            }
            _ => Err(changed(branch)),
        }
    }

    pub fn review_deletion(&self, branch: &Ref, target: &Ref) -> Result<DeletionReview> {
        self.check_head()?;
        let occupied = match self.verify_local(branch, true) {
            Ok(()) => None,
            Err(error) => {
                let Some(owner) = error
                    .get_ref()
                    .and_then(|e| e.downcast_ref::<WorktreeInUse>())
                else {
                    return Err(error);
                };
                Some(owner.clone())
            }
        };
        self.verify_local(target, false)?;
        let review = self.review(
            &Revision::Named(branch.clone()),
            &Revision::Named(target.clone()),
            false,
            50,
        )?;
        Ok(DeletionReview {
            outside: review.incoming,
            occupied,
        })
    }

    /// One reachability walk for the entire picker, even for thousands of
    /// local names. A moved or missing ref is ineligible until a fresh review.
    pub fn cleanup_candidates(&self, target: &Ref) -> Result<Vec<Candidate>> {
        self.check_head()?;
        self.verify_local(target, false)?;
        let data = run(git(&self.root).args([
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(if)%(worktreepath)%(then)busy%(end)%(symref)",
            "--merged",
            &target.tip,
            "--",
            "refs/heads",
        ]))?;
        let mut merged = HashMap::new();
        for line in std::str::from_utf8(&data).map_err(Error::other)?.lines() {
            let mut fields = line.split('\0');
            let (Some(name), Some(tip), Some(held)) = (fields.next(), fields.next(), fields.next())
            else {
                return Err(Error::other("Could not verify branch ownership."));
            };
            merged.insert(name, (tip, held));
        }
        Ok(self
            .refs
            .iter()
            .filter(|r| r.kind == RefKind::Local)
            .map(|r| {
                let blocked = if r.name == target.name {
                    Some("Integration target")
                } else if Some(&r.name) == self.branch.as_ref() {
                    Some("Current branch")
                } else {
                    match merged.get(r.name.as_str()) {
                        None => Some("Unmerged or unavailable"),
                        Some((tip, _)) if *tip != r.tip => Some("Tip changed"),
                        Some((_, "")) => None,
                        Some(_) => Some("In use by another worktree or symbolic ref"),
                    }
                };
                Candidate {
                    branch: r.clone(),
                    blocked,
                }
            })
            .collect())
    }

    pub fn delete_branch(&self, branch: &Ref, target: &Ref) -> Result<()> {
        if branch.name == target.name || Some(&branch.name) == self.branch.as_ref() {
            return Err(Error::other(
                "Keep the integration target and the checked-out branch.",
            ));
        }
        let guard = self.branch_guard(branch)?;
        self.check_local_snapshot(target)?;
        let merged = git(&self.root)
            .args(["merge-base", "--is-ancestor", &branch.tip, &target.tip])
            .output()?;
        if !merged.status.success() {
            return Err(Error::other(format!(
                "Cannot verify that {} is merged into {}. Compare before deleting.",
                branch.short(),
                target.short()
            )));
        }
        self.check_head()?;
        self.verify_local(target, false)?;
        self.verify_local(branch, true)?;
        // Git enforces worktree ownership again and its own upstream/HEAD
        // merge policy. A refusal is final, even for a merged candidate.
        run(guard
            .command(&self.root)
            .args(["branch", "-d", "--", branch.short()]))?;
        Ok(())
    }

    pub fn rename_branch(&self, branch: &Ref, name: &str) -> Result<()> {
        self.check_new_branch(name)?;
        let guard = self.branch_guard(branch)?;
        self.check_head()?;
        self.verify_local(branch, Some(&branch.name) != self.branch.as_ref())?;
        run(guard
            .command(&self.root)
            .args(["branch", "-m", "--", branch.short(), name]))?;
        let fresh = Repository::open(&self.root)?;
        let new_name = format!("refs/heads/{name}");
        let expected = if self.branch.as_ref() == Some(&branch.name) {
            Some(&new_name)
        } else {
            self.branch.as_ref()
        };
        if fresh.branch.as_ref() != expected
            || fresh.head != self.head
            || !fresh
                .refs
                .iter()
                .any(|r| r.name == new_name && r.tip == branch.tip && r.upstream == branch.upstream)
        {
            return Err(Error::other(
                "Git renamed the branch but its checkout, tip or upstream changed. Check the refreshed history.",
            ));
        }
        Ok(())
    }

    pub fn change_upstream(&self, branch: &Ref, upstream: Option<&Ref>) -> Result<()> {
        let guard = self.branch_guard(branch)?;
        let mut command = guard.command(&self.root);
        command.arg("branch");
        if let Some(remote) = upstream {
            if remote.kind != RefKind::Remote
                || !remote.name.starts_with("refs/remotes/")
                || !self.refs.iter().any(|r| {
                    r.kind == RefKind::Remote && r.name == remote.name && r.tip == remote.tip
                })
            {
                return Err(Error::other("Choose an existing remote-tracking branch."));
            }
            Revision::Named(remote.clone()).verify(&self.root)?;
            command.args(["--set-upstream-to", &remote.name]);
        } else {
            command.arg("--unset-upstream");
        }
        self.check_head()?;
        self.verify_local(branch, false)?;
        run(command.args(["--", branch.short()]))?;
        let mut expected = branch.clone();
        expected.upstream = upstream.map(|r| r.name.clone());
        let fresh = Repository::open(&self.root)?;
        fresh.verify_local(&expected, false).map_err(|_| Error::other(
            "Git changed the tracking configuration. Check the refreshed branch before continuing."
        ))
    }
}
