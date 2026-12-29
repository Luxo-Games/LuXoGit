---
tags:
  - luxogit/product
  - decisions
---
[[Start Here]]  /  [[Product brief]]

# Decision log

## Confirmed direction

| ID | Choice | Effect |
| --- | --- | --- |
| D01 | LuXoGit is a Git client implemented in Rust. | Rust owns the application logic and the Git integration. |
| D02 | The primary tree is commit history with branch lanes. Changed files have a separate tree. | Keep the graph and inspector together as shown in [[History and files]]. |
| D03 | Drag and drop is a core interaction. | Pair each gesture in [[Drag and drop]] with menu and keyboard access. |
| D04 | Merging and resolving conflicts are central features. | Design two dedicated views, [[Merge preview]] and [[Conflict editor]]. |
| D05 | Include a flat file list as an alternative view. | Offer [[File list]] alongside the folder tree for the same set of changed files. |
| D06 | The supplied cup is the LuXoGit logo. Its colors guide the design. | Use the transparent cup and its blue, teal, green and lime palette throughout the [[Visual identity]]. |
| D07 | Use GitKraken and SourceGit as layout references. | Explore both arrangements in [[Workspace layouts]] while retaining LuXoGit’s branding. |
| D08 | Put Pull, Push, Stash and Pop at the top. | Keep these actions visible with icon and text in the [[Top toolbar]]. |
| D09 | Double-click a branch label to check out the branch. Right-click a commit to choose checkout. | Distinguish branch checkout and detached commit checkout in [[Checkout]]. |
| D10 | Drop a branch on another branch to open an operation menu. | Choose Merge, Rebase or another action through [[Drag and drop]]. This supersedes P02. |
| D11 | Use a laptop for local branches and the repository owner’s avatar for remotes. | Keep [[Branch indicators]] consistent across the graph, sidebar and open branch picker. |
| D12 | Reduce visual clutter and give the history graph priority. | Keep common actions visible and bring up details as the user selects a commit or file. See [[Workspace layouts]]. |
| D13 | Make commit rows more compact and let the user adjust their height. | Use the same control in all [[Workspace layouts]]. |
| D14 | Show an avatar and name for the author of each commit. | Keep the author in a dedicated column, distinct from [[Branch indicators]]. |
| D15 | Let people customize the graph columns. | Expose visibility, order, width and author display in [[Graph columns]]. |
| D16 | Switch the Date column between relative time and the actual date and time. | Offer both formats in the Date heading and [[Graph columns]]. |
| D17 | Let the user edit the date and time pattern, including `dd.mm.yyyy HH:mm`. | Preview the selected commit in [[Graph columns]] and keep the pattern when switching to relative time. |
| D18 | Keep recent dates relative and use the custom pattern for older commits after a configurable number of days. | Add Hybrid to the Date menu and [[Graph columns]]. |
| D19 | Default to Hybrid with a seven-day cutoff and `dd.mm.yyyy HH:mm` for older commits. | Use these values on first launch and when resetting [[Graph columns]]. |
| D20 | Make graph connections customizable between S-shaped Bézier and rounded 90° turns. | Offer both under [[Workspace layouts#Graph curves]] while keeping the lanes and commits in place. |
| D21 | Use Rounded 90° by default. | Start with rounded turns in every layout. Honor a saved S-shaped Bézier preference on reopen. See G24 in [[Acceptance scenarios]]. |
| D22 | Make the horizontal distance between branch lanes adjustable. | Expose [[Workspace layouts#Lane spacing]] independently of curve style and row height. See G26 in [[Acceptance scenarios]]. |
| D23 | Compare both full files side by side above an editable merged file. | In the [[Conflict editor]], each conflicting line toggles independently. Preserve manual edits across line choices. See M10 in [[Acceptance scenarios]]. |
| D24 | Use the same checkmark for the checked-out branch in history and the sidebar. | Keep selection independent. In detached mode clear both checkmarks and show the commit ID in the picker. See [[Branch indicators]]. |
| D25 | Close the conflict editor after a successful save. | Open the saved file in Changes and use the standard [[Commit panel]] to stage, review the message and finish. Keep the saved version available for editing. See M11 and M12 in [[Acceptance scenarios]]. |
| D26 | Stage and unstage by dragging a file or choosing a hunk or line in the diff. | Show partially staged files in both lists in the [[Commit panel]]. Preserve unstaged edits when committing. |
| D27 | Complete a clean merge on the initial confirmation. | Retain the [[Merge preview]] and skip the additional commit step for clean merges. A conflict still pauses for D25. |
| D28 | Give each open repository its own tab above the toolbar. | Preserve selection, staged changes and unsaved drafts across [[Workspace layouts#Repository tabs]]. Bind every operation to its original worktree. |
| D29 | Drag repository tabs to reorder them. | Keep the active repository selected. Support Shift+Left and Shift+Right in [[Workspace layouts#Repository tabs]]. |
| D30 | Double-click a file to open the full text over history or the diff. | The [[History and files#File viewer]] edits the working copy and preserves committed and staged snapshots. |
| D31 | Show the remote and branch directly on Push. | One click pushes to a clear, configured [[Top toolbar#Push destination]]. Ask first if the destination is missing, ambiguous or clipped. Preserve normal rejection handling. |
| D32 | Put Working Changes above the checked-out commit. D40 supersedes this placement. | Open the [[Commit panel#Working Changes]] on the right. Keep the graph visible until the user selects a file, including while staging whole files and writing the message. |
| D33 | Offer Commit and Commit & Push on a split button. | Default to local commits. Show the full destination in the [[Commit panel]] before publishing. Retain the local commit if the push fails. |
| D34 | Support cloning directly from a URL. | Accept HTTPS and SSH in [[Workspace layouts#Open or clone a repository]]. Keep the address field available independently of [[Hosting accounts]]. |
| D35 | Manage multiple accounts per provider in Settings. | Group [[Hosting accounts]] by host. Offer an account picker for each clone and keep separate defaults for different GitLab instances. |
| D36 | Let users choose the clone location. | Show the complete [[Workspace layouts#Clone location]] before cloning. Distinguish same-named checkouts by path. |
| D37 | Choose a hosting account per repository and show it before pushing. | Put the [[Hosting accounts#Repository account]] beside Push and in Commit & Push. Recheck the selection if the account becomes unavailable. |
| D38 | 2026-12-27 · Run a verified clean merge from the named Merge action. | The product owner clarified D27. Skip the mandatory preview for a clean fast-forward or ordinary two-parent merge into the checked-out target. Keep Shift for one preview and **Always preview merges** in Settings. Conflicts and uncertainty still open [[Merge preview]]. See M1–M3 in [[Acceptance scenarios]]. |
| D39 | 2026-12-27 · Offer the existing checkout for a branch in use. | The product owner requested a new tab from the [[Checkout]] warning. Identify the path, recheck the branch, then open or focus its tab. Keep the original checkout intact. See T4 in [[Acceptance scenarios]]. |
| D40 | 2026-12-29 · Show Working Changes first and include stashes in [[History and files]]. | The product owner treats uncommitted edits as the latest event. A dashed line identifies their checkout. Each stash connects to its base with dots matching its icon. See S12 in [[Acceptance scenarios]]. |
| D41 | 2026-12-29 · Use the free checkout lane for the latest stash based on HEAD. | The product owner requested a straight dotted connection when the working tree is clean. Keep other stashes on their own lanes in [[History and files]]. See S13 in [[Acceptance scenarios]]. |
| D42 | 2026-12-29 · Keep separate stash lines by default and offer [[Workspace layouts#Stash lines|Share stash lines by commit]]. | The optional shared view saves horizontal space while preserving a selectable row for every stash. Only stashes based on the same commit can share a line. See S14 in [[Acceptance scenarios]]. |
| D43 | 2026-12-29 · Remember which review to open for a diverged [[Top toolbar|Pull]] in each checkout. | [Issue 15](https://github.com/Luxo-Games/LuXoGit/issues/15) calls for an explicit preference. Ask every time stays the default. A saved Merge or Rebase choice opens a preview that can be changed for this pull. Integration still requires confirmation. See T11 in [[Acceptance scenarios]]. |

## Proposed defaults

These are working choices for the first prototype. They can change independently.

| ID | Proposal | Reason to try it | Revisit if… |
| --- | --- | --- | --- |
| P01 | Desktop, local repositories first | Real worktrees make merge behavior testable early. | The first use case starts with cloning or remote reviews. |
| P02 | Superseded by D10. The initial prototype opened a merge preview directly. | The new menu lets the same gesture lead to merge, rebase or comparison. | Keep the prior choice here for context. |
| P03 | A commit dropped on a branch offers Compare or Cherry-pick. | A commit can be inspected before copying it. | Users confuse rows with branch labels. |
| P04 | Require a clean worktree for an app-started merge. | Keeps unrelated edits out of the result and makes abort easier to explain. | Dirty worktrees block routine use. Design a user-controlled save and restore flow first. |
| P05 | Use installed Git behind a Rust adapter. | A disposable repository can exercise the same operations as the terminal. | Packaging, latency or the minimum Git version makes that impractical. |
| P06 | Open with the inspector closed. Show it on the right after selection, with an option to move it below history. | The graph gets the available width until a commit needs review. | Opening the pane disrupts navigation or readers prefer a persistent split. |
| P07 | Keep five labeled toolbar actions and put branch commands under More and in context menus. | Pull, Push, Stash and Pop stay easy to find. | Reviewers have trouble finding Merge and Rebase without dragging. |
| P08 | Default to 24 px rows with Dense, Compact, Comfortable and a 20–56 px custom range. Save the choice across repositories. | The full mockup shows 24 commits while keeping named branch targets. | People miss drag targets or need different spacing between projects. |
| P09 | Pin the graph at the left and let Subject fill the available space. Share the saved column settings across repositories. | Keep the history connected while allowing author-first review. | Different projects call for different sets of columns. |
| P10 | D19 supersedes the earlier Relative default. Keep the committer timestamp as the basis for all three modes. | The same instant stays comparable in every mode. | Reviewers need the original author date. |
| P11 | D19 confirms seven days. Count each day as 24 elapsed hours. | The same instant crosses the cutoff everywhere, regardless of local midnight. | People expect dates to switch at the start of a calendar day. |
| P12 | Superseded by D21. The first mockups used S-shaped Bézier curves. | The design review favored rounded turns. | Keep Bézier available under [[Workspace layouts#Graph curves]]. |
| P13 | Start at 29 px between lane centers and allow 14–56 px. | The initial gap matches the desktop mockup. Smaller gaps leave more room for commit subjects. | Adjacent nodes become hard to distinguish or wider forks need more room. |

## Decisions to make next

1. **Which operating system ships first?** Choose the first test platform before settling packaging, input shortcuts and filesystem edge cases.
2. **Which Rust UI toolkit fits the graph?** Compare a small native Rust prototype with another candidate using the same lane layout, text selection and accessibility test. Let the measurements drive the choice.

## How to record a change

Give the decision an ID and date, state the choice and the evidence, and link to the affected note and test. Preserve the previous choice as superseded when its rationale will matter later.
