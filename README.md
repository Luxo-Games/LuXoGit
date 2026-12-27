# LuXoGit

LuXoGit is a desktop client for local Git checkouts. Follow branches through a commit graph, switch local branches, compare changes and preview a merge or rebase. See the [delivery plan](LuXoGit%20Design/Product/Delivery%20plan.md) for the next steps.

## Run on Windows

Install Git and stable Rust with Cargo. For the Windows GNU toolchain, put MinGW-w64 on PATH so Rust can find `dlltool` and `as`. This build was tested with Git for Windows 2.51.2, Rust 1.101.0 and WinLibs POSIX/MSVCRT.

From the workspace root, run `cargo run --locked` for the folder chooser or `cargo run --locked -- .` to open this checkout. To make a standalone desktop executable, run `cargo build --release --locked` and open `target\release\luxogit.exe`. The app uses Git from PATH at runtime.

On Windows, LuXoGit uses Direct3D 11 with precompiled egui shaders. It tries the Windows software renderer (WARP) if hardware initialization fails. To use the previous OpenGL renderer for a launch, set `$env:LUXOGIT_RENDERER = 'glow'` in that PowerShell session before running LuXoGit. Other platforms continue to use OpenGL.

## Browse history

- Use **Open repository**, **Ctrl+O** or a dropped folder. Each checkout opens in its own tab.
- Click a branch or tag to find its tip. During a long jump, choose **Cancel jump**, press **Esc** or select another commit to stop the jump. The green checkmark stays on the checked-out branch. Click the branch in the toolbar to return to HEAD.
- Click a row, or use **Up**, **Down** and **Enter** to inspect a commit. **Esc** closes the inspector.
- Choose a parent to compare a merge against it. Select a changed file to see the patch. Switch between **Tree** and **List** without losing the comparison.
- Use **F5** to refresh after changing the checkout elsewhere.

LuXoGit reads local branches, remote-tracking refs, tags and HEAD without fetching. It can switch branches, check out an exact commit, create a local branch and fast-forward a checked-out branch. Patch previews have a 512 KiB limit. Use trusted local checkouts for this prototype.

## Switch local branches

- **Double-click a local branch label** in the graph or sidebar to switch the working tree to that branch. You can also focus the label, press **Shift+F10** and choose **Checkout** followed by the branch name. After Git confirms the switch, the toolbar, sidebar, graph and status bar show the checked-out branch.
- A single click inspects the tip. Starting a drag cancels a pending double-click. Drops only offer previews. Double-clicking a remote-tracking ref or an ordinary commit row opens details.
- LuXoGit uses `git switch` without forcing, stashing or updating submodules. Git can carry unrelated edits across a switch. Overlapping changes, ignored files that would be overwritten, active operations, moved tips and branches held by other worktrees can block checkout.
- For checkouts that need a content filter or checkout-related hook, review the configuration and switch with Git outside LuXoGit. Press **F5** to refresh afterward.

## Check out a commit

- Right-click a graph row or focus it and press **Shift+F10**. The menu follows that row even if you’re inspecting a different commit. Choose a local branch by name to switch to it, **Compare with HEAD** to review changes, or **Copy commit ID** for the full ID.
- Choose **Checkout commit…** or double-click a tag to see the snapshot and its short ID. Confirm with **Checkout commit** to enter detached HEAD. **Esc** cancels before switching.
- To keep working on a branch, choose **New branch here…**, enter a local name and select **Create and switch**. This starts a new branch at the chosen commit and leaves existing branches in place.
- While detached, new commits belong to no branch. Use **Create branch here** in the toolbar to keep them before switching away. Double-click a local branch to return to it.

## Compare branches and review a merge

- Drag a branch label in the graph or sidebar onto another local branch. You can also drop it on the checked-out branch in the toolbar. Right-click a label, press **Shift+F10** with it focused, or choose **Branches** to pick both refs. **Esc** cancels a drag, dismisses the menu or returns from a review to history.
- Dragging `feature/share` onto `main` makes `feature/share` the source and `main` the target. **Compare branches** shows the patch from the target tip to the source tip. **Swap sides** reverses the comparison. **Commits** lists the commits unique to each side. Select one to inspect it in history.
- Choose **Merge feature/share into main…** to see how `main` would change. **Incoming files** compares the common ancestor with `feature/share`. **Target changes** compares it with `main`. These views require a single verified merge base. Select a file in either view to read its patch.
- The preview distinguishes an up-to-date branch, a fast-forward, a two-parent merge and histories without a verified common ancestor. **Conflicts** lists paths Git predicts would conflict. A missing forecast is reported separately. Local edits and in-progress operations appear as warnings. **Recheck** reruns the review. If a tip moved, use **F5** and choose the pair again.
- Drop on a commit row outside a label, a tag or a remote-tracking ref for comparison only. Squash merge is unavailable. Dropping a branch never checks it out or starts a merge.

Conflict prediction uses Git’s `merge-tree --write-tree` with a temporary object directory. Unsupported Git versions and custom merge drivers can prevent a forecast. The [Folio example](LuXoGit%20Design/Reference/The%20Folio%20merge.md) demonstrates why a tip diff and the incoming files can differ.

### Fast-forward a local branch

1. Drag the source onto the target and choose **Merge**. If the target is an ancestor of the source, the preview shows the current and proposed commit IDs. **Already up to date** means there is nothing to apply. Diverged branches remain preview-only.
2. If a different branch is active, choose **Checkout main** (or the displayed target). LuXoGit switches to that branch and rebuilds the preview. This leaves both branch tips in place.
3. Review the incoming files and choose **Fast-forward main** to confirm. LuXoGit uses `git merge --ff-only` with the reviewed commit ID, selects the new tip and shows the old and new IDs. The source stays in place. No merge commit is created.

Fast-forwarding requires a clean index and worktree, including no untracked files. An active operation, an ignored file in the way, affected content filters, merge hooks or custom merge settings can block the action. LuXoGit checks again at confirmation and never automatically stashes or forces the update. If a branch moved, choose **Refresh preview** to reload the pair and review it again.

## Preview a rebase

- Drag one local branch onto another and choose **Rebase feature/share onto main…**. The dragged branch would move onto `main`, which stays in place. The dashed lane shows the proposed replay. No checkout, rewrite or push occurs.
- Read the original commits oldest first. Select a row to inspect that commit in history. **Published** means a local remote-tracking ref contains it. LuXoGit never fetches to check this. **Already applied** marks an equivalent patch on the target.
- The preview checks up to 32 candidates at first. **Show more commits** extends the list. Git applies each change to temporary trees using `merge-tree --merge-base`. The first predicted conflict lists the affected paths. Later changes stay unchecked because their result depends on the resolution. Unsupported Git versions or custom merge drivers can prevent prediction.
- **Swap sides** reverses the plan. **Recheck** checks the pinned tips and local state again. Use **Compare** for histories without a single verified base or when the source range includes merge commits.

## Move the inspector

- Choose **Layout → Beside** for a tall graph or **Layout → Below** for a wide diff. Drag the dividers to resize the graph, file list and patch. Small windows fold the sidebar and use the full workspace for details when neither split fits.
- Filter by path or change status in **Tree** or **List**. **Expand files** gives the files and diff the whole workspace. Choose **History** or press **Esc** to return. Your commit, comparison parent, file, filters and diff position follow you between layouts.
- **Right** enters details from the graph. Use **Enter** on a file to focus its patch, then scroll with the arrow or page keys. **Left** returns from a file or patch to the graph. **Layout → Hide details** or **Esc** closes details. Reopen the same commit to resume reading.

LuXoGit remembers the split, pane sizes, sidebar and Tree or List preference separately for each worktree. The current review stays in its open tab. Reopening a repository starts in history.

## Customize the graph

- Choose **Layout → Graph columns** or right-click a heading. Reorder columns, toggle optional fields, set widths in pixels and choose how to show authors. The graph stays on the left and Subject fills the remaining space. This build uses initials for avatars.
- Drag a heading or use **Shift+Left/Right** with the heading focused. Drag a divider to resize or double-click it to fit visible values. Header gestures save on release. Narrow windows temporarily hide columns without changing the saved layout.
- Use the **Date** heading for **Relative**, **Date and time**, **Hybrid** or **Customize**. Hybrid shows relative time for seven elapsed days by default, then switches to `dd.mm.yyyy HH:mm`. Try `yyyy-MM-dd HH:mm:ss` or `ddd, d MMM yyyy 'at' H:mm`. Dates use the committer’s timestamp in your local time zone. Hover the row for its recorded offset.
- In the editors, **Apply** keeps the preview and **Cancel** or **Esc** discards it. A pattern edited inside Graph columns stays in preview until you apply the whole panel. **Reset columns** also resets the date format.
- Choose **Layout → Graph curves** for **Rounded 90°** or **S-shaped Bézier**. Click a style or preview with the arrow keys and press **Enter** to save. **Esc** cancels. Row height and lane spacing are independent controls under **Layout**.

The desktop app shares graph settings across repositories and restarts. On Windows, `%LOCALAPPDATA%\LuXoGit\graph.json` holds both the shared graph settings and per-worktree layout preferences keyed by checkout path.

## Development

`core` runs Git, parses history and file records, and assigns graph lanes. `desktop` uses egui as the first toolkit experiment. It requests 256 commits for normal browsing and up to 2,048 at a time for distant jumps and refreshes. The graph and sidebar draw only visible rows. The [design vault](LuXoGit%20Design/Start%20Here.md) covers the intended workflows beyond this build.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
```

The tests create disposable repositories, including a merge on a page boundary. They compare Git state before and after inspection. For a manual check, follow the [Folio example](LuXoGit%20Design/Reference/The%20Folio%20merge.md) through file selection and compare both parents of the earlier merge.

The [100,000-commit benchmark](LuXoGit%20Design/Engineering/Large%20history%20benchmark.md) includes the G4 test results and instructions for measuring first paint, scrolling, selection and memory on Windows.

The [wide graph benchmark](LuXoGit%20Design/Engineering/Wide%20graph%20benchmark.md) repeats G4 with 256 simultaneous branches and an empty-window startup control. Use [`$luxogit-stress-test`](tools/skills/luxogit-stress-test/SKILL.md) in Codex to repeat both workloads or compare builds. To install it on another machine, copy `tools/skills/luxogit-stress-test` into your Codex skills directory.

To check [first-launch memory](LuXoGit%20Design/Engineering/First%20launch%20memory.md), run `./tools/measure.ps1 -StartupOnly -FreshPath -Runs 3 -Label <new-label>` after building the benchmark. The runner copies the executable once and reuses it for the group. `python tools/summarize.py <new-label>` compares the first working set and private memory peaks with the medians of the repeats.

The [working set and frame pacing investigation](LuXoGit%20Design/Engineering/Working%20set%20and%20frame%20pacing.md) breaks down resident pages and slow redraws. For graph runs, the summary includes the longest frame in each sweep and counts frames over 33.33 ms. The raw `slow_frames` events include intervals above 25 ms and their Direct3D presentation timings.
