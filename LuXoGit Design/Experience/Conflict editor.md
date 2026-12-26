---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Merge preview]]  /  [[Recovery and interruption]]

# Conflict editor

One line in Folio defines the toolbar. On `main` someone appended **Print**. On `feature/share` someone appended **Share**. Choosing either line would lose an action. The editor should make it easy to keep both.

![[Conflict editor.svg]]

## Four views of one decision

The file rail groups **Unresolved**, **Draft**, **Saved** and **Staged**. A separate **Auto-merged** group keeps clean paths available for review. The title shows both the file and the number of remaining conflicts. Use branch names throughout a two-head merge.

| View | Purpose | Folio, line 2 |
| --- | --- | --- |
| Base · `8157287` | See what both sides started with | `items = ["Open", "Save"]` |
| Current · `main` | Inspect the target branch | `items = ["Open", "Save", "Print"]` |
| Incoming · `feature/share` | Inspect the branch being merged | `items = ["Open", "Save", "Share"]` |
| Result · editable | Compose the exact line to keep | `items = ["Open", "Save", "Print", "Share"]` |

Align corresponding hunks, allow independent scrolling and keep the result visible. On small screens tab between the read-only inputs above the result. Highlight changed words as well as lines. A blank side must distinguish **File absent** from **Empty file**.

## Working through a file

1. **Find a conflict.** Next and Previous jump to a region across files. The highlight includes unchanged context. A counter says how many regions still need a decision.
2. **Choose or compose.** Use Current, Incoming or Base for this region. For independent lines, offer both orders with an inline preview. For Folio, start with Current and add `"Share"` to its array. Blindly concatenating both lines would create two `items` keys.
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
