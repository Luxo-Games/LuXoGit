"""Offline release tests. The signer is real. Only AWS CLI and public HTTP are simulated."""

import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import publish_r2 as publisher


class PublishTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        self.tag = "v0.1.0-alpha.10"
        self.files = [f"LuXoGit-{self.tag}-{suffix}" for suffix in ("win64.zip", "linux-x86_64.tar.gz")]
        for name in self.files + ["private.log", "source.zip", "stable.json"]:
            (self.directory / name).write_text(name, encoding="ascii")

        key = subprocess.check_output(["openssl", "genpkey", "-algorithm", "ED25519"])
        pub = subprocess.check_output(["openssl", "pkey", "-pubout", "-outform", "DER"], input=key)
        subprocess.run(
            [sys.executable, "-I", str(Path(__file__).with_name("update-feed.py")), str(self.directory), self.tag],
            env=dict(os.environ, LUXOGIT_UPDATE_SIGNING_KEY=key.decode(),
                     LUXOGIT_UPDATE_KEY=base64.b64encode(pub[-32:]).decode(),
                     LUXOGIT_UPDATE_NOTES="Approved public notes"),
            check=True, stdout=subprocess.DEVNULL,
        )
        self.feed = (self.directory / "preview.json").read_bytes()
        self.objects = {}
        self.writes = []
        self.downloads = []
        self.enterContext(patch.dict(os.environ, {
            "R2_ACCOUNT_ID": "a" * 32, "R2_BUCKET": "luxo-downloads",
            "AWS_ACCESS_KEY_ID": "example-access", "AWS_SECRET_ACCESS_KEY": "example-secret",
            "LUXOGIT_UPDATE_BASE": "https://downloads.luxo.games/luxogit/",
        }))
        self.enterContext(patch.object(subprocess, "run", side_effect=self.aws))
        self.enterContext(patch.object(subprocess, "check_output", side_effect=self.curl))

    def aws(self, args, **kwargs):
        def option(flag):
            return args[args.index(flag) + 1]

        self.assertEqual(option("--endpoint-url"), "https://" + "a" * 32 + ".r2.cloudflarestorage.com")
        self.assertEqual(option("--bucket"), "luxo-downloads")
        self.assertNotIn("example-secret", args)
        name = option("--key").removeprefix("luxogit/")
        self.assertEqual(option("--key"), "luxogit/" + name)
        self.assertIn(name, self.files + ["preview.json"])
        if option("s3api") == "get-object":
            self.assertEqual(name, "preview.json")
            if name not in self.objects:
                return subprocess.CompletedProcess(args, 1, "", "An error occurred (NoSuchKey)")
            Path(args[-1]).write_bytes(self.objects[name])
        else:
            self.assertEqual(option("s3api"), "put-object")
            self.writes.append(name)
            if name == "preview.json":
                self.assertEqual(self.downloads[-2:], self.files)
                self.assertEqual(option("--cache-control"), "no-store")
                self.assertEqual(option("--content-type"), "application/json")
            else:
                self.assertIn("immutable", option("--cache-control"))
            if name == "preview.json" and name in self.objects:
                self.assertEqual(option("--if-match"), '"old"')
            else:
                self.assertEqual(option("--if-none-match"), "*")
                if name in self.objects:
                    return subprocess.CompletedProcess(args, 1, "", "An error occurred (PreconditionFailed)")
            self.objects[name] = Path(option("--body")).read_bytes()
        return subprocess.CompletedProcess(args, 0, '"old"' + "\n", "")

    def curl(self, args, env, **kwargs):
        self.assertEqual(args[:2], ["curl", "--disable"])
        self.assertNotIn("--location", args)
        self.assertEqual(set(env), {"PATH"})
        name = args[-1].removeprefix("https://downloads.luxo.games/luxogit/")
        self.downloads.append(name)
        Path(args[args.index("--output") + 1]).write_bytes(self.objects[name])
        return "200"

    def publish(self):
        publisher.publish(publisher.R2(), self.directory, self.tag)

    def test_public_allowlist_and_retry(self):
        self.publish()
        self.assertEqual(self.writes, self.files + ["preview.json"])
        self.assertEqual(self.downloads, self.writes)
        self.assertEqual(self.objects["preview.json"], self.feed)
        self.publish()
        self.assertEqual(len(self.objects), 3)

    def test_partial_upload_cannot_replace_different_bytes(self):
        self.objects[self.files[1]] = b"another release"
        with self.assertRaisesRegex(RuntimeError, "Public download differs"):
            self.publish()
        self.assertNotIn("preview.json", self.writes)
        self.assertEqual(self.objects[self.files[1]], b"another release")

    def test_changed_local_archive_stops_before_upload(self):
        (self.directory / self.files[1]).write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "signed metadata"):
            self.publish()
        self.assertEqual(self.writes, [])

    def test_late_run_cannot_regress_preview(self):
        for version in ["0.1.0-alpha.11", "0.1.0", "0.2.0-alpha.1"]:
            payload = publisher.release(self.directory / "preview.json")
            payload["version"] = version
            self.objects["preview.json"] = json.dumps({
                "payload": base64.b64encode(json.dumps(payload).encode()).decode()
            }).encode()
            with self.assertRaisesRegex(ValueError, "newer"):
                self.publish()
        self.assertEqual(self.writes, [])
        self.assertLess(publisher.version_key("1.0.0-beta.9"), publisher.version_key("1.0.0-beta.10"))

    def test_missing_credentials_or_wrong_destination_fails_closed(self):
        for key in ["R2_BUCKET", "R2_ACCOUNT_ID", "AWS_ACCESS_KEY_ID",
                    "AWS_SECRET_ACCESS_KEY", "LUXOGIT_UPDATE_BASE"]:
            with patch.dict(os.environ, {key: ""}), self.assertRaises(ValueError):
                self.publish()
        self.assertEqual(self.writes, [])

    def test_feed_permission_error_is_not_treated_as_empty_bucket(self):
        with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess(
            [], 1, "", "An error occurred (AccessDenied)"
        )), self.assertRaisesRegex(RuntimeError, "AccessDenied"):
            self.publish()

    def test_feed_write_conflict_fails(self):
        conflict = subprocess.CompletedProcess([], 1, "", "An error occurred (PreconditionFailed)")
        with patch.object(subprocess, "run", return_value=conflict), self.assertRaisesRegex(
            RuntimeError, "PreconditionFailed"
        ):
            publisher.R2().upload(self.directory / "preview.json", "application/json", '"old"')

    def test_reject_public_redirect(self):
        with patch.object(subprocess, "check_output", return_value="302"), self.assertRaisesRegex(
            RuntimeError, "Public download differs"
        ):
            self.publish()
        self.assertNotIn("preview.json", self.writes)
