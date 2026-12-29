"""Compare local Git launch costs on Windows with the desktop client's arguments.

Use only the clean, generated two-lane history. The caller creates a hidden
parent console. Each operation alternates the order of the two launch modes.
This is a process control, not a way to run the desktop application.
"""
import argparse
import csv
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
import time


def measure(repo, pairs):
    env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "LUXOGIT_"))}
    env.update(GIT_CONFIG_GLOBAL="NUL", GIT_CONFIG_NOSYSTEM="1",
               GIT_ALLOW_PROTOCOL="file", GIT_TERMINAL_PROMPT="0")
    prefix = ["git", "--no-pager", "--no-optional-locks", "--no-lazy-fetch",
              "--no-replace-objects", "--literal-pathspecs", "-c", "core.fsmonitor=false", "-C", repo]

    def read(args, flags):
        started = time.perf_counter_ns()
        proc = subprocess.run([*prefix, *args], env=env, stdin=subprocess.DEVNULL,
                              capture_output=True, creationflags=flags, timeout=30)
        elapsed = (time.perf_counter_ns() - started) / 1e6
        if proc.returncode or proc.stderr:
            raise RuntimeError(f"Unexpected result from git {args[0]}")
        return elapsed, proc.stdout.strip()

    hidden = subprocess.CREATE_NO_WINDOW
    if not (repo / ".git").is_dir():
        raise ValueError("Supply the generated two-lane repository")
    for args, expected in [
        (["rev-list", "--all", "--count"], b"100000"),
        (["rev-list", "--all", "--count", "--merges"], b"5000"),
        (["show", "HEAD:config/toolbar.toml"], b"revision = 100000"),
        (["status", "--porcelain"], b""),
        (["stash", "list"], b""),
    ]:
        if read(args, hidden)[1] != expected:
            raise RuntimeError("Expected the clean two-lane fixture with no stashes")
    head = read(["rev-parse", "--verify", "HEAD"], hidden)[1]
    if not head or len(read(["for-each-ref", "--format=%(refname)"], hidden)[1].splitlines()) != 2001:
        raise RuntimeError("Unexpected HEAD or ref count")
    checks = [
        ("version", ["--version"], read(["--version"], hidden)[1]),
        ("resolve_head", ["rev-parse", "--verify", "HEAD"], head),
        ("stash_list", ["stash", "list", "--format=%H%x00%P%x00%gs%x00%an%x00%aI%x00%cn%x00%cI%x00%s", "-z"], b""),
    ]
    modes = [("new_hidden_console", hidden), ("inherited_hidden_console", 0)]
    rows = []
    for operation, args, expected in checks:
        for iteration in range(1, pairs + 1):
            for mode, flags in (modes if iteration % 2 else modes[::-1]):
                ms, output = read(args, flags)
                if output != expected:
                    raise RuntimeError(f"Changed output in {operation}")
                rows.append((iteration, operation, mode, round(ms, 4)))
        for mode, _ in modes:
            times = [r[3] for r in rows if r[1:3] == (operation, mode)]
            print(f"{operation} {mode} n={len(times)} median={median(times):.2f} ms")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--pairs", type=int, default=20)
    parser.add_argument("--child", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if os.name != "nt" or not 1 <= args.pairs <= 100:
        parser.error("Use Windows and 1 to 100 pairs")
    if args.output.exists() or not args.output.parent.is_dir():
        parser.error("Use a fresh output file in an existing results folder")
    if not args.child:
        command = [sys.executable, "-B", __file__, *sys.argv[1:], "--child"]
        result = subprocess.run(command, creationflags=subprocess.CREATE_NO_WINDOW,
                                capture_output=True, text=True)
        print(result.stdout, end="")
        if result.stderr:
            print(result.stderr, end="", file=sys.stderr)
        raise SystemExit(result.returncode)
    rows = measure(args.repo.resolve(strict=True), args.pairs)
    with args.output.open("x", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["run", "operation", "console", "duration_ms"])
        writer.writerows(rows)


if __name__ == "__main__":
    main()
