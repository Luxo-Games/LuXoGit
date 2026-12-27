---
tags:
  - luxogit/engineering
  - benchmark
---
[[Start Here]]  /  [[First launch memory]]  /  [[Wide graph benchmark]]

# Working set and frame pacing

## Findings

On the Windows test desktop, build `1f7d308` cut the extra working set on first launch by **43%** compared with `56a45d6`. The peak fell from 65.50 to 56.35 MiB. Relative to repeat launches, the gap narrowed from 13.34 to 7.67 MiB. The largest remaining contributions came from LuXoGit's executable and the NVIDIA compiler DLL.

Across six runs on two 100,000-commit histories, **40 of 3,240 frame intervals exceeded 33.33 ms before the change and none did afterward**. The longest interval fell from 34.87 to 21.62 ms. The earlier five slow frames came from a separate session. The count varied between sessions even with the same renderer.

The tradeoff was a 0.05–0.12 ms increase in median CPU time per frame across the six scrolling sweeps. First paint improved slightly on the wide graph and slowed slightly on the narrow one. These measurements cover one desktop and synthetic scrolling. See [[Working set and frame pacing#Repeat on Windows|the repeat procedure]] to compare another build.

## What became resident

The 54 MiB private-memory spike traced in [[First launch memory]] did not recur. The remaining difference came mostly from **file-backed image pages**. A process can bring these into physical memory without increasing its private committed bytes.

For each build, I copied the G4 executable to an unused name and launched the empty window three times. In a separate diagnostic group I queried only the benchmark child with `K32QueryWorkingSet`, grouped its resident 4 KiB pages by mapping type with `VirtualQueryEx`, and resolved the mapped files with `K32GetMappedFileNameW`. The table compares snapshots about 960 ms into the first and second launches. The sampled peaks below come from separate runs, so the numbers differ slightly.

| Additional resident pages on first launch | Before | After |
| --- | ---: | ---: |
| LuXoGit executable | 8.93 MiB | 3.49 MiB |
| NVIDIA `nvgpucomp64.dll` | 3.27 MiB | 3.27 MiB |
| Windows `apphelp.dll` | 0.33 MiB | 0.33 MiB |
| All mappings together | 12.98 MiB | 7.43 MiB |

In the baseline timeline the working set jumped by about 9 MiB between 489 and 536 ms with unchanged private bytes. In the page probe the executable gained 8.93 MiB between snapshots. This identifies the mapped file. The counters alone cannot identify what triggered those page faults.

The cup icon now rasterizes from the same SVG at build time. The executable contains its 128 × 128 RGBA pixels and no longer needs the SVG parser and rasterizer at runtime. Release builds use ThinLTO and strip symbols. Cargo optimizes dependencies for size and keeps the two workspace crates at the normal release optimization level. The G4 file shrank from 16,494,614 to 5,357,056 bytes. File size includes data that never enters the working set. The driver and OS pages are outside the app's build. I left caches and system settings intact.

## Where the frame went

The earlier six-run batch had five intervals over 33.33 ms. This session's clean baseline had 40. The old logs retained aggregate timings only. To investigate the same symptom, I added separate timers around rendering and presentation and repeated the original renderer on the wide fixture. Five intervals exceeded 25 ms, three of them over 33.33 ms. The median of those five was 33.34 ms. CPU work before presentation took 0.72 ms and `Present(1)` took 32.32 ms at the median. That localizes the stalls to the presentation call on this system. It cannot establish the exact cause of the five historical events.

A third buffer and a waitable swap chain still produced two-refresh intervals. Removing synchronization alone let the benchmark submit frames faster than the monitor could show them. The hardware path now submits a windowed flip with no minimum hold interval and waits for the current output's vertical blank before the next redraw. It keeps the one-frame queue limit and leaves tearing disabled. WARP and unavailable outputs use synchronized presentation. A failed vertical-blank wait switches subsequent frames back to synchronized presentation.

The G4 JSON records each interval over 25 ms, including its frame number, CPU time and Direct3D presentation time. This captures near misses on both sides of the original 33.33 ms threshold. The Direct3D CPU measurement now follows the immediately completed frame. Previously the benchmark read the preceding frame's CPU sample. Input and frame timing still span to the next redraw after presentation. They include the refresh wait and do not measure display scanout.

## Matched release runs

Baseline `56a45d6` and the optimized build used the same Windows 10.0.26300 desktop, Ryzen 7 3700X, 32 GiB RAM, GeForce RTX 3070, Git 2.51.2 and Rust 1.101.0 GNU. Both ran with `--release --locked --features g4` on hardware Direct3D 11 at 1280 × 760 and 100% scale with default graph settings. I saved the baseline executable before rebuilding. Each group started with a fresh executable path. The launch order for each build was three empty windows, three wide runs, three narrow runs and a separate wide run sampling Git children.

| Empty window, peak MiB | Before | After |
| --- | ---: | ---: |
| Working set, first | 65.50 | 56.35 |
| Working set, repeats | 52.11, 52.21 | 48.62, 48.74 |
| First minus median repeat | +13.34 | +7.67 |
| Private, first | 59.71 | 59.45 |
| Private, repeats | 60.15, 60.29 | 59.20, 59.57 |

The first peak dropped 9.15 MiB and the repeat median dropped 3.48 MiB. The extra working set specific to the first launch fell by 5.67 MiB (43%). The first-launch cost still varies by driver and machine.

### Both 100,000-commit histories

Each fixture has 2,001 refs. The wide one has a 256-parent octopus merge. The narrow one has 5,000 two-parent merges. Each run injects 90 synthetic wheel bursts in each of three 180-frame sweeps. The last sweep hides the sidebar and the wide run also pans to the far right. See [[Large history benchmark#Test conditions]] and [[Wide graph benchmark#Workload]].

The table reports medians of three runs. Each p95 measurement is the median of the three per-run percentiles.

| Measurement | 256 before | 256 after | 2 before | 2 after |
| --- | ---: | ---: | ---: | ---: |
| First graph paint (ms) | 896.12 | 884.64 | 880.82 | 889.65 |
| Latest selection's files ready (ms) | 80.59 | 80.69 | 79.47 | 80.14 |
| Remaining jump to root (ms) | 646.57 | 648.84 | 649.25 | 648.53 |
| Loading input p95 (ms) | 20.43 | 16.90 | 16.98 | 17.05 |
| Loading frame p95 (ms) | 17.75 | 16.89 | 16.98 | 17.07 |
| Loading CPU per frame (ms) | 0.89 | 1.00 | 0.99 | 1.08 |
| Row 50,000 input p95 (ms) | 17.15 | 16.84 | 18.01 | 16.89 |
| Row 50,000 frame p95 (ms) | 18.11 | 16.85 | 17.89 | 16.94 |
| Row 50,000 CPU per frame (ms) | 0.75 | 0.84 | 0.88 | 0.93 |
| Last sweep CPU per frame (ms) | 0.76 | 0.88 | 0.73 | 0.80 |
| Peak working set (MiB) | 119.32 | 115.38 | 121.42 | 117.66 |
| Peak private (MiB) | 130.49 | 129.04 | 130.67 | 130.41 |
| Private near 500 ms (MiB) | 60.70 | 60.24 | 60.33 | 60.29 |
| Private near first paint (MiB) | 60.71 | 60.25 | 60.43 | 60.30 |
| Private near start of remaining jump (MiB) | 87.38 | 87.35 | 83.98 | 84.07 |
| Private 500 ms after root (MiB) | 129.96 | 127.82 | 128.72 | 128.67 |

All runs cancelled the old jump, loaded files for the latest selection and reached the correct root. **Zero of 3,240 frames exceeded 33.33 ms after the change**, down from 40 this session. The longest interval was 21.62 ms. CPU time before presentation rose by 0.05–0.12 ms per frame across the six sweep medians. First paint ranged from 889–922 to 862–889 ms wide and from 853–881 to 888–931 ms narrow. The results show smoother worst-case scrolling on this desktop with a small increase in median CPU time. They do not establish a general launch speed improvement.

### Individual timing runs

Memory pairs give peak working set and peak private bytes in MiB. Timing pairs give synthetic input p95 and frame interval p95 in milliseconds. Counts over 33.33 ms follow sweep order. The last column is the longest frame across all three sweeps.

| Build, lanes, run | Paint (ms) | Memory | Loading | Row 50,000 | Last sweep | Over 33.33 ms | Max (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Before 256 #1 | 889 | 119.32 / 131.62 | 20.43 / 17.75 | 17.15 / 17.14 | 17.74 / 17.55 | 3 / 1 / 0 | 33.60 |
| Before 256 #2 | 922 | 118.74 / 128.96 | 16.96 / 17.01 | 17.76 / 18.11 | 16.97 / 17.95 | 0 / 0 / 0 | 31.75 |
| Before 256 #3 | 896 | 119.87 / 130.49 | 33.49 / 33.41 | 17.10 / 18.38 | 18.10 / 17.60 | 11 / 3 / 0 | 34.30 |
| Before 2 #1 | 881 | 121.05 / 130.79 | 16.88 / 16.89 | 18.01 / 17.89 | 17.42 / 17.71 | 0 / 0 / 0 | 20.41 |
| Before 2 #2 | 881 | 121.72 / 130.67 | 33.48 / 33.49 | 18.29 / 33.23 | 17.35 / 17.23 | 14 / 8 / 0 | 34.87 |
| Before 2 #3 | 853 | 121.42 / 130.63 | 16.98 / 16.98 | 16.96 / 17.24 | 17.10 / 17.76 | 0 / 0 / 0 | 19.80 |
| After 256 #1 | 889 | 115.38 / 130.79 | 16.89 / 16.89 | 16.84 / 16.85 | 16.91 / 16.96 | 0 / 0 / 0 | 20.36 |
| After 256 #2 | 862 | 116.14 / 129.04 | 17.26 / 17.19 | 16.81 / 16.81 | 16.78 / 16.78 | 0 / 0 / 0 | 19.34 |
| After 256 #3 | 885 | 115.18 / 128.64 | 16.90 / 16.87 | 17.17 / 17.08 | 16.90 / 16.91 | 0 / 0 / 0 | 20.28 |
| After 2 #1 | 931 | 117.72 / 131.09 | 17.14 / 17.12 | 16.89 / 16.87 | 16.96 / 16.87 | 0 / 0 / 0 | 21.05 |
| After 2 #2 | 888 | 117.31 / 130.02 | 16.80 / 16.81 | 16.97 / 16.94 | 16.94 / 16.97 | 0 / 0 / 0 | 21.62 |
| After 2 #3 | 890 | 117.66 / 130.41 | 17.05 / 17.07 | 16.87 / 16.96 | 16.87 / 16.87 | 0 / 0 / 0 | 20.44 |

### Separate controls

- One fresh-path launch straight into the wide history per build reduced peak working set from 128.07 to 121.62 MiB. Peak private bytes were 127.54 and 129.58 MiB, and first paint took 893 and 916 ms. Neither had an interval over 33.33 ms.
- The separate wide runs with Git sampling saw simultaneous combined private peaks of 155.07 and 153.50 MiB. Git alone peaked at 70.84 and 71.48 MiB. There were nine intervals over 33.33 ms before and zero after. These runs are excluded from the timing totals.
- The sampler waits 20 ms between polls and samples Git every third poll. Process start precedes entry into `main`, so the phase boundaries in the CSV are approximate. Brief private peaks can be missed. These process measurements exclude dedicated GPU memory. Other graphics drivers, refresh rates, WARP and non-Windows systems were outside this test.

## Repeat on Windows

Use the [G4 skill](../../tools/skills/luxogit-stress-test/SKILL.md) to verify both fixtures before and after the runs. In PowerShell 7.4+ on an interactive desktop, use the following order for each revision. Confirm the setup record says `d3d11`. The empty-window group keeps a copy of the binary for the next three groups. The final direct launch makes a separate copy.

```powershell
cargo build --release --locked --features g4 --target-dir target/g4build
if ($LASTEXITCODE) { throw 'Benchmark build failed' }
$id = Get-Date -Format yyyyMMdd-HHmmss
./tools/measure.ps1 -Label "$id-empty" -StartupOnly -FreshPath -Runs 3
$exe = "target/g4-results/$id-empty/$id-empty.exe"
./tools/measure.ps1 -Label "$id-wide" -Executable $exe -Wide -Runs 3
./tools/measure.ps1 -Label "$id-narrow" -Executable $exe -Runs 3
./tools/measure.ps1 -Label "$id-tree" -Executable $exe -Wide -IncludeGit -Runs 1
./tools/measure.ps1 -Label "$id-direct" -Executable $exe -Wide -FreshPath -Runs 1
python tools/summarize.py "$id-empty" "$id-wide" "$id-narrow" "$id-tree" "$id-direct"
```
