"""Read-only Preview release checks. No creation of refs, releases or deployments."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys


REPOSITORY = "Luxo-Games/LuXoGit"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def api(path):
    return json.loads(subprocess.check_output(["gh", "api", f"repos/{REPOSITORY}/{path}".rstrip("/")]))


def authorize(env, push, get):
    """Check the push, selected release and current server refs on every invocation."""
    repository = push["repository"]
    require(env["GITHUB_EVENT_NAME"] == "push" and env["GITHUB_REPOSITORY"] == REPOSITORY
            and repository["full_name"] == REPOSITORY and repository["fork"] is False,
            "Preview releases require a push to the source repository.")
    require(push["created"] is True and push["deleted"] is False and push["forced"] is False
            and env["GITHUB_REF_TYPE"] == "tag" and env["GITHUB_REF_PROTECTED"] == "true",
            "Preview releases require a new, protected tag.")

    tag = env["GITHUB_REF_NAME"]
    ref = f"refs/tags/{tag}"
    number = r"(?:0|[1-9][0-9]*)"
    part = rf"(?:{number}|[0-9A-Za-z-]*[A-Za-z-][0-9A-Za-z-]*)"
    require(push["ref"] == env["GITHUB_REF"] == ref and len(tag) <= 80
            and re.fullmatch(rf"v{number}\.{number}\.{number}(?:-{part}(?:\.{part})*)?", tag),
            "Expected a v-prefixed release tag.")
    revision = env["GITHUB_SHA"]
    require(re.fullmatch(r"[0-9a-f]{40}", revision)
            and env.get("LUXOGIT_PREVIEW_APPROVAL") == f"{tag}:{revision}",
            "Release hold. Select the reviewed tag and full commit in LUXOGIT_PREVIEW_APPROVAL.")

    require(get("")["visibility"] == "public", "The release repository must be public.")
    main = get("branches/main")
    require(main["name"] == "main" and main["protected"] is True
            and main["commit"]["sha"] == revision,
            "The reviewed commit must still be the tip of protected main.")

    live = get(f"git/ref/tags/{tag}")
    require(live["ref"] == ref and push["after"] in (revision, live["object"]["sha"]),
            "The release tag no longer matches the push.")
    # Lightweight tags point directly at a commit. Follow annotated tags
    # by their immutable object IDs, never by an ambiguous short ref name.
    target = live["object"]
    seen = set()
    while target["type"] == "tag":
        oid = target["sha"]
        require(re.fullmatch(r"[0-9a-f]{40}", oid) and oid not in seen,
                "Invalid annotated tag.")
        seen.add(oid)
        annotated = get(f"git/tags/{oid}")
        require(annotated["sha"] == oid, "Mismatched annotated tag.")
        target = annotated["object"]
    require(target["type"] == "commit" and target["sha"] == revision,
            "The release tag must resolve to the reviewed commit.")


def verify_current():
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_bytes())
    authorize(os.environ, event, api)


if __name__ == "__main__":
    try:
        verify_current()
    except (OSError, KeyError, TypeError, json.JSONDecodeError, subprocess.CalledProcessError):
        sys.exit("Release hold. Could not verify the push or the current GitHub refs.")
    except ValueError as error:
        sys.exit(str(error))
