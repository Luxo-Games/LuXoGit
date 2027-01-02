"""Evaluate the release policy against disposable data, without GitHub or live tags."""
from pathlib import Path
import re
import unittest

import release_authorization as policy


REV = "a" * 40
OTHER = "b" * 40
TAG = "v1.2.3-alpha.4"


def fixture(tag=TAG):
    ref = f"refs/tags/{tag}"
    env = {
        "GITHUB_EVENT_NAME": "push",
        "GITHUB_REPOSITORY": policy.REPOSITORY,
        "GITHUB_REF": ref,
        "GITHUB_REF_TYPE": "tag",
        "GITHUB_REF_NAME": tag,
        "GITHUB_REF_PROTECTED": "true",
        "GITHUB_SHA": REV,
        "LUXOGIT_PREVIEW_APPROVAL": f"{tag}:{REV}",
    }
    push = {
        "repository": {"full_name": policy.REPOSITORY, "fork": False},
        "ref": ref, "created": True, "deleted": False, "forced": False, "after": REV,
    }
    responses = {
        "": {"visibility": "public"},
        "branches/main": {"name": "main", "protected": True, "commit": {"sha": REV}},
        f"git/ref/tags/{tag}": {"ref": ref, "object": {"type": "commit", "sha": REV}},
    }
    return env, push, responses


class ReleaseAuthorization(unittest.TestCase):
    def test_selected_protected_tag_at_main_lightweight_or_annotated(self):
        for tag in [TAG, "v1.2.3"]:
            env, push, responses = fixture(tag)
            policy.authorize(env, push, responses.__getitem__)
            responses[f"git/ref/tags/{tag}"]["object"] = {"type": "tag", "sha": OTHER}
            annotated = {"sha": OTHER, "object": {"type": "commit", "sha": REV}}
            responses[f"git/tags/{OTHER}"] = annotated
            for after in [REV, OTHER]:
                push["after"] = after
                policy.authorize(env, push, responses.__getitem__)
            annotated["object"]["sha"] = OTHER
            with self.assertRaises(ValueError):
                policy.authorize(env, push, responses.__getitem__)

    def test_wrong_event_source_ref_or_selection_denied_before_api(self):
        for change in [
            {"GITHUB_EVENT_NAME": "pull_request"},
            {"GITHUB_REPOSITORY": "other/checkout"},
            {"GITHUB_REF": f"refs/heads/{TAG}"},
            {"GITHUB_REF_TYPE": "branch"},
            {"GITHUB_REF_PROTECTED": "false"},
            {"GITHUB_SHA": OTHER},
            {"LUXOGIT_PREVIEW_APPROVAL": ""},
            {"LUXOGIT_PREVIEW_APPROVAL": f"v1.2.3:{REV}"},
            {"LUXOGIT_PREVIEW_APPROVAL": f"{TAG}:{OTHER}"},
        ]:
            env, push, _ = fixture()
            with self.subTest(change=change), self.assertRaises(ValueError):
                policy.authorize(env | change, push, self.fail)
        for change in [
            {"repository": {"full_name": policy.REPOSITORY, "fork": True}},
            {"repository": {"full_name": "other/checkout", "fork": False}},
            {"created": False}, {"forced": True}, {"deleted": True},
            {"ref": "refs/heads/main"},
        ]:
            env, push, _ = fixture()
            with self.subTest(change=change), self.assertRaises(ValueError):
                policy.authorize(env, push | change, self.fail)

    def test_malformed_tag_cannot_be_authorized(self):
        for name in ["v1.2", "v01.2.3", "v1.2.3-00", TAG + "+build",
                     TAG + "/other", TAG + "\n", TAG + "x" * 80]:
            env, push, _ = fixture(name)
            with self.subTest(name=name), self.assertRaises(ValueError):
                policy.authorize(env, push, self.fail)

    def test_rerun_checks_current_protections_and_targets_again(self):
        for endpoint, change in [
            ("", {"visibility": "private"}),
            ("branches/main", {"protected": False}),
            ("branches/main", {"commit": {"sha": OTHER}}),
            (f"git/ref/tags/{TAG}", {"ref": "refs/heads/main"}),
            (f"git/ref/tags/{TAG}", {"object": {"type": "commit", "sha": OTHER}}),
            (f"git/ref/tags/{TAG}", {"object": {"type": "tree", "sha": REV}}),
        ]:
            env, push, responses = fixture()
            policy.authorize(env, push, responses.__getitem__)
            responses[endpoint].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                policy.authorize(env, push, responses.__getitem__)
        env, push, responses = fixture()
        del responses[f"git/ref/tags/{TAG}"]
        with self.assertRaises(KeyError):
            policy.authorize(env, push, responses.__getitem__)

    def test_one_review_after_builds_then_isolated_publication(self):
        root = Path(__file__).resolve().parents[1]
        workflow = (root / ".github/workflows/portable-prerelease.yml").read_text(encoding="utf-8")
        for action in re.findall(r"uses:\s+(\S+)", workflow):
            self.assertRegex(action, r"@[a-f0-9]{40}$")
        builds, later = workflow.split("\n  sign:\n")
        sign, publish = later.split("\n  publish:\n")
        self.assertIn("ref: refs/heads/main", builds)
        self.assertIn("python3 -I tools/release_authorization.py", builds)
        self.assertIn("needs: [authorize, windows, linux, macos]", sign)
        for platform in ["windows", "linux", "macos"]:
            self.assertIn(f"  {platform}:\n    needs: authorize\n", builds)
            self.assertIn(f"needs.{platform}.result == 'success'", sign)
            self.assertIn(f"needs.{platform}.outputs.artifact != ''", sign)
        self.assertIn("needs.macos.result == 'skipped'", sign)
        self.assertIn("needs.macos.outputs.digest != ''", sign)
        self.assertEqual(builds.count("steps.package.outputs.artifact-id"), 3)
        self.assertNotIn("pattern:", workflow)
        self.assertEqual(workflow.count("artifact-ids:"), 2)
        self.assertIn("${{ needs.windows.outputs.artifact }},${{ needs.linux.outputs.artifact }}", sign)
        self.assertIn("format(',{0}', needs.macos.outputs.artifact)", sign)
        self.assertEqual(workflow.count("environment:"), 1)
        self.assertIn("environment: updates", sign)
        self.assertIn("contents: read", sign)
        self.assertEqual(workflow.count("secrets."), 1)
        self.assertIn("secrets.LUXOGIT_UPDATE_SIGNING_KEY", sign)
        self.assertLess(sign.index("*verify-release"), sign.index("secrets."))
        self.assertLess(sign.index("tools/macos_preview.py selection"), sign.index("secrets."))
        self.assertLess(sign.index("tools/update-feed.py"), sign.index("id: signed"))
        self.assertIn("steps.signed.outputs.artifact-id", sign)
        self.assertNotIn("overwrite: true", sign)
        self.assertEqual(workflow.count("contents: write"), 1)
        self.assertIn("contents: write", publish)
        self.assertIn("needs: [authorize, sign, macos]", publish)
        self.assertIn("needs.sign.result == 'success'", publish)
        self.assertIn("needs.sign.outputs.artifact != ''", publish)
        self.assertIn("artifact-ids: ${{ needs.sign.outputs.artifact }}", publish)
        for stage in [sign, publish]:
            self.assertIn("needs.authorize.result == 'success'", stage)
            self.assertIn("merge-multiple: true", stage)
            self.assertIn("!cancelled()", stage)
            self.assertNotIn("continue-on-error", stage)
        self.assertLess(publish.index("*verify-release"), publish.index("tools/publish_github.py"))
        self.assertLess(publish.index("*check-selection"), publish.index("tools/publish_github.py"))
        self.assertNotIn("R2_", workflow)
        self.assertNotIn("publish_r2.py", workflow)
        self.assertNotIn("vars.LUXOGIT_UPDATE_BASE", workflow)
        base = "LUXOGIT_UPDATE_BASE: https://github.com/Luxo-Games/LuXoGit/releases/download/"
        self.assertIn(base, workflow.split("\njobs:\n")[0])
        for file in ("check-updater.yml", "check-macos.yml"):
            self.assertIn(base, (root / ".github/workflows" / file).read_text(encoding="utf-8"))
