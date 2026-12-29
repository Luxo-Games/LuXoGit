---
tags:
  - luxogit/experience
  - design
---
[[Start Here]]  /  [[History and files]]  /  [[Visual identity]]

# Workspace layouts

Open a repository to see its branches and history. Select a commit to see what changed. Select a file to read its diff.

## Try the mockup

Open [LuXoGit.html](../Prototype/LuXoGit.html) in a browser. Folio starts with three sample changes and one staged file. Click [[Commit panel#Working Changes|Working Changes]] in the graph to prepare a commit. This offline mockup simulates Git actions and never reads or changes a repository.

For the merge walkthrough, [start with a clean Folio checkout](../Prototype/LuXoGit.html#history). To follow the full preview sequence on a real repository, enable **Settings → Merges → Always preview merges**. See [[Desktop parity]] for the differences between the walkthrough and the desktop client.

1. Drag **feature/share** onto the **main** label in history or the sidebar. Choose **Merge feature/share into main…**. Dropping on the commit subject instead compares the two snapshots.
2. Check the two incoming commits and three changed files. Choose **Start merge**. Select the incoming line and choose **Combine items** in the [[Conflict editor]]. **Save result** closes the editor and takes you to Changes.
3. In the [[Commit panel]], review the toolbar diff. Choose **Stage** next to the file, check the message and select **Finish merge**. Inspect the new commit’s two parents and combined toolbar diff.
4. Use **More (⋯) → Reset sample repository** to start again. Repeat the drop and choose **Rebase**. This time the preview asks to check out `feature/share` before replaying its two commits on `main`.
5. Double-click a branch to check it out, or right-click a commit to see the actions for that revision. For keyboard access, focus a branch, press **Shift+F10** and choose **Branch actions with…**.

The sample resets on reload. The standalone preview keeps graph preferences in browser storage when available. The file contents, conflict choices and remote responses are illustrative. See [[The Folio merge]] for the corresponding Git exercise.

## Repository tabs

The strip above the [[Top toolbar]] shows one tab for each open repository. The active tab has a teal edge. An amber dot marks local changes and a diamond marks a paused operation. Hover or focus the tab to read the status. The toolbar acts on the active repository and its checked-out branch.

- **Switch** by clicking a tab. With a tab focused, use Left and Right to cycle or Home and End to jump to the first or last tab. The selected tab stays visible as the strip narrows.
- **Reorder** by dragging a tab left or right. Neighboring tabs move aside to show where it will land. Hold at an edge to scroll. Release in the strip to keep the new order, or press Escape or drop outside to cancel. **Shift+Left** and **Shift+Right** move a focused tab one place. Moving an inactive tab keeps the current repository active.
- **Open or clone** with **+**. The prototype starts with Folio and Atlas and also offers Lumen and Orbit. Choose a repository name for quick access or use the [[Workspace layouts#Open or clone a repository|two repository actions]].
- **Close** with **×**, a middle click or Delete on a focused tab. Closing the active tab selects its neighbor. Closing the last one opens the repository chooser. Closing a tab must never abort a merge, discard a draft or change a branch. Reopen a closed sample with **+** to resume it until the mockup reloads.

Try [partial staging in Folio](../Prototype/LuXoGit.html#stage). Stage one line, enter a summary and switch to Atlas. Check out `feature/pins` there and return to Folio. The selected file, its two diffs and the summary are still in place. A draft in the [[Conflict editor]] also retains its text, line choices and undo history.

Keep the checked-out branch, selected commit, history position, Tree or List choice, [[History and files#File viewer|open file and draft]], [[Commit panel]] and pending operation independent per worktree. Share graph columns, date format, curves, stash line preferences, row height and lane spacing across tabs.

## Resume a desktop session

Leave tabs open when quitting the desktop client. LuXoGit opens the active worktree first and restores the others in their previous order. Each tab returns to its history selection or Working Changes. The window remembers its size and whether it was maximized. Passing a folder at launch focuses its tab or adds it to the saved workspace.

LuXoGit reads the branch, index and working files from each checkout. A branch switch made outside LuXoGit stays in effect. Missing worktrees are listed and skipped. Closing every tab before quitting returns you to the chooser on launch. **Ctrl+Shift+T** reopens the most recently closed worktree. The last five closed tabs survive a restart, along with their navigation state. See [[Recovery and interruption]] for unsaved drafts.

## Open or clone a repository

Choose **+** beside the repository tabs. Both actions are also available when you close the last tab.

- **Open repository…** uses a Git folder you already have. Select the folder and choose **Open**. If the same worktree is already open, **Switch to tab** takes you there with its draft intact.
- **Clone repository…** opens on **URL**. Paste an HTTPS or SSH address, or browse projects through [[Hosting accounts|GitHub, GitLab.com or self-hosted GitLab]]. Check the suggested folder name and full destination, then select **Clone & open**. A successful clone opens in its own tab. If the folder already exists, open it or choose another name.

![[Clone repository.png]]

Try any of these addresses in the [clone dialog](../Prototype/LuXoGit.html#clone). You can clone by URL without linking a hosting account. Leave passwords and tokens out of the address.

- `https://git.example/studio/Beacon.git`
- `git@git.example:studio/Beacon.git`
- `ssh://git@git.example:2222/studio/Beacon.git`

## Clone location

Set **Settings → Cloning → Default parent folder** and choose **Save default**. The mockup starts with `C:/Projects`. Change it to `D:/Dev Projects` to try the example above. Changing this setting leaves existing checkouts in place.

In the clone dialog, edit **Parent folder** for this clone only. Type an absolute path or choose a suggested location. **Local folder name** follows the repository name until you edit it. The full path updates beneath both fields. The same controls apply to URLs and every [[Hosting accounts|linked account]].

1. Clone Beacon into `D:/Dev Projects/Beacon`. The sample tab starts on `main`, tracking `origin/main`. Hover over **origin** under Remotes to check the address.
2. Clone again with `C:/Personal` as the parent. The tabs now read **Beacon · Dev Projects** and **Beacon · Personal**. Hover over a tab to check its full path. Each checkout has its own history selection and changes.
3. Close either tab. Choose **+ → Open repository…** and select its full path to resume. Trying to clone into an existing checkout prompts you to open it or choose another destination.

The preview accepts drive paths, network shares and absolute Unix paths. All paths, account links and clones last only for this session. The desktop client should offer a native directory picker, remember the default across launches, check permissions and show progress with cancellation. Leave the current tab open on errors. See the [[Delivery plan]].

## Browse history

![[Browse history.svg]]

The default **Compact** view fits 24 commits beside the sidebar at this window size. Change the spacing under [[Workspace layouts#Commit row height|Layout → Commit row height]]. **Find** opens search on demand. **All branches** changes the scope of the graph.

- Single-click a branch to locate its tip and show its files. Double-click the label to [[Checkout|check it out]]. Right-click a commit for checkout options.
- The **Date** column defaults to [[Graph columns#Hybrid dates|Hybrid]]. It uses relative time for seven days, then `dd.mm.yyyy HH:mm`.
- The **Author** column pairs a portrait with a name. Open **Layout → [[Graph columns]]** or right-click a heading to reorder, resize or hide columns.
- The [[Branch indicators|laptop and owner avatar]] sit beside branch names. Drop one label onto another to open the [[Drag and drop|branch actions menu]].
- Keep Fetch, Pull, Push, Stash and Pop in one row. The [[Top toolbar|More menu]] holds branch commands. Show progress or a problem only while it needs attention.

## Lane spacing

**Layout → Lane spacing** changes the horizontal distance between the centers of neighboring lanes. Drag the slider or enter a whole number. The prototype starts at **29 px**, matching the full desktop mockup, and offers **14–56 px**. Select **Default · 29 px** to restore the original spacing.

Follow the fork at **Merge shortcut guide** as you move the slider. The main lane stays anchored. At 40 px the next two lanes sit 40 and 80 px from the first. The same spacing applies to [[Workspace layouts#Graph curves|both curve styles]]. Row height, selected commit, parent relationships and branch targets stay intact. The subject column takes the remaining width.

## Graph curves

**Rounded 90° is the default.** Open **Layout → Graph curves** to change how the lines connect commits across lanes.

- **Rounded 90°** follows the lane vertically, turns across the gap between rows, then bends into the next lane. The corners get smaller in dense rows. See [[Workspace layouts#Browse history|Browse history]] above.
- **S-shaped Bézier** follows a continuous curve between lanes, as shown below.

![[Graph curves.svg]]

Follow the blue line from **Add share targets** to **Merge shortcut guide** in both views. The two commits stay in place as the line changes shape. The same rule applies to the teal and lime lanes that meet at **Parse heading levels**.

Use the arrow keys to preview a style and Enter to keep it, or click a style directly. Escape restores the previous style. Save the choice across repositories and layouts. Keep the current row height, scroll position, selection, column settings and branch drop targets in place.

## Stash lines

Each stash has a separate dotted line by default. Turn on **Layout → Share stash lines by commit** to stack icons for stashes with the same base on a single line. **Apply** saves this choice across repositories. **Cancel** or Escape restores the previous view.

Every stash keeps its own row and opens its own files. With a clean working tree, stashes based on the checked-out commit share the first lane. When you edit a file, **Working Changes** takes the first lane and the stacked icons move together.

## Beside the graph

![[Full workspace.svg]]

With the sidebar and inspector open, the full workspace shows 24 compact rows, rounded turns and all four default data columns. Select `feature/share` to inspect Leo Rossi’s commit, then choose `config/toolbar.toml` to see where he added **Share**. The green checkmark stays on `main`.

[[Full workspace.svg|Open the clean layout]]　·　[[Full workspace 2x.png|See the graph with local edits]]

### Narrower window

![[History.svg]]

At this width the repository sidebar folds into an icon strip to leave room for the graph. The inspector shows the selected commit ID, `afef898`, so the narrow graph can omit that column and keep the author visible. The graph still shows 24 rows. The selected commit stays in the same vertical position.

Choose **Expand files** to give the paths and diff the entire workspace. Close details to recover the previous sidebar width and graph position.

## Below the graph

![[History below.svg]]

Choose **Layout → Below** for a wide diff. At the same 24 px spacing, 12 commits fit above the diff. Drag the divider to adjust how much history remains visible.

This example also switches to the [[File list|flat file list]]. The twelve visible commits are all under seven days old, so Hybrid shows relative dates throughout. Both curve styles work in either split. Moving the inspector preserves the date format, file view, selection, filter, diff line and keyboard focus.

## Commit row height

Open **Layout → Commit row height**. Choose a preset or enter a whole number from **20 to 56 px**. Dragging the slider previews the spacing on the graph. Use the arrow keys to adjust it by one pixel. The count shows how many complete rows fit in the current pane.

![[Commit row height.svg]]

| Setting | Height | Full graph · 576 px | Above diff · 288 px |
| --- | ---: | ---: | ---: |
| Dense | 20 px | 28 | 14 |
| Compact · default | 24 px | 24 | 12 |
| Comfortable | 32 px | 18 | 9 |
| Custom example | 27 px | 21 | 10 |

**Apply** saves one preference across repositories and layouts. **Cancel** or Escape restores the previous spacing and scroll position. Choose Compact to return to the default. Changing the height affects only commit rows. The sidebar, file list, diff and menu targets keep their size.

Keep the selected commit in place where possible. If there is no visible selection, anchor the first visible commit. Preserve the lane order, branch names and selection. Large text may require taller rows. Show the effective height if it exceeds the requested value.

The extra rows below `origin/stable` are sample commits added to show the effect of row spacing. The [[The Folio merge|Folio example]] describes the Git operations tested separately.

## What stays in place

- **Layout** sits between Find and More. Choose **Beside**, **Below** or **Hide details** and toggle the sidebar independently. Remember the preferred split, sidebar state and pane sizes per repository.
- **Small windows** fold the sidebar first, then hide optional columns. If neither split leaves a readable diff, open details in a drawer. Escape returns focus to the selected commit.
- **Working Changes** opens the [[Commit panel]] on the right. Keep the graph visible while staging files or writing the message. Selecting a file opens its diff in the center. **Save result** closes the [[Conflict editor]] and selects the saved file directly. Restore the saved graph arrangement when returning to History.

## Layout references

[GitKraken’s interface guide](https://help.gitkraken.com/gitkraken-desktop/interface/) inspired the branch navigation, right-hand inspector and shared staging and commit panel. [SourceGit](https://github.com/sourcegit-org/sourcegit) inspired the compact history and lower review pane. Both arrangements use LuXoGit’s [[Visual identity|cup and branch colors]].
