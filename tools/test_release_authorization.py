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

    def test_workflow_gates_both_destinations_and_keeps_actions_pinned(self):
        root = Path(__file__).resolve().parents[1]
        workflow = (root / ".github/workflows/portable-prerelease.yml").read_text(encoding="utf-8")
        self.assertEqual(workflow.count("contents: write"), 2)
        for action in re.findall(r"uses:\s+(\S+)", workflow):
            self.assertRegex(action, r"@[a-f0-9]{40}$")
        jobs = workflow.split("\njobs:\n", 1)[1]
        for name in ["windows", "linux", "macos"]:
            self.assertIn(f"  {name}:\n    needs: authorize\n", jobs)
        before, later = jobs.split("\n  publish:\n")
        publish, later = later.split("\n  distribution:\n")
        distribution, later = later.split("\n  github-feed:\n")
        github, legacy = later.split("\n  legacy-bridge:\n")
        self.assertIn("ref: refs/heads/main", before)
        self.assertIn("python3 -I tools/release_authorization.py", before)
        self.assertNotIn("secrets.", before + publish + github)
        for stage in [publish, github]:
            self.assertIn("environment: preview-release", stage)
            self.assertIn("contents: write", stage)
        for stage in [distribution, legacy]:
            self.assertIn("environment: updates", stage)
            self.assertNotIn("contents: write", stage)
            self.assertLess(stage.index("*verify-release"), stage.index("secrets."))
        for stage in [publish, distribution, github, legacy]:
            self.assertIn("needs.authorize.result == 'success'", stage)
        self.assertIn("needs.publish.result == 'success'", distribution)
        self.assertLess(publish.index("*verify-release"), publish.index("gh release create"))
        self.assertIn("needs.distribution.result == 'success'", github)
        self.assertLess(github.index("*verify-release"), github.index("tools/publish_github.py"))
        self.assertIn("needs.github-feed.result == 'success'", legacy)
        self.assertIn("needs.github-feed.outputs.bridge == 'true'", legacy)
        self.assertIn("secrets.R2_ACCOUNT_ID", legacy)
        self.assertNotIn("R2_", workflow.split("\n  legacy-bridge:\n")[0])
        self.assertNotIn("secrets.LUXOGIT_UPDATE_SIGNING_KEY", legacy)
        self.assertNotIn("vars.LUXOGIT_UPDATE_BASE", workflow)
        base = "LUXOGIT_UPDATE_BASE: https://github.com/Luxo-Games/LuXoGit/releases/download/"
        self.assertIn(base, workflow.split("\njobs:\n")[0])
        for file in ("check-updater.yml", "check-macos.yml"):
            self.assertIn(base, (root / ".github/workflows" / file).read_text(encoding="utf-8"))
