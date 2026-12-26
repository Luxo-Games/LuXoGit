---
tags:
  - luxogit/experience
  - design
---
[[Start Here]]  /  [[History and files]]  /  [[Top toolbar]]

# Branch indicators

A **laptop** identifies a local branch. An **avatar inside a branch label** identifies the owner of the remote repository. The portrait in the [[Graph columns|Author column]] identifies the person who wrote that commit. When a branch and its configured upstream point to the same commit, show both icons beside one name. Show a green **✓** after the checked-out branch name in both the sidebar and the graph. The checkmark moves on checkout and stays put when selecting a different commit. Announce “checked out” with the branch name. A detached checkout has no checked branch.

![[Branch indicators.svg]]

## Read the graph

| Example | What it means | Interaction |
| --- | --- | --- |
| Laptop · `feature/share` | A local branch. In Folio it has no upstream. | Double-click to check out the branch. Drag it onto another branch to open the action menu. |
| Avatar · `origin/stable` | A remote-tracking ref. Folio Studio owns the repository behind `origin`. | Double-click to choose a local tracking branch. Show the proposed name before creating one. |
| Laptop + avatar · `main` | `main` tracks `origin/main` and their last known tips match. | The label acts on the local branch. Hover or focus to see both full names and the owner. |
| Globe · `mirror/docs` | A remote-tracking ref without a usable owner image. | Keep `mirror/` visible and offer the same actions as an avatar label. |

Use both symbols in the graph and in branch lists. Keep the closed toolbar picker to a branch symbol and the checked-out name. Opening it reveals local and remote details.

The laptop indicates where a ref lives. A laptop by itself can also appear when a tracked upstream points to another commit. Always report tracking status in the details.

## When the tips separate

Anchor each label to its actual commit. Keep the laptop on the local tip and the avatar on the remote-tracking tip. Read counts from the local branch’s perspective.

- **Ahead 2** — Two commits are local only. Inspect them with **Compare**. [[Top toolbar#Push destination|Push]] sends them immediately when the destination is clear.
- **Behind 1** — One commit is upstream only. **Pull** shows the incoming change.
- **2 ahead · 1 behind** — Both tips have unique work. **Compare** shows both sides before choosing merge or rebase.
- **Unknown** — The upstream is missing or there is insufficient history. Offer **Fetch**. Never substitute zero for an unknown count.

A matching pair describes the most recent local observation. Include **Last fetched** or **Not fetched yet** in details. Do not combine refs just because they share a short name. If several remotes share a tip, identify each by remote name in the expanded list.

## Whose picture is it?

Use the repository owner’s user or organization avatar from an available hosting integration. A commit author can change on every row while the owner stays the same. Cache the image by host and owner identity. Reserve the icon space during loading and show a globe for offline, private or unrecognized remotes.

A sample accessible label is “main, checked out, local branch tracking origin/main, owned by Folio Studio, tips match at last fetch.” Keep the laptop, avatar and branch name within one generous target for clicking and dragging. The details popover can expose each ref separately.

## Vector assets

![[Local branch.svg|26]] [[Local branch.svg|Laptop]]  ·  ![[Folio owner.svg|26]] [[Folio owner.svg|Folio Studio example avatar]]  ·  ![[Remote fallback.svg|26]] [[Remote fallback.svg|Globe fallback]]

Folio Studio and the remote labels are illustrative. The local Git experiment in [[The Folio merge]] used no hosting account.
