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


TAG = "v0.1.0-alpha.13"
NOTES = "Approved.\n\n" + github.INSTALL
RUN = subprocess.run


def listing(tag=TAG, *names):
    return {"draft": False, "prerelease": True, "tag_name": tag,
            "body": (NOTES + "\n\nGenerated changes").replace("\n", "\r\n"),
            "assets": [{"name": name, "state": "uploaded"} for name in names]}


class GitHubTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.names = [f"LuXoGit-{TAG}-{suffix}" for suffix in ("win64.zip", "linux-x86_64.tar.gz")]
        key = subprocess.check_output(["openssl", "genpkey", "-algorithm", "ED25519"])
        public = subprocess.check_output(["openssl", "pkey", "-pubout", "-outform", "DER"], input=key)
        self.enterContext(patch.dict(os.environ, LUXOGIT_UPDATE_BASE=github.BASE, GITHUB_REF_NAME=TAG,
                                     LUXOGIT_UPDATE_NOTES="Approved.\n",
                                     LUXOGIT_UPDATE_KEY=base64.b64encode(public[-32:]).decode()))
        self.key = key.decode()
        self.prepare_packages()
        self.pages = [[], [listing(github.TRANSITION, "preview.json")]]
        self.verify = self.enterContext(patch.object(github, "verify_current"))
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
        self.assertTrue(kwargs["check"])
        if args[:4] == ["gh", "release", "create", TAG]:
            self.assertEqual(self.verify.call_count, 1)
            self.assertEqual(self.requests, [])
            self.assertEqual(self.pages[0], [])
            files = [Path(p) for p in args[4:args.index("--repo")]]
            self.assertEqual({p.name: p.read_bytes() for p in files}, self.public)
            self.assertEqual(args[args.index("--repo"):], [
                "--repo", github.REPO, "--verify-tag", "--prerelease", "--latest=false",
                "--title", f"LuXoGit {TAG}", "--generate-notes", "--notes", NOTES,
            ])
            self.pages[0].append(listing(TAG, *self.public))
            return
        self.assertEqual(args[:4], ["gh", "release", "upload", TAG])
        self.assertEqual(args[5:], ["--repo", github.REPO])
        self.assertEqual(self.requests, self.downloads)
        self.assertNotIn("preview.json", self.public)
        self.requests.append("upload")
        self.public["preview.json"] = Path(args[4]).read_bytes()
        self.pages[0][0] = listing(TAG, *self.public)

    def test_create_checks_both_writes_and_retry_only_reads(self):
        github.publish(self.root, TAG)
        self.assertEqual(self.verify.call_count, 2)
        self.assertEqual(self.requests, self.downloads + ["upload", "preview.json"])
        self.assertEqual(self.public["preview.json"], (self.root / "preview.json").read_bytes())
        self.requests.clear()
        github.publish(self.root, TAG)
        self.assertEqual(self.requests, self.downloads + ["preview.json"])
        self.assertEqual(self.verify.call_count, 2)
        self.public["preview.json"] = b"conflict"
        with self.assertRaisesRegex(RuntimeError, "differs"):
            github.publish(self.root, TAG)

    def test_main_change_after_creation_blocks_feed_and_allows_safe_retry(self):
        self.verify.side_effect = [None, ValueError("main changed")]
        with self.assertRaisesRegex(ValueError, "main changed"):
            github.publish(self.root, TAG)
        self.assertEqual(self.requests, self.downloads)
        self.assertNotIn("preview.json", self.public)
        self.verify.side_effect = None
        self.requests.clear()
        github.publish(self.root, TAG)
        self.assertEqual(self.requests, self.downloads + ["upload", "preview.json"])

    def test_three_platforms_require_all_checksums_before_feed_and_retry(self):
        self.prepare_packages(mac=True)
        self.pages[0] = [listing(TAG, *self.public)]
        for name in self.downloads:
            with self.subTest(asset=name), patch.dict(self.public, {name: b"wrong bytes"}):
                self.requests.clear()
                with self.assertRaisesRegex(RuntimeError, "differs"):
                    github.publish(self.root, TAG, macos_arm64=True)
                self.assertNotIn("upload", self.requests)
                self.assertNotIn("preview.json", self.public)
        self.requests.clear()
        github.publish(self.root, TAG, macos_arm64=True)
        self.assertEqual(self.requests, self.downloads + ["upload", "preview.json"])
        self.requests.clear()
        github.publish(self.root, TAG, macos_arm64=True)
        self.assertEqual(self.requests, self.downloads + ["preview.json"])

    def test_changed_public_notes_stop_a_retry_before_feed_upload(self):
        for body in ["Unreviewed.", None]:
            with self.subTest(body=body), self.assertRaisesRegex(ValueError, "Public release notes"):
                self.pages[0] = [dict(listing(TAG, *self.public), body=body)]
                github.publish(self.root, TAG)
        self.verify.assert_not_called()
        self.assertEqual(self.requests, [])

    def test_broken_public_package_stops_before_feed_upload(self):
        self.pages[0] = [listing(TAG, *self.public)]
        self.public[self.names[1]] = b"wrong bytes"
        with self.assertRaisesRegex(RuntimeError, "differs"):
            github.publish(self.root, TAG)
        self.assertNotIn("preview.json", self.public)
        self.verify.assert_not_called()

    def test_signature_tag_notes_and_packages_checked_before_publication(self):
        with self.assertRaisesRegex(ValueError, "tag"):
            github.publish(self.root, "v3.0.0")
        with patch.dict(os.environ, LUXOGIT_UPDATE_KEY=""), self.assertRaises(ValueError):
            github.publish(self.root, TAG)
        with patch.dict(os.environ, LUXOGIT_UPDATE_NOTES="Changed"), self.assertRaisesRegex(ValueError, "notes"):
            github.publish(self.root, TAG)
        with patch.object(github.time, "time", return_value=0), self.assertRaisesRegex(ValueError, "current"):
            github.publish(self.root, TAG)
        (self.root / self.names[0]).write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "differs"):
            github.publish(self.root, TAG)
        self.assertEqual(self.pages[0], [])
        self.assertEqual(self.requests, [])
        self.verify.assert_not_called()

    def test_missing_transition_or_conflicting_release_blocks_all_writes(self):
        old = github.TRANSITION
        with self.assertRaisesRegex(ValueError, "transition"):
            github.release_state(old, False, NOTES)
        mac = listing(old, "preview.json", f"LuXoGit-{old}-macos-arm64.dmg")
        for pages in [
            [], [[listing(old)]], [[dict(listing(old, "preview.json"), draft=True)]],
            [[mac]], [[listing(old, "preview.json")], [listing("v0.1.0-alpha.14", "preview.json")]],
            [[dict(listing(), draft=True)], self.pages[1]],
            [[dict(listing(), prerelease=False)], self.pages[1]],
            [[listing(TAG, *self.public, "unexpected.zip")], self.pages[1]],
        ]:
            with self.subTest(pages=pages), patch.object(self, "pages", pages), self.assertRaises(ValueError):
                github.publish(self.root, TAG)
        self.verify.assert_not_called()
        self.assertNotIn("preview.json", self.public)
        self.pages = [[mac]]
        self.assertIsNone(github.release_state(TAG, True, NOTES))
