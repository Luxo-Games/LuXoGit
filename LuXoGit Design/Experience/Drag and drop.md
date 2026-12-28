---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[Checkout]]  /  [[Merge preview]]  /  [[Rebase preview]]

# Drag and drop

**Drag one branch label onto another, release, then choose an operation from the context menu.** The drop selects the pair. Each action that can change a branch names both branches in order.

![[Branch actions.svg]]

## One drop, different outcomes

Drag `feature/share` onto `main`. Keep both names highlighted until the user picks an action or dismisses the menu.

| Context menu choice | Branch that changes | Review |
| --- | --- | --- |
| **Merge feature/share into main** | `main` | Run a verified clean merge directly. Shift, the Always preview merges setting, an inactive target or uncertainty opens [[Merge preview]]. |
| **Rebase feature/share onto main…** | `feature/share` | [[Rebase preview]] lists the commits to replay with `main` as the new base. |
| **Squash merge feature/share into main…** | `main` after committing | Review the combined staged patch and a single-parent commit. The source branch stays intact. |
| **Compare branches** | Neither | Show a read-only diff with the option to swap sides. |

Reversing the drag reverses the names throughout the menu. A drop never executes the first item automatically. When the branch that would change is inactive, keep the menu available. Offer **Checkout** with its branch name as a separate step, refresh the plan after switching and require confirmation to start the operation. Cancelling after checkout leaves the user on the new branch and offers **Return to** for the previous one.

## Picking an action precisely

1. **Pick up.** Drag a local branch label in the graph or sidebar. Show a badge such as `Branch · feature/share`. Movement beyond the drag threshold cancels any pending double-click [[Checkout|checkout]].
2. **Aim.** A branch label takes precedence over its commit row. Outline valid targets and name both refs. Keep the current branch in the header as a target when the row is offscreen. Near the upper and lower edges, scroll slowly enough to stop on one row.
3. **Release.** Open the menu beside the pointer, within the window. Pin the full source and target IDs. If a ref moved during the gesture, cancel it and explain why. Validate those IDs again when choosing an action.
4. **Choose or dismiss.** The named merge action can complete a clean merge directly. Other actions open the corresponding review. Escape, a click outside or losing focus dismisses the menu. Restore focus to the dragged branch and leave the repository unchanged.

## Move files in Changes

Drag a file from **Unstaged** to **Staged**, or back, in Tree or List. Highlight the destination group as the pointer enters it. On release apply the change directly and focus the file in its new group. A drop in the source group, a drop outside either list, Escape or lost focus cancels the gesture. Save a conflict resolution before dragging the file. Use the adjacent button for keyboard access.

In the desktop app’s Tree view, drag a folder to move all its changes in that group, including nested files. Clear any path filter and save all conflict resolutions in the folder first. A refresh during the drag cancels the drop.

For a partially staged file, dragging the unstaged copy stages the rest. Dragging the staged copy back removes all its staged changes and keeps the working file intact. To transfer less, use [[Commit panel#Stage a file, hunk or line|the diff controls]].

## Other drop targets

| Drag | Destination | Result |
| --- | --- | --- |
| One local branch | Itself or empty space | Cancel. Distinct branches at the same tip may still be compared, with a no-op explanation. |
| Branch label | Bare commit row | Compare the row’s snapshot with the branch tip. |
| Commit row | Local branch label | Offer **Cherry-pick afef898 onto main…** with the actual ID and branch, or **Compare**. A merge commit needs a parent choice before replay. |
| Commit row | Another commit row | Compare the two snapshots. |
| Remote-tracking ref or Git tag | Local branch | Offer comparison and an explicit merge from that ref. Never move a tag or remote-tracking ref through a drop. |
| Any revision | Remote-tracking ref, Git tag or detached HEAD | Compare only. Use Push on the [[Top toolbar]] to publish work. |
| File or folder | Graph | No target. Offer **Open repository** separately for folders. |

## Keyboard equivalent

Focus the source, press **Shift+F10**, choose **Branch actions with…** and select the target. Open the identical menu and move through it with the arrow keys. Enter opens the chosen preview. The [[Top toolbar|More menu]] also offers **Merge…** and **Rebase…** with named branch pickers.

> [!example] Precision test
> Drop `feature/share` just outside the `main` label on the same row. The heading should say **Compare**. Drop on the label itself and the menu should show **Merge**, **Rebase**, **Squash merge** and **Compare**. Dismiss either without a write.
