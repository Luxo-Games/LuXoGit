---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Merge preview]]  /  [[Recovery and interruption]]

# Conflict editor

Compare the two complete files side by side. **Current** is on the left and **Incoming** is on the right. **Use hunk** takes one side of a changed block. Click any highlighted line to include or remove it in **Merged file** below. Type directly in the bottom pane to change any part of the result.

![[Conflict editor.svg]]

## Try it in Folio

Open the [practice merge](../Prototype/LuXoGit.html#resolve) in a browser or choose **More → Try conflict editor…**. This example expands the toolbar into several lines so you can pick individual actions and shortcuts. It runs in memory.

1. Choose **Use hunk** above **Share** on the right. **Share** and **Copy link** replace **Print** and **Print preview** together. The shortcut below stays unchanged. One **Undo** restores both print actions.
2. Click the empty box beside **Share** on the right to add just that line. Click the checkmark beside **Print preview** on the left to remove it. The whole highlighted row is clickable. Enter or Space activates a focused line or hunk button.
3. Change `compact = false` to `compact = true` in **Merged file**. Choose the shortcut block on either side. Your manual change stays in place. If you rewrite a selected line, the text becomes your own and the source checkmark clears. Picking that source again inserts its original text alongside your edit.
4. Use **Undo** and **Redo** for typing, line choices and whole hunks. **Save result** closes the editor and opens [[Commit panel|Changes]] with the saved file selected under **Unstaged**.
5. Review the diff, choose **Stage** beside the file and check the commit message. **Finish merge** creates the simulated commit. To make another change before finishing, choose **Edit result**.

## Reading the comparison

The file rail identifies the current draft and the paths Git merged automatically. The title shows the file and the operation in progress. Use branch names throughout a two-head merge. The [[Commit panel]] owns the staged and unstaged file lists.

| View | Purpose | Folio, line 2 |
| --- | --- | --- |
| Base · `8157287` | See what both sides started with | `items = ["Open", "Save"]` |
| Current · `main` | Inspect the target branch | `items = ["Open", "Save", "Print"]` |
| Incoming · `feature/share` | Inspect the branch being merged | `items = ["Open", "Save", "Share"]` |
| Merged file · editable | Compose the exact line to keep | `items = ["Open", "Save", "Print", "Share"]` |

Keep the two read-only files aligned, including wrapped lines and gaps on one side. Scroll the pair together and the result independently. Highlight changed words within lines. Use **Base** to reveal the common ancestor on demand. A blank side must distinguish **File absent** from **Empty file**.

## Working through a file

1. **Find a conflict.** Next and Previous jump to a region across files. The highlight includes unchanged context. A counter says how many regions still need a decision.
2. **Choose or compose.** Use the button above a block to replace just that block’s source selections. **Use deletion** takes the side with no lines. Manual text and other blocks stay in the draft. To mix both sides, choose individual lines. They appear in source order, current side first. In the original [[The Folio merge|Folio example]], selecting both assignments produces two `items` keys. Choose **Combine items** to put Print and Share in one array or edit the line yourself. This shortcut is specific to the toolbar example.
3. **Review the draft.** Undo and redo apply to result edits. Compare the result against any input. **Mark reviewed** records a manual decision. Editing a reviewed range reopens it. Keep unrelated automatic merges intact.
4. **Save result.** Check for conflict markers and external edits. Write the draft to the working tree, preserving encoding, line endings and final newline where supported. If writing fails, keep the editor and draft open. On success, close the editor and focus **Stage** for that path in [[Commit panel|Changes]]. Leave the index and branch untouched.
5. **Reopen if needed.** **Edit result** restores both original inputs, the saved text and its line choices. **Back to Changes** returns without overwriting the saved file. Confirm before discarding unsaved edits.

> [!important] Two counters protect different things
> “0 regions left” means every visible region was reviewed. “0 unresolved files” means Git’s index has no unmerged entries. The first count can reach zero while a saved file still awaits staging.

## Match the active Git operation

Read the operation before assigning the panes. Keep the [[Top toolbar]] visible, with incompatible commands disabled. All actions in the last column take place in **Changes** after the editor closes.

| Operation | Input labels | After resolution |
| --- | --- | --- |
| Merge | Current branch and incoming branch | Stage the saved file, review all paths and choose **Finish merge**. |
| Squash merge | Current branch and incoming branch | Stage the result and choose **Create squash commit**. |
| [[Rebase preview]] | Rebased so far and the commit being replayed | Show the step number and **Continue rebase**. More commits may follow. |
| Cherry-pick | Destination branch and selected commit | Review the patch and **Continue cherry-pick**. |
| Stash Pop or Apply | Current files and stashed changes | Return to Changes. A conflicting Pop keeps the saved entry. |

Only show **Abort merge** for an active merge. Other operations use their own [[Recovery and interruption|recovery actions]].

## Other kinds of conflict

| Situation | Interaction |
| --- | --- |
| Both sides added a file | Label the missing base and compare both additions. Allow a new combined result. |
| One side deleted an edited file | Show the revised content beside “Deleted on …”. Require an explicit keep or delete decision with the resulting path. |
| Binary data or unsupported encoding | Show metadata and available versions. Offer export or external resolution. Never round-trip unknown bytes through the text editor. |
| Both branches renamed the same file | Show the original and both destinations together. Select the destination and contents independently. Review removals before saving. Stage the three paths together. |
| Ambiguous rename, file versus folder, symlink or submodule | Show the involved paths and modes. Offer **Copy details** for external resolution. |
| File changed in another editor | Keep the unsaved draft, pause writes and offer a disk comparison or export. See [[Recovery and interruption]]. |

## Desktop coverage

The editor opens ordinary UTF-8 text with intact inputs, including two additions without a base. If the operation has both text and binary conflicts, LuXoGit opens the first supported text file. Once the text files are saved, it offers the remaining whole-file choices.

For a two-parent merge, **Competing renames** verifies the common source in Git’s merge base and reads each complete version from the corresponding branch. Git can put identical conflict markers at both destination paths. The review checks the index and working files against Git’s `AUTO_MERGE` snapshot. **Review removals…** identifies the result, the source of its contents and both absent paths. **Cancel** preserves the files and index. After **Save result**, **Edit result** can change the choice before **Stage** resolves all three entries together. If another editor changes either destination, use **Start fresh review**. Unverified copies stay available for external resolution.

For binary files, other encodings and modify/delete, compare the named sides, size, object ID and working copy indicator. **Export version…** writes that side’s original bytes to a new file outside the checkout. **Use current** and **Use incoming** select a version. **Save result** changes the working copy. A deletion requires **Save deletion…** and **Delete file**. **Edit result** can restore the other version before staging. Staging remains a separate action in Changes.

Whole-file choices require ordinary non-executable files, up to 8 MiB per version, with verified paths and modes. If LuXoGit cannot verify the operation, source versions or file on disk, use **Copy details** to take the list of unmerged paths, modes, stages and abbreviated object IDs to another tool. Resolve externally and refresh Changes.

### Compare image versions

For PNG and JPEG conflicts, compare the **Current** and **Incoming** images, branch names and native pixel dimensions. **Fit** uses a common scale. **−** and **+** zoom both images together. Click the percentage for actual size. Each enlarged image scrolls independently.

The chooser identifies a deleted, malformed or oversized preview on its side. The other image remains visible. Previews use the same limits as the inspector, up to 4096 pixels per side, 8,388,608 pixels in total per image and a 48 MiB decoding budget. A smaller graphics limit can apply. Within the whole-file limit, each available version keeps its original bytes for export and saving even if its preview fails. A larger file requires external resolution.
