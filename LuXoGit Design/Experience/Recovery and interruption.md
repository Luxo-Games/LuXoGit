---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Conflict editor]]  /  [[Acceptance scenarios]]

# Recovery and interruption

The word **Cancel** is useful while the preview is open. It becomes misleading once Git has written files. Name the action after what the user can still change.

## Where the user stopped

| Last completed action | State to show | Available next step |
| --- | --- | --- |
| Opened a preview | No branch, index or working file changed by the gesture | Cancel or refresh |
| Started a two-head merge | Merge in progress, possibly with unmerged files | Resume review, resolve or inspect abort options |
| Edited a draft | Unsaved changes in this window | Undo, save, export or explicitly discard |
| Saved a result | The editor closed and selected the working file in Changes. The index may still be unmerged. | Review, stage or reopen via **Edit result** in the [[Commit panel]] |
| Staged a result | Index contains a resolution | Review the staged patch and any later disk edits |
| Finished a merge or fast-forward | Branch moved | Inspect the old and new tips. Offer recovery guidance. |

## If the world changed

**A terminal advanced the source.** Show the previous and current tip IDs. Disable confirmation and offer **Refresh preview**. After a merge has begun, name the pinned incoming commit even if the branch now points elsewhere.

**Another editor wrote the file.** Keep both versions accessible. Show the difference between the last loaded file and disk, plus the current draft. Offer **Export draft** and **Reload from disk** with a discard warning. Never overwrite the newer copy automatically.

**LuXoGit closed.** On normal close prompt for each unsaved draft. Save typed commit messages separately for each worktree after a short pause. Offer **Keep drafts and quit** once file edits are safe. On restart show the original branch and commit and ask before restoring or replacing text. Derive active operations from Git. Reopen a known merge using its current index and files. If the file contains saved resolutions, open those bytes without rebuilding the file from the original three versions. Unsaved file edits can be lost after a crash. Treat ambiguous external operations as inspection-only.

**A command failed or timed out.** Read the repository again before offering another action. A conflict is a resumable state. A lock, denied permission or rejected commit needs a different explanation. Show the failed step, current branch and diagnostic details. Preserve the message and staged result when a commit hook rejects the commit. Never remove lock files automatically.

## Other operations

- **Branch checkout** — After an explicit checkout, cancelling a later preview leaves that branch active. Offer **Return to previous branch** through the usual [[Checkout|checkout checks]].
- **Rebase or cherry-pick** — Reopen the active step, name the commit and offer the appropriate Continue and Abort actions. See [[Rebase preview#When a replay stops|replay conflicts]].
- **Stash conflict** — Keep the stash visible. Show the unmerged paths and remaining edits. Avoid offering a merge abort or a second Pop. The saved entry can be dropped explicitly after review.
- **Interrupted push or pull** — Read the local state and check the remote before retrying. A fetch can have succeeded even when integration failed.

## Abort an active merge

1. Confirm this is the same in-progress merge, started from a known clean state. List files edited since it began, including staged resolutions. If the state is uncertain, provide inspection and export first.
2. Explain that abort attempts to restore the pre-merge state and may discard work made during resolution. Offer **Keep resolving**, **Export work** and a separate **Abort merge** confirmation.
3. Ask Git to abort. Refresh the operation, branch, index and working tree. Report what actually remains. If restoration fails, keep the recovery view open with the error and file list.

A completed merge or fast-forward has no active merge to abort. Show the prior tip and a comparison. A future **Revert merge** flow must name the parent to retain and preview a new commit. Avoid offering a universal Undo that silently rewrites shared history.

See Git’s [merge and abort behavior](https://git-scm.com/docs/git-merge) and [[Rust architecture#Write boundaries|the write boundaries]].
