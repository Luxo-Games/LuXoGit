"""Publish only the signed build, then verify every public file before enabling updates."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

# The release workflow uses isolated Python. Import only from the reviewed checkout.
if sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from release_authorization import REPOSITORY as REPO, verify_current
from publish_r2 import FEED, check_public, digest, verified_packages, version_key


BASE = f"https://github.com/{REPO}/releases/download/"
TRANSITION = "v0.1.0-alpha.12"
INSTALL = (
    "On Windows x64, check prerequisites with setup.cmd and open LuXoGit.exe. "
    "On Linux x86-64, use glibc 2.39+ and an OpenGL desktop. Run ./setup.sh and then ./luxogit. "
    "Both builds use Git 2.45+ on PATH. On first launch or in Check dependencies, you can install "
    "Difftastic and review optional sign-in tools including Git Credential Manager on Linux. "
    "These unsigned test builds change real files and Git history. Try the included SampleRepository first."
)


def release_state(tag, macos_arm64, notes):
    """Return uploaded assets for a retry, or None for a new Preview."""
    version = version_key(tag[1:])
    if version <= version_key(TRANSITION[1:]):
        raise ValueError(f"Keep the {TRANSITION} transition release intact")
    pages = json.loads(subprocess.check_output([
        "gh", "api", "--paginate", "--slurp", f"repos/{REPO}/releases?per_page=100",
    ]))
    transition = False
    existing = None
    for page in pages:
        for item in page:
            other = item["tag_name"]
            names = {a["name"] for a in item["assets"] if a["state"] == "uploaded"}
            if other == tag:
                if (item["draft"] or not item["prerelease"] or existing is not None
                        or len(names) != len(item["assets"])):
                    raise ValueError("Conflicting or incomplete target release")
                # GitHub appends generated notes after our approved text.
                body = (item.get("body") or "").replace("\r\n", "\n")
                expected = notes.replace("\r\n", "\n")
                if body != expected and not body.startswith(expected + "\n"):
                    raise ValueError("Public release notes differ from the approved text")
                existing = names
            elif not item["draft"] and FEED in names:
                if other == TRANSITION and item["prerelease"]:
                    transition = True
                if not other.startswith("v") or version_key(other[1:]) >= version:
                    raise ValueError("A newer or conflicting GitHub Preview already exists")
                if not macos_arm64 and f"LuXoGit-{other}-macos-arm64.dmg" in names:
                    raise ValueError("Refusing to drop the Apple silicon Preview download")
    if not transition:
        raise ValueError(f"Missing {TRANSITION} transition manifest")
    return existing


def publish(directory, tag, *, macos_arm64=False):
    if os.environ.get("LUXOGIT_UPDATE_BASE") != BASE:
        raise ValueError("Expected the LuXoGit GitHub release URL")
    if tag != os.environ["GITHUB_REF_NAME"]:
        raise ValueError("Expected the selected tag")
    with tempfile.TemporaryDirectory() as temp:
        work = Path(temp)
        feed = work / FEED
        feed.write_bytes((directory / FEED).read_bytes())
        new, files = verified_packages(directory, tag, feed, macos_arm64)
        if new["notes"] != os.environ["LUXOGIT_UPDATE_NOTES"].strip():
            raise ValueError("Signed notes differ from the selected release")
        now = time.time()
        if (new["published"] > now + 300 or new["expires"] <= now
                or not 0 < new["expires"] - new["published"] <= 90 * 86400):
            raise ValueError("Preview is not current")

        # Generate the browser checksums from the verified manifest, never from downloaded sidecars.
        assets = {}
        for path, _, expected in files:
            sidecar = work / (path.name + ".sha256")
            line = f"{expected['sha256']}  {path.name}\n".encode()
            sidecar.write_bytes(line)
            assets[path] = expected
            assets[sidecar] = {"bytes": len(line), "sha256": hashlib.sha256(line).hexdigest()}

        notes = new["notes"] + "\n\n" + INSTALL
        if release_state(tag, macos_arm64, notes) is None:
            verify_current()
            subprocess.run([
                "gh", "release", "create", tag, *map(str, assets), "--repo", REPO,
                "--verify-tag", "--prerelease", "--latest=false", "--title", f"LuXoGit {tag}",
                "--generate-notes", "--notes", notes,
            ], check=True)

        base = f"{BASE}{tag}/"
        for path, expected in assets.items():
            check_public(base + path.name, work / "download", expected, github=True)

        # A failed publication can leave the packages visible. Never overwrite them on retry.
        existing = release_state(tag, macos_arm64, notes)
        if existing is None or existing - {FEED} != {path.name for path in assets}:
            raise ValueError("Unexpected public package set")
        if FEED not in existing:
            verify_current()
            subprocess.run(["gh", "release", "upload", tag, str(feed), "--repo", REPO], check=True)
        expected = {"bytes": feed.stat().st_size, "sha256": digest(feed)}
        check_public(base + FEED, work / "readback.json", expected, github=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("tag")
    parser.add_argument("--macos-arm64", action="store_true")
    args = parser.parse_args()
    publish(args.directory, args.tag, macos_arm64=args.macos_arm64)
