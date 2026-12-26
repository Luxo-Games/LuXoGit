---
tags:
  - luxogit/experience
  - design
---
[[Start Here]]  /  [[Workspace layouts]]  /  [[Branch indicators]]

# Graph columns

Open **Layout → Graph columns** or right-click a column heading. In the example, Author has moved ahead of Subject and Commit ID is hidden. The order of the commits stays the same.

![[Graph columns.svg]]

## Choose what to see

| Column | Default | Contents |
| --- | --- | --- |
| Graph | Pinned left | Branch labels and lanes move together so every label stays connected to its commit. |
| Subject | Visible | The first line of the commit message fills the remaining space. Reveal the full text on hover or focus. |
| Author | Avatar and name | The person recorded as the author of the change. Choose **Avatar and name**, **Name only** or **Avatar only**. |
| Commit ID | Visible | The short ID. Copy the full ID from the inspector. |
| Date | Hybrid · 7 days | Show relative time for the first seven days, then use `dd.mm.yyyy HH:mm`. |
| Committer | Hidden | The person who recorded this revision. After a cherry-pick or rebase the author and committer can differ. |

## Date format

**Hybrid is the default.** A new profile shows relative dates for commits younger than seven days. At exactly seven elapsed days, the Date column starts using `dd.mm.yyyy HH:mm`. A saved preference takes precedence on reopen.

Open **Date ▾** in the graph. **Relative** and **Date and time** switch the column immediately. **Hybrid…** lets you set how long dates stay relative. The same choice lives under **Layout → Graph columns → Date format**, where you can preview it before applying. If Date is hidden, check it to show the column again.

![[Date format.svg]]

All three modes use the time the commit was recorded. The examples below use a fixed clock of 10 January 2026 at 10:37 UTC.

| Commit | Relative | Date and time | Hybrid · 7 days |
| --- | --- | --- | --- |
| Restore the last open file | 2 hours ago | 10.01.2026 08:34 | 2 hours ago |
| Remember the cursor position | 6 days ago | 03.01.2026 10:38 | 6 days ago |
| Merge the outline panel | 7 days ago | 03.01.2026 10:37 | 03.01.2026 10:37 |

**Relative** updates as time passes. **Date and time** uses the saved pattern, including for commits made today. Use the viewer’s local time zone in the client. The mockups use UTC. In any mode, hover or focus a date to see its full timestamp with seconds and time zone. The inspector keeps that exact value visible.

Remember the choice across repositories, restarts and layout changes, even when Date is temporarily hidden. Give longer timestamps enough room on one line. Keep the saved width, row height, selected commit, scroll position and graph order intact.

## Hybrid dates

Choose **Date ▾ → Hybrid…**. Enter a positive whole number in **Relative for**. The initial value is **7 days**. Adjust it while watching the graph. **Then use** shows your saved [[Graph columns#Custom date and time|date and time pattern]]. You can edit that pattern here too.

![[Hybrid dates.svg]]

A commit stays relative until it reaches the cutoff. With seven days selected, a commit made at 10:37 on 3 January switches to `03.01.2026 10:37` at 10:37 on 10 January. The commit made one minute later still reads **6 days ago** for one more minute. Each day counts as 24 elapsed hours, so midnight and changes to the local clock offset do not move the cutoff.

**Apply** saves Hybrid, the cutoff and the pattern together. **Cancel** or Escape restores the previous settings. An empty, fractional or nonpositive value keeps the last valid preview and disables Apply. Switching to another mode preserves the day count. Editing the shared pattern changes the older dates in Hybrid and every date in Date and time.

## Custom date and time

Choose **Date ▾ → Customize…** or **Layout → Graph columns → Pattern**. Type `dd.mm.yyyy HH:mm` to see **10.01.2026 10:07** for the selected Share commit. **Presets** fills the field with an editable example. **Format help** lists the available fields.

![[Custom date pattern.svg]]

| Pattern | Example |
| --- | --- |
| `dd.mm.yyyy HH:mm` | 10.01.2026 10:07 |
| `yyyy-MM-dd HH:mm:ss` | 2026-01-10 10:07:00 |
| `MM/dd/yyyy hh:mm A` | 01/10/2026 10:07 AM |
| `ddd, d MMM yyyy 'at' H:mm` | Sat, 10 Jan 2026 at 10:07 |

The preview uses the selected commit, or the first visible one when nothing is selected. Valid edits update the column immediately. If a field is unrecognized or a quote is unfinished, highlight the problem, keep the last valid preview and disable Apply. Blank patterns and patterns without a field need a correction too.

**Apply** saves the pattern. Hybrid stays active if you opened the editor from Hybrid. Otherwise the column switches to Date and time. **Cancel** or Escape restores the previous pattern and mode. Inside Graph columns, applying a pattern updates the draft until the whole panel is applied. Switching to Relative keeps the saved pattern ready for next time.

### Format help

| Field | Pattern |
| --- | --- |
| Day and weekday | `d`, `dd`, `ddd` or `dddd` |
| Month | `M`, `MM`, `MMM` or `MMMM` for 1, 01, Jan or January |
| Year | `yy` or `yyyy` |
| Clock | `H` or `HH` for 24 hours, `h` or `hh` for 12 hours |
| Minutes and seconds | `m`, `mm`, `s` or `ss` |
| Other | `a` or `A` for am or AM, `Z` for an offset such as +00:00 |

Lowercase `m` and `mm` mean minutes after an hour field or before a seconds field, ignoring separators. Elsewhere they mean month. Uppercase `M` and `MM` always mean month. Wrap words in single quotes and double a single quote to print it. Punctuation and spaces appear as typed.

## Arrange the graph

- **Show or hide** optional columns with the checkboxes. Keep Graph and Subject visible.
- **Move** a data column by dragging its header or the handle in the menu. Use the move commands from the focused header for keyboard access. The graph stays on the left.
- **Resize** by dragging a divider, double-clicking it to fit visible values or editing the width in pixels. Subject uses the remaining width. Truncate long names and subjects on one line.
- **Preview** changes in place. Apply saves the arrangement across repositories. Cancel or Escape restores the previous arrangement. Direct header changes save on release. Reset columns previews the standard order, widths and author style, plus Hybrid with seven days and `dd.mm.yyyy HH:mm`. Apply confirms the reset. The [[Workspace layouts#Commit row height|row height]] and [[Workspace layouts#Graph curves|graph curves]] stay independent.
- **Narrow the window** and preserve Author where possible. Temporarily omit Committer, Commit ID and Date in that order. If necessary, reduce Author to its avatar when enabled. Restore the chosen columns as space returns. Never overwrite saved widths or visibility during a resize.

## Who wrote the change?

In [[History and files]], Leo Rossi authored `afef898`. The book on `main` represents Folio Studio, the owner of the remote repository. A portrait in the Author column always belongs to the commit on that row. Clicking it selects the commit. It cannot act as a branch drop target.

Use an 18 px portrait in the 24 px default row. Reduce it to 16 px in a 20 px row. Reserve the space during loading. Show initials when an image is unavailable, or a person outline when even the name is missing. In avatar-only mode, keep the full author name accessible on focus, hover and in commit details.

The people and portraits in the mockups are fictional. See [[Acceptance scenarios#Graph and inspection|G14–G23]] for checks covering identity, spacing, column settings and dates.
