---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Drag and drop]]  /  [[Merge preview]]

# Rebase preview

Drag `feature/share` onto `main`. In the menu, choose **Rebase feature/share onto main…**. The dragged branch is the one that changes. The drop target supplies its new base.

![[Rebase preview.svg]]

## Read the proposed history

The solid lines show the existing tips. Dashed blue segments show the proposed replay. List candidate commits oldest first, using their original IDs. New IDs are known only after Git creates the replacement commits.

| Step | Folio example |
| --- | --- |
| Starting point | `feature/share` ends at `afef898`. Its old base is `8157287`. |
| New base | `main` stays at `d590822` with the Print button. |
| Replay 1 | Apply `33c6ccd`, which adds share targets. |
| Replay 2 | Apply `afef898`, which adds Share to the toolbar. |
| Finish | `feature/share` points to the replayed work on top of `main`. No push happens. |

## Confirm the branch that moves

If the user is still on `main`, offer **Checkout feature/share**. This switches the working branch only. Rebuild the preview and require **Start rebase** separately. If the branch is already checked out, go straight to review.

Block when the worktree is dirty, a different operation is running, the base cannot be verified or the plan has gone stale. Show a no-op if the branch already rests on the selected base. Distinguish a simple fast-forward from replacing commits. Flag commits already visible on remote-tracking refs. For the first version, keep complex histories containing merge commits in comparison mode until preserving their topology has a dedicated design.

## When a replay stops

The [[Conflict editor]] shows **Rebased so far** and **Commit being replayed**, plus the original change and editable result. In Folio’s second step the first side has Print and the second has Share. Keep both in the result. The progress header reads **Rebase · 2 of 2**.

- **Save result** closes the editor. Stage the file in the [[Commit panel]] and choose **Continue rebase** to resume the replay.
- **Skip commit…** identifies the exact patch being omitted and requires confirmation.
- **Abort rebase…** warns about resolution work that will be discarded, then asks Git to restore the branch from before the replay. If checkout happened separately, the user remains on that checked-out branch.

After completion, compare the old and new tips and show any omitted or empty commits. A normal push can be rejected after a rewrite. Offer review of the remote difference and keep forced updates outside this workflow.

> [!example] Checked in an isolated Git repository
> A two-commit replay with the Folio edits stopped on the second commit. Aborting restored the original feature tip. A second run with both buttons retained produced two replacements above the unchanged main tip.

Git’s [rebase documentation](https://git-scm.com/docs/git-rebase) explains how the two sides are assigned during replay.
