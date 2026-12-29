"""Time trial restore using a locally built release with a configured update feed."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from measure import WINDOW, environment


def fixtures(home, env, count):
    roots = []
    for i in range(count):
        root = home / f"checkout {i}"
        root.mkdir()
        roots.append(root)

        def git(*args):
            subprocess.run(["git", "-C", root, *args], env=env, check=True, **WINDOW)

        git("init", "-q", "-b", "main")
        git("config", "core.autocrlf", "false")
        path = root / "draft.txt"
        path.write_bytes(b"first\n")
        git("add", "draft.txt")
        git("commit", "-qm", "Start")
        path.write_bytes(b"staged\n")
        git("add", "draft.txt")
        path.write_bytes(b"unstaged\n")
    return roots


def trial(home, env, candidate, roots):
    profile = home / "profile/LuXoGit"
    session = profile / "session.json"
    graph = profile / "graph.json"
    prefs = profile / "updates.json"
    graph.write_text('{"zoom":110}', encoding="ascii")
    prefs.write_text('{"disabled":true}', encoding="ascii")
    session.write_text(json.dumps({"active": len(roots) - 1, "tabs": [{"root": str(r)} for r in roots]}))
    paths = [session, graph, prefs]
    for root in roots:
        paths.extend(root / name for name in ("draft.txt", ".git/index", ".git/HEAD", ".git/refs/heads/main"))
    before = {path: path.read_bytes() for path in paths}
    ready = candidate.parent / "ready.json"
    if ready.exists():
        raise RuntimeError("Unexpected old ready file")
    start = time.perf_counter_ns()
    proc = subprocess.Popen([candidate, "--luxogit-restore-update", "--profile-v2"],
                            env=env, cwd=candidate.parent, stdin=subprocess.DEVNULL, **WINDOW)
    try:
        while not ready.exists():
            if proc.poll() is not None or time.perf_counter_ns() - start > 120e9:
                raise RuntimeError("Trial did not restore all tabs within the restart deadline")
            time.sleep(0.01)
        ms = (time.perf_counter_ns() - start) / 1e6
        fingerprint = bytes.fromhex(json.loads(ready.read_text(encoding="utf-8")))
        if len(fingerprint) != 32 or proc.poll() is not None:
            raise RuntimeError("Invalid trial response")
    finally:
        if proc.poll() is None:
            proc.kill()
        proc.wait(timeout=10)
    if (candidate.parent.parent / "current.json").exists() or (profile / "setup.json").exists():
        raise RuntimeError("The trial unexpectedly changed the installed version or setup state")
    if any(path.read_bytes() != data for path, data in before.items()):
        raise RuntimeError("Trial changed synthetic profile or Git data")
    ready.unlink()
    return ms, fingerprint


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path, help="Local configured LuXoGit binary, never a downloaded update")
    parser.add_argument("--runs", type=int, default=3, choices=range(1, 11))
    parser.add_argument("--tabs", type=int, nargs="+", default=[1, 4, 12])
    args = parser.parse_args()
    if len(set(args.tabs)) != len(args.tabs) or any(t < 1 or t > 32 for t in args.tabs):
        parser.error("Use distinct tab counts from 1 through 32")
    executable = args.executable.resolve(strict=True)
    if executable.name.lower() not in ("luxogit", "luxogit.exe"):
        parser.error("Expected the configured LuXoGit release executable")
    with tempfile.TemporaryDirectory() as work:
        home = Path(work).resolve()
        env = environment(home)
        candidate = home / "profile/LuXoGit/versions/test/candidate" / executable.name
        candidate.parent.mkdir(parents=True)
        shutil.copy2(executable, candidate)
        roots = fixtures(home, env, max(args.tabs))
        fingerprints = {}
        for run in range(1, args.runs + 1):
            order = args.tabs if run % 2 else args.tabs[::-1]
            for count in order:
                ms, fingerprint = trial(home, env, candidate, roots[:count])
                if fingerprints.setdefault(count, fingerprint) != fingerprint:
                    raise RuntimeError("Same tabs produced different fingerprints")
                if len(set(fingerprints.values())) != len(fingerprints):
                    raise RuntimeError("Different tab counts produced the same fingerprint")
                print(json.dumps(dict(run=run, tabs=count, ready_ms=ms)), flush=True)


if __name__ == "__main__":
    main()
