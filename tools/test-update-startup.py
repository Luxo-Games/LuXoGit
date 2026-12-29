"""Smoke-test trial startup with a configured desktop and isolated user state."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


def run(executable, home):
    profile = home / "LuXoGit"
    folder = profile / "versions" / "test" / "candidate"
    folder.mkdir(parents=True)
    candidate = folder / executable.name
    shutil.copy2(executable, candidate)
    env = dict(os.environ, XDG_CONFIG_HOME=str(home), LOCALAPPDATA=str(home),
               GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
               GIT_TERMINAL_PROMPT="0")
    roots = [home / "SampleRepository", home / "second checkout"]
    for root in roots:
        def git(*args):
            subprocess.run(["git", "-C", root, *args], env=env, check=True)

        root.mkdir()
        git("init", "-q", "-b", "main")
        file = root / "draft.txt"
        file.write_text("first\n", encoding="utf-8")
        git("add", "draft.txt")
        git("-c", "user.name=Test", "-c", "user.email=test@example.org",
            "commit", "-qm", "start")
        file.write_text("staged\n", encoding="utf-8")
        git("add", "draft.txt")
        file.write_text("unstaged\n", encoding="utf-8")

    graph = profile / "graph.json"
    session = profile / "session.json"
    updates = profile / "updates.json"
    graph.write_text(json.dumps({"zoom": 110, "accounts": {
        "hosts": {"https://github.com": ["tester"]}, "projects": {},
        "checkouts": {str(roots[1]): {"https://github.com": "tester"}}
    }}), encoding="utf-8")
    session.write_text(json.dumps({"active": 1, "tabs": [{"root": str(p)} for p in roots]}),
                       encoding="utf-8")
    updates.write_text('{"disabled":true}', encoding="utf-8")
    watched = [graph, session, updates]
    for root in roots:
        watched.extend([root / "draft.txt", root / ".git/HEAD", root / ".git/index"])
    ready = folder / "ready.json"

    def probe(success, *args):
        before = {path: path.read_bytes() for path in watched}
        process = subprocess.Popen([candidate, "--luxogit-restore-update", *args], cwd=folder, env=env)
        try:
            deadline = time.monotonic() + 45
            while process.poll() is None and not ready.exists() and time.monotonic() < deadline:
                time.sleep(.1)
            if success:
                assert process.poll() is None and ready.exists(), f"trial failed ({process.poll()})"
                assert len(bytes.fromhex(json.loads(ready.read_text()))) == 32
                assert not (folder.parent / "current.json").exists()
            else:
                assert process.poll() is not None and not ready.exists(), "accepted a missing tab"
        finally:
            if process.poll() is None:
                process.kill()
            process.wait(timeout=10)
        for path, contents in before.items():
            assert path.read_bytes() == contents, f"trial modified {path.name}"
        assert not (profile / "setup.json").exists(), "trial marked setup complete"

    probe(True)
    legacy = ready.read_bytes()
    ready.unlink()
    probe(True, "--profile-v2")
    assert ready.read_bytes() != legacy, "new trials must check the full current profile"
    ready.unlink()
    session.write_text(json.dumps({"tabs": [{"root": str(home / "missing")}]}), encoding="utf-8")
    probe(False, "--profile-v2")
    print("Trial restored two repositories, rejected a missing tab and preserved profile and Git data.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[1]).resolve(strict=True), Path(tmp).resolve())
