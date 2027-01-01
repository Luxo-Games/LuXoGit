"""Verify public GitHub packages, then attach the signed Preview to their tag."""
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
from publish_r2 import FEED, check_public, digest, verified_packages, version_key


REPO = "Luxo-Games/LuXoGit"
BASE = f"https://github.com/{REPO}/releases/download/"


def release_state(pages, tag, macos_arm64):
    """Return whether this is the first GitHub Preview and whether it is a retry."""
    version = version_key(tag[1:])
    if version <= version_key("0.1.0-alpha.11"):
        raise ValueError("The transition must upgrade existing alpha.11 installations")
    bridge = True
    existing = None
    for page in pages:
        for item in page:
            if item["draft"]:
                continue
            other = item["tag_name"]
            names = {a["name"] for a in item["assets"] if a["state"] == "uploaded"}
            if other == tag:
                existing = FEED in names
            elif FEED in names:
                bridge = False
                if not other.startswith("v") or version_key(other[1:]) >= version:
                    raise ValueError("A newer or conflicting GitHub Preview already exists")
                if not macos_arm64 and f"LuXoGit-{other}-macos-arm64.dmg" in names:
                    raise ValueError("Refusing to drop the Apple silicon Preview download")
    if existing is None:
        raise ValueError("Missing published GitHub release")
    return bridge, existing


def publish(directory, tag, *, macos_arm64=False):
    if os.environ.get("LUXOGIT_UPDATE_BASE") != BASE:
        raise ValueError("Expected the LuXoGit GitHub release URL")
    with tempfile.TemporaryDirectory() as temp:
        feed = Path(temp) / FEED
        feed.write_bytes((directory / FEED).read_bytes())
        new, files = verified_packages(directory, tag, feed, macos_arm64)
        now = time.time()
        if (new["published"] > now + 300 or new["expires"] <= now
                or not 0 < new["expires"] - new["published"] <= 90 * 86400):
            raise ValueError("Preview is not current")
        base = f"{BASE}{tag}/"
        for path, _, expected in files:
            check_public(base + path.name, Path(temp) / path.name, expected, github=True)
            # Browser installs rely on the adjacent checksum. Derive the
            # exact sha256sum line from the verified feed, not the upload.
            sidecar = path.name + ".sha256"
            line = f"{expected['sha256']}  {path.name}\n".encode()
            check_public(base + sidecar, Path(temp) / sidecar,
                         {"bytes": len(line), "sha256": hashlib.sha256(line).hexdigest()}, github=True)

        pages = json.loads(subprocess.check_output([
            "gh", "api", "--paginate", "--slurp", f"repos/{REPO}/releases?per_page=100",
        ]))
        bridge, existing = release_state(pages, tag, macos_arm64)
        if not existing:
            # Never replace an asset. On retry the public bytes must still match.
            subprocess.run(["gh", "release", "upload", tag, str(feed), "--repo", REPO], check=True)
        expected = {"bytes": feed.stat().st_size, "sha256": digest(feed)}
        check_public(base + FEED, Path(temp) / "readback.json", expected, github=True)
        return bridge


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("tag")
    parser.add_argument("--macos-arm64", action="store_true")
    args = parser.parse_args()
    bridge = publish(args.directory, args.tag, macos_arm64=args.macos_arm64)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        print(f"bridge={str(bridge).lower()}", file=output)
