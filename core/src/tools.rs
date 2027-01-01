//! Explicit reviews for repository administration and less frequent Git operations.
//! The plan owns the exact inputs. On confirmation, read Git again before writing.
mod extensions;
mod sequence;
mod transfer;

use crate::{
    Repository, Revision, WorkingChanges,
    checkout::WriteGuard,
    git::{git, lookup, run, run_bounded},
    hosting::Connection,
    review::{active_operations, check_hidden_entries, git_path},
    sync::{Remote, Routes},
};
use std::{
    fs,
    io::{Error, Result, Write},
    path::{Path, PathBuf},
    process::Command,
};

pub use crate::hosting::reviews::{OpenRequest, PublishedRequests, REQUESTS_PER_PAGE};
pub use extensions::{External, Hosted, MergeResult, lfs_files, submodules};
pub(crate) use sequence::MARKER as SEQUENCE_MARKER;
pub use sequence::{Flow, Sequence, todo};
pub use transfer::DisplacedPage;

#[derive(Clone, Debug)]
pub enum Action {
    AddRemote(String, String),
    RenameRemote(String, String),
    EditRemote(String, String),
    RemoveRemote(String),
    Tag {
        name: String,
        commit: String,
        message: String,
    },
    DeleteTag(String),
    Publish {
        access: Access,
        target: Target,
    },
    Identity(Option<(String, String)>),
    AddWorktree {
        path: PathBuf,
        branch: String,
    },
    NewWorktree {
        path: PathBuf,
        branch: String,
        start: Revision,
    },
    RemoveWorktree(PathBuf),
    Export {
        path: PathBuf,
        commit: Option<String>,
        file: String,
    },
    Apply(PathBuf),
    Sign {
        key: String,
        message: String,
    },
    Sequence(Sequence),
    Flow(Flow),
    External(External),
    Hosted(Access, Hosted),
}

#[derive(Clone, Debug)]
pub enum Target {
    PushTag(String),
    DeleteTag(String),
    ForceBranch(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub name: String,
    pub endpoint: String,
    pub user: Option<String>,
    pub connection: Option<Connection>,
}

pub struct Plan {
    action: Action,
    root: PathBuf,
    head: Option<String>,
    branch: Option<String>,
    state: State,
    // Display data is independent of the snapshot checked before writing.
    displaced: Option<DisplacedPage>,
}

#[derive(Default, PartialEq, Eq)]
struct State {
    summary: String,
    payload: Vec<u8>,
    changes: Option<WorkingChanges>,
    routes: Option<Routes>,
    displaced_count: usize,
}

fn invalid(reason: &str) -> Error {
    Error::other(reason.to_owned())
}

fn stale() -> Error {
    invalid("The repository or reviewed inputs changed. Refresh and review again.")
}

fn text(cmd: &mut Command) -> Result<String> {
    Ok(String::from_utf8(run(cmd)?)
        .map_err(Error::other)?
        .trim_end()
        .to_owned())
}

fn read(root: &Path, args: &[&str]) -> Result<String> {
    text(git(root).args(args))
}

fn one_line(value: &str) -> Result<()> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(invalid(
            "Enter a nonempty value without line breaks or control characters.",
        ));
    }
    Ok(())
}

fn reference(root: &Path, namespace: &str, name: &str) -> Result<String> {
    one_line(name)?;
    if name.starts_with('-') || name.starts_with("refs/") || name.eq_ignore_ascii_case("HEAD") {
        return Err(invalid("Choose a short ref name."));
    }
    let full = format!("refs/{namespace}/{name}");
    read(root, &["check-ref-format", &full])?;
    Ok(full)
}

fn oid(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn commit(root: &Path, value: &str) -> Result<String> {
    one_line(value)?;
    let id = read(
        root,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{value}^{{commit}}"),
        ],
    )?;
    if !oid(&id) {
        return Err(invalid("Choose a single commit."));
    }
    Ok(id)
}

// A missing parent in Git's revision walk is only safe to interpret as
// an empty-tree comparison if the commit object itself has no parents.
fn require_root_commit(root: &Path, id: &str) -> Result<()> {
    if let Some(reason) = crate::changes::ancestry_blocker(root, id, &[])? {
        return Err(Error::other(reason));
    }
    Ok(())
}

fn clean(repo: &Repository) -> Result<()> {
    let blockers = crate::review::worktree_blockers(&repo.root)?;
    if !blockers.is_empty() {
        return Err(Error::other(format!(
            "A clean checkout is required. {}",
            blockers.join(", ")
        )));
    }
    Ok(())
}

fn checked_folder(path: &Path, branch: &str) -> Result<()> {
    if !path.is_absolute() || !path.is_dir() {
        return Err(invalid("Choose an existing folder by its absolute path."));
    }
    let root = path.canonicalize()?;
    // Refuse broken gitfiles, bare repositories and subfolders of another checkout.
    for dir in root.ancestors() {
        if dir.join(".git").symlink_metadata().is_ok()
            || (dir.join("HEAD").is_file()
                && dir.join("objects").is_dir()
                && dir.join("refs").is_dir())
        {
            return Err(invalid(
                "This folder is already in a repository. Use Open repository instead.",
            ));
        }
    }
    if git(path)
        .args(["rev-parse", "--git-dir"])
        .output()?
        .status
        .success()
    {
        return Err(invalid("This folder is already a Git repository."));
    }
    reference(path, "heads", branch)?;
    Ok(())
}

pub fn initialize(path: &Path, branch: &str) -> Result<Repository> {
    checked_folder(path, branch)?;
    run(git(path).args(["init", "--template=", "--initial-branch", branch]))?;
    Repository::open(path)
}

pub fn identity(repo: &Repository) -> Result<String> {
    let mut summary = String::new();
    for key in ["user.name", "user.email", "user.signingkey", "gpg.format"] {
        let value = lookup(
            &repo.root,
            &["config", "--show-scope", "--show-origin", "--get", key],
        )?
        .unwrap_or_else(|| "unset".into());
        summary.push_str(&format!("{key}   {value}\n"));
    }
    Ok(summary)
}

pub fn signing_key(repo: &Repository) -> Result<Option<String>> {
    lookup(&repo.root, &["config", "--get", "user.signingkey"])
}

pub fn worktrees(repo: &Repository) -> Result<String> {
    read(&repo.root, &["worktree", "list", "--porcelain"])
}

fn review_new_worktree(
    repo: &Repository,
    path: &Path,
    branch: &str,
    start: &Revision,
    state: &mut State,
) -> Result<String> {
    repo.check_new_branch(branch)?;
    let name = reference(&repo.root, "heads", branch)?;
    if lookup(&repo.root, &["show-ref", "--verify", "--quiet", &name])?.is_some() {
        return Err(invalid("A local branch already has this name."));
    }
    start.verify(&repo.root)?;
    if commit(&repo.root, start.id())? != start.id() {
        return Err(invalid("Choose an available graph commit or branch tip."));
    }
    let subject = read(
        &repo.root,
        &[
            "show",
            "-s",
            "--no-show-signature",
            "--no-notes",
            "--format=%H %s",
            start.id(),
            "--",
        ],
    )?;
    let parent = path
        .parent()
        .filter(|p| p.is_absolute() && p.is_dir())
        .ok_or_else(|| invalid("Choose an existing parent folder by its absolute path."))?;
    if path.file_name().is_none()
        || !matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    {
        return Err(invalid(
            "The destination is occupied. Choose an unused subfolder.",
        ));
    }
    let parent = parent.canonicalize()?;
    let common = git_path(&repo.root, &["--path-format=absolute", "--git-common-dir"])?;
    if parent.starts_with(repo.root.canonicalize()?) || parent.starts_with(common.canonicalize()?) {
        return Err(invalid(
            "Choose a parent outside the current checkout and its Git directory.",
        ));
    }
    // A symlink or junction in the parent must still target the reviewed directory.
    state.payload = parent.as_os_str().as_encoded_bytes().to_vec();
    let source = match start {
        Revision::Named(r) => r.name.as_str(),
        Revision::Commit(_) => "Graph commit",
    };
    Ok(format!(
        "Create branch {branch} and open its linked worktree\nStarting point · {source}\n{subject}\nDestination · {}\nThe current checkout, index and edits stay in place.",
        path.display()
    ))
}

fn removal(repo: &Repository, path: &Path) -> Result<String> {
    if !path.is_absolute() || path.symlink_metadata()?.file_type().is_symlink() {
        return Err(invalid("Choose the absolute path of a linked worktree."));
    }
    let child = Repository::open(path)?;
    if child.root.canonicalize()? != path.canonicalize()?
        || child.root.canonicalize()? == repo.root.canonicalize()?
        || !child.root.join(".git").is_file()
        || git_path(&child.root, &["--path-format=absolute", "--git-common-dir"])?
            != git_path(&repo.root, &["--path-format=absolute", "--git-common-dir"])?
    {
        return Err(invalid(
            "Choose another linked worktree of this repository.",
        ));
    }
    let edits = read(
        path,
        &[
            "status",
            "--porcelain=v1",
            "--ignored",
            "--untracked-files=all",
        ],
    )?;
    if !edits.is_empty() || !active_operations(path)?.is_empty() {
        return Err(Error::other(format!(
            "Cannot remove {}. Check for local edits, ignored files or active operations.\n{edits}",
            path.display()
        )));
    }
    check_hidden_entries(&mut git(&child.root), |name, flag| {
        Err(Error::other(format!(
            "Cannot remove {}. Git can hide edits to {} ({flag}). Review this path and its index flags in Git first.",
            child.root.display(),
            name.display()
        )))
    })?;
    let retained = match &child.branch {
        Some(_) => "The branch stays in the repository.".to_owned(),
        None => {
            let head = child.head.as_deref().ok_or_else(stale)?;
            let name = crate::checkout::retaining_reference(&child.root, head)?;
            format!("The detached commit remains reachable from {name}.")
        }
    };
    Ok(format!(
        "Remove the clean linked checkout and its folder\n{}\n{} at {}\n{retained}",
        child.root.display(),
        child.branch.as_deref().unwrap_or("Detached HEAD"),
        child.head.as_deref().unwrap_or("unborn")
    ))
}

const PATCH_LIMIT: u64 = 8 * 1024 * 1024;

fn patch(repo: &Repository, revision: Option<&str>, file: &str) -> Result<Vec<u8>> {
    let mut cmd = git(&repo.root);
    let base = if let Some(rev) = revision {
        let id = commit(&repo.root, rev)?;
        let parent = lookup(
            &repo.root,
            &["rev-parse", "-q", "--verify", &format!("{id}^1")],
        )?;
        if let Some(first) = &parent {
            // Pin both ends so even a concurrent change in clone depth
            // cannot turn the selected commit into a whole-tree patch.
            cmd.args(["diff", first, &id]);
        } else {
            require_root_commit(&repo.root, &id)?;
            cmd.args([
                "show",
                "--root",
                "--format=",
                "--no-show-signature",
                "--no-notes",
                &id,
            ]);
        }
        parent
    } else {
        cmd.args(["diff", "--cached"]);
        repo.head.clone()
    };
    if !file.is_empty() {
        // Check the paths of the very patch we will write. A pathspec
        // may include former directory children even with literal paths.
        cmd.args(["--numstat", "-z", "-p", "--no-renames"]);
    }
    cmd.args([
        "--binary",
        "--unified=3",
        "--submodule=short",
        "--ignore-submodules=none",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--",
    ]);
    if !file.is_empty() {
        cmd.arg(file);
    }
    let limit_error = "Choose a nonempty change up to 8 MiB.";
    // Bound the Git output while allowing a full-size patch plus one
    // numstat row (two 20-digit counts, two tabs, path and two NULs).
    let output_limit = if file.is_empty() {
        PATCH_LIMIT
    } else {
        PATCH_LIMIT + file.len() as u64 + 44
    };
    let mut bytes = run_bounded(&mut cmd, output_limit, limit_error)?;
    if !file.is_empty() && !bytes.is_empty() {
        let dependency = || {
            invalid(
                "This file depends on other paths. Review the full patch to export a file/directory replacement.",
            )
        };
        // A single numstat row ends with NUL followed by the extra NUL
        // separating it from the patch. A second row is outside scope.
        let end = bytes.iter().position(|&b| b == 0).ok_or_else(stale)?;
        let name = bytes[..end].splitn(3, |&b| b == b'\t').nth(2);
        let name = crate::inspect::path(name.ok_or_else(stale)?)?;
        let selected = Path::new(file);
        if name != selected.strip_prefix(".").unwrap_or(selected) || bytes.get(end + 1) != Some(&0)
        {
            return Err(dependency());
        }
        bytes.drain(..end + 2);
        // Adding a child alone cannot replace a file at an ancestor path.
        // The child's pathspec omits the required deletion of that file.
        let parents = name
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty());
        if parents.clone().next().is_some()
            && let Some(base) = base
        {
            let entries = run(git(&repo.root)
                .args(["ls-tree", "-z", &base, "--"])
                .args(parents))?;
            if entries
                .split(|&b| b == 0)
                .any(|e| !e.is_empty() && !e.starts_with(b"040000 "))
            {
                return Err(dependency());
            }
        }
    }
    if bytes.is_empty() || bytes.len() as u64 > PATCH_LIMIT {
        return Err(invalid(limit_error));
    }
    Ok(bytes)
}

fn patch_input(data: &[u8]) -> Result<fs::File> {
    use std::io::Seek;
    let mut input = tempfile::tempfile()?;
    input.write_all(data)?;
    input.rewind()?;
    Ok(input)
}

fn display_patch(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

// Git can accept a hunk without any unchanged lines by matching it at EOF,
// even when its header names a different position. A whole-file hunk is
// safe because Git also anchors it to the beginning of the file.
fn check_hunk<'a>(header: &[u8], lines: impl Iterator<Item = &'a [u8]>) -> Result<()> {
    let range = header.split(|&b| b == b' ').next().unwrap_or_default();
    let range = std::str::from_utf8(range).map_err(Error::other)?;
    let (start, count) = range.split_once(',').unwrap_or((range, "1"));
    let old = count.parse::<usize>().map_err(Error::other)?;
    if start == "0" || (start == "1" && old > 0) {
        return Ok(());
    }
    // Every old line is either a deletion or context. Stop at the first
    // context line, including an empty one from diff.suppressBlankEmpty.
    let removed = lines
        .take_while(|line| matches!(line.first(), Some(b'+' | b'-' | b'\\')))
        .filter(|line| line.starts_with(b"-"))
        .take(old)
        .count();
    if removed == old {
        return Err(invalid(
            "This patch lacks context to place a change safely. Export it again with surrounding lines.",
        ));
    }
    Ok(())
}

fn check_patch(root: &Path, data: &[u8]) -> Result<()> {
    let mut lines = data.split(|&b| b == b'\n');
    let mut extended = false;
    let mut executable = false;
    while let Some(line) = lines.next() {
        if let Some(header) = line.strip_prefix(b"@@ -") {
            check_hunk(header, lines.clone())?;
            extended = false;
        } else if line.starts_with(b"diff --git ") {
            extended = true;
        } else if line.starts_with(b"--- ") || line == b"GIT binary patch" {
            extended = false;
        } else if extended {
            // Worktree-only Git apply ignores gitlinks and can silently
            // drop the executable bit. Refuse the entire patch up front.
            let mode = line.trim_ascii_end();
            if matches!(
                mode,
                b"old mode 160000"
                    | b"new mode 160000"
                    | b"new file mode 160000"
                    | b"deleted file mode 160000"
            ) || (mode.starts_with(b"index ") && mode.ends_with(b" 160000"))
            {
                return Err(invalid(
                    "This patch changes a submodule pointer. Apply it in Git with the index instead.",
                ));
            }
            executable |= matches!(
                mode,
                b"old mode 100755" | b"new mode 100755" | b"new file mode 100755"
            );
        }
    }
    if executable
        && (cfg!(windows)
            || lookup(root, &["config", "--bool", "--get", "core.filemode"])?.as_deref()
                == Some("false"))
    {
        return Err(invalid(
            "This checkout cannot apply the executable bit through working files alone. Apply the patch in Git with the index instead.",
        ));
    }
    run(git(root)
        .args(["apply", "--check", "--whitespace=nowarn", "-"])
        .stdin(patch_input(data)?))?;
    Ok(())
}

fn validate_url(root: &Path, name: &str, url: &str) -> Result<()> {
    let remote = Remote::parse(name.to_owned(), url.to_owned())?;
    if remote.host().is_none() && !Path::new(url).is_absolute() && !url.starts_with("file:///") {
        return Err(invalid(
            "Use an HTTPS or SSH address or an absolute local path.",
        ));
    }
    if read(
        root,
        &[
            "-c",
            &format!("remote.{name}.url={url}"),
            "ls-remote",
            "--get-url",
            "--",
            url,
        ],
    )? != url
    {
        return Err(invalid(
            "This URL would be rewritten by Git. Check the URL mappings.",
        ));
    }
    Ok(())
}

fn remote_review(
    repo: &Repository,
    action: &Action,
    name: &str,
    state: &mut State,
) -> Result<String> {
    let root = &repo.root;
    reference(root, "remotes", name)?;
    if name.contains('/') {
        return Err(invalid("Choose a remote name without slashes."));
    }
    let routes = Routes::read(repo)?;
    let existing = routes.remote(name);
    let summary = if let Action::AddRemote(_, url) = action {
        if existing.is_some() {
            return Err(invalid("That remote already exists."));
        }
        validate_url(root, name, url)?;
        format!("Add {name} → {url}\nNo fetch will run.")
    } else {
        let remote = existing.ok_or_else(|| invalid("Select a configured remote."))?;
        let tracking = read(
            root,
            &[
                "for-each-ref",
                "--format=%(refname)  %(objectname)",
                &format!("refs/remotes/{name}/"),
            ],
        )?;
        let affected = read(
            root,
            &[
                "for-each-ref",
                "--format=%(refname)  %(upstream)",
                "refs/heads/",
            ],
        )?
        .lines()
        .filter(|l| l.contains(&format!("  refs/remotes/{name}/")))
        .collect::<Vec<_>>()
        .join("\n");
        let change = match action {
            Action::RenameRemote(_, new) => {
                reference(root, "remotes", new)?;
                if new.contains('/') || routes.remote(new).is_some() {
                    return Err(invalid("Choose a new, unused remote name."));
                }
                format!("Rename {name} to {new}")
            }
            Action::EditRemote(_, url) => {
                validate_url(root, name, url)?;
                if lookup(
                    root,
                    &["config", "--get", &format!("remote.{name}.pushurl")],
                )?
                .is_some()
                {
                    return Err(invalid(
                        "Remove the separate push URL in Git before changing this destination.",
                    ));
                }
                format!("Change {name} to {url}\nReview the account before the next transfer.")
            }
            _ => {
                format!("Remove {name} and its local tracking records. The server stays unchanged.")
            }
        };
        format!(
            "{change}\nCurrent address   {}\nTracking branches\n{tracking}\nLocal upstreams\n{affected}",
            remote.endpoint()
        )
    };
    state.routes = Some(routes);
    Ok(summary)
}

impl Action {
    fn check_checkout(&self, repo: &Repository) -> Result<()> {
        match self {
            Self::Sequence(_) => sequence::check_checkout(repo),
            _ => repo.check_head(),
        }
    }

    pub fn review(self, repo: &Repository) -> Result<Plan> {
        self.check_checkout(repo)?;
        let state = self.snapshot(repo)?;
        let mut plan = Plan {
            action: self,
            root: repo.root.clone(),
            head: repo.head.clone(),
            branch: repo.branch.clone(),
            state,
            displaced: None,
        };
        if plan.state.displaced_count > 0 {
            plan.show_displaced_page(0)?;
        }
        Ok(plan)
    }

    fn snapshot(&self, repo: &Repository) -> Result<State> {
        use Action::*;
        let root = &repo.root;
        let mut state = State::default();
        state.summary = match self {
            AddRemote(name, _)
            | RenameRemote(name, _)
            | EditRemote(name, _)
            | RemoveRemote(name) => remote_review(repo, self, name, &mut state)?,
            Tag {
                name,
                commit: at,
                message,
            } => {
                let tag = reference(root, "tags", name)?;
                if lookup(root, &["rev-parse", "--verify", "-q", &tag])?.is_some() {
                    return Err(invalid("This tag already exists."));
                }
                let id = commit(root, at)?;
                state.payload = id.as_bytes().to_vec();
                format!(
                    "Create {} {tag} at {id}\n{message}",
                    if message.is_empty() {
                        "lightweight tag"
                    } else {
                        "annotated tag"
                    }
                )
            }
            DeleteTag(name) => {
                let tag = reference(root, "tags", name)?;
                let id = read(root, &["show-ref", "--verify", "--hash", &tag])?;
                state.payload = id.as_bytes().to_vec();
                format!("Delete local {tag} at {id}. Remote tags stay unchanged.")
            }
            Publish { access, target } => transfer::review(repo, access, target, &mut state)?,
            Identity(values) => {
                let current = identity(repo)?;
                let change = if let Some((name, email)) = values {
                    one_line(name)?;
                    one_line(email)?;
                    format!("Set local author to {name} <{email}>")
                } else {
                    "Remove local author overrides and inherit Git settings".to_owned()
                };
                format!("{change}\n\nEffective configuration\n{current}")
            }
            AddWorktree { path, branch } => {
                if !path.is_absolute()
                    || path.symlink_metadata().is_ok()
                    || !path.parent().is_some_and(Path::is_dir)
                {
                    return Err(invalid(
                        "Choose an unused absolute folder name in an existing parent.",
                    ));
                }
                let name = reference(root, "heads", branch)?;
                let id = read(root, &["show-ref", "--verify", "--hash", &name])?;
                format!(
                    "Create and open {}\n{name} at {id}\n\n{}",
                    path.display(),
                    worktrees(repo)?
                )
            }
            NewWorktree {
                path,
                branch,
                start,
            } => review_new_worktree(repo, path, branch, start, &mut state)?,
            RemoveWorktree(path) => removal(repo, path)?,
            Export { path, commit, file } => {
                if !path.is_absolute() || path.symlink_metadata().is_ok() {
                    return Err(invalid("Select a new absolute file path."));
                }
                state.payload = patch(repo, commit.as_deref(), file)?;
                format!(
                    "Export to {}\n{}",
                    path.display(),
                    display_patch(&state.payload)
                )
            }
            Apply(path) => {
                if !path.is_absolute()
                    || !path.symlink_metadata()?.is_file()
                    || path.metadata()?.len() > PATCH_LIMIT
                {
                    return Err(invalid("Choose a regular patch file up to 8 MiB."));
                }
                state.payload = fs::read(path)?;
                check_patch(root, &state.payload)?;
                format!(
                    "Apply to working files only. Staging stays unchanged.\n{}",
                    display_patch(&state.payload)
                )
            }
            Sign { key, message } => {
                one_line(key)?;
                if message.trim().is_empty() {
                    return Err(invalid("Enter a commit message."));
                }
                let changes = repo.working_changes()?;
                if !changes.operations.is_empty() {
                    return Err(invalid("Finish the current operation before signing."));
                }
                if let Some(reason) = changes.commit_blocker() {
                    return Err(Error::other(reason));
                }
                state.changes = Some(changes);
                format!(
                    "Sign staged changes using {key}\n{}\n{message}\n\n{}",
                    identity(repo)?,
                    read(
                        root,
                        &[
                            "diff",
                            "--cached",
                            "--no-ext-diff",
                            "--no-textconv",
                            "--stat"
                        ]
                    )?
                )
            }
            Sequence(sequence) => sequence.review(repo, &mut state)?,
            Flow(flow) => flow.review(repo)?,
            External(tool) => tool.review(repo, &mut state)?,
            Hosted(access, action) => action.review(repo, access, &mut state)?,
        };
        Ok(state)
    }
}

impl Plan {
    pub fn summary(&self) -> &str {
        self.displaced
            .as_ref()
            .map_or(&self.state.summary, |page| &page.summary)
    }

    fn recheck(&self, repo: &Repository) -> Result<()> {
        self.action.check_checkout(repo)?;
        if self.state != self.action.snapshot(repo)? {
            return Err(stale());
        }
        Ok(())
    }

    pub fn apply(self, repo: &Repository) -> Result<String> {
        use Action::*;
        let root = &repo.root;
        self.action.check_checkout(repo)?;
        if self.root != *root || self.branch != repo.branch || self.head != repo.head {
            return Err(stale());
        }
        // A permission prompt can stay open indefinitely. Prepare all hooks
        // for the command before the final HEAD and reviewed-state checks.
        let guard = match &self.action {
            Export { path, .. } => {
                self.recheck(repo)?;
                fs::File::create_new(path)?.write_all(&self.state.payload)?;
                return Ok(format!(
                    "Exported {} bytes to {}",
                    self.state.payload.len(),
                    path.display()
                ));
            }
            Publish { access, target } => return transfer::publish(repo, access, target, &self),
            Sequence(sequence) => return sequence.execute(repo, &self),
            AddWorktree { branch, .. } => {
                let tip = commit(root, &format!("refs/heads/{branch}"))?;
                WriteGuard::for_worktree(root, &tip)?
            }
            NewWorktree { start, .. } => WriteGuard::for_worktree(root, start.id())?,
            _ => WriteGuard::new(root, "", "", &[])?,
        };
        self.recheck(repo)?;
        let command = || guard.command(root);
        let id = || std::str::from_utf8(&self.state.payload).map_err(Error::other);
        match &self.action {
            AddRemote(name, url) => run(command().args(["remote", "add", "--", name, url]))?,
            RenameRemote(name, new) => run(command().args(["remote", "rename", "--", name, new]))?,
            EditRemote(name, url) => run(command().args(["remote", "set-url", "--", name, url]))?,
            RemoveRemote(name) => run(command().args(["remote", "remove", "--", name]))?,
            Tag { name, message, .. } => {
                let mut cmd = command();
                cmd.args(["-c", "tag.gpgSign=false", "tag", "--no-sign"]);
                if !message.is_empty() {
                    cmd.args(["-a", "--cleanup=verbatim", "-m", message]);
                }
                run(cmd.args(["--", name, id()?]))?
            }
            DeleteTag(name) => run(command().args([
                "update-ref",
                "--no-deref",
                "-d",
                &format!("refs/tags/{name}"),
                id()?,
            ]))?,
            Identity(values) => {
                for (key, value) in [
                    ("user.name", values.as_ref().map(|v| &v.0)),
                    ("user.email", values.as_ref().map(|v| &v.1)),
                ] {
                    if let Some(value) = value {
                        run(command().args(["config", "--local", "--replace-all", key, value]))?;
                    } else if lookup(root, &["config", "--local", "--get", key])?.is_some() {
                        run(command().args(["config", "--local", "--unset-all", key]))?;
                    }
                }
                return identity(repo);
            }
            AddWorktree { path, branch } => run(command()
                .args(["worktree", "add", "--"])
                .arg(path)
                .arg(branch))?,
            NewWorktree {
                path,
                branch,
                start,
            } => {
                // Git accepts existing empty folders. Reserve the name ourselves
                // so even one created just after review can never be reused.
                fs::create_dir(path)?;
                let result = run(command()
                    .args(["worktree", "add", "--no-track", "-b", branch, "--"])
                    .arg(path)
                    .arg(start.id()));
                if let Err(error) = result {
                    // Only remove the empty folder we reserved. A Git hook can
                    // fail after checkout, leaving a usable tree with files.
                    let _ = fs::remove_dir(path);
                    return Err(Error::other(format!(
                        "Check the worktree list and branch before retrying. {error}"
                    )));
                }
                let linked = Repository::open(path)?;
                if linked.head.as_deref() != Some(start.id())
                    || linked.branch != Some(format!("refs/heads/{branch}"))
                    || linked.root.canonicalize()? != path.canonicalize()?
                {
                    return Err(invalid(
                        "The linked checkout differs from the review. Check the worktree list before opening it.",
                    ));
                }
                return Ok("Created the linked checkout.".into());
            }
            RemoveWorktree(path) => run(command().args(["worktree", "remove", "--"]).arg(path))?,
            Apply(_) => run(command()
                .args(["apply", "--whitespace=nowarn", "-"])
                .stdin(patch_input(&self.state.payload)?))?,
            Sign { key, message } => {
                let (summary, body) = message.split_once('\n').unwrap_or((message, ""));
                let id = repo.commit_staged_signed(
                    self.state.changes.as_ref().ok_or_else(stale)?,
                    summary,
                    body,
                    key,
                )?;
                return Ok(format!(
                    "Created {id}\n{}",
                    signature(repo, &id).unwrap_or_else(|e| e.to_string())
                ));
            }
            Export { .. } | Publish { .. } | Sequence(_) => {
                unreachable!("handled before the shared guard")
            }
            Flow(flow) => return flow.execute(repo),
            External(tool) => return tool.execute(repo, &self.state),
            Hosted(access, action) => return action.execute(repo, access, &self.state),
        };
        Ok("Completed. The repository has been refreshed.".into())
    }
}

pub fn signature(repo: &Repository, revision: &str) -> Result<String> {
    let id = commit(&repo.root, revision)?;
    read(
        &repo.root,
        &[
            "show",
            "-s",
            "--no-notes",
            "--format=%H%nSignature status   %G?%nSigner   %GS%nKey   %GK%n%GG",
            &id,
        ],
    )
}
