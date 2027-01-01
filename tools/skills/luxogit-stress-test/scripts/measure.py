"""Time LuXoGit regression cases, release workflows or simulated provider calls from the workspace root."""
import argparse
from collections import Counter
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import shutil
from statistics import median
import subprocess
import sys
import time

import steps

HERE = Path(__file__).resolve().parent
ROOT = Path.cwd()
WINDOW = {"creationflags": subprocess.CREATE_NO_WINDOW} if os.name == "nt" else {}
OPTIONAL = {
    "difftastic": {
        "structural::tests::installed_difftastic_handles_reflow_and_falls_back_on_formatting",
        "tests::structural_review_follows_merge_base_and_swap_sides",
        "inspector::tests::structural_rename_uses_committed_blobs_and_caches_highlights_across_layouts",
    },
    "publisher": {"updates::tests::publisher_and_client_agree_on_signed_bytes"},
    "lfs": {"tests::scale_benchmark::integrations::lfs_pointers"},
    "signing": {"tests::scale_benchmark::integrations::ephemeral_signing"},
}


def output(*cmd, **kwargs):
    return subprocess.check_output(cmd, text=True, encoding="utf-8", **WINDOW, **kwargs).strip()


def scale_probe(source):
    probe = (HERE / "scale.rs").read_text(encoding="utf-8")
    if "pub fn rebase_page(" in (source / "core/src/review/rebase.rs").read_text(encoding="utf-8"):
        return probe
    print("Earlier client. Measuring one-shot rebase previews for growing limits.", flush=True)
    start = probe.index("let mut preview = luxogit_core::RebasePreview::default();")
    end = probe.index("    for limit in [32, 64, 96]", start)
    return probe[:start] + "let page = |limit| repo.rebase_preview(&source, &target, limit);\n" + probe[end:]


def stage(mode, results, source, *, baseline=False, actions=None):
    workspace = source
    args = ["--workspace"]
    if mode != "cases":
        # Add a test module only to an expendable copy. Keep the actual client untouched.
        workspace = results / "src"
        for name in ("core", "desktop"):
            # Keep current mtimes so cached Rust targets cannot mistake an older archive for a fresh build.
            shutil.copytree(source / name, workspace / name, copy_function=shutil.copyfile,
                            ignore=shutil.ignore_patterns("target", ".git"))
        embedded = ("LICENSE", "tools/install-difftastic.ps1")
        for name in ("Cargo.toml", "Cargo.lock", "tools/setup.cmd", "tools/setup.sh", *embedded,
                     "LuXoGit Design/Prototype/LuXoGit.html", "LuXoGit Design/Figures/LuXoGit cup.svg"):
            # Older clients predate some embedded resources.
            if baseline and name in embedded and not (source / name).is_file():
                continue
            (workspace / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source / name, workspace / name)
    if mode == "steps":
        args += steps.cargo_targets(actions)
        spans = steps.instrument(workspace, actions)
        (results / "steps.json").write_text(json.dumps(spans, indent=2), encoding="utf-8")
    if mode == "providers":
        # Extend only the test module that routes every request to queued responses.
        hosting = workspace / "core/src/hosting.rs"
        text = hosting.read_text(encoding="utf-8")
        anchor = "#[cfg(test)]\nmod tests {"
        if text.count(anchor) != 1 or "#[cfg(test)]\nuse tests::pipe;" not in text:
            raise RuntimeError("Review the core hosting test transport before running provider probes")
        include = anchor + '\n    include!("hosting/provider_benchmark.rs");'
        hosting.write_text(text.replace(anchor, include), encoding="utf-8")
        shutil.copyfile(HERE / "providers.rs", hosting.parent / "hosting/provider_benchmark.rs")
        args = ["-p", "luxogit-core", "--lib"]
    if mode == "scale":
        tests = workspace / "desktop/src/tests"
        probe = tests / "scale_benchmark.rs"
        probe.write_text(scale_probe(source), encoding="utf-8")
        probe.with_suffix("").mkdir()
        shutil.copyfile(HERE / "operations.rs", probe.with_suffix("") / "operations.rs")
        integrations = (HERE / "integrations.rs").read_text(encoding="utf-8")
        if "fn wait_for_operation(&mut self)" in tests.with_suffix(".rs").read_text(encoding="utf-8"):
            integrations = integrations.replace('ui.wait_for_operation("Automatic fetch");', 'ui.wait_for_operation();')
        (probe.with_suffix("") / "integrations.rs").write_text(integrations, encoding="utf-8")
        if ((source / "core/src/changes/stash_paths.rs").is_file()
                and (source / "desktop/src/document_find.rs").is_file()
                and "pub fn reviewed_resolutions" in (source / "core/src/resolve.rs").read_text(encoding="utf-8")):
            shutil.copyfile(HERE / "recent.rs", probe.with_suffix("") / "recent.rs")
            with probe.open("a", encoding="utf-8") as file:
                file.write("\nmod recent;\n")
        else:
            print("Earlier client. Skipping selection, image, find, restore and saved conflict probes.", flush=True)
        with tests.with_suffix(".rs").open("a", encoding="utf-8") as file:
            file.write("\nmod scale_benchmark;\n")
        args = ["-p", "luxogit"]
    return workspace, args


def build(mode, results, source=ROOT, *, baseline=False, actions=None):
    workspace, args = stage(mode, results, source, baseline=baseline, actions=actions)
    cmd = ["cargo", "test", "--locked", "--release", "--no-run", "--message-format=json", *args]
    if os.name == "nt" and mode != "providers":
        # The regular release has a GUI subsystem. A console test binary lets
        # fixture Git processes inherit our hidden console instead of opening one each.
        cmd += ["--features", "g4"]
    if mode == "scale":
        cache = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target/feature-build")).resolve()
        cmd += ["--target-dir", cache / "baseline" if baseline else cache]
    if mode in {"providers", "steps"}:
        cache = "provider-build" if mode == "providers" else "step-build"
        cmd += ["--target-dir", ROOT / "target" / cache]
    artifacts = {}
    # Use the development configuration even in a shell prepared for releases.
    clean = {k: v for k, v in os.environ.items() if not k.startswith("LUXOGIT_")}
    process = subprocess.Popen(cmd, cwd=workspace, env=clean, stdout=subprocess.PIPE,
                               text=True, encoding="utf-8")
    for line in process.stdout:
        row = json.loads(line)
        if row["reason"] == "compiler-message":
            print(row["message"]["rendered"], file=sys.stderr)
        if row.get("executable") and row["profile"]["test"]:
            name = row["target"]["name"]
            if name in artifacts:
                raise RuntimeError(f"Ambiguous test target {name}")
            artifacts[name] = (Path(row["manifest_path"]).parent, row["executable"])
    if process.wait() or not artifacts:
        raise RuntimeError("Missing or incomplete release build")
    return artifacts


def environment(results):
    env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "LUXOGIT_"))}
    profile = results / "profile"
    profile.mkdir()
    config = profile / "gitconfig"
    config.write_text("[user]\n\tname = Benchmark\n\temail = benchmark@example.org\n", encoding="ascii")
    env.update(GIT_CONFIG_GLOBAL=str(config), GIT_CONFIG_NOSYSTEM="1", GIT_TERMINAL_PROMPT="0",
               GIT_ALLOW_PROTOCOL="file", GCM_INTERACTIVE="never", LOCALAPPDATA=str(profile),
               XDG_CONFIG_HOME=str(profile), PYTHON=sys.executable)
    if "LUXOGIT_DIFFT" in os.environ:
        env["LUXOGIT_DIFFT"] = os.environ["LUXOGIT_DIFFT"]
    return env


def inventory(artifacts, env, args):
    enabled = set().union(*(OPTIONAL[key] for key in args.include))
    cases, ignored = [], []
    actions = steps.selected(args.match) if args.mode == "steps" else None
    for target, (cwd, exe) in sorted(artifacts.items()):
        def names(*flags):
            lines = output(exe, "--list", "--format", "terse", *flags, env=env, cwd=cwd)
            return {s.removesuffix(": test") for s in lines.splitlines() if s.endswith(": test")}

        tests, skipped = names(), names("--ignored")
        if not tests or skipped - tests:
            raise RuntimeError(f"Cannot enumerate {target}")
        for test in sorted(tests):
            probe = test.startswith("tests::scale_benchmark::")
            provider = test.startswith("hosting::tests::provider_benchmark::")
            if args.mode == "cases" and (probe or provider):
                raise RuntimeError("Probe binary in the case cache. Use a fresh CARGO_TARGET_DIR.")
            if (args.mode == "scale" and not probe) or (args.mode == "providers" and not provider):
                continue
            name = f"{target}/{test}"
            if actions is not None and name not in actions:
                continue
            if args.match and not any(part in name for part in args.match):
                continue
            if args.mode == "scale" and test.endswith("::history_100k") and not args.history:
                ignored.append(name)
                continue
            if test in skipped and test not in enabled:
                ignored.append(name)
                continue
            cases.append((name, cwd, [exe, "--exact", test, "--nocapture",
                                      *(["--ignored"] if test in skipped else [])]))
    if actions is not None:
        missing = actions.keys() - {name for name, _, _ in cases} - set(ignored)
        if missing:
            raise RuntimeError(f"Missing action tests: {sorted(missing)}")
    if not cases:
        raise RuntimeError("No matching tests")
    missing = [part for part in args.match or [] if not any(part in c[0] for c in cases)]
    if missing:
        raise RuntimeError(f"No runnable tests for {missing}. Check the revision and optional flags.")
    return cases, ignored


def trace_counts(path, start, end):
    """Count Git command names within one probe, without publishing trace arguments."""
    counts = Counter()
    with path.open("rb") as stream:
        stream.seek(start)
        while stream.tell() < end:
            line = stream.readline()
            if not line:
                raise RuntimeError("Incomplete trace")
            if b'"cmd_name"' not in line:
                continue
            event = json.loads(line)
            if event["event"] == "cmd_name":
                counts[event["name"]] += 1
    return dict(counts)


def pair_order(cases, reference, iteration):
    """Keep matching workloads next to each other. Alternate who runs first."""
    position = 0
    for case in cases:
        other = reference.get(case[0])
        if other is None:
            yield case
            continue
        if (iteration + position) % 2:
            yield case
            yield other
        else:
            yield other
            yield case
        position += 1


def measure(cases, results, env, args, reference=None, other_env=None):
    samples = {}
    actions = steps.selected(args.match) if args.mode == "steps" else None
    failures = 0
    trace = results / "git-events.jsonl"
    if args.trace_git:
        env["GIT_TRACE2_EVENT"] = trace.as_posix()
        trace.touch(exist_ok=False)
    with (results / "runs.jsonl").open("x", encoding="utf-8") as log:
        for iteration in range(1, args.runs + 1):
            batch = list(pair_order(cases, reference or {}, iteration))
            for i, (name, cwd, cmd) in enumerate(batch, 1):
                profile = other_env if other_env is not None and name.startswith("baseline/") else env
                started = time.perf_counter_ns()
                try:
                    proc = subprocess.run(cmd, cwd=cwd, env=profile, stdin=subprocess.DEVNULL, timeout=600,
                                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, **WINDOW)
                except subprocess.TimeoutExpired as exc:
                    (results / f"failure-{iteration}-{i}.log").write_bytes(exc.stdout or b"")
                    print(json.dumps(dict(run=iteration, case=name, ok=False, timeout_s=600)), file=log)
                    raise RuntimeError(f"{name} timed out. Check the fixture and child processes.") from exc
                elapsed = (time.perf_counter_ns() - started) / 1e6
                raw = proc.stdout.decode("utf-8", errors="replace")
                ok = proc.returncode == 0 and "test result: ok. 1 passed; 0 failed;" in raw
                metrics = {}
                commands = {}
                if args.mode != "cases":
                    for line in raw.splitlines():
                        if args.trace_git and "TRACE " in line:
                            key, start, end = line.split("TRACE ", 1)[1].split()
                            if key in commands or not 0 <= int(start) <= int(end) <= trace.stat().st_size:
                                raise RuntimeError(f"Invalid trace range for {key}")
                            commands[key] = trace_counts(trace, int(start), int(end))
                        if "METRIC " in line:
                            key, value = line.split("METRIC ", 1)[1].split()
                            if key in metrics:
                                raise RuntimeError(f"Duplicate measurement {key}")
                            metrics[key] = float(value)
                            if not math.isfinite(metrics[key]) or metrics[key] < 0:
                                raise RuntimeError(f"Invalid measurement {key}")
                    ok = ok and bool(metrics) and commands.keys() <= metrics.keys()
                    if actions is not None:
                        ok = ok and metrics.keys() == {actions[name].metric}
                elif ok:
                    metrics["case_ms"] = elapsed
                if ok:
                    for key, value in metrics.items():
                        samples.setdefault((name, key), []).append(value)
                else:
                    failures += 1
                    (results / f"failure-{iteration}-{i}.log").write_bytes(proc.stdout)
                row = dict(run=iteration, case=name, ok=ok, process_ms=elapsed, metrics=metrics)
                if args.trace_git:
                    row["git_commands"] = commands
                print(json.dumps(row), file=log, flush=True)
                if i % 25 == 0 or i == len(batch) or not ok or args.mode != "cases":
                    print(f"{iteration}/{args.runs} {i}/{len(batch)}  {failures} failed  {name}", flush=True)

    summary = []
    for (name, key), values in sorted(samples.items()):
        if len(values) != args.runs:
            continue
        summary.append(dict(case=name, metric=key, median=median(values), low=min(values),
                            high=max(values), runs=values))
    (results / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    if failures or not summary or any(len(v) != args.runs for v in samples.values()):
        raise RuntimeError("Incomplete series. See runs.jsonl and failure logs.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["cases", "scale", "providers", "steps"])
    parser.add_argument("--label", required=True)
    parser.add_argument("--runs", type=int, choices=range(1, 11), default=3)
    parser.add_argument("--history", help="Also read a verified two-lane G4 fixture in scale mode")
    parser.add_argument("--baseline", help="Also time matching scale probes from a second source tree")
    parser.add_argument("--trace-git", action="store_true",
                        help="Scale diagnostics only. Tracing distorts timings.")
    parser.add_argument("--match", action="append", help="Keep case names containing this string")
    parser.add_argument("--include", action="append", default=[], choices=OPTIONAL)
    args = parser.parse_args()
    if not re.fullmatch(r"[a-zA-Z0-9_-]+", args.label):
        parser.error("Use a new label with letters, digits, hyphens or underscores")
    if not (ROOT / "desktop/src/tests.rs").is_file() or not (ROOT / "core/src/git.rs").is_file():
        parser.error("Run from the LuXoGit workspace root")
    options = {"cases": {"difftastic", "publisher"}, "scale": {"lfs", "signing"},
               "providers": set(), "steps": {"difftastic"}}[args.mode]
    if set(args.include) - options:
        parser.error(f"--include for {args.mode} expects one of {sorted(options)}")
    if (args.history or args.trace_git) and args.mode != "scale":
        parser.error("--history and --trace-git apply to scale")
    if args.baseline:
        if args.mode != "scale" or args.trace_git:
            parser.error("--baseline requires untraced scale mode")
        source = Path(args.baseline).resolve(strict=True)
        if source == ROOT.resolve() or not (source / "desktop/src/tests.rs").is_file():
            parser.error("Use a separate LuXoGit source tree for --baseline")
    results = ROOT / "target/feature-results" / args.label
    results.mkdir(parents=True, exist_ok=False)
    print(results, flush=True)
    env = environment(results)
    if args.trace_git:
        print("Git tracing enabled. Exclude these runs from timing comparisons.", flush=True)
    if args.history:
        fixture = Path(args.history).resolve(strict=True)
        git = ["git", "--no-optional-locks", "-C", fixture]
        if (not (fixture / ".git").is_dir()
                or output(*git, "rev-list", "--all", "--count", env=env) != "100000"
                or output(*git, "rev-list", "--all", "--merges", "--count", env=env) != "5000"
                or len(output(*git, "for-each-ref", "--format=%(refname)", env=env).splitlines()) != 2001
                or output(*git, "show", "HEAD:config/toolbar.toml", env=env) != "revision = 100000"
                or output(*git, "status", "--porcelain", env=env)):
            parser.error("Expected a clean two-lane G4 fixture")
        env["LUXOGIT_BENCH_HISTORY"] = str(fixture)
    actions = steps.selected(args.match) if args.mode == "steps" else None
    artifacts = build(args.mode, results, actions=actions)
    cases, ignored = inventory(artifacts, env, args)
    reference, other_env = {}, None
    if args.baseline:
        previous = results / "baseline"
        previous.mkdir()
        other_env = environment(previous)
        if args.history:
            other_env["LUXOGIT_BENCH_HISTORY"] = env["LUXOGIT_BENCH_HISTORY"]
        older = build("scale", previous, source, baseline=True)
        options = argparse.Namespace(**vars(args))
        options.match = []
        available, _ = inventory(older, other_env, options)
        wanted = {c[0] for c in cases}
        reference = {name: (f"baseline/{name}", cwd, cmd)
                     for name, cwd, cmd in available if name in wanted}
        if not reference:
            raise RuntimeError("No matching workloads in the baseline")
        artifacts.update({f"baseline/{k}": v for k, v in older.items()})
    hashes = {}
    for name, (_, exe) in artifacts.items():
        with open(exe, "rb") as binary:
            hashes[name] = hashlib.file_digest(binary, "sha256").hexdigest()
    if reference and hashes["luxogit"] == hashes["baseline/luxogit"]:
        raise RuntimeError("Identical test binaries. Check revisions and build caches.")
    info = dict(options=vars(args), platform=platform.platform(), rust=output("rustc", "-Vv"),
                git=output("git", "--version"), binaries=hashes,
                cases=[c[0] for c in cases], ignored=ignored,
                paired=list(reference), unpaired=[c[0] for c in cases if c[0] not in reference] if reference else [])
    (results / "manifest.json").write_text(json.dumps(info, indent=2), encoding="utf-8")
    print(f"{len(cases)} cases, {len(ignored)} ignored", flush=True)
    if reference:
        print(f"{len(reference)} shared, {len(cases) - len(reference)} current only", flush=True)
    measure(cases, results, env, args, reference, other_env)


if __name__ == "__main__":
    main()
