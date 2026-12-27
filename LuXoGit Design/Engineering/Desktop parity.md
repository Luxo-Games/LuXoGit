---
tags:
  - luxogit/engineering
  - design
---
[[Start Here]] / [[Acceptance scenarios]] / [[Decision log]]

# Desktop parity

Reviewed 27 December 2026 on Windows. The reference is the [interactive mockup](../Prototype/LuXoGit.html), its figures and the experience notes. Use D38 and D39 for the two newer product decisions. Compare the action, the state Git actually reaches and what the user sees next. Use disposable repositories for writes.

## Implementation plan and checks

| Order | Gap found | Desktop behavior to check | Evidence |
| --- | --- | --- | --- |
| 1 · Workspace | Narrow windows lost toolbar labels. Wide text, selection rings and graph spacing differed from the reference. | At 760 px, keep the five transfer and stash actions, account and destination on screen. Fit the inspector below history at 940 px when height permits. At 1560 × 722, show 24 full compact rows, with a distinct selection ring and checked-out branch. | T1, G8, G11. Rendered desktop frames and the compact toolbar and workspace tests. |
| 2 · Layout | Settings changed spacing without a reversible preview of the actual graph. | Preview 20–56 px row heights and 14–56 px lane spacing. Keep the selected commit anchored. Cancel restores the original position and settings. Apply persists the choice. | G11–G13, G24. Layout preview and settings tests. |
| 3 · Navigation | A jump could lose the old location. Refresh could lose the selected revision. | Use Back or Alt+Left to restore the prior selection and scroll offset. If an ID disappears after refresh, offer Copy ID, Find commit and Go to HEAD. Reopening an existing worktree focuses its tab. | G3, R1. Navigation, compact and worktree tests. |
| 4 · Inspection | Messages, initial comparisons, rename details and binary information were hard to inspect. | Read a description on demand, switch parents, filter either side of a rename and check the old binary size on deletion. Hover or focus a tracked branch for local counts and recorded fetch time. | G1, G5, G6, G10. Inspection and branch tracking tests. |
| 5 · Checkout and stash | A blocked checkout left the user at an error. A stash could move between listing and review. | Preserve edits. Offer View changes or a stash review. An occupied branch opens or focuses its actual worktree on request. Selecting a sidebar stash still reviews that object after a newer stash arrives. | T2–T6. Checkout, worktree, navigation and stash tests. |
| 6 · Merge | The walk through a clean merge differed from the agreed default. Preview checkout and successful operations lacked a clear next action. | Run a verified clean merge directly. Shift or Always preview merges requests the preview. Offer to return after a separate checkout. Compare the actual before and after commits or inspect the result. | M1–M3, P1. Fast-forward, integration, navigation and Folio tests. |
| 7 · Resolution and recovery | A pause required manually finding a conflict. Abort gave little information about work at risk. | Open the first supported unresolved text file. Use F7 and Shift+F7 within the file. Saving returns to Changes with staging still explicit. Show the paths at risk before abort and offer a separate export of tracked text and the edited message. | M3–M7, M10–M12. Conflict entry, Folio, stale review, export and cancellation tests. |

The cited scenarios are review targets. Automated checks exercise specific cases within them. The screenshots use real Git fixtures, so commit IDs, ordering, authors and relative dates can differ from Folio’s fixed sample. A globe represents a remote without an owner image. One label and a **+N** control represent several refs at the same tip.

## Differences to retain or revisit

- **Live hosting.** The mockup simulates account linking. Desktop project discovery uses an existing matching `gh` or `glab` login. Git still controls transport credentials. Keep a hosted push review while the login is unverified. In a separate provider integration, verify account changes, revoked access, remote-owner imagery and the actual transport identity before enabling the one-click hosted path in T8–T10 and R11–R16.
- **Real files.** Use the external-resolution path for unsupported binary and structural conflicts. Never substitute a guessed result. Abort export is a new JSON file containing repository text for manual recovery. It excludes untracked files, checks status before and after reading, and refuses to replace an existing file. Check the copy before aborting. Status checks rely in part on file size and modification time.
- **Sample reset.** Keep Reset sample repository in the HTML exercise. In the desktop app, compare the tips after a completed merge. Only an in-progress operation can be aborted.
- **Further verification.** Repeat keyboard, high-contrast and enlarged-text checks on the target displays, especially G9, G13 and P5. Exercise hosted accounts only with designated test accounts and remotes. No live account or external push was used for this review.

## Verification record

The first integration passed all 217 workspace tests. After the second desktop-only pass, all 145 desktop tests passed, including the added checkout recovery case. Workspace Clippy passed with warnings denied and the formatting check passed. The desktop frames exercised Git checkout, clean merge, conflict preview, resolution, abort review and layout controls at 760 × 480, 1200 × 722 and 1560 × 722 across the review.

## Windows graph check

The application code at `39dd574` passed the release G4 workload with a clean checkout. Each fixture contains 100,000 commits and 2,001 refs. Wide has one synthetic 256-parent merge and narrow has 5,000 merges across two lanes. The runner verified cancellation, newest selection, root identity, scroll movement and lane counts.

Windows, Ryzen 7 3700X, GeForce RTX 3070, 3840 × 2160 display, 1280 × 760 client at 100%, Direct3D 11, Git 2.51.2.windows.1. Three fresh processes per fixture, wide first. See [[Working set and frame pacing#Repeat on Windows]] for the synthetic input procedure. The local run labels start with `parity-39dd574-1227`.

Median time to the first graph was 938 ms on the wide graph and 886 ms on the narrow one. None of the 3,240 measured frame intervals exceeded 33.33 ms.

Times in ms. Each triple covers loading, deep scrolling, then scrolling with the sidebar hidden. The final wide sweep pans to the far right. Each sweep measures 90 wheel inputs over 180 frames. Memory columns show peak working set and sampled private memory in MiB for LuXoGit only.

| Run | Paint | Latest files | Remaining seek | Input p95 | Frame p95 | CPU median | Max frame | Frames over 33.33 ms | Working set | Private |
| --- | ---: | ---: | ---: | --- | --- | --- | ---: | ---: | ---: | ---: |
| wide 1 | 937.88 | 79.15 | 648.59 | 16.86 / 16.91 / 16.96 | 16.88 / 16.90 / 16.94 | 1.52 / 1.50 / 1.47 | 24.63 | 0 | 134.33 | 146.83 |
| wide 2 | 1078.38 | 96.61 | 647.18 | 17.03 / 16.87 / 16.85 | 17.03 / 16.82 / 16.83 | 1.51 / 1.49 / 1.49 | 21.64 | 0 | 130.47 | 147.82 |
| wide 3 | 864.81 | 79.95 | 648.45 | 16.90 / 16.78 / 16.79 | 16.82 / 16.87 / 16.79 | 1.46 / 1.49 / 1.52 | 21.73 | 0 | 130.14 | 146.55 |
| narrow 1 | 897.77 | 79.76 | 648.46 | 16.88 / 16.85 / 17.01 | 16.85 / 16.85 / 16.96 | 2.05 / 2.36 / 1.90 | 22.01 | 0 | 135.82 | 150.29 |
| narrow 2 | 886.05 | 79.73 | 648.58 | 16.85 / 16.97 / 17.01 | 16.85 / 16.87 / 16.94 | 2.02 / 2.31 / 1.91 | 22.71 | 0 | 134.91 | 149.37 |
| narrow 3 | 857.11 | 80.31 | 649.27 | 16.94 / 16.99 / 16.78 | 16.88 / 16.95 / 16.79 | 2.10 / 2.34 / 1.89 | 21.10 | 0 | 135.10 | 148.74 |
