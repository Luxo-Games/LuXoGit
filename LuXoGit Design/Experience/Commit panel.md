---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Workspace layouts]]  /  [[Conflict editor]]

# Commit panel

## Working Changes

In the [Folio mockup](../Prototype/LuXoGit.html), select **Working Changes** at the top of history. The commit panel opens on the right, with the graph still visible and no file selected. **Changes** in the sidebar opens the same panel. Narrow windows stack the panel below the graph.

![[Working Changes.png]]

The row shows **3 files · 1 staged**. Drag `toolbar.css` to **Staged** and the count changes to **3 files · 2 staged**. You can enter a summary and commit directly from this view.

Select `toolbar.rs` to replace the graph with its diff. Choose **← Graph** or press **Escape** to bring the graph back alongside the panel. Another **Escape** or **×** closes the panel. Selecting a commit returns to its inspector. The commit message and staged selections survive these transitions.

Double-click an **Unstaged** file to edit the full working copy in the [[History and files#File viewer|file viewer]]. Double-click **Staged** to inspect the exact contents prepared for the commit.

## Correct a file or commit in the desktop app

In **Unstaged**, right-click a file in Tree or List and choose **Discard changes…**. Use **Ctrl-click** to toggle individual files or **Shift-click** to select a range. Right-clicking outside the selection targets only that file. Review the paths to restore from the index and the untracked files to delete. Permanent deletion requires an extra checkbox. **Cancel** leaves every file untouched.

To keep some unstaged edits, open the diff and choose **File → Discard hunks or lines…**. Both methods preserve staged changes. The **File** menu also lets you review a rule before adding it to `.gitignore`. For an already tracked path, **Stop tracking** stages its removal while leaving the file on disk.

Open **Changes → Actions** to amend the tip or undo a clean, unpublished single-parent commit. Undo returns the patch to Staged and the message to the composer. Publication checks use the remote-tracking refs available locally. Fetch first if a branch may have been published elsewhere.

Right-click a graph commit to revert it in a new commit or reset the current branch. Choose which parent to keep when reverting a merge. Soft reset preserves the index and files. Mixed also resets the index. Hard can destroy saved edits, so check the affected paths and obstructions before confirming.

## Commit or Commit & Push

The arrow beside **Commit** lets you choose an action for this draft. Choosing an item changes the button. Click the main part of the button to run it. You can inspect the options before typing a summary. The action requires a summary and at least one staged change.

![[Commit and push.png]]

- **Commit** is the default. Record the staged snapshot on the current checkout and leave the remote untouched.
- **Commit & Push** shows the checked-out branch, the complete [[Top toolbar#Push destination|push destination]] and the [[Hosting accounts#Repository account|repository account]] in both the menu and the button. In the example above, Folio publishes `main → origin/main` as `@sam-work`. Unstaged edits stay local.

With no upstream, select the remote branch and choose **Use destination** before committing. Cancelling leaves the draft unchanged. A successful first push sets the upstream. On a detached checkout, create or check out a branch to enable **Commit & Push**.

Switching tabs preserves the choice for that draft. A new commit, a branch change or a change to the selected push account resets the button to **Commit**. Changing or unlinking an account preserves the message and staged files. [Try switching accounts](../Prototype/LuXoGit.html#push) with a prepared draft. Merge, rebase and cherry-pick keep their existing completion actions.

If the commit fails, stop before pushing. If the push fails, show the local commit ID and the rejected destination. Review the remote changes and retry with **Push**. The local commit already exists.

## Stage a file, hunk or line

Open the [partial staging example](../Prototype/LuXoGit.html#stage) or choose **More → Try partial staging…**. The first file contains two changes to the toolbar and its shortcuts. The documentation is already staged.

- **Folder** — In the desktop app’s Tree view, choose **Stage folder** or **Unstage folder** to move the changes counted beside the folder, including those in collapsed subfolders. Click the folder name to expand or collapse it. Clear the path filter and save any conflict resolutions in the folder first.
- **File** — Drag a filename into the opposite group. Drop anywhere inside the highlighted group, including an empty list. **Stage** and **Unstage** beside the filename do the same job. A whole-file action moves every remaining change in that direction.
- **Hunk** — Choose **Stage hunk** in the header above a group of changes. In the staged diff, **Unstage hunk** returns that group to the working copy.
- **Line** — Click a green addition or red removal. Enter or Space works on a focused line. The two halves of a replacement are independent. If you stage the addition alone, the original line remains in the staged version.

Try clicking the added Print line. The file now appears in both lists with a **Partial** label. Select the **Staged** copy to compare the last commit with the index. Select the **Unstaged** copy to compare the index with the working copy. A regular **Commit** records only the staged snapshot. Other edits stay available for the next commit.

![[Partial staging.png]]

In this example, Print is already staged. The first hunk still contains the removal of Export and the addition of Share. The second hunk contains both keyboard shortcuts. Switching [[Workspace layouts#Repository tabs|repository tabs]] preserves these choices.

Context lines stay read-only. Keep the diff near the edited hunk and switch groups when the last change leaves the selected side. If the underlying comparison changes elsewhere, refresh the diff before applying a selection.

## Finish the Folio merge

![[Commit panel.png]]

1. In [[The Folio merge]], **Save result** closes the editor. The diff shows how the saved toolbar differs from the current branch. The label **✓ Saved** means the file is on disk. Git still has an unresolved index entry.
2. Drag `config/toolbar.toml` into **Staged** or select **Stage**. Verify that it joins `src/share.rs` and `src/targets.rs`. Git merged those two files automatically. Select any file to inspect its diff. Switch between Tree and [[File list|List]] without changing the selection.
3. Review the target `main`, parents `d590822` and `afef898`, summary and optional description. **Finish merge** becomes available when all merge files are staged, the index is resolved and the summary has text. The branch advances only after the commit succeeds.

## Reconsider a choice

**Edit result** reopens the [[Conflict editor]] with the saved draft and original inputs. Saving different text requires staging that version again. Keep the commit message and the staging state of other paths. If the user leaves the saved content unchanged, preserve its staging state too.

**Unstage** moves a file back for review. Resolve and save an unmerged path before choosing lines. A saved result can be reviewed in parts, but **Finish merge** requires the complete resolution. When a file changes outside LuXoGit after staging, keep its staged snapshot visible and show the newer working copy separately. Recheck the index and file before staging or finishing. See [[Recovery and interruption]].

**History** lets the user inspect commits without losing the pending operation. Return to **Changes** to continue. Confirm before discarding saved work with **Abort merge**. After a rejected commit keep the staged files, message and diagnostic together.

## Use the same panel for other work

| Context | Final action |
| --- | --- |
| Ordinary edits | **Commit** records staged changes locally. **Commit & Push** then publishes the branch to the displayed destination. |
| Merge paused by a conflict | **Finish merge** creates the reviewed merge commit. A clean merge skips this panel. See [[Merge preview]]. |
| Squash merge | **Create squash commit** records the combined changes with one parent. |
| [[Rebase preview]] or cherry-pick | **Continue rebase** or **Continue cherry-pick** resumes the active operation. Another conflict can follow. |

Try a regular commit in the mockup with **Pop → Pop stash → Changes**. All files and commits in the mockup are simulated. Reloading resets the sample.
