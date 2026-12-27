"""Create the deterministic G4 fixture in a new directory. No network or user Git settings."""
from pathlib import Path
import os
import subprocess
import sys

COMMITS = 100_000
ROOT = Path(__file__).resolve().parents[1] / "target" / "perf-100k"


def records():
    # Every twenty revisions: fork from 16, side 17 -> 18, main 19, merge 20.
    for i in range(1, COMMITS + 1):
        slot = i % 20
        author = i % 32
        message = f"{'Merge' if not slot else 'Revise'} toolbar section {i % 41} for change {i:06}"
        yield (
            f"commit refs/heads/main\nmark :{i}\n"
            f"committer Writer {author} <writer{author}@example.org> {1600000000 + i * 60} +0000\n"
            f"data {len(message)}\n{message}\n"
        )
        if i > 1:
            yield f"from :{i - (3 if slot == 19 else 1)}\n"
        if slot == 0:
            yield f"merge :{i - 2}\n"
        path = "share" if slot in (17, 18) else "toolbar"
        value = f"revision = {i}\n"
        yield f"M 100644 inline config/{path}.toml\ndata {len(value)}\n{value}\n\n"

    # Pinned tips at distinct points, including a named target at the root.
    for prefix, n, start in [("heads/topic", 1000, 0), ("remotes/origin/topic", 500, 1000),
                             ("tags/sample", 500, 1500)]:
        for j in range(n):
            tip = 1 + (start + j) * 50
            yield f"reset refs/{prefix}/{j:04}\nfrom :{tip}\n\n"
    yield "done\n"


def main():
    if len(sys.argv) != 1:
        raise SystemExit("Run without arguments. The destination is target/perf-100k.")
    ROOT.mkdir(parents=True, exist_ok=False)
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
    git = ["git", "-C", str(ROOT), "-c", "gc.auto=0"]

    def run(*args):
        return subprocess.check_output(git + list(args), env=env).strip()

    run("init", "--quiet", "--initial-branch=main")
    with subprocess.Popen(git + ["fast-import", "--quiet", "--done"],
                          env=env, stdin=subprocess.PIPE) as child:
        with child.stdin as stream:
            for record in records():
                stream.write(record.encode("ascii"))
        if child.wait():
            raise SystemExit("Git fast-import failed")
    run("read-tree", "HEAD")
    run("checkout-index", "--all")
    commits = int(run("rev-list", "--all", "--count"))
    merges = int(run("rev-list", "--all", "--merges", "--count"))
    refs = len(run("for-each-ref", "--format=%(refname)").splitlines())
    if (commits, merges, refs) != (COMMITS, 5000, 2001) or run("status", "--porcelain"):
        raise SystemExit("Unexpected fixture contents")
    print(f"{ROOT}: {commits} commits, {merges} merges, {refs} refs, clean checkout")
    print("HEAD", run("rev-parse", "HEAD").decode("ascii"))


if __name__ == "__main__":
    main()
