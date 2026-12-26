---
tags:
  - luxogit/reference
  - walkthrough
---
[[Start Here]]  /  [[Merge walkthrough.canvas|Visual walkthrough]]  /  [[Git glossary]]

# The Folio merge

Folio is a fictional editor. Its toolbar already has **Open** and **Save**. Two branches added a third button independently. You want **Print** and **Share** to survive in that order. This example uses a small disposable Git repository. The short IDs identify the snapshots from that run.

## 1 · Find where the work split

```text
●   d590822  main ✓           Add Print to the toolbar
│ ● afef898  feature/share    Show Share in the toolbar
│ ● 33c6ccd                   Add share targets
├─╯
●   8157287                   Merge shortcut guide
```

Select `afef898` in [[History and files]]. Its parent is `33c6ccd`. The inspector shows the modified `config/toolbar.toml` and the new `src/share.rs`. The current branch remains `main`.

Switch from **Tree** to **List**. The [[File list|expanded list]] shows both paths together, with two lines added and one removed. Return to History with the toolbar diff still selected.

## 2 · Preview the whole branch

Drag the `feature/share` label onto `main`. The [[Drag and drop|drop menu]] offers several actions. Choose **Merge feature/share into main…** to update `main`. Choosing [[Rebase preview|Rebase]] instead would change `feature/share`.

![[Branch actions.svg]]

Check the [[Merge preview|preview]] for **two incoming commits**, **one current-only commit** and **three incoming files**. The extra file, `src/targets.rs`, came from `33c6ccd`. The branches diverged after `8157287`, so a fast-forward cannot combine them.

`git merge-tree --write-tree main feature/share` predicted one content conflict in `config/toolbar.toml`. The working tree stayed clean. The prediction is a useful warning before the user chooses **Start merge**.

## 3 · Keep both buttons

The actual merge stopped on the same path. Compare the three inputs in the [[Conflict editor]]. Both sides changed the same key, so write a single array in the result.

```toml
[toolbar]
items = ["Open", "Save", "Print", "Share"]
compact = false
```

Choose **Save result** to close the editor. In [[Commit panel|Changes]], stage the toolbar file alongside the two Rust files Git merged automatically. Check all three diffs, review the message and choose **Finish merge**.

## 4 · Check the outcome

| Check | Observed in the Git example |
| --- | --- |
| Abort before editing, in a separate attempt | `main` stayed at `d590822` and status was clean. |
| Staged result before committing | Three files, three insertions and one deletion. No unmerged entries. |
| Final merge commit | `9137715` with parents `d590822` and `afef898`, in that order. |
| Branch tips | `main` moved to the merge. `feature/share` stayed at `afef898`. |

These observations came from Git for Windows 2.51.2. The [[Acceptance scenarios|future client checks]] should compare relationships and file content. New test repositories will generate their own commit IDs.
