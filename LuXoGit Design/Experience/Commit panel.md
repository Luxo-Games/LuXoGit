---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Workspace layouts]]  /  [[Conflict editor]]

# Commit panel

Open **Changes** from the sidebar to prepare a commit. Saving a conflict result returns to this same workspace with the saved file selected. The diff fills the center. The right panel holds **Unstaged**, **Staged**, the commit message and the final action. Narrow windows put the panel below the diff.

![[Commit panel.png]]

## Finish the Folio merge

1. In [[The Folio merge]], **Save result** closes the editor. The diff shows how the saved toolbar differs from the current branch. The label **✓ Saved** means the file is on disk. Git still has an unresolved index entry.
2. Select **Stage** beside `config/toolbar.toml`. Verify that it joins `src/share.rs` and `src/targets.rs` under **Staged**. Git merged those two files automatically. Select any file to inspect its diff. Switch between Tree and [[File list|List]] without changing the selection.
3. Review the target `main`, parents `d590822` and `afef898`, summary and optional description. **Finish merge** becomes available when all merge files are staged, the index is resolved and the summary has text. The branch advances only after the commit succeeds.

## Reconsider a choice

**Edit result** reopens the [[Conflict editor]] with the saved draft and original inputs. Saving different text requires staging that version again. Keep the commit message and the staging state of other paths. If the user leaves the saved content unchanged, preserve its staging state too.

**Unstage** moves a file back for review. For a merge, show which files still need staging. When a file changes outside LuXoGit after staging, keep its staged snapshot visible and show the newer working copy separately. Recheck the index and file before staging or finishing. See [[Recovery and interruption]].

**History** lets the user inspect commits without losing the pending operation. Return to **Changes** to continue. Confirm before discarding saved work with **Abort merge**. After a rejected commit keep the staged files, message and diagnostic together.

## Use the same panel for other work

| Context | Final action |
| --- | --- |
| Ordinary edits | **Commit** records only staged files. Other edits stay in the working tree. |
| Two-parent merge | **Finish merge** creates the reviewed merge commit. |
| Squash merge | **Create squash commit** records the combined changes with one parent. |
| [[Rebase preview]] or cherry-pick | **Continue rebase** or **Continue cherry-pick** resumes the active operation. Another conflict can follow. |

Try a regular commit in the mockup with **Pop → Pop stash → Changes**. All files and commits in the mockup are simulated. Reloading resets the sample.
