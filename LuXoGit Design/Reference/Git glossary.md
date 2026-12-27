---
tags:
  - luxogit/reference
---
[[Start Here]]  /  [[The Folio merge]]

# Git glossary

## What you see in the graph

- **Commit** — A recorded snapshot with a message, authorship and zero or more parents.
- **Branch** — A movable name that points to a commit. Several branches can point to the same commit.
- **HEAD** — Usually a reference to the checked-out branch. A detached HEAD points directly to a commit.
- **Lane** — A route LuXoGit draws between related commits. A branch can move without keeping the same lane.
- **Merge base** — A best shared ancestor of two tips. Some histories have more than one.

## What you edit

- **Working tree** — The files checked out on disk, including edits since checkout.
- **Index** — Git’s staging area. It holds the proposed next snapshot and can hold several versions of an unresolved path.
- **Hunk** — A group of nearby changed lines shown together in a diff.
- **Conflict** — A difference Git needs help reconciling, such as competing edits or a deletion on only one side of an edited file.

## Branches and remotes

- **Remote** — A named connection to another repository, such as `origin`.
- **Remote branch** — A branch in that other repository, such as `feature/share` on `origin`.
- **Remote-tracking branch** — A local record such as `origin/feature/share` that reflects the last known remote tip and can become stale.
- **Upstream** — The branch a local branch is configured to follow for operations such as Pull and ahead/behind comparisons.
- **Prune** — In the proposed [[Branch management]] menu, remove local tracking records for branches confirmed absent on the selected remote.

## Everyday actions

- **Checkout** — Switch the working files and HEAD to a branch or an exact commit. An exact commit leaves HEAD detached.
- **Fetch** — Retrieve updates from a remote and refresh the relevant remote-tracking refs.
- **Pull** — Fetch updates and integrate the chosen upstream into the current branch.
- **Push** — Send commits and request an update to a branch on a remote.
- **Stash** — Save selected local changes for later and remove those saved edits from the working state.
- **Pop** — Apply a saved stash and remove its entry on success. **Apply** keeps the saved copy.

## How history changes

- **Fast-forward** — Move a branch to a descendant commit without creating a merge commit.
- **Merge commit** — A commit joining histories through two or more parents.
- **Cherry-pick** — Apply the change introduced by a selected commit to the current work, usually creating a new commit.
- **Rebase** — Replay a line of commits on another base. The replayed commits usually have new identities.

In the [[Conflict editor]], **Current** means the checked-out side of a normal merge. **Incoming** means the side being merged in. Other Git operations can assign different roles.
