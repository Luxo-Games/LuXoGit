---
tags:
  - luxogit/product
---
[[Start Here]]  /  [[Decision log]]

# Product brief

A developer comes back to a branch after a few days. Another change has landed on `main`. They want to see where the work split, check what each side did, and combine it without losing a teammate’s edit. That whole sequence should fit in one workspace.

## Who should find this useful?

- **A developer who thinks visually** can follow the graph from a feature tip back to the shared commit, even if three branch names point to the same place.
- **A maintainer reviewing a merge** can check the direction and incoming changes before confirming. Clean merges finish immediately. A conflict opens the editor and then the [[Commit panel]] for review.
- **A developer who also uses the terminal** can return to LuXoGit after changing a file or finishing a Git operation elsewhere and see the actual state on disk.

## How it should feel

**Keep the graph still.** Open to history with the inspector closed. Selecting a row reveals its files. Selecting a file reveals its diff. The selected commit, scroll position and lane order survive a refresh whenever the history still allows it.

**Let the reviewer choose the layout.** The folder tree gives context. The [[File list]] makes changes across many folders easy to scan. A reviewer can switch between them while keeping the same diff open.

**Name the consequence.** “Merge feature/share into main” tells you more than “Apply.” The target stays visible through the preview, conflict editor and final review.

**Make the result the focus.** Choosing a side is useful for some conflicts. The user must also be able to write a third result and compare it with both inputs.

**Keep common actions close.** Put Pull, Push, Stash and Pop on the [[Top toolbar]]. Double-click a local branch to check it out. Right-click a commit for [[Checkout|checkout options]].

**Leave room to reconsider.** Dropping a branch onto another opens an [[Drag and drop|operation menu]]. Choose Merge or Rebase, then review the plan. Editing a draft, staging a file and recording a merge are separate decisions.

## First useful build

Open an existing local repository, browse its history, inspect a commit, and merge a named local branch into the checked-out branch. Support a clean fast-forward, a two-parent merge and a conflicting text file. Include keyboard equivalents and recovery from interruption in that same build.

Show the compact toolbar, More menu and context menus in the first prototype. Enable actions as their Git behavior and recovery paths pass the [[Delivery plan|milestone checks]]. Checkout, rebase, sync and stash management are core workflows.

## A practical review

Give someone the [[The Folio merge|Folio example]] without instructions. Before they confirm, ask which branch will move and which files will change. After resolving the conflict, ask them to show where both actions survived. If they have to leave the workspace to answer, revisit the relevant screen.
