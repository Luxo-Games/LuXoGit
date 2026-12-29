---
name: luxogit-stress-test
description: Benchmark LuXoGit desktop features, Windows G4 scrolling and memory, repository workflows, UI responsiveness and release regression cases. Use for broad performance rounds, before/after comparisons and reproducing measured slowdowns.
---

# LuXoGit feature benchmarks

Run from the LuXoGit workspace root. Use the README toolchain, Git, Python 3.11+ and PowerShell 7.4+. G4 requires an interactive Windows desktop. Record the revision, local changes, OS, CPU, display and renderer, Git and Rust versions, and any background load. Compare like builds. For a broad round read `README.md`, `LuXoGit Design/Product/Desktop feature roadmap.md`, `LuXoGit Design/Engineering/Desktop parity.md` and the current tests. Check for new features since the last round. Use [the coverage guide](references/workloads.md) to map them to cases, probes or explicit gaps.

- Use `cases` for correctness and whole-test duration, `steps` for timed sections of existing tests, `scale` for size-dependent actions and headless UI updates, `providers` for simulated hosting responses and native G4 for presentation, input and memory. Run all five for a full round. For a focused request, select the relevant workloads.
- Keep writes in synthetic repositories, disposable profiles and new output directories. Never benchmark writes against a user's checkout, remote or saved accounts. Keep release publication, real reviews, external account edits, installer promotion and credential prompts outside these workloads.
- Build first, then time serially. Avoid competing builds, scans and diagnostics during comparisons. Keep the first run, all outliers and the range. Three repetitions are a starting point. Repeat unstable results before drawing conclusions.

## Run cases and workflow probes

Use the repository copy below, or the installed skill's `scripts/measure.py` when testing a different revision. Keep the matching Rust modules beside it. Use a fresh label per run. A quick check can use `--runs 1 --match folder_and_discard` on scale or `--runs 1 --match <name>` on cases. Repeat `--match` to include several substrings. Each must select a runnable test. Check the runner itself with `python -B tools/skills/luxogit-stress-test/scripts/test_measure.py`.

```powershell
$id = Get-Date -Format yyyyMMdd-HHmmss
$runner = 'tools/skills/luxogit-stress-test/scripts/measure.py'
python $runner cases --label "$id-cases" --runs 3
if ($LASTEXITCODE) { throw 'Check the release case logs' }
python $runner scale --label "$id-scale" --runs 3
if ($LASTEXITCODE) { throw 'Check the workflow probe logs' }
python $runner steps --label "$id-steps" --runs 3
if ($LASTEXITCODE) { throw 'Check the action intervals' }
python $runner providers --label "$id-hosting" --runs 3
if ($LASTEXITCODE) { throw 'Check the provider probe logs' }
```

For the full scale suite add `--history target/perf-100k` after verifying the fixture below. Without that flag the runner skips the large history probe. For the optional features, add `--include difftastic --include publisher` to `cases`, `--include difftastic` to `steps` and `--include lfs --include signing` to `scale` when their prerequisites are available. See [optional checks](references/workloads.md#optional-checks) for package validation, public feed and restart trials.

For a before/after comparison, run `scale` from the newer source with `--baseline <other-source-root>`. Each shared probe runs back to back with its counterpart. The first build alternates across probes and repetitions. Check `paired` and `unpaired` in the manifest. Names starting with `baseline/` refer to the second source. Compare only like inputs and metrics. Run `--trace-git` separately on a single build.

The runner uses locked release builds and records SHA-256 hashes of the test binaries in the manifest. On Windows it enables `g4` to give fixture subprocesses a hidden console. No graph workload runs in the case harness. `steps`, `scale` and `providers` instrument only disposable copies under the result directory. `steps` times selected spans of existing tests and records the exact source ranges in `steps.json`. Inspect [the action boundaries](references/workloads.md#timed-test-sections) on new revisions. It uses its own `target/step-build` cache. `providers` uses the core test transport and its own `target/provider-build` cache. It never uses live accounts. Keep the scale build cache separate from cases. Use a distinct `CARGO_TARGET_DIR` for cases and scale on each revision. Paired mode creates a second cache under `baseline` within the scale target directory. Archived files can have older timestamps than the build cache. Check the compile log for both crates, record binary hashes and investigate unexpected matches. For repeat measurements use the same toolchain, cache settings and fixtures.

Inspect `target/feature-results/<label>/manifest.json`, `runs.jsonl`, `failure-*.log` and `summary.json`. A missing case, ignored test, timeout or failed assertion needs an explanation. A nonzero exit means the series is incomplete even if a partial summary exists. Check prerequisites for tests that return early when a helper is absent. Rerun a failure with a fresh label and keep the original evidence. Never convert whole-test duration into click latency or headless update time into presented frame rate.

For an expensive operation use a separate `scale --trace-git --runs 1 --match <probe> --label <fresh-label>`. Inspect `git_commands` in `runs.jsonl` for Git command counts within the timed actions. Tracing changes timings. Keep raw Git traces local, as they include paths and arguments.

## Run native G4

Read `LuXoGit Design/Engineering/Large history benchmark.md` and `Wide graph benchmark.md`. Only use generated fixtures under `target`. Verify existing directories before reuse and check them again after the run. Each must be clean with 100,000 commits and 2,001 refs. Expect 5,000 merges in `perf-100k` and one 256-parent merge in `perf-wide`. Preserve unfamiliar or incomplete directories.

```powershell
if (!(Test-Path target/perf-100k)) { python tools/large_history.py }
if (!(Test-Path target/perf-wide)) { python tools/large_history.py --wide }
foreach ($repo in 'target/perf-100k', 'target/perf-wide') {
    git -C $repo rev-parse HEAD
    git -C $repo rev-list --all --count
    git -C $repo rev-list --all --merges --count
    (git -C $repo for-each-ref --format='%(refname)').Count
    (git -C $repo show -s --format=%P HEAD).Split(' ').Count
    git --no-optional-locks -C $repo status --porcelain
}
```

Continue only after checking the outputs. Preserve the baseline executable before rebuilding and change `--target-dir` for the other revision. Use a fresh path for the first empty launch, then reuse that executable for every repeat. Never reuse a result label.

```powershell
cargo build --release --locked --features g4 --target-dir target/g4build
if ($LASTEXITCODE) { throw 'Benchmark build failed' }
$id = Get-Date -Format yyyyMMdd-HHmmss
./tools/measure.ps1 -StartupOnly -FreshPath -Runs 3 -Label "$id-empty"
$exe = "target/g4-results/$id-empty/$id-empty.exe"
./tools/measure.ps1 -Executable $exe -Label "$id-wide" -Runs 5 -Wide
./tools/measure.ps1 -Executable $exe -Label "$id-narrow" -Runs 5
./tools/measure.ps1 -Executable $exe -Label "$id-wide-git" -Runs 3 -Wide -IncludeGit
./tools/measure.ps1 -Executable $exe -Label "$id-narrow-git" -Runs 3 -IncludeGit
python tools/summarize.py "$id-empty" "$id-wide" "$id-narrow" "$id-wide-git" "$id-narrow-git"
```

- Inspect `target/g4-results/<label>/*.stderr` and the JSON Lines phases. Check root, lanes, scroll motion, last selection and cancellation of the long jump. Reject a missing phase or failed assertion. Label the synthetic wheel input and the octopus topology. The final wide sweep pans right with the sidebar hidden.
- Report first paint, latest files, remaining seek, CPU time, per-run p95 input and frame intervals, slow frames, peak working set and private bytes. Match window size, renderer, display scale, launch order and sampling mode. Include the narrow graph in comparisons. To check the alternate renderer set `LUXOGIT_RENDERER=glow` in a separate process, repeat with fresh labels and verify the backend in `setup`.
- Analyze `-IncludeGit` separately. Use the CSV sample nearest 500 ms, then first paint, seek and post-root values using JSON elapsed times as approximate boundaries. A blank Git sample was skipped. Take the peak of simultaneous private bytes, never the sum of separate peaks.

## Document findings

Report the exact revision and coverage, medians, ranges, controls and observed user impact. Identify local, simulated and live dependencies. Distinguish an environment failure, a slow fixture and a product regression. Include a way to rerun each finding and the state that must be preserved. Keep local paths, command traces, identities, test binaries and raw profiles out of published material. For authorized GitHub tracking follow the repository's `github-feature-issues` skill, check open and closed matches and verify every write. A pending manual check alone is insufficient reason to file an issue.
