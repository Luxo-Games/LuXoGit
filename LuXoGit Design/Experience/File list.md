---
tags:
  - luxogit/experience
---
[[Start Here]]  /  [[History and files]]  /  [[The Folio merge]]

# File list

**Tree** shows where a change lives. **List** shows one row per changed path in a sortable table. Reviewers can scan a patch without expanding folders. Both layouts work beside the commit graph or in an expanded **Files** view.

The [[Workspace layouts#Below the graph|bottom inspector]] also supports both views. Moving the inspector keeps the current file layout.

![[Files view.svg]]

## Switch without losing your place

1. Select the Share commit in [[History and files]]. Open `config/toolbar.toml` in the folder tree and scroll to the changed line.
2. Choose the **List** icon beside the file count. A short teal line shows the active view. The same file stays selected. The comparison remains `33c6ccd → afef898`, the count stays at two and the diff remains on the same line.
3. Choose **Expand files** beside the switch to give the list and diff the whole workspace. The branch and comparison IDs stay visible. **History** returns to the same graph position.
4. Switch back to **Tree**. Restore the folders that were open and reveal the selected file, even if its parent folder was previously closed.

Tree is the initial default. Remember the last layout and list sort per repository. Keep the current search, status filter and diff position when changing the layout. Switching views never checks out a branch or stages a file.

## Read and narrow the list

| Column | Contents |
| --- | --- |
| Status | A symbol and a word such as Added, Modified, Deleted, Renamed or Unresolved. |
| Path | Repository-relative path with the filename emphasized. Show old → new on one row for a rename. Search both names. |
| Added / Removed | Line counts when available. Show a dash for binary data and a loading indicator for pending counts. |

Start in ascending path order. Clicking a heading or activating it by keyboard changes the sort. Use the full path to break ties. Keep the selected file in view when sorting. On narrow panes hide the counts first. Give long paths a copy action and expose the complete path on focus.

In expanded Files, use the magnifier above the table to search by filename or path. The filter icon beside it narrows results by status. Show the visible count, such as **1 of 2 files**. If a filter hides the selection, pause the diff and offer **Clear filters**. Restore the prior selection when it becomes visible. Distinguish “No files match” from “No changes.”

## Use it throughout review

- **History and comparisons** — A path appears once per comparison. Identical filenames in different folders must remain distinguishable.
- **Working tree** — Keep Staged, Unstaged and Untracked groups. A partially staged path can appear in two groups because each represents a different diff.
- **Merge preview and resolution** — Reuse Tree and List within the chosen scope. Keep conflict states visible, even in a short row. Changing the layout must preserve an unsaved result in the [[Conflict editor]].
- **Keyboard** — Show the Tree and List names on hover and focus. Tab to the view switch, use the arrow keys to choose a layout, then move through rows with Up and Down. Enter focuses the diff. Announce the selected layout, sort direction and visible count.

See [[Acceptance scenarios#Graph and inspection|G6 and G7]] for the checks that keep the views in sync.
