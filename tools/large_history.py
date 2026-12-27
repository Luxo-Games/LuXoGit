"""Create the deterministic G4 fixture in a new directory. No network or user Git settings."""
import argparse
from pathlib import Path
import os
import subprocess

COMMITS = 100_000
LANES = 256


def header(i, message):
    author = i % 32
    return (
        f"commit refs/heads/main\nmark :{i}\n"
        f"committer Writer {author} <writer{author}@example.org> {1600000000 + i * 60} +0000\n"
        f"data {len(message)}\n{message}\n"
    )


def edit(path, i):
    value = f"revision = {i}\n"
    return f"M 100644 inline config/{path}.toml\ndata {len(value)}\n{value}\n"


def narrow():
    # Every twenty revisions: fork from 16, side 17 -> 18, main 19, merge 20.
    for i in range(1, COMMITS + 1):
        slot = i % 20
        message = f"{'Merge' if not slot else 'Revise'} toolbar section {i % 41} for change {i:06}"
        yield header(i, message)
        if i > 1:
            yield f"from :{i - (3 if slot == 19 else 1)}\n"
        if slot == 0:
            yield f"merge :{i - 2}\n"
        path = "share" if slot in (17, 18) else "toolbar"
        yield edit(path, i) + "\n"


def records(wide):
    tips = []
    if wide:
        # A single octopus keeps every lane live until the common root,
        # regardless of the order in which Git walks the parallel branches.
        yield header(1, "Start parallel sections") + edit("base", 1) + "\n"
        i = 1
        length, extra = divmod(COMMITS - 2, LANES)
        for lane in range(LANES):
            parent = 1
            for _ in range(length + (lane < extra)):
                i += 1
                yield header(i, f"Revise section {lane:03} for change {i:06}")
                yield f"from :{parent}\n" + edit(lane, i) + "\n"
                parent = i
            tips.append(i)
        yield header(COMMITS, f"Merge all {LANES} sections")
        for lane, tip in enumerate(tips):
            yield f"{'merge' if lane else 'from'} :{tip}\n"
        for lane, tip in enumerate(tips):
            yield edit(lane, tip)
        yield "\n"
    else:
        yield from narrow()

    # Keep topic/0000 at the root for both workloads.
    for prefix, n, start in [("heads/topic", 1000, 0), ("remotes/origin/topic", 500, 1000),
                             ("tags/sample", 500, 1500)]:
        for j in range(n):
            index = start + j
            tip = tips[index - 1] if 1 <= index <= len(tips) else 1 + index * 50
            yield f"reset refs/{prefix}/{j:04}\nfrom :{tip}\n\n"
    yield "done\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wide", action="store_true", help="keep 256 branches open across history")
    wide = parser.parse_args().wide
    root = Path(__file__).resolve().parents[1] / "target" / ("perf-wide" if wide else "perf-100k")
    root.mkdir(parents=True, exist_ok=False)
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
    git = ["git", "-C", str(root), "-c", "gc.auto=0"]

    def run(*args):
        return subprocess.check_output(git + list(args), env=env).strip()

    run("init", "--quiet", "--initial-branch=main")
    with subprocess.Popen(git + ["fast-import", "--quiet", "--done"],
                          env=env, stdin=subprocess.PIPE) as child:
        with child.stdin as stream:
            for record in records(wide):
                stream.write(record.encode("ascii"))
        if child.wait():
            raise SystemExit("Git fast-import failed")
    run("read-tree", "HEAD")
    run("checkout-index", "--all")
    commits = int(run("rev-list", "--all", "--count"))
    merges = int(run("rev-list", "--all", "--merges", "--count"))
    refs = len(run("for-each-ref", "--format=%(refname)").splitlines())
    expected = (COMMITS, 1 if wide else 5000, 2001)
    if (commits, merges, refs) != expected or run("status", "--porcelain"):
        raise SystemExit("Unexpected fixture contents")
    if wide and len(run("show", "-s", "--format=%P", "HEAD").split()) != LANES:
        raise SystemExit("Unexpected merge width")
    print(f"{root}: {commits} commits, {merges} merges, {refs} refs, clean checkout")
    print("HEAD", run("rev-parse", "HEAD").decode("ascii"))


if __name__ == "__main__":
    main()
