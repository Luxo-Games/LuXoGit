---
tags:
  - luxogit/experience
  - desktop
---
[[Start Here]]  /  [[Desktop feature roadmap]]  /  [[Checkout]]  /  [[Acceptance scenarios#Branch management|Branch checks]]

# Branch management

After [[The Folio merge]], `main` contains both toolbar buttons and `feature/share` still points to `afef898`. The next question is whether it is safe to remove that name.

## Delete a local branch today

Switch to `main`. Right-click `feature/share` in the graph or sidebar and choose **Delete local branch…**. Check the target and the tip. Use **Compare** for commits outside the target or confirm deletion if the branch is merged and available. The result lets you copy the old commit ID.

To cross-check the Folio example in a terminal, list local tips reachable from `main`.

```sh
git branch --merged main
```

If `feature/share` appears and you no longer need that local name, remove it with the following command. Substitute your own target and branch names for other repositories.

```sh
git branch -d -- feature/share
```

The active tab refreshes automatically after a local branch change. Press **F5** for a manual refresh. The remote branch stays in place. If Git refuses, check whether another worktree holds the branch or its upstream still lacks commits. Compare the tips before deciding what to keep.

> [!important] Which branch contains the work?
> [Git’s normal delete check](https://git-scm.com/docs/git-branch) uses the branch’s configured upstream when present and otherwise uses HEAD. A feature branch can be fully pushed to its own upstream while still missing from `main`. Check the intended target separately. A squash merge can also include the changes without making the original commits reachable from `main`.

## Branch menu

Right-click a **branch label** in the graph or sidebar, or focus it and press **Shift+F10**. The menu follows that name even when several labels share a commit. Right-clicking the commit row opens [[Checkout|commit actions]].

| Group | Actions |
| --- | --- |
| Navigate | Checkout · New branch here… · Checkout commit… |
| Integrate | Compare with… · Merge into current branch · Rebase onto… · Squash merge into current branch |
| Publish | Push branch… · Set upstream… · Unset upstream |
| Organize | Rename branch… · Copy branch name · Copy short ID |
| Remove | Bulk branch cleanup… · Delete local branch… |

Use the actual ref names in directional actions. **Push branch…** names the selected local source and destination even if a different branch is checked out. The toolbar’s [[Top toolbar#Push destination|Push]] keeps its existing scope. **Copy branch name** copies the full short name, including `feature/`. Show why an action is unavailable. Keep destructive actions out of [[Drag and drop]].

## Three different ways to clean up

| Action | What changes | What stays |
| --- | --- | --- |
| **Delete local branch…** on `feature/share` | Remove the local branch name after review. | The checked-out branch, working files, index and server branch. |
| **Delete remote branch…** on `origin/feature/share` | Ask the named remote to delete its `feature/share` branch. Refresh the local record after confirmation from the server. | Local branches, including any branch that tracked it. Show the missing upstream. |
| **Prune stale branches…** on `origin` | Remove selected local tracking records for branches confirmed absent on that remote. | Server branches, local branches, tags and records for other remotes. |

### Review a local deletion

1. Show the full branch name, tip and intended integration target. For Folio, show that `afef898` is an ancestor of the merge at `9137715`. List any commits outside the selected target and offer **Compare**.
2. Block deletion if the branch is checked out here or in another worktree. Offer to open the existing worktree as described in [[Checkout]]. If the tip is unmerged or its status is unknown, explain the risk and keep normal deletion unavailable.
3. On confirmation, recheck both tips and worktree ownership. Stop for a fresh review if anything changed. Respect a refusal from Git. Never escalate to forced deletion automatically.
4. Refresh the graph, sidebar, branch picker and affected tabs. Show the removed name and former tip with **Copy commit ID**. Keep the selected commit visible when it remains reachable.

### Review a remote deletion or prune

Show the host, repository, account, branch and expected tip before remote deletion. Require the server update to match the reviewed tip. If access is denied, the branch is protected or it moved, report the rejection. On a lost response, verify the remote before offering another attempt.

For pruning, show a preview limited to one remote’s branch namespace. Treat a failed lookup as unknown. Exclude ambiguous mappings and tags, which can otherwise be affected by [Git’s pruning rules](https://git-scm.com/docs/git-fetch). Ordinary **Fetch** keeps its existing behavior.

## Rename, tracking and bulk cleanup

- **Rename branch…** previews the old and new names, the unchanged tip and the tracking relationship. Reject name collisions. Follow the renamed branch in the graph and toolbar when it is active.
- **Set upstream…** shows the local name and the exact branch to follow. **Unset upstream** clears that association. Refresh counts and the Pull destination. Neither action publishes commits.
- **Bulk branch cleanup…** starts with a target and a list of merged local branches. Exclude the target and branches in use. Review the selected names, recheck each before removal and report skipped or failed branches individually.

The deletion review shows up to 50 outside commits and offers **Compare**. A push from this menu preserves tracking. Use **Set upstream…** to change it separately.

Use [[Acceptance scenarios#Branch management|B1–B8]] to check the workflow. See the [[Git glossary#Branches and remotes|glossary]] for the distinction between a branch on a server and its local record.
