"""Offline release tests with real signatures and simulated R2 and HTTPS requests."""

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

RUN = subprocess.run
PUT_BASE = "https://updates.example.org/preview/"
PUT_TOKEN = "test-put-token"


class PublishTests(unittest.TestCase):
    def prepare(self, tag):
        self.tag = tag
        self.files = [f"LuXoGit-{self.tag}-{suffix}" for suffix in ("win64.zip", "linux-x86_64.tar.gz")]
        self.mac = f"LuXoGit-{self.tag}-macos-arm64.dmg"
        for name in self.files + ["private.log", "source.zip", "stable.json"]:
            (self.directory / name).write_text(name, encoding="ascii")

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        self.prepare("v0.1.0-alpha.10")

        key = subprocess.check_output(["openssl", "genpkey", "-algorithm", "ED25519"])
        pub = subprocess.check_output(["openssl", "pkey", "-pubout", "-outform", "DER"], input=key)
        self.public = base64.b64encode(pub[-32:]).decode()
        self.sign_env = dict(os.environ, LUXOGIT_UPDATE_SIGNING_KEY=key.decode(),
                             LUXOGIT_UPDATE_KEY=self.public, LUXOGIT_UPDATE_NOTES="Approved public notes")
        self.feed = self.sign()
        self.objects = {}
        self.writes = []
        self.downloads = []
        self.read_error = None
        self.feed_conflict = False
        self.dmg_upload_denied = False
        self.dmg_status = "200"
        self.etag = '"old"'
        self.put_status = None
        self.enterContext(patch.dict(os.environ, {
            "R2_ACCOUNT_ID": "a" * 32, "R2_BUCKET": "luxo-downloads",
            "AWS_ACCESS_KEY_ID": "example-access", "AWS_SECRET_ACCESS_KEY": "example-secret",
            "LUXOGIT_UPDATE_BASE": "https://downloads.luxo.games/luxogit/",
            "LUXOGIT_UPDATE_KEY": self.public,
        }))
        self.enterContext(patch.object(subprocess, "run", side_effect=self.aws))
        self.enterContext(patch.object(subprocess, "check_output", side_effect=self.curl))

    def sign(self, *args):
        RUN([sys.executable, "-I", str(Path(__file__).with_name("update-feed.py")),
             str(self.directory), self.tag, *args],
            env=self.sign_env, check=True, capture_output=True)
        return (self.directory / "preview.json").read_bytes()

    def add_mac(self):
        self.files.append(self.mac)
        (self.directory / self.mac).write_bytes(b"final DMG")
        self.feed = self.sign("--macos-arm64")

    def previous(self, version="0.1.0-alpha.9"):
        # Older metadata is only an ordering check. The signing key may have rotated.
        prior = publisher.release(self.directory / "preview.json")
        prior["version"] = version
        raw = json.dumps({"payload": base64.b64encode(json.dumps(prior).encode()).decode()}).encode()
        self.objects["preview.json"] = raw
        return raw

    def aws(self, args, **kwargs):
        if args[0] == "openssl":
            self.assertEqual(set(kwargs["env"]), {"PATH"})
            return RUN(args, **kwargs)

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
            if self.read_error:
                return subprocess.CompletedProcess(args, 1, "", f"An error occurred ({self.read_error})")
            if name not in self.objects:
                return subprocess.CompletedProcess(args, 1, "", "An error occurred (NoSuchKey)")
            Path(args[-1]).write_bytes(self.objects[name])
        else:
            self.assertEqual(option("s3api"), "put-object")
            self.writes.append(name)
            if name == "preview.json":
                self.assertEqual(self.downloads[-len(self.files):], self.files)
                self.assertEqual(option("--cache-control"), "no-store")
                self.assertEqual(option("--content-type"), "application/json")
            else:
                self.assertIn("immutable", option("--cache-control"))
                if name == self.mac:
                    self.assertEqual(option("--content-type"), "application/x-apple-diskimage")
                    if self.dmg_upload_denied:
                        return subprocess.CompletedProcess(args, 1, "", "An error occurred (AccessDenied)")
            if name == "preview.json" and name in self.objects:
                self.assertEqual(option("--if-match"), '"old"')
                if self.feed_conflict:
                    return subprocess.CompletedProcess(args, 1, "", "An error occurred (PreconditionFailed)")
            else:
                self.assertEqual(option("--if-none-match"), "*")
                if name in self.objects:
                    return subprocess.CompletedProcess(args, 1, "", "An error occurred (PreconditionFailed)")
            self.objects[name] = Path(option("--body")).read_bytes()
        return subprocess.CompletedProcess(args, 0, '"old"' + "\n", "")

    def curl(self, args, env, **kwargs):
        def option(flag):
            return args[args.index(flag) + 1]

        self.assertEqual(args[:2], ["curl", "--disable"])
        self.assertEqual(option("--proto"), "=https")
        self.assertIn("--globoff", args)
        self.assertNotIn("--location", args)
        self.assertNotIn(PUT_TOKEN, " ".join(args))
        self.assertEqual(set(env), {"PATH"})
        base = os.environ["LUXOGIT_UPDATE_BASE"]
        name = option("--url").removeprefix(base)
        self.assertIn(name, self.files + ["preview.json"])
        if "--upload-file" in args:
            self.assertEqual(base, PUT_BASE)
            self.assertNotIn("--retry", args)
            self.assertEqual(option("--header"), "@-")
            headers = kwargs["input"].splitlines()
            self.assertIn("Authorization: Bearer " + PUT_TOKEN, headers)
            self.writes.append(name)
            if name == "preview.json":
                self.assertEqual(self.downloads[-len(self.files):], self.files)
                self.assertIn("Cache-Control: no-store", headers)
                self.assertIn("Content-Type: application/json", headers)
            else:
                self.assertIn("Cache-Control: public, max-age=31536000, immutable", headers)
                if name == self.mac:
                    self.assertIn("Content-Type: application/x-apple-diskimage", headers)
            if name == "preview.json" and name in self.objects:
                self.assertIn("If-Match: " + self.etag, headers)
                if self.feed_conflict:
                    return "412"
            else:
                self.assertIn("If-None-Match: *", headers)
                if name in self.objects:
                    return "412"
            if self.put_status:
                return self.put_status
            self.objects[name] = Path(option("--upload-file")).read_bytes()
            return "201"
        self.assertIsNone(kwargs.get("input"))
        if "--etag-save" in args:
            self.assertEqual(base, PUT_BASE)
            self.assertEqual(name, "preview.json")
            if self.read_error:
                return self.read_error
            if name not in self.objects:
                return "404"
            Path(option("--etag-save")).write_text(self.etag + "\n", encoding="ascii")
            Path(option("--output")).write_bytes(self.objects[name])
            return "200"
        self.assertNotIn("--header", args)
        self.downloads.append(name)
        Path(option("--output")).write_bytes(self.objects[name])
        return self.dmg_status if name == self.mac else "200"

    def publish(self, *, mac=False):
        publisher.publish(publisher.R2(), self.directory, self.tag, macos_arm64=mac)

    def put(self, *, mac=False):
        with patch.dict(os.environ, {"LUXOGIT_UPDATE_BASE": PUT_BASE, "UPLOAD_TOKEN": PUT_TOKEN}):
            publisher.publish(publisher.HttpsPut(), self.directory, self.tag, macos_arm64=mac)

    def test_https_put_requires_a_credential_free_https_base_and_one_token(self):
        for base in ["http://updates.example.org/", "https://user@updates.example.org/",
                     PUT_BASE + "no-trailing-slash", PUT_BASE + "?query/", PUT_BASE + "#fragment/",
                     "https:///empty/", "https://updates.example.org/\n/"]:
            with patch.dict(os.environ, LUXOGIT_UPDATE_BASE=base, UPLOAD_TOKEN=PUT_TOKEN):
                with self.assertRaises(ValueError):
                    publisher.HttpsPut()
        for token in ["", "token\r\nX-Header: value"]:
            with patch.dict(os.environ, LUXOGIT_UPDATE_BASE=PUT_BASE, UPLOAD_TOKEN=token):
                with self.assertRaises(ValueError):
                    publisher.HttpsPut()

    def test_https_put_first_release_then_promote_mac_and_retry(self):
        self.put()
        self.assertEqual(self.objects["preview.json"], self.feed)
        self.prepare("v0.1.0-alpha.11")
        self.add_mac()
        for _ in range(2):
            self.put(mac=True)
            self.assertEqual(self.objects["preview.json"], self.feed)
            self.assertEqual(self.writes, self.downloads)
        self.assertEqual(len(self.objects), 6)

    def test_https_prior_feed_requires_success_and_a_strong_etag(self):
        self.previous()
        for status in ["302", "403", "500"]:
            self.read_error = status
            with self.assertRaisesRegex(RuntimeError, status):
                self.put()
        self.read_error = None
        for etag in ["", 'W/"weak"', "unquoted", '"changed"\nX-Header: value']:
            self.etag = etag
            with self.assertRaisesRegex(ValueError, "strong ETag"):
                self.put()
        self.assertEqual(self.writes, [])

    def test_https_put_rejects_redirects_and_conflicting_archives_or_feed(self):
        previous = self.previous()
        self.add_mac()
        self.put_status = "307"
        with self.assertRaisesRegex(RuntimeError, "307"):
            self.put(mac=True)
        self.put_status = None
        self.objects[self.mac] = b"unexpected"
        with self.assertRaisesRegex(RuntimeError, "Public download differs"):
            self.put(mac=True)
        self.assertEqual(self.objects[self.mac], b"unexpected")
        self.assertNotIn("preview.json", self.writes)
        self.objects[self.mac] = (self.directory / self.mac).read_bytes()
        self.feed_conflict = True
        with self.assertRaisesRegex(RuntimeError, "412"):
            self.put(mac=True)
        self.assertEqual(self.objects["preview.json"], previous)

    def test_https_put_refuses_older_versions_and_missing_mac_support(self):
        self.previous("0.2.0")
        with self.assertRaisesRegex(ValueError, "newer"):
            self.put()
        self.add_mac()
        self.previous()
        self.sign()
        with self.assertRaisesRegex(ValueError, "drop"):
            self.put()
        self.assertEqual(self.writes, [])

    def test_public_allowlist_and_retry(self):
        (self.directory / self.mac).write_bytes(b"not approved")
        self.publish()
        self.assertEqual(self.writes, self.files + ["preview.json"])
        self.assertEqual(self.downloads, self.writes)
        self.assertEqual(self.objects["preview.json"], self.feed)
        self.publish()
        self.assertEqual(len(self.objects), 3)

    def test_promote_a_new_version_with_apple_silicon_then_retry_identical_bytes(self):
        self.previous()
        self.add_mac()
        self.publish(mac=True)
        self.assertEqual(self.writes, self.files + ["preview.json"])
        self.assertEqual(self.downloads, self.writes)
        self.assertEqual(self.objects["preview.json"], self.feed)
        self.publish(mac=True)
        self.assertEqual(len(self.objects), 4)

    def test_mac_requires_explicit_opt_in_on_both_steps_and_a_fresh_tag(self):
        with self.assertRaisesRegex(ValueError, "--macos-arm64"):
            self.publish(mac=True)
        self.objects["preview.json"] = self.feed
        self.add_mac()
        with self.assertRaisesRegex(ValueError, "--macos-arm64"):
            self.publish()
        with self.assertRaisesRegex(ValueError, "new tag"):
            self.publish(mac=True)
        self.assertEqual(self.writes, [])

    def test_cannot_drop_mac_support_in_a_later_preview(self):
        self.add_mac()
        self.previous()
        self.sign()
        with self.assertRaisesRegex(ValueError, "drop"):
            self.publish()
        self.assertEqual(self.writes, [])

    def test_missing_empty_or_changed_dmg_stops_before_upload(self):
        self.add_mac()
        path = self.directory / self.mac
        path.unlink()
        for data in [None, b"", b"corrupted"]:
            if data is not None:
                path.write_bytes(data)
            with self.assertRaises(ValueError):
                self.publish(mac=True)
            if not data:
                with self.assertRaises(subprocess.CalledProcessError):
                    self.sign("--macos-arm64")
        self.assertEqual(self.writes, [])

    def test_wrong_key_or_damaged_signature_stops_before_upload(self):
        self.add_mac()
        for key in ["", base64.b64encode(bytes(32)).decode()]:
            with patch.dict(os.environ, {"LUXOGIT_UPDATE_KEY": key}), self.assertRaises(ValueError):
                self.publish(mac=True)
        envelope = json.loads(self.feed)
        envelope["signature"] = base64.b64encode(bytes(64)).decode()
        (self.directory / "preview.json").write_text(json.dumps(envelope), encoding="ascii")
        with self.assertRaisesRegex(ValueError, "signature"):
            self.publish(mac=True)
        self.assertEqual(self.writes, [])

    def test_conflicting_mac_upload_preserves_old_feed(self):
        prior = self.previous()
        self.add_mac()
        self.objects[self.mac] = b"wrong DMG"
        with self.assertRaisesRegex(RuntimeError, "Public download differs"):
            self.publish(mac=True)
        self.assertNotIn("preview.json", self.writes)
        self.assertEqual(self.objects[self.mac], b"wrong DMG")
        self.assertEqual(self.objects["preview.json"], prior)

    def test_denied_mac_upload_leaves_the_prior_feed_usable(self):
        prior = self.previous()
        self.add_mac()
        self.dmg_upload_denied = True
        with self.assertRaisesRegex(RuntimeError, "AccessDenied"):
            self.publish(mac=True)
        self.assertEqual(self.writes, self.files)
        self.assertNotIn(self.mac, self.objects)
        self.assertEqual(self.objects["preview.json"], prior)

    def test_failed_mac_readback_then_successful_retry(self):
        self.publish()
        previous = self.objects.copy()
        self.writes.clear()
        self.prepare("v0.1.0-alpha.11")
        self.add_mac()
        self.dmg_status = "503"
        with self.assertRaisesRegex(RuntimeError, "Public download differs"):
            self.publish(mac=True)
        self.assertEqual(self.writes, self.files)
        self.assertEqual({name: self.objects[name] for name in previous}, previous)
        self.dmg_status = "200"
        self.publish(mac=True)
        self.assertEqual(self.objects["preview.json"], self.feed)

    def test_conflicting_dmg_for_already_published_tag_stops_before_upload(self):
        self.add_mac()
        self.objects["preview.json"] = self.feed
        (self.directory / self.mac).write_bytes(b"rebuilt DMG")
        self.sign("--macos-arm64")
        with self.assertRaisesRegex(ValueError, "new tag"):
            self.publish(mac=True)
        self.assertEqual(self.writes, [])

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
            self.previous(version)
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
        self.read_error = "AccessDenied"
        with self.assertRaisesRegex(RuntimeError, "AccessDenied"):
            self.publish()
        self.assertEqual(self.writes, [])

    def test_feed_write_conflict_fails(self):
        prior = self.previous()
        self.add_mac()
        self.feed_conflict = True
        with self.assertRaisesRegex(RuntimeError, "PreconditionFailed"):
            self.publish(mac=True)
        self.assertEqual(self.objects["preview.json"], prior)
        self.assertEqual(self.downloads, self.files)

    def test_reject_public_redirect(self):
        with patch.object(subprocess, "check_output", return_value="302"), self.assertRaisesRegex(
            RuntimeError, "Public download differs"
        ):
            self.publish()
        self.assertNotIn("preview.json", self.writes)
