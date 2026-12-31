"""Count identities in a publication candidate without printing personal data."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys


def git(repo, *args):
    # Keep an explicit environment, including empty Git config values on Windows.
    # A caller's checkout or object database must never redirect this audit.
    env = os.environ.copy()
    for key in ("GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_NAMESPACE",
                "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_SHALLOW_FILE"):
        env.pop(key, None)
    return subprocess.check_output(
        ["git", "--no-replace-objects", "-C", repo, *args], stderr=subprocess.DEVNULL, env=env
    )


def inventory(repo):
    if git(repo, "rev-parse", "--is-shallow-repository").strip() != b"false":
        raise ValueError("shallow history")
    commits = git(repo, "log", "--all", "-z", "--format=%an%x00%ae%x00%cn%x00%ce")
    fields = commits.decode("utf-8").split("\0")
    if len(fields) == 1 or fields.pop() or len(fields) % 4:
        raise ValueError("missing or malformed commit metadata")
    authors = list(zip(fields[::4], fields[1::4], strict=True))
    committers = list(zip(fields[2::4], fields[3::4], strict=True))
    tags = git(repo, "for-each-ref", "--format=%(objecttype)%00%(taggername)%00%(taggeremail:trim)",
               "refs/tags").decode("utf-8")
    taggers = []
    for line in tags.splitlines():
        kind, name, email = line.split("\0")
        if kind == "tag":
            taggers.append((name, email))
    return {"authors": authors, "committers": committers, "taggers": taggers}


def review(repo, approved):
    roles = inventory(repo)
    identities = set()
    for role, records in roles.items():
        identities.update(records)
        print(f"{role}: {len(records)} records, {len(set(records))} distinct, "
              f"{sum(pair not in approved for pair in records)} unapproved records")
    remaining = identities - approved
    print(f"Distinct identities: {len(identities)}, unapproved: {len(remaining)}")
    return 1 if remaining else 0


def load_approvals(path):
    if path is None:
        return set()
    records = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(records, list) or not all(
        isinstance(row, list) and len(row) == 2 and
        all(isinstance(s, str) and s.strip() for s in row) for row in records
    ):
        raise ValueError("invalid approval list")
    return set(map(tuple, records))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repository", type=Path)
    parser.add_argument("--approved", type=Path, help="Private JSON list of exact [name, email] pairs")
    args = parser.parse_args()
    try:
        sys.exit(review(args.repository, load_approvals(args.approved)))
    except (ValueError, OSError, subprocess.SubprocessError):
        sys.exit("Unable to audit the candidate. Verify the full repository and private approval list.")
