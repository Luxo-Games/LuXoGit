"""Publish a signed LuXoGit Preview release to Cloudflare R2 or a conditional HTTPS PUT host."""

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
from urllib.parse import urlsplit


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


def release(path, *, verify=False):
    # Only use metadata to check ordering and consistency, never to choose URLs or paths.
    envelope = json.loads(path.read_bytes())
    data = base64.b64decode(envelope["payload"], validate=True)
    if verify:
        verify_signature(data, base64.b64decode(envelope["signature"], validate=True))
    payload = json.loads(data)
    if payload["schema"] != 1 or payload["channel"] != "preview":
        raise ValueError("Expected a Preview feed")
    return payload


def verify_signature(data, signature):
    # Verify the exact bytes that clients will see with their embedded public key.
    public = base64.b64decode(os.environ.get("LUXOGIT_UPDATE_KEY", ""), validate=True)
    if len(public) != 32 or len(signature) != 64:
        raise ValueError("Check LUXOGIT_UPDATE_KEY and Preview signature")
    with tempfile.TemporaryDirectory() as temp:
        key, message, sig = (Path(temp) / name for name in ("public.der", "payload", "signature"))
        key.write_bytes(bytes.fromhex("302a300506032b6570032100") + public)
        message.write_bytes(data)
        sig.write_bytes(signature)
        result = subprocess.run(
            ["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
             "-inkey", str(key), "-in", str(message), "-sigfile", str(sig)],
            capture_output=True, timeout=30, env={"PATH": os.environ["PATH"]},
        )
        if result.returncode:
            raise ValueError("Invalid Preview signature")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def cache_control(name):
    return "no-store" if name == FEED else "public, max-age=31536000, immutable"


class R2:
    public_base = PUBLIC_BASE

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
        # A retry may find an archive from a partial run. Verify its public bytes
        # below before advancing the feed. A feed conflict always fails the run.
        self.request("put-object", path.name, "--body", str(path),
                     "--content-type", mime, "--cache-control", cache_control(path.name), *guard,
                     allow=None if metadata else "PreconditionFailed")


def curl(url, destination, *args, headers=None):
    # Ignore curlrc and inherited credentials. Only PUT supplies headers on stdin.
    limit = "300" if headers else "180"
    return subprocess.check_output(
        ["curl", "--disable", "--silent", "--show-error", "--globoff", "--proto", "=https",
         "--connect-timeout", "10", "--max-time", limit, *args,
         "--output", str(destination), "--write-out", "%{http_code}", "--url", url],
        input=headers, env={"PATH": os.environ["PATH"]}, text=True, timeout=330 if headers else 300,
    )


class HttpsPut:
    def __init__(self):
        base = os.environ.get("LUXOGIT_UPDATE_BASE", "")
        url = urlsplit(base)
        if (url.scheme != "https" or not url.hostname or url.username is not None
                or url.query or url.fragment or url.port == 0
                or not base.endswith("/") or url.geturl() != base
                or "\\" in base or not re.fullmatch(r"[!-~]+", base)):
            raise ValueError("Expected an HTTPS directory in LUXOGIT_UPDATE_BASE")
        self.public_base = base
        self.token = os.environ.get("UPLOAD_TOKEN", "")
        if not re.fullmatch(r"[!-~]+", self.token):
            raise ValueError("Missing or invalid UPLOAD_TOKEN")

    def current(self, path):
        etag = path.with_suffix(".etag")
        status = curl(self.public_base + FEED, path, "--max-filesize", "65536",
                      "--header", "Cache-Control: no-cache", "--etag-save", str(etag))
        if status == "404":
            return None
        if status != "200":
            raise RuntimeError(f"Reading {FEED} failed (HTTP {status})")
        value = etag.read_text(encoding="ascii").rstrip("\r\n") if etag.is_file() else ""
        if not re.fullmatch(r'"[!#-~]*"', value):
            raise ValueError(f"Expected a strong ETag for {FEED}")
        return value

    def upload(self, path, mime, etag=None):
        metadata = path.name == FEED
        guard = f"If-Match: {etag}" if etag else "If-None-Match: *"
        headers = (f"Authorization: Bearer {self.token}\n{guard}\n"
                   f"Content-Type: {mime}\nCache-Control: {cache_control(path.name)}\n")
        status = curl(self.public_base + path.name, os.devnull, "--header", "@-",
                      "--upload-file", str(path), headers=headers)
        # A previous attempt may already have uploaded these exact archive bytes.
        # Only the anonymous readback below can establish that. Never retry a feed write.
        if status == "412" and not metadata:
            return
        if status not in ("200", "201", "204"):
            raise RuntimeError(f"PUT of {path.name} failed (HTTP {status})")


def check_public(url, destination, expected, *, github=False):
    redirects = ("--location", "--proto-redir", "=https", "--max-redirs", "2") if github else ()
    status = curl(url, destination, *redirects, "--fail", "--retry", "2",
                  "--max-filesize", str(expected["bytes"]))
    if (status != "200" or destination.stat().st_size != expected["bytes"]
            or digest(destination) != expected["sha256"]):
        raise RuntimeError(f"Public download differs from {destination.name}")


def publish(bucket, directory, tag, *, macos_arm64=False):
    with tempfile.TemporaryDirectory() as temp:
        # Upload the same feed we verified, even if the build folder changes mid-run.
        feed = Path(temp) / FEED
        feed.write_bytes((directory / FEED).read_bytes())
        publish_verified(bucket, directory, tag, feed, macos_arm64)


def verified_packages(directory, tag, feed, macos_arm64):
    new = release(feed, verify=True)
    version_key(new["version"])
    if tag != "v" + new["version"]:
        raise ValueError("Release tag does not match preview.json")
    if ("macos_arm64" in new) != macos_arm64:
        raise ValueError("The signed Preview and --macos-arm64 must agree")
    archives = ARCHIVES.copy()
    if macos_arm64:
        archives["macos_arm64"] = ("macos-arm64.dmg", "application/x-apple-diskimage")
    files = []
    for platform, (suffix, mime) in archives.items():
        path = directory / f"LuXoGit-{tag}-{suffix}"
        if path.is_symlink() or not path.is_file() or path.stat().st_size == 0:
            raise ValueError(f"Missing package {path.name}")
        if new[platform] != {"bytes": path.stat().st_size, "sha256": digest(path)}:
            raise ValueError(f"{path.name} differs from signed metadata")
        files.append((path, mime, new[platform]))
    return new, files


def publish_verified(bucket, directory, tag, feed, macos_arm64):
    new, files = verified_packages(directory, tag, feed, macos_arm64)
    order = version_key(new["version"])

    with tempfile.TemporaryDirectory() as temp:
        current = Path(temp) / "current.json"
        etag = bucket.current(current)
        if etag is not None:
            previous = release(current)
            if not etag or order < version_key(previous["version"]):
                raise ValueError("Refusing to overwrite a newer or unversioned Preview feed")
            if "macos_arm64" in previous and not macos_arm64:
                raise ValueError("Refusing to drop the Apple silicon Preview download")
            if new["version"] == previous["version"] and any(
                new.get(p) != previous.get(p) for p in (*ARCHIVES, "macos_arm64")
            ):
                raise ValueError("Existing version has different archives. Use a new tag.")
        for path, mime, expected in files:
            bucket.upload(path, mime)
            check_public(bucket.public_base + path.name, Path(temp) / path.name, expected)
        expected = {"bytes": feed.stat().st_size, "sha256": digest(feed)}
        bucket.upload(feed, "application/json", etag)
        check_public(bucket.public_base + FEED, Path(temp) / FEED, expected)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("tag")
    parser.add_argument("--macos-arm64", action="store_true",
                        help="Require and publish the Apple silicon Preview DMG")
    parser.add_argument("--https-put", action="store_true",
                        help="Use a conditional HTTPS PUT host and UPLOAD_TOKEN instead of R2")
    args = parser.parse_args()
    bucket = HttpsPut() if args.https_put else R2()
    publish(bucket, args.directory, args.tag, macos_arm64=args.macos_arm64)
    print(f"Verified all public downloads and {bucket.public_base}{FEED} for {args.tag}")
