---
tags:
  - luxogit/engineering
  - benchmark
---
[[Start Here]]  /  [[Wide graph benchmark]]  /  [[Large history benchmark]]

# First launch memory

See [[Working set and frame pacing]] for the follow-up on the remaining working-set increase and the five slow frames.

The first empty window used **112.08 MiB** of private memory on OpenGL and **58.64 MiB** on Direct3D 11. The extra 54 MiB came from compiling and linking egui's OpenGL shaders. Windows now uses precompiled Direct3D 11 shaders through `egui-directx11`. The graph, inspector, Git reader and egui widgets are shared across renderers.

## Locating the allocation

I instrumented an isolated copy of eframe and egui_glow 0.33.3. The probe read `PROCESS_MEMORY_COUNTERS_EX.PrivateUsage` from `K32GetProcessMemoryInfo` immediately before and after the OpenGL calls in `egui_glow/src/misc_util.rs`. The test opened an empty window at a fresh executable path, then launched the same binary again. No repository or Git worker was active.

| Checkpoint | First launch | Repeat |
| --- | ---: | ---: |
| Before the first shader | 45.71 MiB | 46.26 MiB |
| After vertex shader compilation | 64.89 MiB | 46.29 MiB |
| After fragment shader compilation | 64.89 MiB | 46.29 MiB |
| After linking the program | 100.04 MiB | 46.98 MiB |
| After LuXoGit setup | 101.10 MiB | 48.03 MiB |
| After the first buffer swap | 108.89 MiB | 55.68 MiB |

The first `glCompileShader` added 19.18 MiB and `glLinkProgram` added 35.15 MiB. On repeat, these calls added 0.03 and 0.69 MiB. The data identifies which calls caused the allocations. It does not expose the driver's internal data structures. The probe added logging overhead and was excluded from timing comparisons.

On this machine, `glReleaseShaderCompiler` left private memory unchanged at 100.51 MiB immediately after linking. I also tested wgpu with smaller allocation blocks. Direct3D 12 used 107–108 MiB and Vulkan used 149–166 MiB at peak in the empty-window runs. Direct3D 11 avoided the first-run cost while keeping subsequent launches close to the previous level.

## Matched release runs

Baseline `c68926e` and the Direct3D 11 build used the same Windows 10.0.26300 machine, Ryzen 7 3700X, 32 GiB RAM, GeForce RTX 3070, Rust 1.101.0 GNU and Git 2.51.2. Both used `--release --features g4`, a 1280 × 760 window at 100% scale, default row and lane settings and isolated preferences. For each build, I ran the empty window three times starting from an unused executable name, then reused it for three wide runs, three narrow runs and a separate wide Git sampling run. I left system and driver caches intact.

| Empty window | OpenGL | Direct3D 11 |
| --- | ---: | ---: |
| First sampled private peak | 112.08 MiB | 58.64 MiB |
| Repeat private peaks | 58.28, 56.99 MiB | 59.04, 59.00 MiB |
| First minus median repeat | +54.44 MiB | −0.38 MiB |
| First peak working set | 125.91 MiB | 65.24 MiB |
| Repeat peak working sets | 58.74, 58.73 MiB | 52.22, 52.19 MiB |

The first private peak fell by 53.44 MiB (48%). The median repeat rose by 1.38 MiB. A smaller first-launch working-set increase of about 13 MiB remains. Working set includes resident shared pages and measures a different quantity from private bytes.

### Both 100,000-commit histories

Each cell gives the median of three runs. For p95 rows, the median is across the three per-run percentiles. Input starts with a synthetic wheel burst. Frame timing ends on the next redraw after presentation. CPU timing covers the UI and renderer up to presentation. See [[Large history benchmark#Test conditions]] and [[Wide graph benchmark#Workload]].

| Measurement | 256 lanes, GL | 256 lanes, D3D11 | 2 lanes, GL | 2 lanes, D3D11 |
| --- | ---: | ---: | ---: | ---: |
| First graph paint | 892 ms | 888 ms | 898 ms | 889 ms |
| Private memory near 500 ms | 57.96 MiB | 60.55 MiB | 57.42 MiB | 61.49 MiB |
| Peak app working set | 129.26 MiB | 117.67 MiB | 131.64 MiB | 120.42 MiB |
| Peak app private | 129.93 MiB | 130.13 MiB | 130.32 MiB | 130.71 MiB |
| Input delay while loading, p95 | 16.90 ms | 16.92 ms | 17.12 ms | 16.99 ms |
| Input delay at row 50,000, p95 | 16.95 ms | 17.09 ms | 16.87 ms | 16.97 ms |
| Frame interval at row 50,000, p95 | 16.98 ms | 17.09 ms | 16.90 ms | 16.97 ms |
| CPU per frame at row 50,000 | 0.81 ms | 0.84 ms | 1.21 ms | 0.88 ms |
| Latest selection's files ready | 79.85 ms | 81.07 ms | 81.16 ms | 79.87 ms |

Every graph run cancelled the old jump, kept the latest selection and loaded its files, and reached the correct root. Wide runs also scrolled at the far right. First paint ranged from 888–905 ms to 865–905 ms on the wide graph and from 884–1,114 ms to 868–1,009 ms on the narrow one. These overlapping ranges do not establish a startup speed improvement. Of 3,240 frame intervals across the six Direct3D runs, five exceeded 33.33 ms (four wide, one narrow). None crossed that threshold in the baseline runs.

### Individual graph runs

The wide fixture uses one 256-parent octopus merge. The narrow fixture uses 5,000 two-parent merges. Each pair below gives p95 synthetic input delay and p95 frame interval in milliseconds, in that order. The last sweep hides the sidebar and pans to the right on the wide graph. All intervals over 33.33 ms occurred at row 50,000. The last column gives the count and the longest interval in milliseconds.

| Lanes, renderer, run | Paint (ms) | Private peak (MiB) | Loading | Row 50,000 | Last sweep | Over 33.33 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 256 GL #1 | 892 | 129.32 | 16.90 / 16.85 | 16.85 / 16.83 | 16.83 / 16.90 | 0 |
| 256 GL #2 | 888 | 130.72 | 16.85 / 16.86 | 17.17 / 16.98 | 16.98 / 16.98 | 0 |
| 256 GL #3 | 905 | 129.93 | 16.96 / 16.85 | 16.95 / 17.10 | 17.04 / 16.99 | 0 |
| 256 D3D11 #1 | 905 | 128.78 | 16.91 / 16.98 | 17.11 / 17.11 | 17.04 / 17.04 | 3 (33.539) |
| 256 D3D11 #2 | 888 | 130.34 | 17.29 / 17.22 | 16.79 / 16.94 | 17.03 / 16.97 | 0 |
| 256 D3D11 #3 | 865 | 130.13 | 16.92 / 16.99 | 17.09 / 17.09 | 17.03 / 17.00 | 1 (33.334) |
| 2 GL #1 | 1114 | 130.41 | 17.12 / 17.10 | 16.78 / 16.95 | 16.86 / 16.84 | 0 |
| 2 GL #2 | 898 | 130.32 | 17.13 / 16.94 | 16.95 / 16.86 | 16.95 / 16.94 | 0 |
| 2 GL #3 | 884 | 130.29 | 16.93 / 16.99 | 16.87 / 16.90 | 16.83 / 16.82 | 0 |
| 2 D3D11 #1 | 889 | 130.71 | 16.99 / 17.07 | 16.83 / 16.89 | 17.04 / 16.94 | 0 |
| 2 D3D11 #2 | 1009 | 129.45 | 17.00 / 17.00 | 17.04 / 17.03 | 16.99 / 16.94 | 1 (33.368) |
| 2 D3D11 #3 | 868 | 130.77 | 16.84 / 16.96 | 16.97 / 16.97 | 17.08 / 16.99 | 0 |

### Checking the same executable with each renderer

I also switched renderers on copies of the final executable at unused paths. The first empty launch used 112.49 MiB private on OpenGL and 59.21 MiB on Direct3D 11. The repeat medians were 58.18 and 59.45 MiB respectively. Opening the wide graph directly on a fresh path once per renderer gave **182.78 vs 130.86 MiB** peak private and 197.81 vs 130.94 MiB peak working set. First paint took 886 and 887 ms respectively.

In the matched runs following empty-window warmup, private memory converged as the history filled. The wide graph medians near first paint, at 23,552 rows, and half a second after reaching the root were 59.96, 85.38 and 129.35 MiB for OpenGL and 60.55, 86.66 and 128.57 MiB for Direct3D 11. The narrow graph followed a similar trajectory. In the separate Git sampling run per build, the simultaneous combined private peak for LuXoGit and Git was 155.72 MiB before and 151.97 MiB after. The sampler uses a 20 ms wait between polls and samples Git every third poll. Short peaks can be missed. These are process metrics and exclude dedicated GPU memory.

## Repeat on Windows

From the workspace root in PowerShell 7.4+, use an interactive Windows desktop. `-FreshPath` makes one copy per new label under `target/g4-results` and reuses it across repeats. Run each group sequentially and keep its first result. Each graph group below starts with a fresh executable, so compare those first launches to the fresh-path results above. For the matched warmup sequence, pass the path to the empty group's copy via `-Executable` instead of `-FreshPath` for later groups.

```powershell
cargo build --release --locked --features g4 --target-dir target/g4build
if (!(Test-Path target/perf-wide)) { python tools/large_history.py --wide }
if (!(Test-Path target/perf-100k)) { python tools/large_history.py }
$id = Get-Date -Format yyyyMMdd-HHmmss
$previous = $env:LUXOGIT_RENDERER
try {
    foreach ($renderer in 'glow', 'd3d11') {
        $env:LUXOGIT_RENDERER = $renderer
        $label = "$id-$renderer"
        ./tools/measure.ps1 -FreshPath -StartupOnly -Label "$label-empty" -Runs 3
        ./tools/measure.ps1 -FreshPath -Wide -Label "$label-wide" -Runs 3
        ./tools/measure.ps1 -FreshPath -Label "$label-narrow" -Runs 3
        python tools/summarize.py "$label-empty" "$label-wide" "$label-narrow"
    }
} finally {
    $env:LUXOGIT_RENDERER = $previous
}
```

Check the renderer recorded in the setup event. Windows tries hardware Direct3D 11 first and falls back to WARP software rendering if initialization fails. Keep WARP results separate. OpenGL remains available through `LUXOGIT_RENDERER=glow`. Other GPU models, drivers, WARP and non-Windows platforms were outside these measurements.
