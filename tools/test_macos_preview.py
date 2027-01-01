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

    def test_candidate_bundle_numbers_distinguish_rebuilds(self):
        for run, attempt, expected in [("42", "1", "42.1.0"), ("42", "2", "42.2.0"),
                                       ("43", "1", "43.1.0")]:
            with patch.dict(os.environ, GITHUB_RUN_NUMBER=run, GITHUB_RUN_ATTEMPT=attempt):
                info = mac.info(TAG, REV, candidate=True)
                self.assertEqual(info["CFBundleVersion"], expected)
                self.assertEqual(info["CFBundleShortVersionString"], "0.1.0")
                self.assertEqual(info["CFBundleIdentifier"], mac.BUNDLE_ID)
        with patch.dict(os.environ, GITHUB_RUN_NUMBER="42", GITHUB_RUN_ATTEMPT=""):
            with self.assertRaises(ValueError):
                mac.info(TAG, REV, candidate=True)

    def test_build_uses_matching_cargo_outputs_and_embedded_feed(self):
        values = {"LUXOGIT_VERSION": TAG[1:], "LUXOGIT_BUILD": REV,
                  "LUXOGIT_DEFAULT_CHANNEL": "preview", "LUXOGIT_FEED": "https://example.org/",
                  "LUXOGIT_VERIFY_KEY": "test-key"}
        binary = {"reason": "compiler-artifact", "package_id": "desktop",
                  "target": {"name": "luxogit"}, "executable": "bin/luxogit"}

        def events(env):
            script = {"reason": "build-script-executed", "package_id": "desktop",
                      "env": list(env.items()), "out_dir": "current"}
            return "\n".join(map(json.dumps, [dict(script, package_id="other"), script, binary]))

        with patch.dict(os.environ, LUXOGIT_UPDATE_BASE="https://example.org/",
                        LUXOGIT_UPDATE_KEY="test-key"):
            with patch.object(mac, "output", return_value=events(values)):
                self.assertEqual(mac.build(TAG, REV),
                                 (Path("bin/luxogit"), Path("current/LuXoGit.iconset")))
            for key in values:
                with self.subTest(key=key), patch.object(
                        mac, "output", return_value=events({**values, key: "stale"})):
                    with self.assertRaises(ValueError):
                        mac.build(TAG, REV)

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
            sidecar = folder / (image.name + ".sha256")
            sidecar.write_bytes(f"{approved}  {image.name}\n".encode())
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

    def test_rehearsal_evidence_binds_platform_bundle_and_tester_checksum(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(
                os.environ, LUXOGIT_UPDATE_BASE="https://example.org/", LUXOGIT_UPDATE_KEY="test"):
            folder = Path(tmp)
            image = folder / mac.name(TAG)
            image.write_bytes(b"fixture")
            record = mac.receipt(image, TAG, REV)
            digest = record["sha256"]
            manifest = folder / "candidate.json"
            manifest.write_text(json.dumps(record))
            sidecar = folder / (image.name + ".sha256")
            for content in [None, f"{digest}  different.dmg\n", f"{'0' * 64}  {image.name}\n"]:
                if content:
                    sidecar.write_bytes(content.encode())
                with self.assertRaisesRegex(ValueError, "checksum"):
                    mac.verify(folder, TAG, REV, digest)
            sidecar.write_bytes(f"{digest}  {image.name}\n".encode())
            for key in ["target", "bundle", "minimum_os", "filename"]:
                manifest.write_text(json.dumps({**record, key: "different"}))
                with self.subTest(key=key), self.assertRaisesRegex(ValueError, "settings"):
                    mac.verify(folder, TAG, REV, digest)
            manifest.write_text(json.dumps(record))
            (folder / "extra.dmg").write_bytes(b"extra")
            with self.assertRaisesRegex(ValueError, "exactly one"):
                mac.verify(folder, TAG, REV, digest)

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

    def test_strict_verification_also_requires_the_expected_ad_hoc_identity(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(mac, "check_binary"), patch.object(mac, "run"):
            app = Path(tmp) / "LuXoGit.app"
            contents = app / "Contents"
            (contents / "Resources").mkdir(parents=True)
            (contents / "Resources/LuXoGit.icns").write_bytes(b"icon")
            expected = mac.info(TAG, REV)
            (contents / "Info.plist").write_bytes(mac.plistlib.dumps(expected))
            seal = f"Identifier={mac.BUNDLE_ID}\nSignature=adhoc"
            with patch.object(mac, "output", return_value=seal):
                mac.check_app(app, expected)
            for bad in [seal.replace("adhoc", "other"), seal.replace(mac.BUNDLE_ID, "another")]:
                with patch.object(mac, "output", return_value=bad), self.assertRaisesRegex(ValueError, "signature"):
                    mac.check_app(app, expected)

    def test_mounted_volume_rejects_stale_notes_and_unrelated_files(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(os, "readlink", return_value="/Applications"):
            volume = Path(tmp)
            (volume / "Applications").touch()
            (volume / "LuXoGit.app").mkdir()
            (volume / "SampleRepository").mkdir()
            (volume / "README.txt").write_bytes(mac.GUIDE.read_bytes())
            (volume / "CHANGELOG.txt").write_bytes(b"Reviewed")
            mac.check_volume(volume, b"Reviewed")
            with self.assertRaisesRegex(ValueError, "notes"):
                mac.check_volume(volume, b"Different")
            (volume / "private.txt").touch()
            with self.assertRaisesRegex(ValueError, "contents"):
                mac.check_volume(volume, b"Reviewed")

    def test_relaunch_requires_both_worktrees_in_order_and_current_focus(self):
        with tempfile.TemporaryDirectory() as tmp:
            file = Path(tmp) / "session.json"
            roots = [Path(tmp) / name for name in ("Folio café", "Édition liée")]
            for root in roots:
                root.mkdir()
            self.assertFalse(mac.session_matches(file, roots, 1))
            file.write_text(json.dumps({"tabs": [{"root": str(r)} for r in roots], "active": 1}))
            self.assertTrue(mac.session_matches(file, roots, 1))
            self.assertFalse(mac.session_matches(file, roots, 0))
            self.assertFalse(mac.session_matches(file, roots[::-1], 1))
            self.assertFalse(mac.session_matches(file, roots[:1], 0))

    def test_quit_must_save_even_when_the_tabs_did_not_change(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(mac.subprocess, "Popen") as start:
            home = Path(tmp)
            session = home / "session.json"
            snapshot = json.dumps({"tabs": [{"root": str(home)}], "active": 0})

            def save_on_quit(*args, **kwargs):
                replacement = home / "new.json"
                replacement.write_text(snapshot)
                replacement.replace(session)

            def spawn(*args, **kwargs):
                session.write_text(snapshot)
                start.return_value.poll.side_effect = [None, 0]
                start.return_value.wait.return_value = 0
                return start.return_value

            start.side_effect = spawn
            with patch.object(mac, "run"), self.assertRaisesRegex(ValueError, "skipped"):
                mac.open_and_quit("fixture", home, {}, session, [home], 0)
            session.unlink()
            with patch.object(mac, "run", side_effect=save_on_quit):
                mac.open_and_quit("fixture", home, {}, session, [home], 0)

    def test_folio_resolves_into_two_ordered_parents(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(
                os.environ, GIT_DIR="unrelated-checkout", GIT_WORK_TREE="unrelated-tree"):
            repo = Path(tmp) / "Folio à la carte"
            mac.sample(repo)
            mac.check_sample(repo)


if __name__ == "__main__":
    unittest.main()
