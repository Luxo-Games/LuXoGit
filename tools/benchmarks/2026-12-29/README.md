# LuXoGit benchmark data • 29 December 2026

[Follow-up measurements for eight fixes](integration/README.md) include paired release runs, Git command counts and graph memory samples.

[Findings and issue links](../../../LuXoGit%20Design/Engineering/Feature%20benchmarks.md) · [Benchmark skill](../../skills/luxogit-stress-test/SKILL.md) · [Probe descriptions](../../skills/luxogit-stress-test/references/workloads.md)

## Reading the files

All times are elapsed milliseconds. Memory is in MiB. Blank cells mean the measurement did not apply. Each three-run summary retains all three samples. For small samples compare medians and ranges. Within a frame sweep, p95 is the nearest-rank 95th percentile.

| File | How to use it |
| --- | --- |
| [builds.csv](builds.csv) | SHA-256 of the native comparisons, diagnostic G4 executable and the final workflow, provider and step test binaries. Hashes distinguish these exact builds. Rebuilds can differ by toolchain and path. |
| [coverage.csv](coverage.csv) | Look up a roadmap action, delivered GitHub issue or desktop workflow. The representative case joins to `target/test` in cases.csv. Follow `timing_file` and `metric` for the timed example. The 121 entries can share tests. |
| [cases.csv](cases.csv) | 539 individual release tests on Windows, with three process times per test. Setup, test execution, teardown and helper entry points are included. Competing builds ran during part of this sweep. |
| [workflows.csv](workflows.csv) | 279 current-client metrics from 29 probes, including separate review and apply timers. Excludes Git tracing. A name ending in `_p95_ms` contains a per-run p95. |
| [steps.csv](steps.csv) | 50 timed sections in existing release tests. The original source interval at `2fbc835` is one-based and inclusive. Each timer includes input, polling and any checks within that interval. Fast classification and shape tests include multiple examples and are sensitive to timer resolution. |
| [providers.csv](providers.csv) | Two simulated hosting probes. The three run columns give per-process medians or p95s over 31 samples after three warmups. At 3,000 files the timer ends at the expected file-limit refusal. |
| [shared-workflows.csv](shared-workflows.csv) | 209 common metrics. The three run columns and first median refer to `38df588`. The last columns give the `2fbc835` median and the ratio of current to earlier median. A ratio above one means the current time was longer. |
| [repeats.csv](repeats.csv) | Four additional untraced runs for the Git Flow, bisect and interactive rebase probe, LFS, file viewing and selected files. The first three probes have paired data. The selection API was only available in the newer build. The medians use only the four extra values. |
| [sequence-commands.csv](sequence-commands.csv) | One more trace per build for Git Flow, bisect and interactive rebase. Counts by command and differences from the selected to the newer build. |
| [git-commands.csv](git-commands.csv) | One diagnostic sample for each of 209 action timers. Counts Git Trace2 `cmd_name` events, including nested helpers. UI regions may contain background work. The frame loops and search callbacks have separate clocks. |
| [repeated-arguments.csv](repeated-arguments.csv) | A second trace for selected actions. The distinct count uses the complete original argument vector, including flags. Only aggregate counts are included. Repeated inputs can be intentional on opposite sides of a write. |
| [git-launch.csv](git-launch.csv) | Twenty pairs before and after the workflow series per operation, alternating new and inherited hidden Windows consoles. Each Python subprocess invocation reads version, HEAD or the empty stash list. |
| [native-graph.csv](native-graph.csv) | 121 unmodified native G4 launches, including empty windows, historical controls and an OpenGL run group. `order` counts within each launch campaign. Compare the same `shape`, `renderer` and `git_sampling`. |
| [native-controls.csv](native-controls.csv) | One warmup plus 32 diagnostic G4 launches at `2fbc835`. Each pair uses a single additional build. See below for the two controlled changes. |
| [native-git.csv](native-git.csv) | 30 separate G4 Trace2 diagnostics. An overlap is a command whose start-to-exit interval intersects `git log`. The stash indicator is one when that command completed before the log began. |
| [updates.csv](updates.csv) | Whole-process package, startup and download checks. The default DNS failure row records time to error. Only the diagnostic download used a host mapping. |
| [restart.csv](restart.csv) | Fresh-process trial readiness for 1, 4, 12 and 32 dirty tabs. The second pass reversed the tab-count order. Timing ends at the ready file, sampled every 10 ms. |

## Reproduce the workflow measurements

Use disposable archives of [2fbc835](https://github.com/Luxo-Games/LuXoGit/commit/2fbc83527c224178775b38ce33d2dabde289936e) and [38df588](https://github.com/Luxo-Games/LuXoGit/commit/38df588d259b2cbe56022c02089b957cf31c9737). Keep the runner and its sibling modules from this report's branch. From the newer application root, point `$runner` at the absolute path to `scripts/measure.py` in that skill and `$older` at the other archive. Use the [skill](../../skills/luxogit-stress-test/SKILL.md) to create and check the history fixtures. Have Git LFS, ssh-keygen, Python, OpenSSL 3 and the pinned Difftastic 0.72.0 available. Set `LUXOGIT_DIFFT` to its absolute path. Use a fresh shell with `CARGO_TARGET_DIR` unset so the defaults keep cases, probes and revisions in separate build directories. Run each source archive from its own directory.

```powershell
$id = Get-Date -Format yyyyMMdd-HHmmss
python $runner cases --label "$id-cases" --runs 3 --include difftastic --include publisher
if ($LASTEXITCODE) { throw 'Check case failures' }
$probes = @('--history', 'target/perf-100k', '--include', 'lfs', '--include', 'signing')
$control = Join-Path (Split-Path $runner) 'windows_git.py'
python $control target/perf-100k --pairs 20 --output "target/$id-before.csv"
if ($LASTEXITCODE) { throw 'Check the first launch control' }
python $runner scale --label "$id-workflows" --runs 3 --baseline $older @probes
if ($LASTEXITCODE) { throw 'Check paired workflow results' }
python $control target/perf-100k --pairs 20 --output "target/$id-after.csv"
if ($LASTEXITCODE) { throw 'Check the second launch control' }
python $runner steps --label "$id-steps" --runs 3 --include difftastic
if ($LASTEXITCODE) { throw 'Check timed test sections' }
python $runner providers --label "$id-hosts" --runs 3
if ($LASTEXITCODE) { throw 'Check simulated hosting probes' }
python $runner scale --label "$id-git" --runs 1 --trace-git @probes
if ($LASTEXITCODE) { throw 'Check Git diagnostics' }
```

Cases ran one at a time in exact-test mode. For the extra action times, check the 50 spans in `steps.json` against the pinned application source. Each of those tests ran three more times with an `Instant` clock around the specified part. The untraced scale series ran separately, after the case sweep. Each shared workflow ran on both versions back to back with alternating order. Check that the manifest lists 21 pairs and eight current-only probes. The command-count diagnostics here used three disjoint selections of 8, 9 and 12 probes. The command above covers all 29 in a single diagnostic pass. Keep the raw traces private.

To check the larger differences and variable results, we repeated four probes with the verified executables from the initial run. We created fresh profiles, kept tracing disabled and used four passes to balance the order exactly. To rebuild and repeat the same workloads, run the following from the newer source. For the separate Git count comparison run the last command in each source directory, with distinct build caches and labels.

```powershell
$id = Get-Date -Format yyyyMMdd-HHmmss
$again = @('--match', 'flow_bisect_and_interactive', '--match', 'lfs_pointers',
           '--match', 'text_viewer', '--match', 'selection_and_stash')
python $runner scale --label "$id-repeat" --runs 4 --baseline $older --include lfs @again
if ($LASTEXITCODE) { throw 'Check the repeat timings' }
python $runner scale --label "$id-sequences" --runs 1 --match flow_bisect_and_interactive --trace-git
if ($LASTEXITCODE) { throw 'Check the command counts' }
```

For the process control use the flags in `core/src/git.rs`, disable optional locks, run against the narrow fixture and direct output to pipes. Compare the Windows `CREATE_NO_WINDOW` flag with a child inheriting an already hidden console. The main workload controls use the repository's test helper, while application Git commands use the client’s normal process options.

## Reproduce the native series

Build each revision in its own Cargo target with `cargo build --release --locked --features g4`. The runner, fixture generator and G4 source were checked against the tested history. Verify distinct executable hashes, keep normal OS caches and reuse each binary after the fresh-path empty run. See the [wide graph workload](../../../LuXoGit%20Design/Engineering/Wide%20graph%20benchmark.md).

| Data key | Source or condition |
| --- | --- |
| `previous` | [39dd574](https://github.com/Luxo-Games/LuXoGit/commit/39dd574281808475c97987fac11f09c875418034), historical comparison |
| `alpha8` → `stash` | [0d86c71](https://github.com/Luxo-Games/LuXoGit/commit/0d86c7125c72ce715684af3c195142413799a796) → [3d46ee0](https://github.com/Luxo-Games/LuXoGit/commit/3d46ee04888c68ce9fbca4a7bf56e0c9ef034b9e), timeline change |
| `alpha9` → `watch` | [1d38e05](https://github.com/Luxo-Games/LuXoGit/commit/1d38e05b86a76c054dbd76cf3173e22eb807de25) → [5fe038e](https://github.com/Luxo-Games/LuXoGit/commit/5fe038ef2dd5562b8d2cba02d7af9bdd66a526d8), automatic refresh |
| `main` | `2fbc835` without diagnostic changes |
| `normal` | Extra diagnostic build from `2fbc835`, both controls off |
| `empty_stash` | On a verified stash-free fixture only, give `Reader::new` in `desktop/src/session.rs` the known empty list in place of `repo.stashes()`. |
| `settled_refs` | On an unchanged fixture only, omit the single `Change::CheckRefs` signal after watcher installation in `desktop/src/watch.rs`. Keep the watcher and event handling active. |

An early attempt to reuse a Cargo target across historical source archives produced identical binaries despite source changes. We discarded those builds, recompiled the four historical steps from separate clean targets and verified distinct hashes and matching workload sources before collecting the paired series. The controls were conditional on the G4 test invocation and were never installed. They isolate costs on static fixtures. Production behavior must handle a nonempty stash list and changes during watch registration.

For each historical or diagnostic pairing, warm the binaries and alternate A–B, B–A, A–B, B–A per shape. `initial` follows the standard G4 sequence of three empty, five timing and three Git-sampled runs per graph shape. `glow` uses three of each. `timeline` and `release` compare first paint without Git sampling. `refresh` and `release-memory` compare memory with `-IncludeGit`. Do not mix in runs with `GIT_TRACE2_EVENT` set.

The narrow fixture has HEAD `979936ee943672cdb06d3b250a9cce3489b33c36`. The wide one has HEAD `291d227789daeb3ff91cac2e44432f356c2f8293`. Both were checked for expected topology, refs and a clean status before and after measurement.

Use `app_peak_ws_mib` for peak resident pages. The other memory fields use private bytes. Samples near 500 ms and first paint are the closest available observations. Seek and post-root peaks use the recorded phase boundaries. `combined_peak_mib` uses one simultaneous sample, including only Git descendants of the benchmark process. The two `at_peak` columns break down that same observation. See the [optional release checks](../../skills/luxogit-stress-test/references/workloads.md#optional-checks) for package and restart prerequisites.

The startup validation launched a locally built release configured for trial mode. Run `python tools/test-update-startup.py $candidate` for the combined legacy, current and missing-tab test. For the four sizes, point `$candidate` at that same locally built executable and run `python (Join-Path (Split-Path $runner) 'restart.py') $candidate --runs 3 --tabs 1 4 12 32`. The process ends after the readiness signal. The client never becomes the active installation.
