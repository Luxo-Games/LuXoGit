---
name: luxogit-stress-test
description: Run and compare LuXoGit's Windows G4 stress tests for 100,000-commit histories, wide graphs, scrolling, first paint and memory spikes.
---

# LuXoGit graph stress test

Work from the LuXoGit checkout in an interactive Windows desktop session with PowerShell 7.4+, Git, Python 3 and the Rust toolchain from the README. Check `LuXoGit Design/Engineering/Large history benchmark.md` and `Wide graph benchmark.md` for the workloads and previous measurements. Record the revision, local changes, hardware and display scale. Use the same window size and build flags for comparisons.

## Run G4

Use the isolated generated fixtures under `target`. If a folder already exists, confirm the expected checkout is clean with 100,000 commits and 2,001 refs. Expect 5,000 merges in `perf-100k` and one 256-parent merge in `perf-wide`. Preserve unfamiliar or incomplete directories and report the issue. Run the relevant cases sequentially, with fresh labels for each build.

```powershell
if (!(Test-Path target/perf-100k)) { python tools/large_history.py }
if (!(Test-Path target/perf-wide)) { python tools/large_history.py --wide }
cargo build --release --locked --features g4 --target-dir target/g4build
if ($LASTEXITCODE) { throw 'Benchmark build failed' }
$id = Get-Date -Format yyyyMMdd-HHmmss
./tools/measure.ps1 -Label "$id-wide" -Runs 3 -Wide
./tools/measure.ps1 -Label "$id-narrow" -Runs 3
python tools/summarize.py "$id-wide" "$id-narrow"
```

The runner launches the native app, exercises rapid selection and cancellation, verifies the root and scroll motion, then closes the benchmark window. A failed assertion or missing phase invalidates that run. Inspect `target/g4-results/<label>/*.stderr` and the JSON Lines log. Keep the fixture, measurements and binaries under `target`.

## Investigate memory or compare changes

- Repeat the affected case with `-IncludeGit` and a new label to sample simultaneous app and Git private memory. Keep these results separate from timing runs. Use `-StartupOnly` alone for three repository-free launches. A fresh copy of the instrumented executable at an unused path under `target` can expose first-launch costs. Pass its path via `-Executable` for every repeat.
- Compare the CSV private bytes near 500 ms, at first graph paint, during the remaining seek and after the full history loads. Use the elapsed times in the JSON Lines log as approximate boundaries. A blank Git sample means the sampler skipped that poll. Report the simultaneous combined peak directly, since separate process peaks can occur at different times.
- For before and after comparisons, preserve the baseline instrumented binary before rebuilding. Match the launch order, workload, sampling mode and display. Include the first run, all outliers and the range alongside medians. Check the narrow graph for regressions.
- Report first paint, per-run p95 input and frame intervals, CPU time, memory, lane count, latest selection and cancellation. The final wide sweep pans right with the sidebar hidden. Label synthetic input and the octopus topology clearly. Recheck both fixtures with Git after the run.
