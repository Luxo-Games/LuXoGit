//! Moving a local tip requires a review tied to that branch, index and
//! checkout. Re-read remote reachability and hard-reset obstructions at apply.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TipEdit {
    Amend,
    Undo,
    Reset(ResetMode, String),
}

#[derive(Debug, Eq, PartialEq)]
pub struct TipReview {
    pub edit: TipEdit,
    pub old: String,
    pub parents: Vec<String>,
    pub message: String,
    pub published: usize,
    pub blocked: Option<String>,
    pub obstructions: Vec<PathBuf>,
    snapshot: WorkingChanges,
    fingerprints: Vec<(PathBuf, [u8; 32])>,
}

impl TipReview {
    pub fn files(&self) -> &[WorkingFile] {
        &self.snapshot.files
    }

    pub fn destination(&self) -> Option<&str> {
        match &self.edit {
            TipEdit::Amend => None,
            TipEdit::Undo => self.parents.first().map(String::as_str),
            TipEdit::Reset(_, id) => Some(id),
        }
    }
}

#[derive(Debug)]
pub struct Amendment {
    id: String,
    source: WorkingChanges,
    staged: bool,
    tree: String,
    bytes: Vec<u8>,
}

impl Amendment {
    pub fn id(&self) -> &str {
        &self.id
    }
}

fn string(bytes: Vec<u8>) -> Result<String> {
    Ok(String::from_utf8(bytes)
        .map_err(Error::other)?
        .trim_end()
        .to_owned())
}

// Count the commits displaced from this branch that are reachable through
// remote-tracking refs. HEAD itself may be unpublished while a parent is shared.
fn published(root: &Path, old: &str, target: Option<&str>) -> Result<usize> {
    let Some(target) = target else {
        return Ok(usize::from(
            !run(git(root).args([
                "for-each-ref",
                "--count=1",
                "--format=%(refname)",
                "--contains",
                old,
                "refs/remotes",
            ]))?
            .is_empty(),
        ));
    };
    let count = |local_only: bool| -> Result<usize> {
        let mut cmd = git(root);
        cmd.args(["rev-list", "--count", old, "--not", target]);
        if local_only {
            cmd.arg("--remotes");
        }
        string(run(cmd.arg("--"))?)?.parse().map_err(Error::other)
    };
    count(false)?.checked_sub(count(true)?).ok_or_else(stale)
}

fn key(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(p.to_string_lossy().to_lowercase())
    }
    #[cfg(not(windows))]
    {
        p.to_owned()
    }
}

fn paths(raw: &[u8]) -> impl Iterator<Item = Result<PathBuf>> {
    raw.split(|b| *b == 0).filter(|s| !s.is_empty()).map(path)
}

fn hard_risks(root: &Path, target: &str, review: &mut TipReview) -> Result<()> {
    // A hard reset can overwrite ignored files as well as ? entries. Include
    // both directions of file/directory replacement and skip unrelated files.
    let flags = run(git(root).args(["ls-files", "-v", "-z"]))?;
    if flags
        .split(|b| *b == 0)
        .any(|s| !s.is_empty() && s[0] != b'H')
    {
        return Err(Error::other(
            "Review sparse or assume-unchanged index entries in Git before a hard reset.",
        ));
    }
    let tree = run(git(root).args(["ls-tree", "-r", "-z", "--name-only", target, "--"]))?;
    let tracked = paths(&tree)
        .map(|p| p.map(|p| key(&p)))
        .collect::<Result<BTreeSet<_>>>()?;
    let others = run(git(root).args(["ls-files", "--others", "-z"]))?;
    for file in paths(&others) {
        let file = file?;
        let item = key(&file);
        if item.ancestors().any(|a| tracked.contains(a))
            || tracked
                .range(item.clone()..)
                .next()
                .is_some_and(|p| p.starts_with(&item))
        {
            review.obstructions.push(file);
        }
    }
    // Send literal, NUL-delimited paths on stdin. Bound Git's attribute
    // output independently of the size of the checkout or command line.
    for batch in review.snapshot.files.chunks(512) {
        let paths = names(
            batch
                .iter()
                .filter(|f| f.staged.is_some() || f.unstaged != Some('?')),
        );
        crate::checkout::check_path_filters(root, &paths, None)?;
    }
    let edits = review
        .snapshot
        .files
        .iter()
        .filter(|f| f.unstaged.is_some_and(|s| s != '?' && s != 'D'))
        .map(|f| &f.path);
    for file in edits.chain(&review.obstructions) {
        crate::file::checked(root, file, false)?.ok_or_else(stale)?;
        // Compare raw bytes, not Git object IDs. Read again late in each
        // review, including at confirmation and for ignored obstructions.
        let hash = work::file_hash(&root.join(file))?;
        review.fingerprints.push((file.clone(), hash));
    }
    Ok(())
}

impl Repository {
    pub fn review_tip(&self, edit: TipEdit) -> Result<TipReview> {
        let root = &self.root;
        let old = self
            .head
            .clone()
            .ok_or_else(|| Error::other("There is no commit yet."))?;
        let snapshot = self.working_changes()?;
        if self
            .branch
            .as_ref()
            .is_none_or(|b| !b.starts_with("refs/heads/"))
            || !snapshot.operations.is_empty()
            || snapshot.files.iter().any(|f| f.unmerged)
        {
            return Err(Error::other(
                "Check out a local branch and finish any active Git operation first.",
            ));
        }
        let description = string(run(git(root).args([
            "show",
            "-s",
            "--no-color",
            "--no-show-signature",
            "--no-notes",
            "--format=%P%x00%B",
            &old,
            "--",
        ]))?)?;
        let (parents, message) = description.split_once('\0').ok_or_else(stale)?;
        let parents = parents
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut review = TipReview {
            edit,
            old,
            parents,
            message: message.into(),
            published: 0,
            snapshot,
            obstructions: vec![],
            fingerprints: vec![],
            blocked: None,
        };
        let reset = match &review.edit {
            TipEdit::Reset(_, id) => {
                crate::Revision::Commit(id.clone()).verify(root)?;
                if lookup(
                    root,
                    &[
                        "rev-parse",
                        "--verify",
                        "-q",
                        "--end-of-options",
                        &format!("{id}^{{commit}}"),
                    ],
                )?
                .as_ref()
                    != Some(id)
                {
                    return Err(stale());
                }
                Some(id.as_str())
            }
            _ => None,
        };
        review.published = published(root, &review.old, reset)?;
        match &review.edit {
            TipEdit::Amend => {
                review.blocked = ancestry_blocker(root, &review.old, &review.parents)?;
            }
            TipEdit::Undo => {
                review.blocked = if review.published > 0 {
                    Some("This tip is on a remote-tracking branch. Revert it to preserve shared history.".into())
                } else if review.parents.len() != 1 {
                    Some("Undo needs a tip with exactly one parent.".into())
                } else if !review.snapshot.files.is_empty() {
                    Some("Undo needs a clean working tree and index.".into())
                } else {
                    None
                };
            }
            TipEdit::Reset(ResetMode::Hard, target) => {
                hard_risks(root, &target.clone(), &mut review)?
            }
            _ => {}
        }
        self.check_changes(&review.snapshot)?;
        Ok(review)
    }

    fn validate_tip(&self, review: &TipReview) -> Result<()> {
        if self.review_tip(review.edit.clone())? != *review {
            return Err(stale());
        }
        if let Some(reason) = &review.blocked {
            return Err(Error::other(reason.clone()));
        }
        Ok(())
    }

    pub fn reset_tip(&self, review: &TipReview) -> Result<()> {
        let mode = match review.edit {
            TipEdit::Undo | TipEdit::Reset(ResetMode::Soft, _) => "--soft",
            TipEdit::Reset(ResetMode::Mixed, _) => "--mixed",
            TipEdit::Reset(ResetMode::Hard, _) => "--hard",
            TipEdit::Amend => return Err(stale()),
        };
        let target = review.destination().ok_or_else(stale)?;
        let root = &self.root;
        let head = self.head.as_ref().ok_or_else(stale)?;
        crate::Revision::Commit(target.into()).verify(root)?;
        let guard = WriteGuard::new(
            root,
            head,
            if mode == "--hard" { target } else { head },
            &[],
        )?;
        self.validate_tip(review)?;
        // Git locks the index and writes ORIG_HEAD and the reflog.
        run(guard
            .command(root)
            .args(["reset", mode, "--no-recurse-submodules", target, "--"]))?;
        self.verify_tip(target)
    }

    fn verify_tip(&self, id: &str) -> Result<()> {
        if lookup(&self.root, &["symbolic-ref", "-q", "HEAD"])? != self.branch
            || lookup(&self.root, &["rev-parse", "--verify", "HEAD^{commit}"])?.as_deref()
                != Some(id)
        {
            return Err(Error::other(
                "HEAD changed again. Inspect the refreshed branch.",
            ));
        }
        Ok(())
    }

    fn amend_guard(&self) -> Result<WriteGuard> {
        if lookup(&self.root, &["config", "--bool", "--get", "commit.gpgSign"])?.as_deref()
            == Some("true")
        {
            return Err(Error::other(
                "This checkout requires signed commits. Amend with Git.",
            ));
        }
        self.changes_guard(&[
            "pre-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
            "post-rewrite",
        ])
    }

    /// Build the exact replacement in memory. Previewing a staged tree uses
    /// a private index and object directory, avoiding even loose tree writes.
    pub fn plan_amendment(
        &self,
        review: &TipReview,
        message: &str,
        staged: bool,
    ) -> Result<Amendment> {
        if message.trim().is_empty() || message.contains('\0') || review.edit != TipEdit::Amend {
            return Err(Error::other("Enter a commit message before amending."));
        }
        let guard = crate::hooks::preview(|| self.amend_guard())?;
        self.validate_tip(review)?;
        let root = &self.root;
        let old = String::from_utf8(run(git(root).args(["cat-file", "commit", &review.old]))?)
            .map_err(Error::other)?;
        let (header, _) = old.split_once("\n\n").ok_or_else(stale)?;
        if header.lines().any(|s| {
            !["tree ", "parent ", "author ", "committer "]
                .iter()
                .any(|p| s.starts_with(p))
        }) {
            return Err(Error::other(
                "Amend signed or specially encoded commits in Git to review their extra headers.",
            ));
        }
        let tree = if staged {
            let temp = tempfile::tempdir()?;
            let index = temp.path().join("index");
            copy_index(
                &git_path(root, &["--path-format=absolute", "--git-path", "index"])?,
                &fs::File::create_new(&index)?,
            )?;
            let objects = git_path(root, &["--path-format=absolute", "--git-path", "objects"])?;
            string(run(guard
                .command(root)
                .env("GIT_INDEX_FILE", &index)
                .env("GIT_OBJECT_DIRECTORY", temp.path())
                .env(
                    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                    std::env::join_paths([objects]).map_err(Error::other)?,
                )
                .args(["-c", "core.splitIndex=false", "write-tree"]))?)?
        } else {
            header
                .lines()
                .next()
                .and_then(|s| s.strip_prefix("tree "))
                .ok_or_else(stale)?
                .to_owned()
        };
        let mut contents = format!("tree {tree}\n");
        for line in header
            .lines()
            .filter(|s| s.starts_with("parent ") || s.starts_with("author "))
        {
            contents.push_str(line);
            contents.push('\n');
        }
        let committer = string(run(git(root).args(["var", "GIT_COMMITTER_IDENT"]))?)?;
        contents.push_str(&format!("committer {committer}\n\n{}\n", message.trim()));
        let bytes = contents.into_bytes();
        let id = string(run(git(root)
            .args(["hash-object", "-t", "commit", "--stdin"])
            .stdin(input(&bytes)?))?)?;
        if id == review.old {
            return Err(Error::other("The proposed commit matches the current tip."));
        }
        self.check_changes(&review.snapshot)?;
        Ok(Amendment {
            id,
            source: review.snapshot.clone(),
            staged,
            tree,
            bytes,
        })
    }

    pub fn amend_tip(&self, review: &TipReview, proposal: &Amendment) -> Result<()> {
        let root = &self.root;
        let index = Index::new(root, self.amend_guard()?)?;
        self.validate_tip(review)?;
        let branch = self.branch.as_deref().ok_or_else(stale)?;
        if review.edit != TipEdit::Amend
            || proposal.source != review.snapshot
            || (proposal.staged
                && string(run(index.command(root).arg("write-tree"))?)? != proposal.tree)
        {
            return Err(stale());
        }
        // Amend publishes a reviewed object with update-ref. Git won't
        // dispatch commit hooks for that plumbing command.
        if ["pre-commit", "prepare-commit-msg", "commit-msg"]
            .iter()
            .any(|name| index.guard.has_hook(name))
        {
            if !proposal.staged {
                run(index.command(root).args(["read-tree", &review.old]))?;
            }
            let message = index.work.path().join("COMMIT_EDITMSG");
            let (_, body) = std::str::from_utf8(&proposal.bytes)
                .map_err(Error::other)?
                .split_once("\n\n")
                .ok_or_else(stale)?;
            let body = body.as_bytes();
            fs::write(&message, body)?;
            for name in ["pre-commit", "prepare-commit-msg", "commit-msg"] {
                if index.guard.has_hook(name) {
                    let mut cmd = index.command(root);
                    cmd.env("GIT_EDITOR", ":").args(["hook", "run", name]);
                    if name != "pre-commit" {
                        cmd.arg("--").arg(&message);
                    }
                    if name == "prepare-commit-msg" {
                        cmd.args(["commit", &review.old]);
                    }
                    run(&mut cmd)?;
                }
            }
            if fs::read(&message)? != body
                || string(run(index.command(root).arg("write-tree"))?)? != proposal.tree
            {
                return Err(Error::other(
                    "A hook changed the reviewed amendment. The branch was left unchanged. Review the hook edits in Git.",
                ));
            }
            self.validate_tip(review)?;
        }
        let id = string(run(index
            .command(root)
            .args(["hash-object", "-w", "-t", "commit", "--stdin"])
            .stdin(input(&proposal.bytes)?))?)?;
        if id != proposal.id {
            return Err(stale());
        }
        self.check_head()?;
        run(index.command(root).args([
            "update-ref",
            "-m",
            "commit (amend)",
            branch,
            &id,
            &review.old,
        ]))?;
        if index.guard.has_hook("post-commit")
            && let Err(error) = run(index.command(root).args(["hook", "run", "post-commit"]))
        {
            crate::hooks::post_failure("post-commit", error);
        }
        if index.guard.has_hook("post-rewrite") {
            let mapping = index.work.path().join("rewritten");
            if let Err(error) =
                fs::write(&mapping, format!("{} {id}\n", review.old)).and_then(|_| {
                    run(index
                        .command(root)
                        .args(["hook", "run", "--to-stdin"])
                        .arg(mapping)
                        .args(["post-rewrite", "--", "amend"]))
                })
            {
                crate::hooks::post_failure("post-rewrite", error);
            }
        }
        self.verify_tip(&id)
    }
}
