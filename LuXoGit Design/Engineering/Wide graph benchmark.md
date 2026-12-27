---
tags:
  - luxogit/engineering
  - benchmark
---
[[Start Here]]  /  [[Acceptance scenarios#Graph and inspection]]  /  [[Large history benchmark]]  /  [[Rust architecture]]

# Wide graph benchmark

The follow-up in [[First launch memory]] traces the startup spike to the OpenGL driver and compares the Windows renderers. The measurements below used the original OpenGL build.

With 100,000 commits and **256 simultaneous lanes**, the median LuXoGit peak working set fell from **332.27 to 131.32 MiB**. Scroll input reached the next rendered movement in about one frame. The first launch of a newly named executable can still consume extra memory, even with no repository open.

## Workload

The original G4 fixture has 2,001 refs and two simultaneous lanes. The new fixture keeps the same commit and ref counts. It forks 256 named branches from one root. Each writes its own file for 390 or 391 revisions. One octopus merge at HEAD keeps all 256 edges active down to the shared root in the topological walk. This tests sustained width. Repositories with frequent changes in active lanes may need more snapshots.

The test checks the first page, two rapid clicks while loading, cancellation, the latest file list, the middle row's 256 incoming lanes and the root's 255 side joins. Each scrolling sweep tracks 90 synthetic wheel bursts across 180 native frames. The last sweep hides the sidebar and pans to the rightmost lanes before scrolling. The other sweeps use the left edge. See [[Large history benchmark#Test conditions]] for the timing definitions.

## Results

Windows 10.0.26300, Ryzen 7 3700X, 32 GiB RAM, GeForce RTX 3070, Git for Windows 2.51.2, Rust 1.101.0 GNU and eframe 0.33.3. Release builds used default 29-point lane spacing, rounded curves and a 1280 × 760 window at 100% scale. The baseline was `b7b819a` with the wide workload added. Each build started at a fresh executable path and ran three times. Caches were left intact. The table shows medians across the three runs, including the first launch.

| Wide history | Before | After |
| --- | ---: | ---: |
| First graph paint | 961 ms | 911 ms |
| Scroll input delay while loading, p95 | 17.16 ms | 16.96 ms |
| UI CPU time per frame while loading, median | 1.64 ms | 1.28 ms |
| Jump from 23,552 loaded commits to the root | 714 ms | 648 ms |
| UI CPU time at row 50,000, median | 1.43 ms | 1.19 ms |
| Frame interval at row 50,000, p95 | 16.84 ms | 17.03 ms |
| Scroll input delay at row 50,000, p95 | 16.88 ms | 16.91 ms |
| Scroll input delay at the far right, p95 | 16.99 ms | 17.00 ms |
| Peak app working set | 332.27 MiB | 131.32 MiB |
| Highest sampled app private bytes | 342.69 MiB | 129.63 MiB |

All six runs reached the expected root and selected the latest commit and its files. No scroll frame exceeded 33.33 ms. The first paint ranges overlapped (894–989 ms before and 904–963 ms after). The clearest improvement was memory usage.

Two extra runs per build sampled Git alongside the app. Simultaneous combined private peaks were **350.74 and 347.75 MiB** before and **155.67 and 157.95 MiB** after. The sampler reads Git descendants every third poll and can miss brief peaks.

## Where the memory went

- **Active lanes.** Duplicating 256 eight-byte lane IDs on 99,999 rows costs about 195 MiB in IDs alone. Rows now share an immutable sorted list until the active set changes. A lookup by parent ID finds arriving edges and sorts them by lane before handling shared targets. The renderer skips invisible vertical lines and nodes but retains forks and joins crossing the viewport.
- **Growing the history.** The two-lane control showed private memory rising by 35–36 MiB in a single sample and falling by about 16 MiB in the next. At 65,536 commits, doubling the old contiguous array of 272-byte entries required a 34 MiB replacement while the 17 MiB original was still live. The timing and sizes match that allocation. Fixed 256-row pages now stay in place, including during batched jumps. The transient rise disappeared in the repeat traces.
- **First launch.** Both wide builds showed about 53–55 MiB extra private memory by 500 ms, before first graph paint. A freshly named executable launched without a repository or Git reproduced this on the empty window. Peak private bytes were 111.80, 58.88 and 57.90 MiB on successive launches. A second fresh name reproduced the gap (110.40 vs 55.55 MiB at 850 ms). This isolates a startup cost independent of history. The exact allocator or library responsible remains unknown. Keep first launches in the results.

| Wide run | Peak working set before | Peak working set after | Peak private before | Peak private after |
| --- | ---: | ---: | ---: | ---: |
| 1 | 390.77 MiB | 197.56 MiB | 395.98 MiB | 182.09 MiB |
| 2 | 332.27 MiB | 130.86 MiB | 342.69 MiB | 128.76 MiB |
| 3 | 331.92 MiB | 131.32 MiB | 341.81 MiB | 129.63 MiB |

### Two-lane control

Three runs per build with Git sampling saw median peak app private bytes fall from 144.44 to 130.50 MiB. Combined app and Git peaks fell from 169.39 to 157.94 MiB. Deep scroll input p95 stayed near 17 ms. Median UI CPU time rose from 0.98 to 1.29 ms in that batch. Two additional pairs without Git sampling alternated the optimized and baseline builds. Deep scroll CPU time was 1.23 vs 1.27 ms and 1.20 vs 1.24 ms respectively. The CPU difference was inconsistent across batches.

## Repeat on Windows

Use PowerShell 7.4+, Python 3, Git and Rust from the workspace root. The [stress-test skill](../../tools/skills/luxogit-stress-test/SKILL.md) includes the narrow control and comparison procedure.

```powershell
if (!(Test-Path target/perf-wide)) { python tools/large_history.py --wide }
cargo build --release --locked --features g4 --target-dir target/g4build
$id = Get-Date -Format yyyyMMdd-HHmmss
./tools/measure.ps1 -Wide -Runs 3 -Label "$id-wide"
./tools/measure.ps1 -Wide -IncludeGit -Runs 2 -Label "$id-tree"
./tools/measure.ps1 -StartupOnly -Runs 3 -Label "$id-empty"
python tools/summarize.py "$id-wide" "$id-tree" "$id-empty"
```

To reproduce first-launch behavior, use `-Executable` with a fresh copy of the instrumented build under `target` for each comparison group. Reuse that same copy across the group's runs. In `target/g4-results/<label>/` each JSON Lines file has a matching CSV timeline. The sampler measures elapsed time from process creation and the application starts its clock in `main`. Treat the two time axes as approximate. Blank Git fields mark unsampled polls.
