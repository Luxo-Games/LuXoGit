---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Drag and drop]]  /  [[The Folio merge]]

# History and files

Select a commit to inspect one change. Right-click it for [[Checkout|checkout options]]. Drag a branch label onto another and choose **Merge** to inspect what the whole branch would bring in. Those two selections can have different file lists.

![[History.svg]]

## A stable place to read

When local edits exist, an amber **Working Changes** row comes first in history. A dashed line runs down the left lane from the plus sign to the checked-out commit, even when other branches have newer commits. Select the row or focus it and press **Enter** to open the [[Commit panel#Working Changes|commit panel]] beside the graph.

Count each changed path once. A partially staged path contributes one file to the total and one to the staged count. After a partial commit the row stays first and its line follows the new tip. It disappears when the index and working tree are clean.

A thin solid line connects each purple **stash@{n}** label to its tray icon. Follow the purple dotted line to the commit it was based on. By default each stash uses a separate line. With a clean working tree, the newest stash based on the checked-out commit uses the first lane. Its dots run straight down to that commit. Local edits return the first lane to **Working Changes**. Turn on [[Workspace layouts#Stash lines|Share stash lines by commit]] to stack icons for stashes with the same base. **All branches** places stashes by save time. Filtering to one branch shows only stashes based on its history, just above the corresponding commits. Select a stash to review its files before applying, popping or deleting it.

Open in [[Workspace layouts#Browse history|History]] with the full graph beside the sidebar. Selecting a commit opens the inspector on the right. It lists changed files until you choose one to read. The [[Workspace layouts#Below the graph|bottom inspector]] gives the diff more width. Closing details returns focus to the same commit.

Use **Layout → [[Workspace layouts#Commit row height|Commit row height]]** to adjust the graph. Keep subjects on a single line. Align the branch label and commit subject with the center of the node. The branch target extends through the height of its row, with no overlap into the next row. Use the full row highlight for selection without changing its height.

> [!tip] Two ways to browse changed files
> Choose **Tree** to explore folders or **List** for a [[File list|sortable list of paths]]. **Expand files** gives either layout the whole workspace. Switching layouts preserves the selected path, filters and diff position.

- **Branch label** — A pill attached to a tip. Single-click to select, double-click to check out, or drag to a second label to choose a branch action. The checked-out branch has a distinct ring and the same checkmark as in the sidebar. A selected row has a tinted background.
- **Commit** — A dot connected to each parent. Use a hollow dot where two parent lines meet. Keep subjects aligned. The default [[Graph columns|column layout]] pairs each subject with the author’s avatar and name, short ID and date. Use [[Graph columns#Date format|Date ▾]] for relative or exact dates. The default [[Graph columns#Hybrid dates|Hybrid]] mode switches to `dd.mm.yyyy HH:mm` when a commit reaches seven days old. Choose [[Graph columns#Custom date and time|Customize…]] to change the pattern. Details show the selected ID, author, exact timestamp and parents, with the full ID available to copy.
- **Lanes** — Start the checked-out line at the left. Continue along first parents. Allocate another lane for a second parent and reuse its space only after the join. Connect lanes with **Rounded 90°** turns by default. Choose **S-shaped Bézier** under [[Workspace layouts#Graph curves|Layout → Graph curves]]. Keep a line running to the edge of a history page when its parent is still loading.
- **Branch crowding** — Show one label and a **+N** button when several branches share a commit. Keep the checked-out branch visible. Open **+N** to list all refs at that commit. Click a local branch once to check it out. Right-click a name or press **Shift+F10** to open its actions without switching.

Use cup green for the checked-out line, rim blue for the incoming line and leaf lime for another lane. Follow the [[Visual identity|cup palette]] across the preview and conflict editor. Pair each color with text, a symbol or a line style. Keep a separate focus outline. When motion is reduced, update the graph in place without animated transitions.

## Explore a revision in the desktop app

Select a commit and choose **Browse** in the inspector. **Snapshot** includes unchanged paths. Open **File history** to follow a path across detected renames, then choose a revision. **Blame** links lines to their last modifying commits. **Patch** uses the first parent. Choose **Back** to return to the previous file and revision without switching the checkout.

Supported PNG and JPEG pairs share a zoom control. Each image must fit within 12 MiB, 4096 pixels per side and 8,388,608 pixels in total. Some graphics devices have a lower limit. Other binary files and images beyond the preview limits keep their metadata view.

Open **Find → Filters** to combine UTC dates, a path and case-sensitive text in added or removed lines. **Find → Reflog** lists local HEAD movements for this worktree. Check the original ID before creating a recovery branch. The current checkout stays put.

## File viewer

Single-click a file for its diff. **Double-click the filename** or press **Enter** to read the entire file over the graph. This works in Tree, List and expanded files. The sidebar and inspector stay available. Close with **×** or **Escape** to reveal the same commit and scroll position.

In the desktop client, click another path to switch files while the viewer stays open. If you have unsaved edits, choose **Save and switch**, **Discard edits** or **Keep editing**. Green lines mark additions and red marks show where lines were removed. Choose **Diff** to read the selected Git comparison, then **Full file** to return to the text. Unsaved edits stay in the editor. Drag to select text in a diff and press **Ctrl+C** to copy it.

Try [Folio](../Prototype/LuXoGit.html). Double-click `toolbar.toml` in the right pane. Commit `afef898` contains **Share**. Choose **Edit working copy** and the header switches to `main`, where the file contains **Print**. The selected commit stays intact. If the file is absent on the current branch, **Create working copy** starts a draft from the selected version.

| Opened from | File shown | How to edit |
| --- | --- | --- |
| History | Snapshot at the selected commit | Choose **Edit working copy** on the checked-out branch. |
| Staged | Snapshot in the index, including partial selections | Choose **Edit working copy** to see the file with all local edits. |
| Unstaged | Current working copy | Start typing directly. |
| Unresolved conflict | Both inputs and the editable result | Use the [[Conflict editor]] to save the result. |

![[File viewer.png]]

In the [partial staging example](../Prototype/LuXoGit.html#stage), the green marks beside lines 4 and 12 show two unsaved edits to the Print label. The staged version still contains the original label.

**Save** or **Ctrl+S** (**Cmd+S** on macOS) updates only the working copy. Review the new diff in the [[Commit panel]]. Previously staged lines stay staged. If you close a file with unsaved edits, choose **Keep editing**, **Discard edits** or **Save and close**. Switching [[Workspace layouts#Repository tabs|repository tabs]] preserves the draft. Reloading the browser resets all sample files and drafts.

## Reading the author column

**Leo Rossi** appears beside “Show Share in the toolbar” and in its inspector. The portrait follows the author even when several people commit to the same branch. **AP** shows how Alex Park appears without a cached image. Open [[Graph columns]] to change the author display or move this column next to the lanes.

## Local and remote tips

The [[Branch indicators|laptop and owner avatar]] identify the two kinds of branch. In Folio, `main` has both icons because it matches `origin/main`. The laptop on `feature/share` marks a local branch. The book avatar on `origin/stable` stands for the example repository owner. When tracked tips separate, each icon follows its own commit.

## The inspector always names its comparison

| Selection | Inspector heading | Show changes between |
| --- | --- | --- |
| Ordinary commit | Commit ID and parent ID | Parent and selected commit |
| First commit | Initial files | Empty tree and selected commit |
| Merge commit | Compared with parent 1 | Selected parent and merge result. Offer the other parents by ID. |
| Two commits | Compare A → B | The two snapshots in the displayed order. Allow Swap. |
| Local changes | Working tree | HEAD and index for Staged, index and disk for Unstaged. List untracked files separately. |

Show folder counts when a directory contains multiple changes. Collapse single-child folders while preserving the full path in the accessible name. Use A, M, D and R for added, modified, deleted and renamed entries. Give the full status on focus and hover, in the accessible name and in the expanded list. Show both names for a rename. Keep the tree usable while a large diff loads. Binary files show size and type.

In Folio, selecting `afef898` shows **two files**. The [[Merge preview|branch preview]] also includes `src/targets.rs` from an earlier commit. The heading and comparison IDs change when that happens.

## Navigation and unusual states

- **Up / Down** selects rows. **Right** enters the inspector. **Left** returns to the graph. **Enter** opens details and **Escape** closes the current overlay. All controls also participate in normal focus traversal.
- **Find** jumps to a matching subject, ID or ref in context. Keep connecting rows visible. Clicking a parent ID follows that edge. **Back** restores the previous selection and scroll position.
- An empty repository shows its path and “No commits yet.” With a detached HEAD, pin the commit and explain why dropping onto it cannot update a branch.
- If a refresh removes the selected commit from view, retain its ID in a notice and offer **Find commit** or **Go to HEAD**. Avoid quietly choosing a different revision.

See [[Acceptance scenarios#Graph and inspection|graph checks]] for the cases that tend to break lane continuity.
