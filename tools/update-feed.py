"""Sign release metadata for a static HTTPS directory. Requires OpenSSL 3."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time


def encode(data):
    return base64.b64encode(data).decode("ascii")


def archive(path):
    if not path.is_file() or path.stat().st_size == 0:
        raise ValueError(f"Missing package {path.name}")
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    return {"bytes": path.stat().st_size, "sha256": digest}


def sign(payload, key, public):
    # Keep the key out of command arguments, output artifacts and child environments.
    def openssl(*args):
        return subprocess.run(
            ["openssl", *args], input=key, stdout=subprocess.PIPE, check=True
        ).stdout

    der = openssl("pkey", "-pubout", "-outform", "DER")
    if len(der) != 44 or not der.startswith(bytes.fromhex("302a300506032b6570032100")):
        raise ValueError("Expected an Ed25519 signing key")
    if encode(der[-32:]) != public:
        raise ValueError("Signing key does not match the key embedded in the builds")
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp) / "payload"
        path.write_bytes(payload)
        with tempfile.NamedTemporaryFile(dir=temp, delete=False) as pem:
            pem.write(key)
        return openssl("pkeyutl", "-sign", "-rawin", "-inkey", pem.name, "-in", str(path))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("tag")
    parser.add_argument("--channel", choices=["preview", "stable"], default="preview")
    parser.add_argument("--macos-arm64", action="store_true",
                        help="Require and include the Apple silicon Preview DMG")
    args = parser.parse_args()
    if args.macos_arm64 and args.channel != "preview":
        parser.error("The Apple silicon package is only available on Preview")
    key = os.environ.pop("LUXOGIT_UPDATE_SIGNING_KEY").encode("ascii")
    public = os.environ["LUXOGIT_UPDATE_KEY"]
    notes = os.environ["LUXOGIT_UPDATE_NOTES"].strip()
    if not 0 < len(notes.encode()) <= 8192:
        parser.error("Provide up to 8192 UTF-8 bytes of approved release notes")
    number = r"(?:0|[1-9][0-9]*)"
    part = rf"(?:{number}|[0-9A-Za-z-]*[A-Za-z-][0-9A-Za-z-]*)"
    if len(args.tag) > 80 or not re.fullmatch(
        rf"v{number}\.{number}\.{number}(?:-{part}(?:\.{part})*)?", args.tag
    ):
        parser.error("Expected a v-prefixed release version")
    if args.channel == "stable" and "-" in args.tag:
        parser.error("A prerelease cannot be published on Stable")
    stamp = int(time.time())
    prefix = f"LuXoGit-{args.tag}-"
    data = {
        "schema": 1,
        "channel": args.channel,
        "version": args.tag[1:],
        "published": stamp,
        "expires": stamp + 90 * 86400,
        "notes": notes,
        "win64": archive(args.directory / (prefix + "win64.zip")),
        "linux_x86_64": archive(args.directory / (prefix + "linux-x86_64.tar.gz")),
    }
    if args.macos_arm64:
        data["macos_arm64"] = archive(args.directory / (prefix + "macos-arm64.dmg"))
    payload = json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode()
    envelope = {"payload": encode(payload), "signature": encode(sign(payload, key, public))}
    target = args.directory / f"{args.channel}.json"
    target.write_text(json.dumps(envelope) + "\n", encoding="utf-8")
    print(f"Signed {target.name} for {args.tag}")


if __name__ == "__main__":
    main()
