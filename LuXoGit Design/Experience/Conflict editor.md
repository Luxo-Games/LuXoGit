---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Merge preview]]  /  [[Recovery and interruption]]

# Conflict editor

Compare the two complete files side by side. **Current** is on the left and **Incoming** is on the right. Click any highlighted line to include or remove it in **Merged file** below. Type directly in the bottom pane to change any part of the result.

![[Conflict editor.svg]]

## Try it in Folio

Open the [practice merge](../Prototype/LuXoGit.html#resolve) in a browser or choose **More → Try conflict editor…**. This example expands the toolbar into several lines so you can pick individual actions and shortcuts. It runs in memory.

1. The draft starts with the current file. Click the **+** beside **Share** on the right to add it. Click the checkmark beside **Print preview** on the left to remove that line. The whole highlighted row is clickable. Enter or Space does the same on a focused line.
2. Change `compact = false` to `compact = true` in **Merged file**. Toggle either shortcut above. Your manual change stays in place. If you rewrite a selected line, the text becomes your own and the source checkmark clears. Picking that source again inserts its original text alongside your edit.
3. Use **Undo** and **Redo** for both typing and line choices. Select **Save result → Stage resolution → Finish merge** to inspect the simulated commit. A later edit requires a fresh save and stage.

## Reading the comparison

The file rail groups **Unresolved**, **Draft**, **Saved** and **Staged**. A separate **Auto-merged** group keeps clean paths available for review. The title shows both the file and the number of remaining conflicts. Use branch names throughout a two-head merge.

| View | Purpose | Folio, line 2 |
| --- | --- | --- |
| Base · `8157287` | See what both sides started with | `items = ["Open", "Save"]` |
| Current · `main` | Inspect the target branch | `items = ["Open", "Save", "Print"]` |
| Incoming · `feature/share` | Inspect the branch being merged | `items = ["Open", "Save", "Share"]` |
| Merged file · editable | Compose the exact line to keep | `items = ["Open", "Save", "Print", "Share"]` |

Keep the two read-only files aligned, including wrapped lines and gaps on one side. Scroll the pair together and the result independently. Highlight changed words within lines. Use **Base** to reveal the common ancestor on demand. A blank side must distinguish **File absent** from **Empty file**.

## Working through a file

1. **Find a conflict.** Next and Previous jump to a region across files. The highlight includes unchanged context. A counter says how many regions still need a decision.
2. **Choose or compose.** Keep shared lines once. Within a changed block, insert selected lines in source order, current side first. In the original [[The Folio merge|Folio example]], selecting both assignments produces two `items` keys. Choose **Combine items** to put Print and Share in one array or edit the line yourself. This shortcut is specific to the toolbar example.
3. **Review the draft.** Undo and redo apply to result edits. Compare the result against any input. **Mark reviewed** records a manual decision. Editing a reviewed range reopens it. Keep unrelated automatic merges intact.
4. **Save result.** Recheck the file on disk. Save the draft to the working tree only after explicit action. Retain the original encoding, line endings and final newline where supported. Warn on possible leftover conflict markers. A literal marker in a test fixture needs explicit review.
5. **Stage resolution.** Require reviewed regions and a saved, unchanged file. Stage that path and re-read the index. Only move it to **Staged** when there are no unmerged entries for that path. If disk changes after staging, show the unstaged difference.
6. **Review staged result.** Show every staged path, including auto-merges. Offer the final commit step in [[Merge preview#After confirmation|the merge flow]] once the full index is resolved.

> [!important] Two counters protect different things
> “0 regions left” means every visible region was reviewed. “0 unresolved files” means Git’s index has no unmerged entries. The first count can reach zero while a saved file still awaits staging.

## Match the active Git operation

Read the operation before assigning the panes or offering the next step. Keep the [[Top toolbar]] visible, with incompatible commands disabled.

| Operation | Input labels | After resolution |
| --- | --- | --- |
| Merge | Current branch and incoming branch | Review all staged changes and create the merge commit. |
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
| Competing renames, file versus folder, symlink or submodule | Show the involved paths and modes. Explain the issue and offer external resolution until a dedicated workflow is tested. |
| File changed in another editor | Keep the unsaved draft, pause writes and offer a disk comparison or export. See [[Recovery and interruption]]. |

The first editor milestone covers ordinary UTF-8 text with intact inputs. Other conflict types must be recognized and safely handed off before enabling writes for those cases.
