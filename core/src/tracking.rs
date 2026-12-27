//! Branch details use only the references in the loaded snapshot and local
//! objects. The shared Git command builder disables lazy object retrieval.
use crate::{
    Ref, RefKind, Repository,
    git::{git, run},
};
use std::path::Path;

pub(crate) fn counts(root: &Path, local: &str, upstream: &str) -> Option<(usize, usize)> {
    if ![local, upstream]
        .iter()
        .all(|id| matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return None;
    }
    if local == upstream {
        return Some((0, 0));
    }
    // A shallow boundary can make Git count only part of either side.
    let shallow = run(git(root).args(["rev-parse", "--is-shallow-repository"])).ok()?;
    if shallow.trim_ascii() != b"false" {
        return None;
    }
    let raw = run(git(root).args([
        "rev-list",
        "--left-right",
        "--count",
        "--end-of-options",
        &format!("{local}...{upstream}"),
        "--",
    ]))
    .ok()?;
    let mut nums = std::str::from_utf8(&raw).ok()?.split_whitespace();
    Some((nums.next()?.parse().ok()?, nums.next()?.parse().ok()?))
}

impl Repository {
    /// Local-only commits, then upstream-only commits. Never infer the
    /// configured upstream from two similar short names.
    pub fn tracking_counts(&self, local: &Ref) -> Option<(usize, usize)> {
        let name = local.upstream.as_ref()?;
        let upstream = self.refs.iter().find(|r| r.name == *name)?;
        counts(&self.root, &local.tip, &upstream.tip)
    }

    /// Unix time of a recorded fetch update to this exact remote-tracking
    /// branch. A no-op fetch need not leave evidence. Never return the reflog
    /// message, which can include a private transport URL.
    pub fn recorded_fetch(&self, remote: &Ref) -> Option<i64> {
        if remote.kind != RefKind::Remote || !remote.name.starts_with("refs/remotes/") {
            return None;
        }
        let raw = run(git(&self.root).args([
            "reflog",
            "show",
            "-n1",
            "--no-show-signature",
            "--no-notes",
            "--date=unix",
            "--format=%gD",
            "--grep-reflog=^fetch ",
            "--grep-reflog=^pull ",
            "--end-of-options",
            &remote.name,
            "--",
        ]))
        .ok()?;
        std::str::from_utf8(&raw)
            .ok()?
            .trim_end()
            .strip_prefix(&remote.name)?
            .strip_prefix("@{")?
            .strip_suffix('}')?
            .parse()
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracking_observes_renamed_upstream_and_only_its_recorded_fetch() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let command = |args: &[&str]| {
            run(git(root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .args([
                    "-c",
                    "user.name=Folio",
                    "-c",
                    "user.email=folio@example.org",
                ])
                .args(args))
            .unwrap();
        };
        command(&["init", "-q", "-b", "main"]);
        command(&["commit", "--allow-empty", "-qm", "base"]);
        command(&["remote", "add", "origin", "."]);
        let remote = "refs/remotes/origin/trunk";
        command(&[
            "update-ref",
            "-m",
            "update by push",
            "refs/remotes/origin/main",
            "HEAD",
        ]);
        command(&[
            "update-ref",
            "-m",
            "fetch origin: fast-forward",
            remote,
            "HEAD",
        ]);
        command(&["branch", "--set-upstream-to", "origin/trunk", "main"]);
        command(&["commit", "--allow-empty", "-qm", "local"]);
        let repo = Repository::open(root).unwrap();
        let branch = &repo.refs[0];
        let named = |name| repo.refs.iter().find(|r| r.name == name).unwrap();
        assert_eq!(repo.tracking_counts(branch), Some((1, 0)));
        assert!(repo.recorded_fetch(named(remote)).is_some());
        assert_eq!(repo.recorded_fetch(named("refs/remotes/origin/main")), None);
        command(&["update-ref", "-d", remote]);
        assert_eq!(repo.tracking_counts(branch), Some((1, 0)));
        let refreshed = Repository::open(root).unwrap();
        assert!(refreshed.refs[0].upstream.is_some());
        assert_eq!(refreshed.tracking_counts(&refreshed.refs[0]), None);
        // A shallow boundary must not be reported as a complete history.
        std::fs::write(root.join(".git/shallow"), format!("{}\n", branch.tip)).unwrap();
        assert_eq!(repo.tracking_counts(branch), None);
        assert_eq!(counts(root, &branch.tip, &branch.tip), Some((0, 0)));
    }
}
