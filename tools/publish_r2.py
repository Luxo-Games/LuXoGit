"""Publish exactly one signed LuXoGit Preview release using the runner's AWS CLI v2."""

import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


BUCKET = "luxo-downloads"
PREFIX = "luxogit/"
PUBLIC_BASE = f"https://downloads.luxo.games/{PREFIX}"
FEED = "preview.json"
ARCHIVES = {
    "win64": ("win64.zip", "application/zip"),
    "linux_x86_64": ("linux-x86_64.tar.gz", "application/gzip"),
}


def version_key(version):
    # The signer validates SemVer and excludes build metadata. Numeric identifiers
    # precede text identifiers, and a final release sorts after its prereleases.
    match = re.fullmatch(r"([0-9]+)\.([0-9]+)\.([0-9]+)(?:-([0-9A-Za-z.-]+))?", version)
    if not match or len(version) > 79:
        raise ValueError("Invalid Preview version")
    pre = match[4]
    parts = [(0, int(p)) if p.isdigit() else (1, p) for p in pre.split(".")] if pre else []
    return (int(match[1]), int(match[2]), int(match[3]), pre is None, parts)


def release(path):
    # Only use metadata to check ordering and consistency, never to choose URLs or paths.
    envelope = json.loads(path.read_bytes())
    payload = json.loads(base64.b64decode(envelope["payload"], validate=True))
    if payload["schema"] != 1 or payload["channel"] != "preview":
        raise ValueError("Expected a Preview feed")
    return payload


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


class R2:
    def __init__(self):
        account = os.environ.get("R2_ACCOUNT_ID", "")
        if not re.fullmatch("[0-9a-f]{32}", account):
            raise ValueError("Set R2_ACCOUNT_ID to the Cloudflare account ID")
        if not os.environ.get("AWS_ACCESS_KEY_ID") or not os.environ.get("AWS_SECRET_ACCESS_KEY"):
            raise ValueError("Missing R2_ACCESS_KEY_ID or R2_SECRET_ACCESS_KEY in updates")
        if os.environ.get("R2_BUCKET") != BUCKET or os.environ.get("LUXOGIT_UPDATE_BASE") != PUBLIC_BASE:
            raise ValueError("Check LUXOGIT_R2_BUCKET and LUXOGIT_UPDATE_BASE")
        self.endpoint = f"https://{account}.r2.cloudflarestorage.com"

    def request(self, operation, name, *args, allow=None):
        result = subprocess.run(
            ["aws", "--no-cli-pager", "--region", "auto", "--endpoint-url", self.endpoint,
             "s3api", operation, "--bucket", BUCKET, "--key", PREFIX + name,
             "--query", "ETag", "--output", "text", *args],
            capture_output=True, text=True, timeout=300,
        )
        if result.returncode:
            if allow and f"({allow})" in result.stderr:
                return None
            # Keep provider diagnostics and request headers out of release logs.
            code = re.search(r"An error occurred \(([A-Za-z0-9]+)\)", result.stderr)
            raise RuntimeError(f"R2 {operation} failed for {name}: {code[1] if code else 'AWS CLI error'}")
        return result.stdout.strip()

    def current(self, path):
        return self.request("get-object", FEED, str(path), allow="NoSuchKey")

    def upload(self, path, mime, etag=None):
        metadata = path.name == FEED
        guard = ("--if-match", etag) if etag else ("--if-none-match", "*")
        cache = "no-store" if metadata else "public, max-age=31536000, immutable"
        # A retry may find an archive from a partial run. Verify its public bytes
        # below before advancing the feed. A feed conflict always fails the run.
        self.request("put-object", path.name, "--body", str(path),
                     "--content-type", mime, "--cache-control", cache, *guard,
                     allow=None if metadata else "PreconditionFailed")


def check_public(path, destination):
    # Match the updater's anonymous HTTPS request. Never pass S3 credentials to curl.
    status = subprocess.check_output(
        ["curl", "--disable", "--silent", "--show-error", "--fail", "--proto", "=https",
         "--connect-timeout", "10", "--max-time", "180", "--retry", "2",
         "--max-filesize", str(path.stat().st_size), "--output", str(destination),
         "--write-out", "%{http_code}", "--url", PUBLIC_BASE + path.name],
        env={"PATH": os.environ["PATH"]}, text=True, timeout=300,
    )
    if status != "200" or digest(destination) != digest(path):
        raise RuntimeError(f"Public download differs from {path.name}")


def publish(bucket, directory, tag):
    feed = directory / FEED
    new = release(feed)
    order = version_key(new["version"])
    if tag != "v" + new["version"]:
        raise ValueError("Release tag does not match preview.json")
    files = []
    for platform, (suffix, mime) in ARCHIVES.items():
        path = directory / f"LuXoGit-{tag}-{suffix}"
        if new[platform] != {"bytes": path.stat().st_size, "sha256": digest(path)}:
            raise ValueError(f"{path.name} differs from signed metadata")
        files.append((path, mime))

    with tempfile.TemporaryDirectory() as temp:
        current = Path(temp) / "current.json"
        etag = bucket.current(current)
        if etag is not None:
            previous = release(current)
            if not etag or order < version_key(previous["version"]):
                raise ValueError("Refusing to overwrite a newer or unversioned Preview feed")
            if new["version"] == previous["version"] and any(
                new[p] != previous[p] for p in ARCHIVES
            ):
                raise ValueError("Existing version has different archives. Use a new tag.")
        for path, mime in files:
            bucket.upload(path, mime)
            check_public(path, Path(temp) / path.name)
        bucket.upload(feed, "application/json", etag)
        check_public(feed, Path(temp) / FEED)


if __name__ == "__main__":
    publish(R2(), Path(sys.argv[1]), sys.argv[2])
    print(f"Verified both public downloads and {PUBLIC_BASE}{FEED} for {sys.argv[2]}")
