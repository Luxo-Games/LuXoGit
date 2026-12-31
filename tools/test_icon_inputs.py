from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


class IconInputs(unittest.TestCase):
    def test_candidate_check_is_read_only_and_rejects_missing_or_unsynced_assets(self):
        root = Path(__file__).resolve().parents[1]
        script = "tools/sync-icons.py"
        cup = "LuXoGit Design/Figures/LuXoGit cup.svg"
        html = "LuXoGit Design/Prototype/LuXoGit.html"
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            for name in (script, "desktop/icons.svg", cup, html):
                (folder / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(root / name, folder / name)

            def check():
                return subprocess.run([sys.executable, "-I", script, "--check"], cwd=folder,
                                      capture_output=True, text=True)

            self.assertEqual(check().returncode, 0)
            (folder / cup).unlink()
            self.assertIn("Missing regular file", check().stderr)
            shutil.copyfile(root / cup, folder / cup)
            atlas = folder / "desktop/icons.svg"
            atlas.write_text(atlas.read_text(encoding="utf-8").replace("<svg ", '<svg id="changed" ', 1),
                             encoding="utf-8")
            self.assertIn("Prototype icons differ", check().stderr)
            self.assertEqual((folder / html).read_bytes(), (root / html).read_bytes())
