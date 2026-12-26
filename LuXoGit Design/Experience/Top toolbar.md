---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Workspace layouts]]  /  [[Checkout]]  /  [[Drag and drop]]

# Top toolbar

Keep **Pull**, **Push**, **Stash** and **Pop** visible at the top. Each has an icon beside its label. One divider separates remote actions from stash actions. The toolbar stays in place through file review, previews and conflict resolution.

![[Browse history.svg]]

## Everyday actions

| Action | First click | What to check |
| --- | --- | --- |
| **Fetch** | Fetch the configured remote, or choose one if ambiguous. | Update remote-tracking refs. Put incoming and outgoing counts in branch details. Keep local files and the current branch in place. |
| **Pull** | Show the upstream and checked-out branch. Fetch before planning integration. | Offer a fast-forward when possible. For divergence, choose Merge or Rebase and review its direction. |
| **Push** | Show local branch → remote branch and the outgoing commits. | Confirm the remote and destination. If rejected, offer Fetch and Compare. Never retry with force automatically. |
| **Stash** | Review the changes to set aside, add a message and choose whether to include untracked files. | Include tracked staged and unstaged edits by default. Keep ignored files out. Show what remains on disk. |
| **Pop** ▾ | Open the stash picker with the newest entry selected. | Verify the entry, destination and local edits before applying it. Offer **Apply** to keep a copy. |

The branch picker below the [[Workspace layouts#Repository tabs|repository tabs]] identifies the working branch. Selecting `feature/share` in history leaves `main` checked out. In this example, **Push** still starts with `main → origin/main`. For tracking details, open the picker or focus a [[Branch indicators|branch label]].

## Right end of the bar

**Find** opens search. **Layout** controls the sidebar, inspector, [[Graph columns|graph columns]], [[Workspace layouts#Lane spacing|lane spacing]], [[Workspace layouts#Commit row height|row height]] and [[Workspace layouts#Graph curves|graph curves]]. **More** gives keyboard and pointer access to secondary actions.

- **New branch…** starts at the selected commit, falling back to HEAD. Offer **Checkout after creation** separately.
- **Merge…** names a source and destination and opens the same [[Merge preview]] as a drop.
- **Rebase…** names the branch to replay and the new base. Show the affected commits in [[Rebase preview]].
- **Compare…** opens two revisions. **Refresh** rereads the local repository. Fetch contacts the remote.

## Pop a specific stash

![[Pop stash.svg]]

This example adds two illustrative stashes to Folio. **Pop onto main** names the branch that will receive the edits.

1. Choose an entry by message and original branch. Inspect the affected paths and pin its object ID. A new stash from the terminal can change the numbering.
2. **Apply** restores changes while retaining the entry. **Pop stash** removes the entry only after a successful application. If the stash list changed, refresh and ask for a new selection.
3. On conflict, show **Current files** and **Stashed changes** in the [[Conflict editor]]. Keep the stash visible. After resolution, offer a separate **Drop saved copy…** action. Retrying Pop could apply the same edits twice.

## Small windows and feedback

Scroll the repository tabs horizontally when needed. On very narrow windows wrap the toolbar to a second row before hiding the four priority actions. Give every icon a keyboard focus state, tooltip and accessible name.

A clean repository needs no status strip. During a command, show progress beside the action and disable incompatible commands with a reason. Show missing upstream setup or “No saved stashes” in the relevant menu. Keep errors visible until the user can act on them. Refresh after success, cancellation or error. If a push loses its connection, check the remote before offering another attempt.

The operation rules follow Git’s [pull](https://git-scm.com/docs/git-pull), [push](https://git-scm.com/docs/git-push) and [stash](https://git-scm.com/docs/git-stash) behavior. The picker, layout and confirmation steps are LuXoGit design choices.
