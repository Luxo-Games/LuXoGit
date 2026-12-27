---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[History and files]]  /  [[Top toolbar]]

# Checkout

**Double-click a branch label to check out that branch. Right-click a commit and choose Checkout commit… to check out that exact snapshot.** Keep both paths available in either workspace layout.

![[Checkout menu.svg]]

## A branch label and a commit can point to the same place

In Folio, `feature/share` points at `afef898`. Checking out the branch keeps HEAD attached to it. Checking out the exact ID opens that snapshot with a detached HEAD. The files initially look identical, so the header must explain the difference.

| Gesture | Result |
| --- | --- |
| Single-click a local branch label in the graph or sidebar | Select its tip and show the files. HEAD stays put. |
| Double-click the same label | Check out that local branch once. Update the header, the checkmarks in the sidebar and graph, and the Changes view. |
| Click a local branch in the graph’s **+N** dropdown | Check out that branch in one click, even when it points to the current commit. Clicking the checked-out branch just closes the list. |
| Right-click a name in **+N** or press **Shift+F10** with it focused | Open actions for that name. HEAD stays put. |
| Right-click a commit row | Open the menu for the clicked ID, even if a different row was selected. |
| Choose **Checkout feature/share** | Check out that named local branch. If several local branches share a tip, list them by name. |
| Choose **Checkout commit…** | Show the short ID, explain detached HEAD and offer **Checkout commit** or **New branch here…**. |
| Double-click a Git tag | Offer the same detached checkout explanation or creation of a local branch at the tagged commit. |
| Double-click a remote-tracking branch | Offer to check out its existing local counterpart or create a named tracking branch. |

The branch-shaped label on a graph row is the branch target. A Git tag is a separate kind of ref. Double-clicking an ordinary commit row opens details. The row’s context menu also offers creating a branch, cherry-picking, comparing and copying the full ID.

## Avoid accidental switches

Use the platform double-click interval and drag threshold. Capture the ref under the first click. Defer any pane resize until the gesture resolves so the target cannot move before the second click. Crossing the drag threshold cancels the double-click action. Two clicks on different labels only change selection.

For a clean, available local branch, double-click goes straight to checkout. If switching would overwrite work, or an unfinished operation blocks checkout, explain the reason. Offer **View changes**, **Stash…** when applicable and **Cancel**. If another worktree holds the branch, show its path and offer **Open in new tab** or **Switch to tab**. Recheck that the folder still holds the requested branch. Opening it ends this checkout attempt. Never force checkout or silently stash.

A detached checkout clears both checkmarks and replaces the branch picker label with **Detached HEAD · afef898**. Keep **Create branch here** visible. Before leaving previously unreferenced commits, offer to name a branch so the user can return.

## After a branch is merged

A merge leaves the source branch in place. See [[Branch management#Delete a local branch today|how to check and delete a merged local branch]] and the [[Branch management#Proposed branch menu|proposed branch menu]] for cleanup and renaming.

## Keyboard

Focus a branch and use **Shift+F10 → Checkout**. On a commit the same shortcut opens the row menu. Escape dismisses it without changing HEAD. A screen reader announces the active branch or detached ID after Git confirms the checkout.

See [Git’s switch behavior](https://git-scm.com/docs/git-switch) and [[Acceptance scenarios#Toolbar and checkout|the checkout checks]].
