---
tags:
  - luxogit/product
  - roadmap
---
[[Start Here]]  /  [[Delivery plan]]  /  [[Desktop parity]]  /  [[Acceptance scenarios]]

# Desktop feature roadmap

**Looking for Delete branch?** LuXoGit can create and switch branches, but the desktop client has no delete or rename action yet. [[Branch management]] covers the terminal workaround and the proposed menu in the graph and sidebar.

This inventory covers the Rust desktop client at `d58028f`. The 38 proposals cover missing actions and gaps in existing workflows. The seven milestones suggest an order for discussion. They carry no release dates or commitments. The HTML mockup uses sample data.

## What works today

| Workflow | Available in the desktop client |
| --- | --- |
| Open a project | Open or clone a checkout, connect GitHub or GitLab accounts and choose a repository account. Keep existing worktrees open in separate tabs. See [[Hosting accounts]] and [[Workspace layouts]]. |
| Follow history | Search subjects, authors, refs and commit IDs. Inspect a commit against either parent, filter changed files, open a text snapshot and customize the [[Graph columns]], curves and spacing. |
| Switch and compare | Create a branch at a commit, check out a local branch, track a remote branch or inspect a tag in detached HEAD. Compare branch tips and commits unique to each side. See [[Checkout]] and [[Drag and drop]]. |
| Record changes | Edit files, stage or unstage files, hunks and lines, then commit or use Commit & Push. See [[Commit panel]]. |
| Combine work | Drag branches to compare, merge, squash merge or rebase. Preview conflicts, resolve text side by side, choose whole files for supported conflicts and resume a paused operation. Cherry-pick one commit at a time. See [[Merge preview]], [[Rebase preview]] and [[Conflict editor]]. |
| Set work aside and sync | Save, apply and pop stashes. Fetch manually, pull by fast-forward, merge or rebase, and push the checked-out branch. See [[Top toolbar]]. |

## How to read the milestones

**Essential** covers 14 everyday actions. **Important** covers 13 ways to inspect, recover or share work. **Advanced** covers 11 specialized workflows. The order groups related changes so each milestone can be tried in a disposable repository. Each row gives a proposed action and an observable check.

## 1 · Branch management

Start with the [[Branch management|branch context menu]]. Today a new tracking branch or a first push can establish an upstream. Fetch leaves stale remote-tracking branches in place.

| Action | Priority | Try it and check the result |
| --- | --- | --- |
| Delete branch | Essential | Delete a merged local branch and verify the remote still has it. Deleting the server branch requires a separate review naming the remote and branch. |
| Rename branch | Essential | Rename `feature/share` to `feature/export`. Keep the tip and working files unchanged and show the resulting upstream. Leave the server name unchanged. |
| Manage upstream | Essential | Point a branch at `origin/trunk`, then unset it. Pull and the ahead/behind display follow the choice without a push. |
| Prune branches | Essential | Preview stale records for one remote. Remove only the reviewed remote-tracking branches. Keep local branches and tags. |
| Bulk branch cleanup | Advanced | Select several merged branches. Exclude active, occupied and unmerged branches, recheck each tip and report the result for each name. |

## 2 · Working changes

The [[Commit panel]] can unstage changes while keeping the edits on disk. Discarding an editor draft also leaves the last saved file on disk.

| Action | Priority | Try it and check the result |
| --- | --- | --- |
| Discard changes | Essential | Preview an unstaged file, hunk or line against the index. Discard one part of a partially staged file. Its staged version and unrelated edits survive. Give untracked file deletion a separate warning. |
| Ignore files | Essential | Add a file, folder or pattern to `.gitignore` and show the resulting rule. For a tracked file, offer **Stop tracking** separately. Confirm it stages removal while leaving the file on disk. |

## 3 · Commit management

Start from the selected commit in the graph or the latest commit in Changes. Show the old and proposed tips before rewriting history. Flag commits known to be published and offer a history-preserving revert.

| Action | Priority | Try it and check the result |
| --- | --- | --- |
| Amend commit | Essential | Correct the last message or include reviewed staged changes. The replacement keeps the original parents and excludes unstaged edits. |
| Undo last commit | Essential | Undo an unpublished, single-parent tip in a clean checkout. HEAD returns to its parent, the patch is staged and the message returns to the composer. |
| Revert commit | Essential | Reverse an earlier change in a new commit. For a merge, choose the parent to keep and preview the inverse patch. A conflict offers resolution or abort. |
| Reset to commit | Essential | Try each mode on separate copies. Soft moves the branch and keeps the index and files. Mixed also resets the index. Hard updates both index and files. List edits and obstructing untracked paths at risk before confirming Hard. |

Compare Git’s [reset modes](https://git-scm.com/docs/git-reset) and [revert semantics](https://git-scm.com/docs/git-revert). Follow [[Recovery and interruption]] when a review goes stale or an operation stops.

## 4 · Repository management

Open and Clone already work. Existing tags can be inspected and checked out. **Drop saved copy** appears only for a stash retained after a conflict.

| Action | Priority | Try it and check the result |
| --- | --- | --- |
| Create repository | Essential | Initialize an empty or populated folder with a chosen initial branch. Existing files stay intact and unstaged. Detect an existing repository before initialization. |
| Manage remotes | Essential | Add a second remote, rename it, edit its URL and remove it. Show affected tracking branches and recheck the account when the destination changes. |
| Manage tags | Essential | Create a lightweight or annotated tag on a chosen commit. Push just that tag. Deleting it locally leaves the remote tag intact unless separately selected for removal. |
| Delete stash | Essential | Drop an arbitrary entry without applying it. If a newer stash changes the numbering, verify the reviewed object and leave every other stash, the index and files intact. |
| Automatic fetching | Important | Opt into a per-repository interval. A remote update refreshes counts without pulling, pruning or changing files. Pause it and verify scheduled transfers stop. |
| Repository-specific Git configuration | Advanced | Set a local author identity and show where the effective value comes from. Removing the override restores the inherited value and leaves other repositories unchanged. |

## 5 · History exploration

Today the inspector lists paths changed by the selected commit. Binary previews report metadata. The proposed views answer questions across commits or across a whole snapshot.

| Action | Priority | Try it and check the result |
| --- | --- | --- |
| File history | Important | Follow a file across a rename, open an earlier change and return to the same file and revision. |
| Git blame | Important | Select a line at an older revision, see the author and last modifying commit, then open that commit’s patch. |
| Reflog viewer | Important | Find a previous local tip after a reset. Create a recovery branch there without moving the current branch. Explain when the entry or object has expired. |
| Image diff | Important | Compare old and new images side by side at the same zoom. Show dimensions and retain a metadata fallback for unsupported formats. |
| Repository browser | Important | Browse every tracked path at a selected commit, including unchanged files. Open a file deleted later without switching the checkout. |
| Advanced history search | Important | Combine date range, path and text added or removed in a patch. A commit matching only the subject does not count as a patch match. |

## 6 · Advanced workflows

A linear rebase already supports Continue, Skip and Abort. Squash merge combines a branch into one commit. Worktree tabs can open a checkout that already exists.

| Action | Priority | Try it and check the result |
| --- | --- | --- |
| Interactive rebase | Important | Reorder, reword, edit, squash, fix up or drop individual commits in a preview. Compare the resulting history with the plan. Aborting a stopped replay restores the original tip. |
| Force push with lease | Important | Review the destination, displaced commits and exact expected server tip. Advance the server from another clone and fetch in the background. The old review must still fail. Never retry a rejected Push with force. |
| Worktree management | Important | Create a worktree on another branch and open it in a tab. Show the path and local edits before removal. Closing the tab alone keeps the checkout. |
| Patch management | Important | Export a selected change as a patch, preview it in another checkout and apply it. Report mismatched paths or context before writing. |
| Commit signing | Important | Choose a configured signing identity, sign a commit and inspect verification status. Cancelling signing leaves the changes staged. |
| Git bisect | Advanced | Mark good and bad revisions, test candidates, skip an untestable revision and finish or cancel. Restore the original checkout and report any remaining ambiguity. |
| Multiple-commit cherry-pick | Advanced | Preview an ordered selection. Stop on a conflict in the second patch, then continue or abort the sequence. Show which commits were already applied. |
| Git Flow | Advanced | Configure branch names and prefixes, then preview starting and finishing a feature or release. List branches, merges and tags before moving any ref. |

The proposed publishing action uses an [explicit lease](https://git-scm.com/docs/git-push) pinned to the reviewed remote commit. A later fetch must never silently change that expectation.

## 7 · Integrations

The existing [[Hosting accounts|account picker]] connects projects to a hosting identity. These proposals extend the work a user can do with that identity or with locally installed tools.

| Action | Priority | Try it and check the result |
| --- | --- | --- |
| Pull and merge requests | Important | Create a GitHub pull request or GitLab merge request with explicit source and target branches. Open it again, inspect the diff and submit a review. |
| Git LFS | Advanced | Track a pattern, review the attributes change and distinguish an LFS pointer from downloaded content. Identify missing objects and offer a fetch. |
| Submodules | Advanced | Inspect the recorded and checked-out commits, initialize and update a submodule. Warn about local edits before changing its checkout. |
| External diff and merge tools | Advanced | Open the selected versions in a configured tool. Recheck the returned file and preview it before staging. Cancellation keeps the conflict unresolved. |
| Custom actions | Advanced | Define a named action for the selected file or ref. Show its arguments and working folder before running it and report the exit status. |
| Integrated terminal | Advanced | Open a terminal in the active worktree. Switch tabs and verify each session keeps its own folder. Refresh after an external Git change. |
| Branch protection settings | Advanced | Show the host’s rules for a branch and why an update is blocked. Offer edits only with sufficient permissions and reread the rules after saving. |

## Evidence and updates

Use [[Acceptance scenarios#Evidence to retain|the existing evidence checklist]] before marking an action available. Record the tested revision, move the verified behavior into the relevant workflow note and keep any unresolved portion here.

The comparison draws on [GitKraken branch actions](https://help.gitkraken.com/gitkraken-desktop/branching-and-merging/), [working changes](https://help.gitkraken.com/gitkraken-desktop/staging/), [stash management](https://help.gitkraken.com/gitkraken-desktop/stashing/), [GitHub Desktop commit recovery](https://docs.github.com/en/desktop/managing-commits/undoing-a-commit-in-github-desktop) and [Fork’s feature overview](https://git-fork.com/). The priorities and checks are proposals for LuXoGit.
