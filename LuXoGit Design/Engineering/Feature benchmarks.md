---
tags:
  - luxogit/engineering
  - benchmark
---
[[Start Here]]  /  [[Desktop feature roadmap]]  /  [[Desktop parity]]  /  [[Wide graph benchmark]]

# Desktop feature benchmarks • 29 December 2026

[Follow-up measurements for eight fixes](../../tools/benchmarks/2026-12-29/integration/README.md) compare the integrated changes with this baseline. The original findings follow.

**Start with bulk actions.** Cleaning up 32 merged branches took 24.50 s. Reviewing 96 cherry-picks took 16.46 s. Staging 128 selected files took 15.46 s. These were local operations on small files. A separate trace found 448, 294 and 275 Git commands respectively.

All three operations were also slow in the earlier checkout. Starting bisect took 24% longer in the newer build, and the difference persisted across seven paired runs. Opening a repository used roughly 53–56 MiB more at peak across the app and its Git processes than in alpha.9. Scroll pacing held up on both 100,000-commit fixtures.

This round tested [the desktop client at 2fbc835](https://github.com/Luxo-Games/LuXoGit/commit/2fbc83527c224178775b38ce33d2dabde289936e). The next merge [9558c47](https://github.com/Luxo-Games/LuXoGit/commit/9558c47a4ae004019dab6383587748a17d28c313) changed issue-handling instructions only. The results describe the tested revisions on this Windows machine. We filed 11 issues with measurements, reproduction steps and checks for each proposed change.

[Coverage by action](../../tools/benchmarks/2026-12-29/coverage.csv) · [Workflow timings](../../tools/benchmarks/2026-12-29/workflows.csv) · [Reproduction and data guide](../../tools/benchmarks/2026-12-29/README.md)

## Findings to reproduce

Times in this section are milliseconds. Each cell gives the median of three untraced release runs, with the full range in parentheses. The Git counts come from separate diagnostic runs. Git rechecks can be necessary after user input, hooks and writes. The issues identify which state must stay protected.

| Issue | User action | Time in ms | Evidence |
| --- | --- | ---: | --- |
| [#40](https://github.com/Luxo-Games/LuXoGit/issues/40) | Apply cleanup to 32 merged branches | 24,500.90 (24,380.72–24,613.59) | 14 Git commands per deletion. Reviewing the entire group took five commands. |
| [#41](https://github.com/Luxo-Games/LuXoGit/issues/41) | Review 96 cherry-picks | 16,456.56 (16,272.13–16,588.62) | 192 `show` calls. One ordered read of the metadata alone took 74.50 ms. |
| [#42](https://github.com/Luxo-Games/LuXoGit/issues/42) | Stage 128 files across folders | 15,459.83 (15,450.95–26,144.59) | 128 `check-attr` and 128 `update-index` calls. The folder action had the same counts. |
| [#43](https://github.com/Luxo-Games/LuXoGit/issues/43) | Expand a rebase preview to 96 commits | 6,886.57 (6,745.00–6,936.19) | The last page repeated both earlier pages. Showing 32, 64 and 96 rows took 14,891.27 ms in total and 192 merge predictions. |
| [#47](https://github.com/Luxo-Games/LuXoGit/issues/47) | Finish a two-commit Git Flow feature | 5,355.71 (5,310.32–5,413.61) | One clean fast-forward with 104 Git commands, including 48 `rev-parse` calls. |
| [#45](https://github.com/Luxo-Games/LuXoGit/issues/45) | Stage eight saved text conflicts | 3,724.25 (3,712.24–3,746.79) | Eight index reads and eight hashes also recur when checking the saved count and committing. |
| [#46](https://github.com/Luxo-Games/LuXoGit/issues/46) | Stage a competing rename | 3,144.33 (3,115.59–3,181.32) | Three merge-base queries against the same pair and three scans of each committed side. The unrelated image stayed unresolved. |

**Useful controls.** For 128 tracked edits, discarding the reviewed set took 797.87 ms with 12 Git commands. Stashing only that selection took 2,519.08 ms with 39. Both counts were unchanged at one and 16 files. A file outside the batch kept distinct committed, staged and working bytes. Plain Git staged the 128 paths in 113.28 ms and unstaged them in 47.33 ms. These controls omit application safeguards and use the test harness's inherited console.

## Working Changes and the viewer

[#44](https://github.com/Luxo-Games/LuXoGit/issues/44) tracks the cost of processing rows outside the viewport. Each number below is the median of three per-run p95 update times. Each run measured 60 egui updates after five warmups at 1280 × 720. The timer excludes fixture creation, status loading, test label collection and GPU presentation.

| Untracked paths | Tree, ms | List, ms | List with one match, ms |
| ---: | ---: | ---: | ---: |
| 100 | 0.28 | 0.27 | 0.20 |
| 2,000 | 3.59 | 2.74 | 0.61 |
| 10,000 | 17.36 | 13.22 | 1.53 |
| 25,000 | 44.05 | 32.33 | 4.02 |

With 20,000 lines open, p95 updates took 0.29 ms in Diff and 0.79 ms in Full file. Finding 20,000 Unicode matches took 1.57 ms. Switching from an unstaged image comparison to the staged pair took 901.06 ms. The latter two timers include test input and waiting for the result to appear.

## Other workflows

The [complete results](../../tools/benchmarks/2026-12-29/workflows.csv) contain 279 measurements across 29 probes. The 21 probes shared with [the selected checkout at 38df588](https://github.com/Luxo-Games/LuXoGit/commit/38df588d259b2cbe56022c02089b957cf31c9737) ran in alternating order against both clients. The [paired data](../../tools/benchmarks/2026-12-29/shared-workflows.csv) cover 209 common measurements. Eight probes need APIs added after that checkout. Three trials are useful for finding candidates for investigation. Small differences can be noise.

| Representative action | 38df588 median, ms | 2fbc835 median, ms | 2fbc835 range, ms |
| --- | ---: | ---: | ---: |
| Read 2,001 refs | 381.54 | 376.75 | 376.26–393.87 |
| Return first page of 256 commits | 464.16 | 462.89 | 459.71–476.93 |
| Check 1,001 local branches for cleanup | 821.59 | 813.53 | 801.24–832.85 |
| Search patch and path over 100,000 commits | 2,276.00 | 2,289.61 | 2,262.05–2,298.86 |
| Read 85,000 file revisions | 1,413.24 | 1,432.84 | 1,385.29–1,496.18 |
| Clone all 100,000 commits from disk | 9,378.97 | 9,388.87 | 9,274.44–9,469.06 |
| Fetch with no new commits | 953.35 | 973.43 | 926.17–986.69 |
| Add a worktree | 786.75 | 794.68 | 793.62–797.12 |
| Commit the staged part of a file | 880.36 | 889.28 | 885.59–894.19 |
| Undo a local commit | 1,075.15 | 1,086.22 | 1,064.03–1,087.01 |
| Sign with a disposable SSH identity | 2,139.20 | 2,145.30 | 2,131.61–2,173.85 |
| Inspect 1,024 missing LFS objects | 2,635.30 | 2,583.46 | 2,516.88–2,610.12 |
| Update a cached submodule | 2,762.03 | 2,777.48 | 2,762.07–2,792.22 |
| Last of 50 saves to visible patch | 1,429.22 | 1,402.80 | 1,385.29–1,462.80 |
| Terminal Enter to visible staged change | 770.01 | 772.68 | 770.73–780.88 |

The newer client also found a remote branch among 2,048 in 1.30 ms and returned to the selected history search result in 93.55 ms. Restoring a historical version took 424.51 ms for the write and preserved the index. Local transfers used bare peers.

### Costs present on both clients

The selected checkout had the same expensive paths for deleting a group of branches, building a cherry-pick plan and staging a folder. A new way to reach an operation can expose a cost that was already present. The comparison below times the shared operation, independent of how the user started it.

| Shared operation | 38df588 median, ms | 2fbc835 median, ms |
| --- | ---: | ---: |
| Apply cleanup to 32 branches | 24,320.06 | 24,500.90 |
| Review 96 commits to cherry-pick | 16,311.25 | 16,456.56 |
| Stage a folder of 128 edits | 15,440.26 | 15,531.40 |
| Build the 96-row rebase preview | 6,911.64 | 6,886.57 |
| Apply Finish feature | 5,372.87 | 5,355.71 |
| Tree p95 update at 25,000 paths | 44.57 | 44.05 |

### Follow-up measurements

Starting bisect and applying interactive rebase took longer in the newer build. Four additional alternating pairs with the same executables reproduced the difference. [#48](https://github.com/Luxo-Games/LuXoGit/issues/48) tracks the cost of the new destination checks. They protect against a last-minute branch switch or edit. A fix needs to preserve those checks.

| Step | 38df588 initial, ms | 2fbc835 initial, ms | 38df588 repeat, ms | 2fbc835 repeat, ms |
| --- | ---: | ---: | ---: | ---: |
| Start bisect | 1,345.28 | 1,664.73 | 1,338.10 | 1,663.36 |
| Mark good | 1,207.98 | 1,394.95 | 1,206.79 | 1,380.31 |
| Reset bisect | 1,171.10 | 1,327.53 | 1,159.07 | 1,328.39 |
| Apply interactive rebase | 1,984.65 | 2,295.55 | 1,986.28 | 2,307.36 |

The [separate traces](../../tools/benchmarks/2026-12-29/sequence-commands.csv) count the Git commands in each step. The initial medians use three runs and the repeat medians use four. The [extra samples](../../tools/benchmarks/2026-12-29/repeats.csv) also check variability in staging, stash, file viewing and Git LFS. The third trial staging 128 selected files lasted 26.14 seconds. We kept it and ran four more trials. Their median was 15,347.85 ms (15,262.93–15,604.82).

Each build had one 4.7-second result in seven runs inspecting 1,024 missing LFS objects. The medians of the four extra runs were 2,537.51 ms on `38df588` and 2,545.13 ms on `2fbc835`. The occasional delay appeared on both revisions.

## Desktop actions inside existing tests

We added timers to [50 sections of existing tests](../../tools/benchmarks/2026-12-29/steps.csv) in a temporary copy. These numbers include the input events, polling and assertions inside the named interval. Follow the file and line numbers in the CSV to see precisely where each timer starts and ends. The whole test still had to pass.

| Timed section | Median, ms | Range, ms |
| --- | ---: | ---: |
| Five Up and Down keys with prompt recall | 2.46 | 2.10–2.97 |
| Interrupt, run status and read a variable in the same shell | 99.61 | 96.80–106.96 |
| Restart the test session and offer the saved commit draft | 302.67 | 295.62–308.89 |
| Reopen a comparison and show two of five files reviewed | 947.55 | 939.26–967.42 |
| Drag a file to stage and then unstage it | 3,478.61 | 3,477.72–3,507.58 |
| Confirm a clean merge on a diverged local pull | 3,512.26 | 3,471.18–3,587.83 |
| Confirm a graph worktree and activate its new branch | 1,668.96 | 1,655.29–1,820.67 |
| Change a filter and show that one staged path is hidden | 1.50 | 1.47–1.52 |
| Open both compact comparison choices with F2 | 0.74 | 0.56–0.74 |
| Show a structural TOML diff with Difftastic | 524.15 | 514.89–532.16 |
| Save an edited file with Ctrl+S | 389.99 | 379.20–401.62 |
| Reopen the target and cherry-pick one commit | 2,353.38 | 2,350.30–2,372.96 |
| Apply a clean two-parent merge | 1,850.82 | 1,827.84–1,851.65 |
| Squash a branch and read the staged result | 2,988.45 | 2,987.00–3,003.21 |
| Apply a two-commit rebase after checkout | 2,739.58 | 2,731.17–2,748.76 |
| Confirm abort and wait for the original branch | 2,851.09 | 2,837.02–2,925.63 |
| Wait for a rejecting local pre-push hook | 1,305.45 | 1,304.08–1,310.17 |

## Hosted reviews and branch protection

The [provider measurements](../../tools/benchmarks/2026-12-29/providers.csv) cover request construction, simulated transport, JSON parsing and formatting. No real provider or credential manager participated. Each cell is the median of three process medians, with 31 samples per process after three warmups.

| Files in a simulated review | GitHub, ms | GitLab, ms |
| ---: | ---: | ---: |
| 1 | 1.27 | 1.22 |
| 100 | 2.03 | 1.97 |
| 1,000 | 8.99 | 8.65 |
| 2,999 | 23.02 | 22.81 |

Both providers produced the complete simulated diff at 2,999 files. At 3,000, the client returned its explicit 30-page limit. Reading GitHub rules with 512 required checks took 1.37 ms. The two GitLab permission cases distinguished read-only controls from maintainer access. No real service latency or live permission changes were measured.

## Native graph

Both generated repositories had 100,000 commits and 2,001 refs. The narrow history has two lanes and 5,000 merges. The wide one sustains 256 lanes with one octopus merge. The normal window measured 1280 × 760 at 100% scale. Each graph launch checked the root, latest selection and long-jump cancellation. Each of three sweeps used 90 synthetic wheel bursts and 180 native frames. The last sweep hid the sidebar and panned to the right in the wide graph.

The table shows medians on `2fbc835` across five D3D11 timing launches per shape and three OpenGL launches per shape. Each p95 comes from the named sweep in one launch. The last two rows use a separate three-run series per renderer and shape with Git sampling. Timings after first paint refer to their respective phases.

| Measurement | D3D11 narrow | D3D11 wide | OpenGL narrow | OpenGL wide |
| --- | ---: | ---: | ---: | ---: |
| First graph paint, ms | 1,013.32 | 1,004.81 | 2,294.42 | 1,993.67 |
| Both selections applied, ms | 31.20 | 31.51 | 28.81 | 26.89 |
| Latest selected files, ms | 114.79 | 114.93 | 279.72 | 262.73 |
| Remaining seek to root, ms | 650.03 | 666.44 | 1,083.83 | 982.87 |
| Loading median UI CPU, ms | 1.79 | 1.61 | 1.98 | 1.78 |
| Loading p95 input, ms | 17.02 | 17.03 | 18.75 | 17.90 |
| Deep median UI CPU, ms | 2.05 | 1.70 | 1.86 | 1.61 |
| Deep p95 input, ms | 17.06 | 17.10 | 17.95 | 17.60 |
| Deep p95 frame interval, ms | 17.00 | 17.20 | 18.14 | 17.79 |
| Sidebar hidden p95 frame interval, ms | 16.96 | 17.10 | 18.20 | 17.81 |
| Peak app working set, MiB | 140.89 | 135.75 | 144.23 | 140.76 |
| Peak app private, MiB | 150.52 | 148.47 | 138.54 | 138.57 |
| App private near 500 ms, MiB | 69.55 | 70.09 | 28.33 | 28.27 |
| App private at first paint, MiB | 70.15 | 70.68 | 71.20 | 71.41 |
| App private peak during seek, MiB | 138.33 | 139.66 | 131.55 | 132.24 |
| App private peak after reaching root, MiB | 150.52 | 148.47 | 138.53 | 138.57 |
| Git descendants private peak, MiB | 137.78 | 138.38 | 138.47 | 137.54 |
| App and Git combined private peak, MiB | 221.18 | 221.30 | 221.68 | 220.81 |

Only one of 31,320 frames in the native timing runs exceeded 33.33 ms. It took 36.46 ms during the deep sweep on the wide OpenGL graph. The total includes 10,800 in the initial comparison, 8,640 in the timeline pairs, 8,640 in the preview pairs and 3,240 on OpenGL. The [per-launch data](../../tools/benchmarks/2026-12-29/native-graph.csv) separate renderer, sampling and build. The first empty D3D11 launch from a fresh path reached 78.35 MiB working set and 70.29 MiB private. The two repeats had medians of 62.74 and 70.12 MiB.

### Isolating launch costs

An earlier client, [39dd574](https://github.com/Luxo-Games/LuXoGit/commit/39dd574281808475c97987fac11f09c875418034), painted the narrow and wide graphs in 899.11 and 885.34 ms. Its combined peaks were 168.36 and 170.36 MiB. The initial comparison ran each build as a group. To investigate the differences, we then alternated the order of each build pair over four repeats on each shape. The last two rows use a single [diagnostic build](../../tools/benchmarks/2026-12-29/native-controls.csv) with one change enabled at a time on explicitly unchanged, stash-free fixtures.

| Pair and metric | Narrow, A → B | Wide, A → B |
| --- | ---: | ---: |
| alpha.8 → timeline change, first paint in ms | 990.50 → 1,032.98 | 912.20 → 1,035.03 |
| alpha.9 → auto-refresh change, combined peak in MiB | 171.54 → 223.47 | 167.16 → 223.16 |
| alpha.9 → 2fbc835, first paint in ms | 1,026.91 → 1,032.56 | 1,010.62 → 983.46 |
| alpha.9 → 2fbc835, combined peak in MiB | 169.24 → 221.81 | 168.24 → 223.11 |
| Current path → known empty stash list, first paint in ms | 1,033.35 → 978.85 | 1,016.27 → 982.77 |
| Current path → skip initial watcher signal, combined peak in MiB | 222.18 → 169.35 | 221.92 → 166.15 |

- [#49](https://github.com/Luxo-Games/LuXoGit/issues/49) covers startup with an empty stash list. In each of four separate traces on `2fbc835`, `git stash list` finished before `git log` started.
- [#50](https://github.com/Luxo-Games/LuXoGit/issues/50) covers the overlapping ref and status checks after watcher registration. In separate traces, Git commands rose from 17 at alpha.9 to 30. The current diagnostic build used 19 without that initial signal. The combined peak fell in all eight controlled pairs. The median app-only private peak changed by at most 1 MiB per shape, which points to the overlap with Git processes. A production fix must still catch edits made while the watcher was starting.

In the separate Git-sampled runs on unmodified builds, one of 27,000 frames exceeded 33.33 ms. The two diagnostic comparisons recorded 27 such frames out of 17,280, including one at 66.81 ms. Both control settings and the normal setting saw slow frames. We used those builds for the targeted startup and memory comparisons and kept them out of the main scrolling totals.

Combined memory is the maximum of the simultaneous app and descendant Git private bytes sampled together. It can miss brief peaks. Trace2 was used only for [command order and counts](../../tools/benchmarks/2026-12-29/native-git.csv). Its timings and memory are excluded.

## Updates and session recovery

| Check | Result | Median, ms | Range, ms |
| --- | --- | ---: | ---: |
| Extract both alpha.8 packages locally | 3/3 | 1,132.41 | 1,125.98–1,183.95 |
| Extract both alpha.9 packages locally | 3/3 | 1,078.53 | 1,077.75–1,142.78 |
| Download alpha.9 via normal DNS | 0/3 on retry | — | — |
| Download alpha.9 via request-only DNS mapping | 3/3 | 1,504.11 | 1,484.57–2,173.17 |
| Validate legacy and current trial startup, including a missing tab | 3/3 | 4,111.21 | 4,089.80–4,218.73 |
| Time to trial readiness with 1 dirty tab | 3/3 | 618.11 | 597.47–1,038.08 |
| 4 dirty tabs | 3/3 | 1,482.13 | 1,481.74–1,501.83 |
| 12 dirty tabs | 3/3 | 3,845.75 | 3,826.85–3,851.54 |
| 32 dirty tabs | 3/3 | 9,687.82 | 9,684.54–9,819.99 |

The configured client could not resolve the feed hostname on the first attempt or on three retries. System curl also returned error 6 for `downloads.luxo.games`, matching the [earlier Windows DNS limitation](https://github.com/Luxo-Games/LuXoGit/issues/7#issuecomment-8167408537). A disposable client copy with a curl `--resolve` entry for that host downloaded and validated the signed preview. TLS verification stayed enabled. System DNS settings stayed unchanged. The table keeps this diagnostic separate.

The single-tab trial took 1.04 seconds on the first launch, then 0.62 and 0.60 seconds on the two repeats. All three 32-tab trials reached readiness in less than ten seconds.

The eight offline publisher tests passed with simulated publication. Both platforms' signed packages were checked on Windows. The startup trials ran a locally built release and preserved the profile, HEAD, branch, index and working bytes. No downloaded executable was run. This round did not install, promote or roll back an update, boot Linux or change any live provider account.

## Coverage and reliability

- The [coverage index](../../tools/benchmarks/2026-12-29/coverage.csv) maps all 38 desktop roadmap actions, issues #6 through #39 and 49 other workflows to representative test cases. All 121 entries link to an individual timing and a passing case. Several entries use different parts of the same case. Branch protection used the simulated provider transport.
- All 535 default Windows cases plus three Difftastic cases and the disposable publisher case passed three times, for **1,617 completed case invocations**. The [case times](../../tools/benchmarks/2026-12-29/cases.csv) include process startup, setup, waits and teardown. Some are helper entry points. Other builds and diagnostics overlapped part of the case sweep. Use the independent workflow measurements for user actions.
- A preliminary run with the Windows GUI test executable stopped after 192 attempts with six failures starting fixture Git commands. The Windows runner now uses the console subsystem via `g4` and starts test binaries with a hidden console. The graph workload stays inactive in tests. No preliminary samples went into the reported series.
- The reported workflow, test-section and provider measurements ran serially after the case sweep. The [Git command counts](../../tools/benchmarks/2026-12-29/git-commands.csv) cover 209 timed regions. A separate [process control](../../tools/benchmarks/2026-12-29/git-launch.csv) measured a median of 53.08 ms for a local HEAD lookup with the client's Windows console flag. Repeating Git launches can dominate the cost of small local operations on this machine.
- Windows 11 build 26300, Ryzen 7 3700X, 32 GiB RAM, GeForce RTX 3070, 3840 × 2160 at 100%, Git for Windows 2.51.2, Git LFS 3.7.1, Rust 1.101.0 GNU, Python 3.12.16 and PowerShell 7.7. Results are hardware-specific. Manual input, other operating systems and live network services require separate checks.
