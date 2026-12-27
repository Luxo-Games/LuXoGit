---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Drag and drop]]  /  [[Conflict editor]]

# Merge preview

Drop one branch on another and choose **Merge** from the [[Drag and drop|context menu]], or choose **More → Merge…** on the [[Top toolbar]]. Both paths show which branch moves, what files may change and whether a new commit will be created.

In the desktop client, the named **Merge** action also confirms a verified clean merge into the checked-out target. Hold **Shift** when choosing it to preview once, or enable **Settings → Merges → Always preview merges**. Conflicts, an uncertain forecast, a blocked checkout or another active branch still lead to review. This updates the clean example in the offline walkthrough. See D38 in [[Decision log]].

![[Merge preview.svg]]

## Read the direction first

Use **Merge feature/share into main** as the title. Pin the source, destination and both short IDs. Spell out that `feature/share` stays where it is. Show the unique commits on each side and a small drawing of the expected history. Use a dashed line for the proposed result.

If another worktree has the destination checked out, show its path and offer **Review in main’s worktree**. Open or focus that tab and move the preview there. Verify the worktree and branch again, keep both reviewed commit IDs and check for local changes in the destination. Leave the source checkout and its edits in place. If the worktree has switched branches or disappeared, keep the original preview open.

If the destination is free, offer **Checkout main** and rebuild the preview after the explicit switch. Both paths require a separate confirmation to start the merge. An up-to-date destination needs no switch.

The **Incoming files** menu starts with the three paths from the common ancestor `8157287` to `afef898`. Let the user switch to **Current changes** to see Print on `main`. Keep a predicted conflict count separate from the file count. A side-by-side comparison of the tips alone cannot tell the user what the merge will produce.

## Choose a path from the history

Evaluate the rows in order. The first matching row determines the available action.

| History | What the preview says | Primary action |
| --- | --- | --- |
| Both tips equal or the source is already contained in the target | Already up to date | **Close** |
| The target is an ancestor of the source | Move main to the source tip. No new commit. | **Fast-forward main** |
| Both sides have unique commits and a shared base | Create a two-parent commit immediately if clean. Pause for conflicts. | **Start merge** |
| No verified shared history | A shared ancestor could not be established. Explain incomplete history if detected. | **Compare only** |

Multiple best bases require Git’s merge calculation. Hide the single-base file summary when it would be misleading. A failed or unsupported forecast reads **Conflict check unavailable**. Keep the comparison accessible and block starting from an incomplete plan in the first build.

## Before enabling a write

- Verify an ordinary local checkout with the same destination, refs and tips as the preview. Require a clean index and working tree, including no untracked files under the proposed first-build policy.
- Report active operations, missing objects, unsupported Git capabilities and ignored paths that would be overwritten. Offer **Refresh preview** or **View local changes** as appropriate. Never stash, switch branches or delete files as a side effect.
- Recheck on confirmation. When anything material changed, replace the action with **Refresh preview** and explain why. Require a new confirmation after refresh.

## After confirmation

After a successful merge or fast-forward, **Compare changes** shows the actual before and after commits. **Inspect commit** opens the new tip. If you checked out the target just to review the plan, cancelling offers **Return to** with the previous branch name. The usual checkout checks still apply.

**Fast-forward main** performs the approved branch movement immediately. Show the old and new IDs. There is no later commit step.

**Start merge** is the final confirmation for a clean two-parent merge. Show the proposed message and both tips before starting. On success, select the new commit immediately. Try [a clean merge](../Prototype/LuXoGit.html#clean) or choose **More → Try clean merge…**. The sample brings `docs/export` into `main`. A squash merge still needs its own single-parent commit.

If Git reports unmerged entries, keep the target at its old tip and open [[Conflict editor]]. Saving returns to [[Commit panel|Changes]] with the saved path awaiting staging. The actual index takes precedence over the forecast. If a hook or signing step fails, show the error and preserve the pending work for [[Recovery and interruption|recovery]].

**Finish merge** in the [[Commit panel]] records the reviewed message, target, two expected parents and staged snapshot. Require review of any unexpected path and block while unmerged entries, unsaved drafts or unexplained file changes remain. After success, focus the new commit and link to both parents.

**Cancel** closes an untouched preview. After a merge has begun use [[Recovery and interruption#Abort an active merge|Abort merge]] with an explicit warning. Completed operations have their own recovery rules.
