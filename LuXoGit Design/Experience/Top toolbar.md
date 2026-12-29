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
| **Fetch** | Fetch all branches from the configured remote, or choose one if ambiguous. | Update remote-tracking refs. **Settings → Repository → Fast-forward branches on manual fetch** optionally advances local branches strictly behind their upstream. Skip branches in other worktrees. The current checkout follows the Pull and Merges settings. Show updated and skipped counts. |
| **Pull** | Show the upstream and checked-out branch. Fetch before planning integration. | Fast-forward when possible. For divergence, **Settings → Repository** defaults to **Ask every time**. A saved **Merge** or **Rebase** opens that review. Switch reviews for this pull before confirming. |
| **Push** | Push immediately when the destination and account are known and fully visible. | Review a clipped or uncertain route first. A missing linked account opens the repository picker. On rejection, offer **Compare**. |
| **Stash** | Review the changes to set aside, add a message and choose whether to include untracked files. | Include tracked staged and unstaged edits by default. Keep ignored files out. Show what remains on disk. |
| **Pop** ▾ | Open the stash picker with the newest entry selected. | Verify the entry, destination and local edits before applying it. Offer **Apply** to keep a copy. |

## Push destination

[[Commit panel#Commit or Commit & Push|Commit & Push]] uses the same destination and rejection rules. The split button shows the route before creating the commit.

The branch picker below the [[Workspace layouts#Repository tabs|repository tabs]] names the source. **Push** shows the remote and branch in teal. The adjacent handle opens the [[Hosting accounts#Repository account|repository account picker]]. Selecting `feature/share` in Folio’s history leaves `main → origin/main` and `@alex` intact. Checking out a branch or switching tabs refreshes the route. The button’s accessible name includes both ends and the account.

- **Known destination** — One click sends the checked-out branch’s commits. Show the completed route or “Already up to date” beside the destination. Working files and staged changes stay local.
- **First push** — **Push…** opens the destination picker. Show whether the selected remote branch will be created or updated. Remember the upstream after a successful choice. If several destinations are possible, require an explicit choice.
- **Long name** — Keep the full route available on hover and focus. If the branch or account is clipped, show the complete route, host and account for confirmation before pushing.
- **Account change** — The handle opens settings without pushing. Show the account in first-push reviews, successful updates and rejection messages. Stop for a new selection if the saved account is no longer linked. Never fall back to another login silently.
- **Rejected update** — Keep both tips intact. Offer **Compare** and explain how to integrate remote changes. Never retry with force. A detached checkout needs a local branch first.

Try [the clean merge in Folio](../Prototype/LuXoGit.html#clean). Choose **Start merge**, then **Push origin/main**. The remote avatar rejoins the laptop at the new tip. Click again to see the up-to-date message. The mockup updates only its simulated remote.

## Right end of the bar

**Find** opens search. **Layout** controls the sidebar, inspector, [[Graph columns|graph columns]], [[Workspace layouts#Lane spacing|lane spacing]], [[Workspace layouts#Commit row height|row height]] and [[Workspace layouts#Graph curves|graph curves]]. **More** gives keyboard and pointer access to secondary actions.

- **New branch…** starts at the selected commit, falling back to HEAD. Offer **Checkout after creation** separately.
- **Merge…** names a source and destination. The named action follows D38 in [[Decision log]]. Hold Shift to open the [[Merge preview]] for a clean merge.
- **Rebase…** names the branch to replay and the new base. Show the affected commits in [[Rebase preview]].
- **Compare…** opens two revisions. **Refresh** rereads the local repository. Fetch contacts the remote.
- **Repository tools…** groups repository settings, advanced Git operations and integrations. Under **Automatic fetch**, choose a remote and an interval from 1 to 1440 minutes. The schedule belongs to this worktree and runs while its tab is open. Scheduled fetches only update remote-tracking refs, even when manual fast-forwards are enabled. Pause the schedule in the same view. If the destination changes, review the new address before enabling it again.
- **Terminal** opens this worktree’s command line. Type beside `>` and press **Enter**. Use **Up** and **Down** to recall commands. **Ctrl+C** copies selected text or interrupts the command when the prompt has focus. Hide the panel to keep the shell and history, or choose **End session** to clear them. Local changes refresh automatically. Press **F5** for an immediate refresh.

## Pop a specific stash

![[Pop stash.svg]]

This example adds two illustrative stashes to Folio. **Pop onto main** names the branch that will receive the edits.

1. Choose an entry by message and original branch. Inspect the affected paths and pin its object ID. A new stash from the terminal can change the numbering.
2. **Apply** restores changes while retaining the entry. **Pop stash** removes the entry only after a successful application. If the stash list changed, refresh and ask for a new selection.
3. On conflict, show **Current files** and **Stashed changes** in the [[Conflict editor]]. Keep the stash visible. After resolution, offer a separate **Drop saved copy…** action. Retrying Pop could apply the same edits twice.

To remove an entry without restoring it, choose **Delete stash…** and confirm the displayed ID. If a newer stash arrives, LuXoGit locates the reviewed object at its new position. A missing or ambiguous ID stops deletion.

## Small windows and feedback

Scroll the repository tabs horizontally when needed. On very narrow windows wrap the toolbar to a second row before hiding the four priority actions. Give every icon a keyboard focus state, tooltip and accessible name.

A clean repository needs no status strip. During a command, show progress beside the action and disable incompatible commands with a reason. Show missing upstream setup or “No saved stashes” in the relevant menu. Keep errors visible until the user can act on them. Refresh after success, cancellation or error. If a push loses its connection, check the remote before offering another attempt.

The operation rules follow Git’s [pull](https://git-scm.com/docs/git-pull), [push](https://git-scm.com/docs/git-push) and [stash](https://git-scm.com/docs/git-stash) behavior. The picker, layout and confirmation steps are LuXoGit design choices.
