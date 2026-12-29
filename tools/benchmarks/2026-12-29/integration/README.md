# Follow-up measurements for eight LuXoGit issues

We compared [the original measurement build](https://github.com/Luxo-Games/LuXoGit/commit/2fbc83527c224178775b38ce33d2dabde289936e) (`2fbc835`) with [the integrated fixes](https://github.com/Luxo-Games/LuXoGit/commit/f1353210cd2111e84b55aef077cd2e756c0d1f48) (`f135321`). These are end-to-end comparisons of the two revisions. They include the other changes on main through [7ec60a0](https://github.com/Luxo-Games/LuXoGit/commit/7ec60a0f1acd39b2010164b58e6278ff5a84dd30). The [previous results](../README.md) remain available for the other workflows.

The biggest time savings came from larger selections. Reviewing 96 cherry-picks fell from 16.13 seconds to 300 ms. Cleaning up 32 merged branches saved 8.18 seconds. Graphs painted sooner in all eight timing pairs, although the file list took longer to arrive after the graph appeared.

## Local Git actions

Each time is the median in milliseconds with the range of four paired release runs. The last column counts Git Trace2 command names during each action in separate diagnostic runs, including Git's own child commands. A negative percentage means less time after the change.

| Issue | Action | 2fbc835 | f135321 | Median change | Git commands |
| --- | --- | ---: | ---: | ---: | ---: |
| [#40](https://github.com/Luxo-Games/LuXoGit/issues/40) | Clean up 1 branch | 764.49 (734.25–875.69) | 746.35 (741.87–796.47) | -2.4% | 14 → 14 |
| [#40](https://github.com/Luxo-Games/LuXoGit/issues/40) | Clean up 8 branches | 6066.19 (5910.02–6779.53) | 4420.52 (4298.63–4497.00) | -27.1% | 112 → 77 |
| [#40](https://github.com/Luxo-Games/LuXoGit/issues/40) | Clean up 32 branches | 24235.96 (23575.18–34257.09) | 16056.84 (16017.72–36357.35) | -33.7% | 448 → 293 |
| [#41](https://github.com/Luxo-Games/LuXoGit/issues/41) | Review 2 picks | 641.41 (628.31–749.76) | 267.06 (265.18–270.02) | -58.4% | 12 → 5 |
| [#41](https://github.com/Luxo-Games/LuXoGit/issues/41) | Review 16 picks | 2953.27 (2942.61–2978.62) | 272.45 (266.48–275.96) | -90.8% | 54 → 5 |
| [#41](https://github.com/Luxo-Games/LuXoGit/issues/41) | Review 96 picks | 16132.61 (15918.10–16272.46) | 300.25 (294.20–305.65) | -98.1% | 294 → 5 |
| [#45](https://github.com/Luxo-Games/LuXoGit/issues/45) | Check 1 resolution | 206.35 (202.13–214.58) | 158.32 (154.14–164.57) | -23.3% | 4 → 3 |
| [#45](https://github.com/Luxo-Games/LuXoGit/issues/45) | Check 8 resolutions | 944.80 (932.91–1065.38) | 157.54 (155.56–170.52) | -83.3% | 18 → 3 |
| [#45](https://github.com/Luxo-Games/LuXoGit/issues/45) | Stage 1 resolution | 1438.80 (1421.42–1488.05) | 1395.81 (1383.08–1425.80) | -3.0% | 27 → 26 |
| [#45](https://github.com/Luxo-Games/LuXoGit/issues/45) | Stage 8 resolutions | 3695.20 (3621.83–3725.51) | 1395.41 (1367.45–1417.50) | -62.2% | 69 → 26 |
| [#45](https://github.com/Luxo-Games/LuXoGit/issues/45) | Commit 1 resolution | 1239.61 (1224.33–1307.51) | 1089.06 (1066.17–1099.89) | -12.1% | 23 → 20 |
| [#45](https://github.com/Luxo-Games/LuXoGit/issues/45) | Commit 8 resolutions | 2720.41 (2669.07–2761.89) | 1072.28 (1063.17–1118.61) | -60.6% | 51 → 20 |
| [#46](https://github.com/Luxo-Games/LuXoGit/issues/46) | Stage competing rename | 3064.06 (3039.30–3103.98) | 2664.53 (2654.38–2878.87) | -13.0% | 58 → 50 |
| [#46](https://github.com/Luxo-Games/LuXoGit/issues/46) | Stage independent PNG | 1621.21 (1585.15–1703.08) | 1583.94 (1521.76–1653.05) | -2.3% | 30 → 29 |
| [#47](https://github.com/Luxo-Games/LuXoGit/issues/47) | Finish after switching | 5300.99 (5181.18–5752.64) | 3692.74 (3621.53–3771.42) | -30.3% | 104 → 70 |
| [#47](https://github.com/Luxo-Games/LuXoGit/issues/47) | Finish on destination | 4439.74 (4312.44–4635.67) | 2646.99 (2585.96–2696.15) | -40.4% | 88 → 48 |
| [#48](https://github.com/Luxo-Games/LuXoGit/issues/48) | Start bisect | 1709.93 (1642.86–1744.20) | 1347.55 (1340.95–1416.00) | -21.2% | 31 → 25 |
| [#48](https://github.com/Luxo-Games/LuXoGit/issues/48) | Mark good | 1386.96 (1315.87–1508.12) | 1086.83 (1050.21–1311.18) | -21.6% | 26 → 20 |
| [#48](https://github.com/Luxo-Games/LuXoGit/issues/48) | Reset bisect | 1303.96 (1261.45–1337.10) | 1006.88 (972.25–1044.71) | -22.8% | 25 → 19 |
| [#48](https://github.com/Luxo-Games/LuXoGit/issues/48) | Apply interactive rebase | 2314.11 (2287.20–2322.21) | 1891.06 (1849.27–1961.64) | -18.3% | 40 → 32 |

[Timing samples](workflows.csv) · [Command counts by action](git-commands.csv) · [Build hashes](builds.csv)

- **Branch deletion.** At 32 branches the trace shows 130 `rev-parse` calls instead of 192, 34 `for-each-ref` calls instead of 64 and no individual `merge-base` calls. That leaves 9.16 commands per selected branch. The single-branch case still used 14 commands. Its median moved from 764.49 to 746.35 ms. This fixture uses one merged tip. Separate tests check distinct tips, late hook and upstream changes, worktree ownership, Git refusals and mixed per-name outcomes.
- **Cherry-pick review.** Each size used two `rev-parse` calls and one ordered `log` for full IDs. Revision expressions still use the individual checks. Tests cover a reordered selection of 256 commits, rejection at 257, duplicates, stale confirmation and paused operations. The timing ends at review.
- **Saved text conflicts.** For eight paths, each of the three actions used one `ls-files` and one `hash-object` call in place of eight of each. Saving is outside the timers. The test suite also checks changed bytes, index stages, line endings, merge identity and mixed decisions.
- **Competing rename.** In one Stage, the same merge base was queried three times before and once after. Each of the two distinct tree comparisons ran once instead of three times. All four `ls-tree` reads and three `update-index` writes remained. The fixture keeps the incoming bytes in `guide.txt`, leaves the PNG conflicted until separately resolved and checks both parents and clean status.
- **Git Flow.** Applying Finish to a two-commit feature cut `rev-parse` calls from 48 to 33 after a switch and from 38 to 20 with the destination already active. Both cases verify the destination branch and both tips. Tests also cover a release, tag placement, hook refusal and partial completion.
- **Bisect and interactive rebase.** The baseline here already includes the late checkout checks. Both builds check the destination and worktree before execution. The candidate usually gets the root, tip and full branch in one read. Tests cover same-tip switches, moved tips, late edits, a vanished nested checkout, bisect decisions, restart, reordering, fixup and drop.

Two previous rounds used the same six probes with four pairs each. In [704b0da](https://github.com/Luxo-Games/LuXoGit/commit/704b0da24ec05e01129916f4721023caeaf02fc0), 32-branch cleanup went from 23.49 to 15.38 seconds and reviewing 96 picks went from 15.68 to 0.30 seconds. On [5d10929](https://github.com/Luxo-Games/LuXoGit/commit/5d109296633e8b74bc2b07caf2aa100d0679f5f0), the same medians went from 23.55 to 15.60 seconds and 15.95 to 0.29 seconds. All 20 actions had the same command counts in the three rounds. The tables and data files use the final round only.

### Branch cleanup follow-up

The fourth 32-branch pair ran slowly on both builds. It took 34,257.09 ms before the fixes and 36,357.35 ms after. We kept it in the comparison above and ran two more pairs with the same binaries and new profiles. The 32-branch median still improved by 8.18 seconds across all six pairs. The single-branch measurements show no consistent speedup.

The first two timing columns list the extra runs in order. The next two give medians and ranges for all six pairs in milliseconds. The last column counts pairs in which the new build finished sooner.

| Branches | 2fbc835 extra runs | f135321 extra runs | 2fbc835 all six | f135321 all six | Faster pairs |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 753.83, 746.03 | 1427.69, 753.87 | 750.19 (734.25–875.69) | 752.17 (741.87–1427.69) | 1 of 6 |
| 8 | 5961.58, 7120.20 | 4525.14, 4129.60 | 6066.19 (5910.02–7120.20) | 4420.52 (4129.60–4525.14) | 6 of 6 |
| 32 | 23753.73, 26075.99 | 15573.73, 16491.32 | 24235.96 (23575.18–34257.09) | 16056.84 (15573.73–36357.35) | 5 of 6 |

To repeat the extra pairs, replace `@cases` in the paired command below with `--match bulk_branch_cleanup`, set `--runs 2` and use a fresh label. Start with the new build in the first pair and the earlier build in the second.

## First paint and input

For [#49](https://github.com/Luxo-Games/LuXoGit/issues/49), first paint came earlier in all eight pairs. The file list for the last selected row took 9.3 ms longer after the graph appeared on two lanes and 24.5 ms longer on the wide history. Adding first paint and the latest-files interval within each run gives an approximate time from launch to those files. That median fell from 1,055.35 to 1,025.84 ms with two lanes and from 1,048.79 to 1,014.89 ms with 256 lanes.

These are milliseconds, measured without Git sampling or tracing. The first page contains 256 entries. A click cancels the long jump and the next click selects a different row. Both click and latest-files times start with the first click. Root time includes the first scroll sweep. Remaining seek measures the wait from the second request for the root.

| Lanes | Build | First paint | Both clicks | Latest files | Root | Remaining seek |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 2 | `2fbc835` | 943.59 (940.29–953.15) | 28.69 (28.57–30.46) | 111.76 (96.23–112.16) | 4730.22 (4726.40–4739.32) | 649.27 (648.51–665.34) |
| 2 | `f135321` | 900.02 (894.19–932.49) | 29.06 (28.41–29.66) | 121.06 (111.85–129.79) | 4699.08 (4687.76–4718.73) | 648.86 (648.48–648.96) |
| 256 | `2fbc835` | 945.80 (941.09–955.55) | 29.77 (28.47–30.26) | 96.61 (96.28–111.79) | 4726.05 (4718.43–4728.87) | 649.37 (647.09–665.36) |
| 256 | `f135321` | 893.91 (876.72–908.54) | 29.29 (27.59–30.13) | 121.10 (113.29–128.66) | 4688.05 (4663.02–4711.46) | 648.15 (646.33–648.75) |

No frame exceeded 33.33 ms in these 16 input runs. Each launch includes three sweeps of 180 frames with 90 synthetic wheel inputs each. The deep sweep starts at row 50,000. The final wide sweep also pans to the outer lanes. Values are medians of the four runs' per-sweep statistics in ms. The final column totals frames longer than 33.33 ms across the four runs. See [every sweep](scroll.csv) for individual p95s and slow frame counts.

| Lanes | Build | Sweep | Median CPU | CPU p95 | Frame p95 | Wheel p95 | Slow frames |
| ---: | --- | --- | ---: | ---: | ---: | ---: | ---: |
| 2 | `2fbc835` | loading | 1.64 | 2.13 | 17.10 | 17.16 | 0 |
| 2 | `2fbc835` | deep | 1.63 | 2.14 | 16.80 | 16.85 | 0 |
| 2 | `2fbc835` | sidebar hidden | 1.23 | 1.59 | 16.81 | 16.80 | 0 |
| 2 | `f135321` | loading | 1.59 | 2.06 | 16.88 | 16.89 | 0 |
| 2 | `f135321` | deep | 1.61 | 2.14 | 16.90 | 16.86 | 0 |
| 2 | `f135321` | sidebar hidden | 1.23 | 1.64 | 16.81 | 16.80 | 0 |
| 256 | `2fbc835` | loading | 1.47 | 1.85 | 16.92 | 16.98 | 0 |
| 256 | `2fbc835` | deep | 1.29 | 1.53 | 16.81 | 16.78 | 0 |
| 256 | `2fbc835` | sidebar hidden | 1.36 | 1.73 | 16.89 | 16.93 | 0 |
| 256 | `f135321` | loading | 1.40 | 1.78 | 16.85 | 16.86 | 0 |
| 256 | `f135321` | deep | 1.29 | 1.56 | 16.81 | 16.85 | 0 |
| 256 | `f135321` | sidebar hidden | 1.36 | 1.72 | 16.83 | 16.87 | 0 |

## Memory during open

For [#50](https://github.com/Luxo-Games/LuXoGit/issues/50), the median simultaneous private peak fell by 48.49 MiB with two lanes and 52.56 MiB with 256 lanes. It fell in all 16 pairs, while the app’s own median private peak stayed within 0.3 MiB of the baseline. At 500 ms the new build already used 109–110 MiB combined, up from 74–75 MiB. By first paint, both builds were near 142–145 MiB.

On the baseline, the combined peak occurred 1.62–1.76 seconds into startup. With the fixes, five peaks occurred at 1.14–1.30 seconds and eleven around the final seek at 4.60–4.71 seconds. The highest combined sample across both fixtures fell from 225.41 to 186.28 MiB.

Each line summarizes eight launches with Git sampling for the integrated comparison and four for the historical one. Sizes are MiB. Private bytes are sampled, and working set uses the app's OS peak counter. Git is the sampled peak across descendant Git processes. Combined is the maximum of the **simultaneous** app and Git readings in each run. Peak time is the median elapsed time to that combined maximum. A short peak can fall between samples.

The historical pair repeats the comparison of [alpha.9](https://github.com/Luxo-Games/LuXoGit/commit/1d38e05b86a76c054dbd76cf3173e22eb807de25) and [the first auto-refresh change](https://github.com/Luxo-Games/LuXoGit/commit/5fe038ef2dd5562b8d2cba02d7af9bdd66a526d8).

| Lanes | Build | App private | App working set | Git private | Combined private | Peak time in ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 2 | `2fbc835` | 152.23 (151.15–154.09) | 150.64 (150.09–152.75) | 138.10 | 223.76 (221.90–224.48) | 1708 |
| 2 | `f135321` | 152.53 (151.32–154.33) | 151.58 (149.75–151.74) | 73.19 | 175.27 (171.41–185.93) | 4628 |
| 2 | `1d38e05` | 152.44 (152.34–152.79) | 149.97 (149.76–150.44) | 88.13 | 179.94 (173.32–186.61) | 2975 |
| 2 | `5fe038e` | 152.94 (150.43–153.69) | 150.57 (149.45–150.98) | 138.44 | 224.46 (221.83–225.38) | 1654 |
| 256 | `2fbc835` | 150.62 (149.32–152.35) | 146.82 (146.39–147.51) | 137.75 | 225.00 (223.41–225.41) | 1698 |
| 256 | `f135321` | 150.51 (149.38–151.71) | 147.10 (145.68–147.46) | 72.50 | 172.44 (169.66–186.28) | 4624 |
| 256 | `1d38e05` | 150.12 (149.77–150.72) | 146.02 (145.38–146.84) | 72.81 | 172.25 (170.20–188.88) | 4603 |
| 256 | `5fe038e` | 150.63 (149.64–150.97) | 146.64 (145.78–147.53) | 138.94 | 225.78 (224.19–259.16) | 1636 |

[Native launches](graph.csv) lists the input and memory launches. The order column also counts the separate trace launches between the two memory passes. Each comparison excludes warmups. The app sample count includes the lighter samples between Git reads. For memory runs the intermediate columns use the nearest combined sample at 500 ms, first paint, the start of the remaining seek and arrival at the root. The last column gives the highest combined reading more than 100 ms after reaching the root.

## Git activity at startup

Each trace of `f135321` recorded 14 Git commands, down from 30. No ref enumeration overlapped the history walk, and the empty stash needed no Git listing. The tests exercise stashes on deleted branches, filtering, renumbering, watcher registration races, linked worktrees and recovery after a failed watch. Uncertain stash storage still uses Git. A registration that missed part of the initial read still requests a refresh.

[Trace counts](graph-git.csv) come from independent diagnostics. The table shows counts per launch. Overlap means a Git command's start-to-exit interval intersected `git log`. The last column counts stash commands that finished before the log began.

| Lanes | Build | Runs | Commands | Ref scans during log | Status calls | Status during log | Earlier stash reads |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 2 | `2fbc835` | 2 | 30 | 2 | 2 | 2 | 1 |
| 2 | `f135321` | 2 | 14 | 0 | 1 | 1 | 0 |
| 2 | `1d38e05` | 1 | 17 | 0 | 1 | 1 | 1 |
| 2 | `5fe038e` | 1 | 30 | 2 | 2 | 2 | 1 |
| 256 | `2fbc835` | 2 | 30 | 2 | 2 | 2 | 1 |
| 256 | `f135321` | 2 | 14 | 0 | 1 | 1 | 0 |
| 256 | `1d38e05` | 1 | 17 | 0 | 1 | 1 | 1 |
| 256 | `5fe038e` | 1 | 30 | 2 | 2 | 2 | 1 |

## Reproduce the comparisons

Use Windows 11 Pro 10.0.26300, an AMD Ryzen 7 3700X, 32 GiB of RAM and a GeForce RTX 3070 with driver 32.0.16.1088 for a close match. The display was set to 3840 × 2160 at 59 Hz. We used Git 2.51.2.windows.1, Rust 1.101.0 for `x86_64-pc-windows-gnu`, Python 3.12 and PowerShell 7. The machine was in ordinary interactive use. No local builds or other test suites ran alongside the paired timers. These small samples describe one machine.

### Workflow runs

Use clean archives of both commits. Start in `f135321` with `$older` pointing to the absolute path of `2fbc835`. Keep the runner and its sibling modules from `f135321` for both builds. A fresh shell with no `CARGO_TARGET_DIR` or `GIT_TRACE2_EVENT` uses separate Cargo targets. Use new labels for every run. The runner generates the instrumented copies under `target` and uses local disposable repositories.

```powershell
$runner = (Resolve-Path tools/skills/luxogit-stress-test/scripts/measure.py).Path
$id = Get-Date -Format yyyyMMdd-HHmmss
$cases = @(
    '--match', 'bulk_branch_cleanup', '--match', 'compare_and_rebase',
    '--match', 'merge_conflicts', '--match', 'competing_rename_and_image',
    '--match', 'flow_bisect_and_interactive', '--match', 'flow_finish_on_destination'
)
python $runner scale --label "$id-paired" --runs 4 --baseline $older @cases
if ($LASTEXITCODE) { throw 'Check paired results' }
python $runner scale --label "$id-after" --runs 1 --trace-git @cases
if ($LASTEXITCODE) { throw 'Check candidate diagnostics' }
Push-Location $older
try {
    python $runner scale --label "$id-before" --runs 1 --trace-git @cases
    if ($LASTEXITCODE) { throw 'Check baseline diagnostics' }
} finally {
    Pop-Location
}
```

The commands above rebuild from source. For the reported timings we reused the earlier baseline timing binary and the candidate diagnostic binary after verifying their SHA-256 digests and the generated probes. We ran the same runner’s `inventory` and `measure` functions with new profiles and tracing disabled. This is why the candidate SHA-256 repeats in `builds.csv`.

The runner switches which build starts each successive pair. Inspect `runs.jsonl`, the build hashes in `manifest.json` and the [probe definitions](../../../skills/luxogit-stress-test/references/workloads.md). Trace the competing rename within its Stage interval and group the `merge-base` and `diff-tree` events by complete argument vector. Keep raw traces, profiles and generated binaries local.

### Native graph runs

Use the [G4 fixture checks](../../../skills/luxogit-stress-test/SKILL.md#run-native-g4) on `f135321`. Each repository must have a clean checkout, an empty stash, 100,000 commits and 2,001 loose refs. We verified these heads and merge counts before and after the measurements.

| Lanes | HEAD | Merges |
| ---: | --- | ---: |
| 2 | `979936ee943672cdb06d3b250a9cce3489b33c36` | 5,000 |
| 256 | `291d227789daeb3ff91cac2e44432f356c2f8293` | One merge with 256 parents |

Build each revision in a separate target with `cargo build --release --locked --features g4 --target-dir <target>`. Run `tools/measure.ps1` from the fixture root with a different label per launch. For each binary, start with `-StartupOnly -FreshPath -Runs 1 -Executable <built-exe>`, then reuse the copy under `target/g4-results/<label>`. Launches ran serially on an inactive Windows desktop, isolated from the visible desktop. Every measured window used Direct3D 11, 1280 × 760 and scale 1.0.

For each mode use four pairs, alternating which build goes first. Start with the earlier build for two lanes and the later build for 256. Use `-Runs 1` each time and add `-Wide` for 256 lanes. First measure input without Git sampling. Repeat with `-IncludeGit` for memory. In a separate pass without that switch, run two pairs per shape with `GIT_TRACE2_EVENT` pointing at a fresh absolute path per launch. An earlier round showed variation in the memory peaks. We ran a second set of four memory pairs per shape after tracing and kept both sets. For the historical builds, run four memory pairs per shape and one traced pair per shape. Verify empty stderr, completed phases, the expected lanes and row counts, successful cancellation and selection, and actual scroll motion.
