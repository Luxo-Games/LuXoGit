"""Exercise the GitHub handoff with disposable keys and no network or publication."""
import base64
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import publish_github as github


TAG = "v0.1.0-alpha.12"
RUN = subprocess.run


def listing(tag=TAG, *names):
    return {"draft": False, "tag_name": tag,
            "assets": [{"name": name, "state": "uploaded"} for name in names]}


class GitHubTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.names = [f"LuXoGit-{TAG}-{suffix}" for suffix in ("win64.zip", "linux-x86_64.tar.gz")]
        key = subprocess.check_output(["openssl", "genpkey", "-algorithm", "ED25519"])
        public = subprocess.check_output(["openssl", "pkey", "-pubout", "-outform", "DER"], input=key)
        self.enterContext(patch.dict(os.environ, LUXOGIT_UPDATE_BASE=github.BASE,
                                     LUXOGIT_UPDATE_KEY=base64.b64encode(public[-32:]).decode()))
        self.key = key.decode()
        self.prepare_packages()
        self.pages = [[listing(), listing("v0.1.0-alpha.11", "checksum")]]
        self.requests = []
        self.enterContext(patch.object(subprocess, "check_output", side_effect=self.read))
        self.enterContext(patch.object(subprocess, "run", side_effect=self.run_command))

    def prepare_packages(self, mac=False):
        if mac:
            self.names.append(f"LuXoGit-{TAG}-macos-arm64.dmg")
        self.public = {}
        for name in self.names:
            content = name.encode()
            (self.root / name).write_bytes(content)
            self.public[name] = content
            self.public[name + ".sha256"] = hashlib.sha256(content).hexdigest().encode() + b"  " + content + b"\n"
        self.downloads = list(self.public)
        RUN([sys.executable, "-I", str(Path(__file__).with_name("update-feed.py")), str(self.root), TAG,
             *(["--macos-arm64"] if mac else [])],
            env=dict(os.environ, LUXOGIT_UPDATE_SIGNING_KEY=self.key,
                     LUXOGIT_UPDATE_NOTES="Approved."), capture_output=True, check=True)

    def read(self, args, **kwargs):
        if args[0] == "gh":
            self.assertEqual(args[1:], ["api", "--paginate", "--slurp",
                                         "repos/Luxo-Games/LuXoGit/releases?per_page=100"])
            return json.dumps(self.pages)
        self.assertEqual(args[:2], ["curl", "--disable"])
        self.assertEqual(set(kwargs["env"]), {"PATH"})
        self.assertIsNone(kwargs["input"])
        self.assertIn("--location", args)
        self.assertEqual(args[args.index("--proto-redir") + 1], "=https")
        self.assertEqual(args[args.index("--max-redirs") + 1], "2")
        name = args[-1].removeprefix(f"{github.BASE}{TAG}/")
        self.requests.append(name)
        Path(args[args.index("--output") + 1]).write_bytes(self.public[name])
        return "200"

    def run_command(self, args, **kwargs):
        if args[0] == "openssl":
            return RUN(args, **kwargs)
        self.assertEqual(args[:4], ["gh", "release", "upload", TAG])
        self.assertEqual(args[5:], ["--repo", "Luxo-Games/LuXoGit"])
        self.assertEqual(self.requests, self.downloads)
        self.assertNotIn("preview.json", self.public)
        self.assertTrue(kwargs["check"])
        self.requests.append("upload")
        self.public["preview.json"] = Path(args[4]).read_bytes()

    def test_only_first_signed_preview_bridges_including_identical_retry(self):
        self.assertTrue(github.publish(self.root, TAG))
        self.assertEqual(self.requests, self.downloads + ["upload", "preview.json"])
        self.assertEqual(self.public["preview.json"], (self.root / "preview.json").read_bytes())
        self.pages[0][0] = listing(TAG, "preview.json")
        self.requests.clear()
        self.assertTrue(github.publish(self.root, TAG))
        self.assertEqual(self.requests, self.downloads + ["preview.json"])
        self.pages.append([listing("v0.1.0-alpha.11", "preview.json")])
        self.assertFalse(github.publish(self.root, TAG))
        self.public["preview.json"] = b"conflict"
        with self.assertRaisesRegex(RuntimeError, "differs"):
            github.publish(self.root, TAG)

    def test_second_signed_preview_uses_only_github(self):
        self.pages.append([listing("v0.1.0-alpha.11", "preview.json")])
        self.assertFalse(github.publish(self.root, TAG))
        self.assertEqual(self.requests, self.downloads + ["upload", "preview.json"])

    def test_three_platforms_require_all_checksums_before_feed_and_retry(self):
        self.prepare_packages(mac=True)
        for name in self.downloads:
            with self.subTest(asset=name), patch.dict(self.public, {name: b"wrong bytes"}):
                self.requests.clear()
                with self.assertRaisesRegex(RuntimeError, "differs"):
                    github.publish(self.root, TAG, macos_arm64=True)
                self.assertNotIn("upload", self.requests)
                self.assertNotIn("preview.json", self.public)
        self.requests.clear()
        self.assertTrue(github.publish(self.root, TAG, macos_arm64=True))
        self.assertEqual(self.requests, self.downloads + ["upload", "preview.json"])
        self.pages[0][0] = listing(TAG, *self.public)
        self.requests.clear()
        self.assertTrue(github.publish(self.root, TAG, macos_arm64=True))
        self.assertEqual(self.requests, self.downloads + ["preview.json"])

    def test_broken_public_package_stops_before_upload(self):
        self.public[self.names[1]] = b"wrong bytes"
        with self.assertRaisesRegex(RuntimeError, "differs"):
            github.publish(self.root, TAG)
        self.assertNotIn("preview.json", self.public)

    def test_signature_and_tag_checked_before_network(self):
        with self.assertRaisesRegex(ValueError, "tag"):
            github.publish(self.root, "v3.0.0")
        with patch.dict(os.environ, LUXOGIT_UPDATE_KEY=""), self.assertRaises(ValueError):
            github.publish(self.root, TAG)
        self.assertEqual(self.requests, [])

    def test_missing_release_regression_or_dropped_mac_block_upload(self):
        previous = "v0.1.0-alpha.11"
        with self.assertRaisesRegex(ValueError, "alpha.11"):
            github.release_state([[listing(previous)]], previous, False)
        mac = listing(previous, "preview.json", f"LuXoGit-{previous}-macos-arm64.dmg")
        for rows in [[], [dict(listing(), draft=True)], [listing(), mac],
                     [listing(), listing("v0.1.0-alpha.13", "preview.json")]]:
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                github.release_state([rows], TAG, False)
        self.assertEqual(github.release_state([[listing(), mac]], TAG, True), (False, False))
