---
tags:
  - luxogit/engineering
  - benchmark
---
[[Start Here]]  /  [[Acceptance scenarios#Graph and inspection]]  /  [[Rust architecture]]

# Large history benchmark

See [[Wide graph benchmark]] for the follow-up with 256 simultaneous branches, memory traces and the empty-window control.

G4 passed on the Windows egui build. The graph displayed its first 256 commits in **920 ms**. With all 100,000 loaded, the first visible movement followed a scroll input in **16.7 ms**. Frame rate held at about 60 fps throughout both builds.

## Results

Each column reports the median of three fresh process runs, baseline first. For p95 rows, each run contributes its own nearest-rank 95th percentile. The baseline was `9b509ab` with the same measurement hooks and workload. Both builds used release settings.

| Measurement | Before | After |
| --- | ---: | ---: |
| Launch to first graph paint | 1,322 ms | 920 ms |
| Scroll input to movement while loading, median | 33.36 ms | 16.69 ms |
| Scroll input to movement while loading, p95 | 33.57 ms | 17.07 ms |
| Frame interval while loading, p95 | 16.93 ms | 17.00 ms |
| UI CPU time per frame while loading, median | 3.15 ms | 1.29 ms |
| Remaining jump from 23,552 loaded commits to the root | 5,001 ms | 647 ms |
| Scroll input to movement at row 50,000, median | 33.35 ms | 16.67 ms |
| Scroll input to movement at row 50,000, p95 | 33.63 ms | 16.87 ms |
| Frame interval at row 50,000, median | 16.68 ms | 16.68 ms |
| Frame interval at row 50,000, p95 | 17.00 ms | 16.87 ms |
| UI CPU time per frame at row 50,000, median | 2.99 ms | 1.09 ms |
| LuXoGit peak working set | 155.50 MiB | 135.21 MiB |
| LuXoGit highest sampled private bytes | 159.92 MiB | 139.35 MiB |

All six runs cancelled a pending jump on the first click and selected the second commit on the next frame. The second commit's file list was ready 79.6 ms after the first click in the optimized build (79.7 ms before). No frame interval exceeded 33.33 ms in either scroll test with the sidebar open.

### Individual runs

| Build | First paint (ms) | Loading input p95 (ms) | Deep input p95 (ms) | Peak working set (MiB) | Private peak (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Before 1 | 1,381 | 33.56 | 33.63 | 222.00 | 212.02 |
| Before 2 | 1,322 | 33.73 | 33.58 | 155.25 | 159.92 |
| Before 3 | 1,278 | 33.57 | 33.67 | 155.50 | 158.75 |
| After 1 | 931 | 16.97 | 16.87 | 134.89 | 139.35 |
| After 2 | 916 | 17.12 | 16.85 | 135.49 | 140.45 |
| After 3 | 920 | 17.07 | 17.04 | 135.21 | 138.78 |

Three extra runs per build sampled LuXoGit and its Git children together. The median simultaneous private memory peak fell from **188.79 to 170.48 MiB**. Individual peaks were 188.80, 188.79 and 188.49 MiB before and 169.44, 223.96 and 170.48 MiB after. Git alone peaked at a median 67.64 MiB before and 72.27 MiB after. Peaks can occur at different times. Both builds had occasional memory spikes, including a 193.39 MiB app working set in the second extra run after optimization. The cause of the spikes is unresolved.

## What changed

- **Startup.** Reading the initial repository now overlaps window creation when a path is supplied at launch. Local branches, remote branches and tags, and HEAD are read concurrently in three groups. The history walk still starts from the collected tips.
- **Scrolling.** Hiding the sidebar brought baseline CPU time at row 50,000 down from 2.99 to 1.00 ms. Drawing only visible references brought the open sidebar to 1.09 ms. The graph now consumes vertical wheel movement before laying out rows, saving one frame of delay.
- **Jumps.** Waiting for a redraw after every 256 commits limited progress. Distant jumps now read up to 2,048 commits per batch in the background. Normal paging stays at 256. Selecting a row, pressing Esc or choosing **Cancel jump** stops the jump. The reader keeps the in-flight page for later use.
- **Memory.** The parser reuses the parent ID for single-parent commits. Common lane lists fit inside the graph row. Wider forks and merges can still grow dynamically. Loaded history remains in memory for the life of the tab.

## Test conditions

- Windows 10.0.26300, Ryzen 7 3700X (8 cores, 16 logical processors), 32 GiB RAM. Git for Windows 2.51.2, Rust 1.101.0 GNU, eframe/egui 0.33.3. Native 1280 × 760 window at 100% scale, default 24-point rows and rounded curves. Filesystem caches were left intact.
- Git fast-import created 100,000 commits from 32 authors, 5,000 merges, 1,001 local branches, 500 remote-tracking refs and 500 tags. The two-lane history edits small text files. Wider graphs and large patches need separate measurements.
- First paint spans entry into `main` to the first redraw after the renderer swapped the first graph frame. The benchmark checks the initial 256 rows and all 2,001 refs. It clicks the third and fifth rows in consecutive frames while the reader is active and checks the selected ID and file load.
- Each scroll test injects 90 bursts of 96 points through egui over 180 frames. It tracks a row's rendered position and checks that every burst moves it four rows. The first test requests a page per burst. The next starts at row 50,000 after checking the root and full count. A final control repeats it with the sidebar hidden.
- Input delay runs from event injection to the redraw following the first buffer swap with the row moved. It includes scheduling and synchronization. Physical input, OS dispatch and display scanout are outside this measurement. Frame intervals measure time between redraws. CPU time comes from eframe and excludes the wait for vertical sync.
- The Windows sampler reads the app's peak working set and private bytes with a 20 ms wait between polls. The extra runs sample Git descendants every third poll. Short private memory peaks can be missed. GPU memory is excluded.

## Repeat on Windows

Use PowerShell 7.4+, Python 3, Git and the Rust toolchain from the README. Run from the workspace root in an interactive desktop session.

```powershell
if (!(Test-Path target/perf-100k)) { python tools/large_history.py }
cargo build --release --locked --features g4 --target-dir target/g4build
./tools/measure.ps1 -Label local -Runs 3
./tools/measure.ps1 -Label tree -Runs 3 -IncludeGit
```

The generator refuses to overwrite a directory. It verifies the counts and clean status of the fixture. The runner uses isolated settings, closes the benchmark window and writes one JSON Lines file, CSV memory timeline and stderr log per run to `target/g4-results/<label>/`. Use a fresh label to keep earlier measurements. Pass `-Executable` to compare a saved instrumented build. Normal releases omit the workload.
