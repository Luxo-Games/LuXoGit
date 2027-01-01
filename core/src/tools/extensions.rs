use super::*;
use crate::hosting::reviews::Project;

#[derive(Clone, Debug)]
pub enum Hosted {
    Create {
        source: String,
        target: String,
        title: String,
    },
    Comment {
        number: u64,
        message: String,
    },
    Protect {
        branch: String,
        enable: bool,
    },
}

impl Access {
    fn project(&self) -> Result<Project> {
        let connection = self.connection.as_ref().ok_or_else(|| {
            invalid("Connect and select a verified HTTPS account for this project first.")
        })?;
        Project::new(connection, &self.endpoint, self.user.as_deref())
    }

    pub fn open_requests(&self, repo: &Repository, page: u32) -> Result<Vec<OpenRequest>> {
        self.routes(repo)?;
        let requests = self.project()?.open_requests(page)?;
        self.routes(repo)?;
        Ok(requests)
    }

    pub fn published_requests(&self, repo: &Repository, source: &str) -> Result<PublishedRequests> {
        self.routes(repo)?;
        reference(&repo.root, "heads", source)?;
        let requests = self.project()?.published_requests(source)?;
        self.routes(repo)?;
        Ok(requests)
    }

    pub fn inspect_request(&self, repo: &Repository, number: u64) -> Result<String> {
        self.routes(repo)?;
        let diff = self.project()?.inspect(number)?.0;
        self.routes(repo)?;
        Ok(diff)
    }

    pub fn rules(&self, repo: &Repository, branch: &str) -> Result<(String, bool)> {
        self.routes(repo)?;
        reference(&repo.root, "heads", branch)?;
        self.project()?.rules(branch)
    }
}

impl Hosted {
    pub(super) fn review(
        &self,
        repo: &Repository,
        access: &Access,
        state: &mut State,
    ) -> Result<String> {
        state.routes = Some(access.routes(repo)?);
        let subject = match self {
            Self::Create {
                source,
                target,
                title,
            } => {
                reference(&repo.root, "heads", source)?;
                reference(&repo.root, "heads", target)?;
                one_line(title)?;
                if source == target {
                    return Err(invalid("Choose different source and target branches."));
                }
                if access.connection.is_none() {
                    return Err(invalid("Connect a verified account first."));
                }
                format!(
                    "Open request   {source} → {target}\n{title}\nBoth branches must already exist on this project."
                )
            }
            Self::Comment { number, message } => {
                if message.trim().is_empty() {
                    return Err(invalid("Enter your review."));
                }
                let (description, tip) = access.project()?.inspect(*number)?;
                state.payload = tip.into_bytes();
                format!("Post review comment\n{message}\n\n{description}")
            }
            Self::Protect { branch, enable } => {
                reference(&repo.root, "heads", branch)?;
                let project = access.project()?;
                let (description, allowed) = project.rules(branch)?;
                if !allowed {
                    return Err(invalid("This account lacks permission to edit protection."));
                }
                format!("{}\n{description}", project.change_label(*enable))
            }
        };
        Ok(format!(
            "{}   {}\n{subject}",
            access.endpoint,
            access.user.as_deref().unwrap_or_default()
        ))
    }

    pub(super) fn execute(
        &self,
        repo: &Repository,
        access: &Access,
        state: &State,
    ) -> Result<String> {
        let project = access.project()?;
        state
            .routes
            .as_ref()
            .ok_or_else(stale)?
            .verify(repo, false)?;
        match self {
            Self::Create {
                source,
                target,
                title,
            } => project.create(source, target, title),
            Self::Comment { number, message } => project.comment(
                *number,
                std::str::from_utf8(&state.payload).map_err(Error::other)?,
                message,
            ),
            Self::Protect { branch, enable } => project.protect(branch, *enable),
        }
    }
}

#[derive(Clone, Debug)]
pub enum External {
    LfsTrack(String),
    LfsFetch(String),
    Submodule(String),
    Custom {
        name: String,
        program: PathBuf,
        args: Vec<String>,
    },
    Diff {
        program: PathBuf,
        file: PathBuf,
        old: String,
        new: String,
    },
}

fn application(program: &Path, root: &Path) -> Result<Command> {
    if !program.is_absolute() || !program.is_file() {
        return Err(invalid("Select the absolute path to a trusted executable."));
    }
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.current_dir(root).stdin(std::process::Stdio::null());
    Ok(cmd)
}

pub fn submodules(repo: &Repository) -> Result<String> {
    read(&repo.root, &["submodule", "status"])
}

pub fn lfs_files(repo: &Repository) -> Result<String> {
    let output = read(&repo.root, &["lfs", "ls-files", "--long", "--size"])?;
    let dir =
        git_path(&repo.root, &["--path-format=absolute", "--git-common-dir"])?.join("lfs/objects");
    let mut result = String::from("*  Downloaded content     –  Pointer in checkout\n");
    for line in output.lines() {
        let id = line
            .split_ascii_whitespace()
            .next()
            .filter(|s| oid(s))
            .ok_or_else(stale)?;
        let available = dir.join(&id[..2]).join(&id[2..4]).join(id).is_file();
        result.push_str(if available {
            "Cached   "
        } else {
            "Missing in standard cache   "
        });
        result.push_str(line);
        result.push('\n');
    }
    Ok(result)
}

fn module_review(root: &Path, path: &str) -> Result<String> {
    one_line(path)?;
    if path.contains('\\')
        || !Path::new(path)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(invalid("Select a repository-relative submodule path."));
    }
    // Git C-quotes non-ASCII paths by default unless records end in NUL.
    let raw = read(root, &["ls-files", "--stage", "-z", "--", path])?;
    let select_one = || invalid("Select one tracked submodule path.");
    let entry = raw.strip_suffix('\0').ok_or_else(select_one)?;
    let (meta, recorded) = entry.split_once('\t').ok_or_else(select_one)?;
    if recorded != path
        || !meta
            .strip_prefix("160000 ")
            .and_then(|rest| rest.strip_suffix(" 0"))
            .is_some_and(oid)
    {
        return Err(select_one());
    }
    let config = read(
        root,
        &[
            "config",
            "--file",
            ".gitmodules",
            "-z",
            "--get-regexp",
            r"^submodule\..*\.path$",
        ],
    )?;
    let mut keys = config.split_terminator('\0').filter_map(|record| {
        let (key, value) = record.split_once('\n')?;
        (value == path).then_some(key.strip_suffix(".path")?)
    });
    let key = keys.next().ok_or_else(stale)?;
    if keys.next().is_some() {
        return Err(invalid("Multiple submodules use the selected path."));
    }
    let key = format!("{key}.url");
    let url = lookup(root, &["config", "--get", &key])?.unwrap_or(read(
        root,
        &["config", "--file", ".gitmodules", "--get", &key],
    )?);
    let remote = Remote::parse("submodule".into(), url.clone())?;
    if remote.host().is_none() {
        return Err(invalid(
            "Only HTTPS and SSH submodules can be initialized here.",
        ));
    }
    let folder = root.join(path);
    let current = if folder.join(".git").exists() {
        let edits = read(
            &folder,
            &[
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
                "--ignored",
                "--ignore-submodules=none",
            ],
        )?;
        if !edits.is_empty() || !active_operations(&folder)?.is_empty() {
            return Err(Error::other(format!(
                "Submodule has local changes or an active operation\n{edits}"
            )));
        }
        let actual = read(&folder, &["remote", "get-url", "origin"])?;
        if actual != url {
            return Err(invalid(
                "The submodule remote differs from the recorded URL.",
            ));
        }
        commit(&folder, "HEAD")?
    } else {
        "Uninitialized".into()
    };
    Ok(format!(
        "Initialize or update {path} from {url} using Git credentials\nCurrent   {current}\nRecorded   {entry}"
    ))
}

impl External {
    pub(super) fn review(&self, repo: &Repository, state: &mut State) -> Result<String> {
        let root = &repo.root;
        match self {
            Self::LfsTrack(pattern) => {
                one_line(pattern)?;
                if pattern.starts_with('-') {
                    return Err(invalid("Choose a pattern without a leading dash."));
                }
                if crate::file::checked(root, Path::new(".gitattributes"), false)?.is_some() {
                    state.payload = fs::read(root.join(".gitattributes"))?;
                }
                Ok(format!(
                    "Update .gitattributes for {pattern}\n{}",
                    read(root, &["lfs", "track", "--dry-run", pattern])?
                ))
            }
            Self::LfsFetch(name) => {
                let routes = Routes::read(repo)?;
                let remote = routes.remote(name).ok_or_else(stale)?;
                let description = format!(
                    "Fetch LFS objects for HEAD from {name}   {}\nGit LFS uses its own credentials and endpoint configuration. Working files stay unchanged.",
                    remote.endpoint()
                );
                state.routes = Some(routes);
                Ok(description)
            }
            Self::Submodule(path) => module_review(root, path),
            Self::Custom {
                name,
                program,
                args,
            } => {
                one_line(name)?;
                application(program, root)?;
                Ok(format!(
                    "Run {name} with your user permissions\nFolder   {}\nExecutable   {}\nArguments, one per line\n{}",
                    root.display(),
                    program.display(),
                    args.join("\n")
                ))
            }
            Self::Diff {
                program,
                file,
                old,
                new,
            } => {
                application(program, root)?;
                let before = commit(root, old)?;
                let after = commit(root, new)?;
                repo.commit_text(&before, file)?;
                repo.commit_text(&after, file)?;
                state.payload = format!("{before}\n{after}").into_bytes();
                Ok(format!(
                    "Open temporary copies of {} in {}\n{before}\n{after}",
                    file.display(),
                    program.display()
                ))
            }
        }
    }

    pub(super) fn execute(&self, repo: &Repository, state: &State) -> Result<String> {
        let root = &repo.root;
        match self {
            Self::LfsTrack(pattern) => read(root, &["lfs", "track", pattern]),
            Self::LfsFetch(name) => {
                run(git(root)
                    .env("GCM_INTERACTIVE", "never")
                    .args(["lfs", "fetch", name, "HEAD"]))
                .map_err(|_| {
                    invalid(
                        "Git LFS could not fetch the objects. Check its endpoint and credentials.",
                    )
                })?;
                lfs_files(repo)
            }
            Self::Submodule(path) => {
                run(git(root)
                    .env("GIT_ALLOW_PROTOCOL", "https:ssh")
                    .env("GCM_INTERACTIVE", "never")
                    .args(["submodule", "update", "--init", "--checkout", "--", path]))
                .map_err(|_| {
                    invalid(
                        "Submodule update failed. Inspect its local edits, URL and credentials.",
                    )
                })?;
                submodules(repo)
            }
            Self::Custom { program, args, .. } => {
                let out = application(program, root)?.args(args).output()?;
                Ok(format!(
                    "{}\n{}\n{}",
                    out.status,
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ))
            }
            Self::Diff { program, file, .. } => {
                let dir = tempfile::tempdir()?;
                let mut cmd = application(program, root)?;
                for (id, side) in std::str::from_utf8(&state.payload)
                    .map_err(Error::other)?
                    .lines()
                    .zip(["old", "new"])
                {
                    let version = dir.path().join(side);
                    fs::create_dir(&version)?;
                    let copy = version.join(file.file_name().ok_or_else(stale)?);
                    fs::write(&copy, repo.commit_text(id, file)?)?;
                    cmd.arg(copy);
                }
                Ok(format!("External diff   {}", cmd.status()?))
            }
        }
    }
}

pub struct MergeResult {
    resolution: crate::Resolution,
    pub text: String,
}

impl MergeResult {
    pub fn open(repo: &Repository, program: &Path, file: &Path) -> Result<Self> {
        let resolution = repo.resolution(file)?;
        let dir = tempfile::tempdir()?;
        let mut cmd = application(program, &repo.root)?;
        for (name, version) in [
            ("base", resolution.base.as_deref().unwrap_or("")),
            ("current", &resolution.current),
            ("incoming", &resolution.incoming),
            ("result", resolution.disk_text()),
        ] {
            let path = dir.path().join(name);
            fs::write(&path, version)?;
            cmd.arg(path);
        }
        if !cmd.status()?.success() {
            return Err(invalid(
                "External merge cancelled or failed. The conflict stays unresolved.",
            ));
        }
        let result = dir.path().join("result");
        let meta = result.symlink_metadata()?;
        if !meta.is_file() || meta.len() > 512 * 1024 {
            return Err(invalid("Expected a text result up to 512 KiB."));
        }
        let text = fs::read_to_string(result)?;
        if text == resolution.disk_text() {
            return Err(invalid(
                "No result returned. The conflict stays unresolved.",
            ));
        }
        Ok(Self { resolution, text })
    }

    pub fn save(self, repo: &Repository) -> Result<String> {
        repo.save_resolution(&self.resolution, &self.text)?;
        Ok("Saved the reviewed resolution. Stage it in Changes when ready.".into())
    }
}
