"""Exercise the actual ignore file without relying on a contributor's global rules."""
from pathlib import Path
import subprocess
import tempfile
import unittest


class IgnorePolicy(unittest.TestCase):
    def test_local_credentials_and_intentional_fixtures(self):
        root = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as work:
            copied = Path(work) / ".gitignore"
            copied.write_bytes((root / ".gitignore").read_bytes())
            git = ["git", "-C", work, "-c", "core.excludesFile="]
            subprocess.run([*git, "init", "-q"], check=True)
            private = ["updates.pem", "local/updates.pem", ".luxogit-secrets/release",
                       ".env", ".env.local", ".env.preview.local", ".git-credentials",
                       ".aws/credentials"]
            kept = [".env.example", ".env.sample", "tests/fixtures/.env",
                    "tests/keys/public.pem", "docs/updates.pem.example", "tools/update-feed.py"]
            result = subprocess.run([*git, "check-ignore", "--no-index", "--", *private, *kept],
                                    check=True, stdout=subprocess.PIPE, text=True)
            self.assertEqual(result.stdout.splitlines(), private)
