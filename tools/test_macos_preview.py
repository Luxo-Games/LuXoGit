"""Platform-independent checks for Mac packaging and artifact promotion."""
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import macos_preview as mac


TAG = "v0.1.0-alpha.12"
REV = "a" * 40


class MacPreview(unittest.TestCase):
    def test_numeric_bundle_version_and_full_build_identity(self):
        info = mac.info(TAG, REV)
        self.assertEqual(info["CFBundleShortVersionString"], "0.1.0")
        self.assertEqual(info["CFBundleVersion"], "0.1.0")
        self.assertEqual(info["LuXoGitVersion"], TAG[1:])
        self.assertEqual(info["LuXoGitRevision"], REV)
        self.assertEqual(info["LSMinimumSystemVersion"], "15.0")
        self.assertEqual(mac.name(TAG), "LuXoGit-v0.1.0-alpha.12-macos-arm64.dmg")
        with self.assertRaises(ValueError):
            mac.info(TAG, REV[:8])
        for bad in ["0.1.0", "v1.02.3", "v1.2.3-00", TAG + "+build", TAG + "/other",
                    TAG + "\n", TAG + "x" * 80]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                mac.name(bad)

    def test_final_bytes_must_match_independent_approval_and_revision(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(
                os.environ, LUXOGIT_UPDATE_BASE="https://example.org/", LUXOGIT_UPDATE_KEY="test"):
            folder = Path(tmp)
            image = folder / mac.name(TAG)
            manifest = folder / "candidate.json"
            image.write_bytes(b"fixture")
            record = mac.receipt(image, TAG, REV)
            manifest.write_text(json.dumps(record))
            approved = record["sha256"]
            mac.verify(folder, TAG, REV, approved)
            for tag, rev, digest in [(TAG, "b" * 40, approved), ("v1.2.3", REV, approved),
                                     (TAG, REV, "0" * 64)]:
                with self.assertRaises(ValueError):
                    mac.verify(folder, tag, rev, digest)
            with patch.dict(os.environ, LUXOGIT_UPDATE_KEY="different"), self.assertRaises(ValueError):
                mac.verify(folder, TAG, REV, approved)
            image.write_bytes(b"changed")
            manifest.write_text(json.dumps(mac.receipt(image, TAG, REV)))
            with self.assertRaises(ValueError):
                mac.verify(folder, TAG, REV, approved)
            image.unlink()
            with self.assertRaises(ValueError):
                mac.verify(folder, TAG, REV, approved)

    def test_distribution_never_silently_adds_or_drops_a_mac(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            mac.selection(folder, TAG, "", "")
            image = folder / mac.name(TAG)
            image.write_bytes(b"approved")
            digest = mac.image_digest(image, TAG)
            approval = "1234:" + digest
            mac.selection(folder, TAG, approval, digest)
            for value, forwarded in [("", ""), ("", digest), (approval, ""),
                                     ("invalid:" + digest, digest), (approval, "0" * 64)]:
                with self.subTest(value=value), self.assertRaises(ValueError):
                    mac.selection(folder, TAG, value, forwarded)
            extra = folder / "unapproved.dmg"
            extra.write_bytes(b"other")
            with self.assertRaises(ValueError):
                mac.selection(folder, TAG, approval, digest)
            extra.unlink()
            image.write_bytes(b"substitution")
            with self.assertRaises(ValueError):
                mac.selection(folder, TAG, approval, digest)
            image.unlink()
            with self.assertRaises(ValueError):
                mac.selection(folder, TAG, approval, digest)

    def test_reject_incompatible_binaries(self):
        with tempfile.TemporaryDirectory() as tmp:
            exe = Path(tmp) / "luxogit"
            exe.write_bytes(b"fixture")
            exe.chmod(0o755)
            for arch, build, libs in [
                ("x86_64", "minos 15.0", "exe:\n /usr/lib/libSystem.B.dylib"),
                ("arm64", "minos 16.0", "exe:\n /usr/lib/libSystem.B.dylib"),
                ("arm64", "minos 15.0", "exe:\n /opt/homebrew/lib/local.dylib"),
            ]:
                with patch.object(mac, "output", side_effect=[arch, build, libs]), self.assertRaises(ValueError):
                    mac.check_binary(exe)

    def test_folio_resolves_into_two_ordered_parents(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(
                os.environ, GIT_DIR="unrelated-checkout", GIT_WORK_TREE="unrelated-tree"):
            repo = Path(tmp) / "Folio à la carte"
            mac.sample(repo)
            mac.check_sample(repo)


if __name__ == "__main__":
    unittest.main()
