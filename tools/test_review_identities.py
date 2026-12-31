import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import review_identities as audit


class IdentityReview(unittest.TestCase):
    def test_scans_pr_only_commits_and_taggers_without_outputting_identities(self):
        with tempfile.TemporaryDirectory() as work:
            repo = Path(work)
            env = dict(os.environ, GIT_AUTHOR_NAME="Fixture", GIT_COMMITTER_NAME="Fixture",
                       GIT_AUTHOR_EMAIL="a@example.invalid", GIT_COMMITTER_EMAIL="c@example.invalid")

            def git(*args):
                subprocess.run(["git", "-C", repo, *args], env=env, check=True,
                               stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)

            git("init", "-q", "-b", "main")
            git("commit", "--allow-empty", "--no-gpg-sign", "-m", "root")
            git("tag", "--no-sign", "light")
            env["GIT_COMMITTER_EMAIL"] = "tag@example.invalid"
            git("tag", "-a", "--no-sign", "annotated", "-m", "test")
            git("checkout", "--detach")
            env["GIT_AUTHOR_EMAIL"] = "pr@example.invalid"
            git("commit", "--allow-empty", "--no-gpg-sign", "-m", "proposal")
            git("update-ref", "refs/audit/pull/1", "HEAD")
            git("checkout", "main")
            out = io.StringIO()
            approved = {("Fixture", f"{s}@example.invalid") for s in ("a", "c", "tag")}
            with contextlib.redirect_stdout(out), patch.dict(os.environ, GIT_DIR="unrelated-checkout"):
                self.assertEqual(audit.review(repo, approved), 1)
                self.assertEqual(audit.review(repo, approved | {("Fixture", "pr@example.invalid")}), 0)
            self.assertIn("taggers: 1 records", out.getvalue())
            self.assertIn("authors: 2 records", out.getvalue())
            self.assertNotIn("Fixture", out.getvalue())
            self.assertNotIn("example.invalid", out.getvalue())

    def test_approval_shape(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "decisions.json"
            path.write_text(json.dumps(["**"]), encoding="utf-8")
            with self.assertRaises(ValueError):
                audit.load_approvals(path)
            self.assertEqual(audit.load_approvals(None), set())
