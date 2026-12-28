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

## Follow-up implementation

| Area | How to check it | Evidence |
| --- | --- | --- |
| Account identity and publishing | Sign in through Settings → Accounts. Choose the account for this repository. A connected HTTPS transfer checks the credential against the expected username and stable provider ID. A fully visible, known tracked destination can be pushed directly. Changing the project URL requires a fresh selection. | T8–T10, R11–R16. Tests use synthetic provider replies, real Git URL matching and disposable local remotes. They cover cancelled reconnects, reassigned usernames, rejected access, host case, path prefixes, account changes and clipped labels. |
| Owner images | Open the remote menu with Shift+F10 or **…**. Choose a local PNG or JPEG. For a connected repository use **Load owner picture** in Repository settings. Check the sidebar and tracked branch labels. A stale or ambiguous remote shows the globe. | Tests check image limits, saved thumbnails, endpoint matching and public image requests without a credential. The rendered Folio workspace uses the mockup’s owner picture. |
| Whole-file conflicts | Resolve two text additions, choose a binary version, export each side and confirm or cancel a deletion. Saving leaves the index alone. Stage separately and inspect the merge parents. Unsafe conflicts provide a read-only list of Git stages and modes. | M3–M7, M10–M12. Real Git fixtures include rename/delete, modify/delete, binary attributes, unknown disk edits, locked index and changed filters. The compact test clicks both export controls and compares the output bytes. |
| Keyboard and display | Open Layout → Accessibility. Adjust zoom and contrast. Tab to a branch and use Shift+F10. In a review, F1 lists the named sides and warnings. Escape closes the list first. | G9, G13, P5. Desktop tests exercise a dense graph at 125%, keyboard interaction, focus outlines, warnings, reversible preferences and the minimum working area. |

## Differences and validation still open

- **Hosted services.** Self-hosted GitLab supports native browser sign-in with PKCE. The desktop stores credentials through [Git Credential Manager](https://github.com/git-ecosystem/git-credential-manager/blob/main/docs/environment.md). See [[Hosting accounts#Current desktop workflow]]. SSH and name-only profiles still require push review. Provider login, project discovery, credential renewal, picture downloads and publication against live test accounts remain unverified. For a live check, use a throwaway private project, deny access once, reconnect, push a known branch twice and verify both server and local tips. Repeat after changing accounts and revoking access.
- **File safety.** The chooser supports unfiltered, ordinary non-executable files up to 8 MiB per side. Ambiguous renames, links, submodules, unknown working copies and unsafe transformations require external resolution. Whole-file export writes one original version. Abort export is a separate JSON recovery copy of tracked text and the edited message. It excludes untracked files.
- **Sample reset.** Reset sample repository belongs to the HTML exercise. Desktop compares the tips after a completed merge. Only an in-progress operation can be aborted.
- **Display coverage.** Repeat G9 and G13 on physical displays at different Windows scales, including native grayscale and high contrast. Application-rendered frames and simulated keyboard input do not establish OS assistive technology compatibility.

## Verification record

The implementation at `3de5b15` passed 244 workspace tests, including 159 desktop tests. After refining the external resolution message, all five desktop conflict entry tests and five whole-file Git tests passed again. Workspace Clippy passed with warnings denied, along with the formatting check. The new gallery uses software-rendered desktop frames from temporary repositories at 760 × 480, 1200 × 722, 1280 × 720 and 1520 × 800. The account identities are fixtures. No live sign-in or remote publication was attempted.

A luminance spot check compared the brightest text or symbol pixel in each sampled area with an adjacent flat background. The active branch check and selected subject measured 16.9∶1 and 9.77∶1 in high contrast. The current and incoming headings in the compact file chooser measured 9.92∶1 and 6.65∶1. The source, target and warning in the details panel measured at least 9.72∶1. These samples cover specific labels only.

The first integration passed all 217 workspace tests. After the second desktop-only pass, all 145 desktop tests passed, including the added checkout recovery case. Workspace Clippy passed with warnings denied and the formatting check passed. The desktop frames exercised Git checkout, clean merge, conflict preview, resolution, abort review and layout controls at 760 × 480, 1200 × 722 and 1560 × 722 across the review.

## Earlier Windows graph check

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
