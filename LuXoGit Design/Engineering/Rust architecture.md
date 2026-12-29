---
tags:
  - luxogit/engineering
---
[[Start Here]]  /  [[Decision log]]  /  [[Acceptance scenarios]]

# Rust architecture

**Design goal** — Keep the repository usable from the terminal while LuXoGit is open. The interface renders recent observations. Git on disk decides what is actually true.

Rust is confirmed. The desktop toolkit, Git backend and release platforms remain open. The first experiment uses an installed Git executable behind a Rust interface so we can reproduce each operation in an isolated test repository.

## Responsibilities

| Part | Owns | Boundary |
| --- | --- | --- |
| Desktop UI | Focus, panes, menus, drag state and unsaved buffers | Sends the same intent for a drop and a keyboard action. |
| Graph layout | Visible rows, lane geometry and parent connections | Pure transformation of ordered commits and a continuation state. |
| Repository session | Worktree identity, snapshots, selection and refresh | Rejects results for a previous repository or superseded request. |
| Operation planner | Source, destination, pinned IDs, blockers and predicted effects | Produces a plan for review. Cannot start a merge. |
| Operation runner | Revalidation, write queue and observed result | Runs only an explicitly confirmed action. |
| Git adapter | Structured arguments, byte streams, errors and capability checks | Keeps CLI parsing and platform details outside the UI. |

A small Rust workspace can start with one application and a testable core library. Split packages when a second frontend or backend actually needs them.

## Keeping the graph stable

After allocating lanes, compute each node’s horizontal center as `first_lane_x + lane_index * lane_spacing`. Use the same positions for drawing, hit testing, drag previews and label connectors. Store [[Workspace layouts#Lane spacing|lane spacing]] separately from row height and curve style. Reserve enough graph width for the outermost lane and its node. Changing the gap requires no new history traversal.

Request an ordered stream of commits with full object IDs, ordered parent IDs and ref decorations. Carry a list of pending parents across page boundaries. Continue first-parent edges in their lane where possible. When two edges meet, join at the referenced commit. Release a lane only after its pending edge is consumed.

Key selection by repository and full commit ID. Cache immutable commit details separately from mutable labels and working files. Render only visible rows plus a small margin. Fetch file lists on selection and individual patches on demand. Cancel outdated reads and check their request IDs on completion.

Apply [[Workspace layouts#Graph curves|graph curves]] after allocating lanes. Preserve each edge’s commit IDs and node centers. For an S-shaped cubic Bézier, place one control point on each lane halfway between rows. For Rounded 90°, use vertical runs and a horizontal segment between rows, joined by quarter circles. Cap the radius at 5 logical pixels, one fifth of the row height or one quarter of the lane gap, whichever is smallest. Keep straight edges straight. At a shared target, route the outer line into the side of the node so it remains distinct from the inner line.

Read the curve style from the desktop profile. Use Rounded 90° when the setting is absent or invalid. Preserve an explicit S-shaped Bézier choice across repositories and restarts. On a style change, redraw the connecting paths and retain node hit areas, scroll anchor and lane allocation. Calculate the complete edge before clipping to a page. A style change requires no new Git query.

Use the [[Workspace layouts#Commit row height|effective row height]] in logical pixels for both drawing and input. Compute it from the saved preference and the minimum height needed for text and icons. Position nodes at row centers. Calculate visible rows, hit regions and drop targets from that same geometry. On a spacing change, retain the anchor commit ID and its screen offset, then clamp scroll to the new range. Defer changes until any active pointer gesture ends. The preference belongs to the user’s desktop settings and requires no Git write.

Build the folder tree and [[File list]] from one collection of changes. Key a file by the comparison, staging group and raw path, including the original path for a rename. Store the selected key and diff position outside the widgets. Sorting, flattening or expanding the pane should require no new Git operation.

## Columns and authors

Store [[Graph columns|column preferences]] under stable column IDs in the desktop profile. Track order, preferred widths, visibility and the author display mode separately from any temporary collapse. Derive headers, cells and resize handles from one set of bounds. Column changes leave commit order, lane assignment, selection, scroll anchor and inspector state intact.

Initialize missing date preferences with **Hybrid**, **7 days** and **`dd.mm.yyyy HH:mm`**. Honor explicit saved values. Keep the commit instant and its recorded offset separate from the [[Graph columns#Date format|date display preference]]. Use the committer timestamp in all three modes. Calculate elapsed time from instants and convert to the viewer’s zone for calendar display. Expose the exact time with its offset in details. Refresh visible relative labels at the next unit boundary and after wake or clock changes. A change of time zone also refreshes local timestamps. Formatting never reorders the graph or triggers a Git operation. Use “in 2 minutes” for a future timestamp and “Unknown” when the timestamp is missing.

For [[Graph columns#Hybrid dates|Hybrid]], store a positive whole number of days alongside the shared pattern and mode. Compare the elapsed duration to that many 24-hour periods before rounding any displayed text. At equality and beyond, use the saved calendar pattern. Future commits stay relative until their own cutoff. For each visible recent commit, refresh at the earlier of its next relative label change and its cutoff. Recompute on resume. Reserve enough space for both forms so a label change does not move adjacent columns or resize a row.

Store the [[Graph columns#Custom date and time|user’s pattern]] independently of the date mode. Parse the pattern into fields and literal text once per valid edit. Resolve lowercase `m` or `mm` as minutes when the preceding field is an hour or the next field is seconds. Otherwise resolve it as month. Use uppercase `M` for an explicit month. Format both the preview and graph through the same function. Render the output as plain text, keep the raw instant for comparisons, and preserve the last valid pattern across invalid edits. Keep the inspector timestamp unambiguous even if the pattern omits fields.

Read author and committer identities separately. Paint the author name and initials immediately. Resolve portraits asynchronously from available local images or an enabled hosting integration. Use the resolved account identity for the image cache. Avoid matching people on display name alone or sending commit addresses to an avatar service by default. Keep the remote owner lookup separate. When an image arrives, verify the current author identity before painting a recycled row.

## Branch labels and ownership

Build [[Branch indicators]] from full ref names, tip IDs and the configured tracking relationship. Group the local and upstream icons only when both tips match. Resolve the hosting identity from the remote through the configured integration. Avatar lookup and ahead/behind calculations must not block drawing. Use the globe until the owner is known and discard late results after a remote changes.

## Route gestures to named operations

Keep the selected row separate from the checked-out ref. A primary click changes selection. A double-click on one local branch label requests a checked [[Checkout]]. A context menu binds to the row under the pointer. A drag takes precedence over double-click detection.

A branch drop produces a pair of full refs and pinned tip IDs. Only a menu choice creates an operation. For dragged A and target B, a merge updates **B**, a rebase replays **A** onto B and comparison writes neither. If a separate checkout is required, invalidate the old plan and rebuild it afterwards. Toolbar and keyboard commands use the same planners.

For [[Top toolbar#Push destination|Push]], resolve the configured push remote and destination ref for the checked-out branch. Bind the displayed route to the worktree, source ref and object ID, remote URL, destination ref, observed remote state and [[Hosting accounts#Repository account|selected account]]. Recheck that binding before sending. Allow one normal update immediately when the displayed destination and identity are complete, verified and unambiguous. If the binding changes, refresh the route and require a new action. Reject implicit multi-ref updates and forced retries.

Store the preference in LuXoGit’s local profile using the canonical checkout and push endpoint as the key. Reference the provider, instance URL and stable account ID. Leave Git’s author configuration and remote URLs untouched. When a remote changes, an account is unlinked or a credential no longer matches, invalidate pending publish choices across affected sessions. Never substitute the host default. The mockup models one remote named `origin` per checkout.

For [[Commit panel#Commit or Commit & Push|Commit & Push]], validate the staged snapshot, route and account before committing. Capture the resulting commit ID. Push only if the same worktree and branch still point to that ID and the remote destination and account still match the choice. Report the two outcomes separately. On a failed or interrupted push, keep the local commit and follow [[Recovery and interruption]] before trying Push again.

Keep fetch separate from integration. When the user opts in, follow a manual fetch of all branches on the selected remote with a fast-forward check. Pin the advertised upstream tips, verify ancestry and update inactive branches in a conditional ref transaction. Use the existing guarded fast-forward for the current checkout when Pull settings permit it. Scheduled fetches never move local branches.

For Pop, pin the stash object and verify the current selector before applying. Refresh the stash list and index even on conflict. Never reuse a merge abort for a stash operation.

## Planning a merge

The desktop client implements the read-only part of [[Drag and drop]] and [[Merge preview]]. A review belongs to one open worktree. The menu checks the selected refs, and the background reader verifies them again before and after computing the review. A changed tip requires a repository refresh. **Recheck** repeats the review against the pinned pair. No operation runner is connected.

The inspector uses the same file and patch reader for a parent comparison, a tip comparison and either side of a single merge base. Git supplies the unique commit counts and the first 100 subjects on each side. The reviewer can request more. The forecast writes into a temporary object directory and reads the checkout’s objects through Git alternates. Custom merge drivers make the forecast unavailable. Status and forecast commands disable external content filters for the duration of the read. The preview describes committed history separately from worktree warnings.

A `MergePlan` holds the repository and worktree identities, checked-out ref, destination and source IDs, relevant status observations, outcome type, comparison range, forecast and blockers. The displayed short IDs are labels. Resolve full identities before constructing arguments.

| Information needed | Candidate Git operation | Design implication |
| --- | --- | --- |
| Branch and file state | [git status](https://git-scm.com/docs/git-status) with `--porcelain=v2 --branch -z` | Parse structured records and preserve path bytes. Request no optional locks for background refresh. |
| Relationship between tips | [git merge-base](https://git-scm.com/docs/git-merge-base) ancestry checks in both directions | Distinguish an ordinary negative answer from a command failure. |
| Conflict forecast | [git merge-tree](https://git-scm.com/docs/git-merge-tree) with `--write-tree` and machine-readable output | This can write Git objects. Keep the index, working files and refs unchanged. Treat a conflict separately from a failed forecast. |
| Actual unresolved inputs | [git ls-files](https://git-scm.com/docs/git-ls-files) with `--unmerged -z` | In this merge, stages 1, 2 and 3 supply base, current and incoming where present. Preserve modes and missing stages. |
| Final review | [git diff](https://git-scm.com/docs/git-diff) with `--cached` against the pinned target | Show the entire proposed snapshot change, including auto-merges. |

Use the same Git settings and supported merge strategy for forecast and execution. If behavior depends on an unsupported driver, operation or configuration, explain the limit and offer inspection. Never assume a clean forecast guarantees the actual result.

## Repository tabs

Use the canonical repository and worktree identities to look up an existing tab. Different linked worktrees can share an object database while having separate working files, index and checked-out branches. Bind reads, writes and completion events to that identity and a session generation. Never apply a late result to whichever tab happens to be visible.

Keep the selected revision, scroll position, file and diff scope, commit message and active editor state with the tab. On return, refresh the observed Git state before enabling writes. If a paused operation or file changed elsewhere, protect the draft and follow [[Recovery and interruption]]. Closing a tab releases its views. Retain draft recovery data and surface any running operation before closing the application.

## Partial staging

Pin the worktree, path, mode and compared versions when building the [[Commit panel]] diff. For ordinary text, apply selected edits from index to disk to the index only. For unstaging, reverse the selected edits from the HEAD-to-index comparison. Use the original bytes and positions, preserving line endings and the final newline. Validate the current index and file before writing. Refresh both comparisons afterward. The same text at another position must never be treated as the selected line. See [Git’s patch selection model](https://git-scm.com/docs/git-add).

Keep unresolved index stages intact until the user approves a saved resolution. A partial selection on a saved conflict can be held as a preview until the entire path is resolved. Require the complete saved version before finishing a merge. Use whole-path actions for binary data and structural changes.

## Write boundaries

1. **Confirm one plan.** Serialize LuXoGit writes that share a repository. Re-read the checked-out branch, both tips, active operation and file state immediately before execution. An internal queue cannot exclude a terminal or another client.
2. **Constrain Git.** Pass validated arguments directly, use the pinned incoming commit, and keep paths literal. For a fast-forward request `--ff-only`. For diverged tips use `--no-ff --commit` with the previewed message. Let Git complete clean merges and pause on conflicts. Disable implicit autostash and refuse overwriting ignored files. See [git merge](https://git-scm.com/docs/git-merge).
3. **Observe again.** Refresh on success, error or interruption. If the observed state differs from the intended result, stop and show the discrepancy. Never automatically repeat a write.
4. **Protect draft edits.** Compare a saved file fingerprint with the current disk version before replacement. Validate the path, file type and expected index inputs. Stage only the approved path. Recheck for unmerged entries and compare the staged content with the reviewed result.
5. **Finish deliberately.** Verify the pending parents, message and reviewed index before committing. Respect hooks and signing settings. Refresh the actual parents, tips and status afterward. Route discrepancies to [[Recovery and interruption]].

Repository content and Git configuration can invoke local tools. Before executing repository-configured helpers, filters, hooks or merge drivers, define a trust policy and an inspection path for unfamiliar repositories. Keep file contents and command diagnostics out of automatic telemetry.

## Windows graph performance

The first desktop prototype uses egui. The [[Acceptance scenarios#Graph and inspection|G4 scenario]] exercises two histories with 100,000 commits and 2,001 refs each. Four experiments informed the implementation.

| Observation | Implementation | Evidence |
| --- | --- | --- |
| Laying out offscreen refs cost time on every scroll. Long jumps waited for a redraw after each page. | Draw visible refs and let the reader batch distant jumps. Keep selection and cancellation available while loading. | [[Large history benchmark]] |
| Copying 256 active lane IDs into each row consumed about 195 MiB. Growing a contiguous history also caused transient peaks. | Share unchanged lane lists and store history in fixed 256-row pages. | [[Wide graph benchmark]] |
| Compiling and linking OpenGL shaders added about 54 MiB of private memory on a fresh executable path. | Use precompiled Direct3D 11 shaders on Windows. Keep OpenGL available for comparison. | [[First launch memory]] |
| File-backed pages accounted for most of the remaining startup increase. Reproduced long frames spent most of their time in presentation. | Rasterize the icon at build time, shrink the release executable and pace hardware redraws to the monitor's refresh. | [[Working set and frame pacing]] |

When checking a regression, compare first and repeat launches of an empty window before loading history. Track private bytes and working set separately. For scrolling, inspect the longest intervals alongside p95 input delay. A handful of missed refreshes can leave p95 nearly unchanged.

## Prototype questions

Measure first paint, scrolling, hit testing, screen reader navigation and peak memory with the same large history on each candidate toolkit. Check selected text, complex filenames, IME input and a long conflict region. Decide the UI toolkit and minimum supported Git capabilities from those results. Record the decision in [[Decision log]].
