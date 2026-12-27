---
tags:
  - luxogit/product
---
[[Start Here]]  /  [[Decision log]]  /  [[Acceptance scenarios]]

# Delivery plan

Build one complete local merge workflow before expanding the command set. Each milestone ends with a demonstration in a disposable repository. These are proposed milestones, with no release dates or completed implementation implied.

## Start implementation

The first task is a read-only Rust application that opens a local checkout. Use Windows as the initial test environment and installed Git behind a Rust adapter. Both choices are provisional. A release platform, hosted sign-in and a final UI toolkit can wait.

1. **Check the build environment.** Confirm that `rustc`, `cargo` and `git` run, then build and test a small Rust workspace with an application and a core library.
2. **Read one page of history.** Use a disposable repository with a root, a branch and a merge. Return full commit IDs, ordered parents, ref labels, author names and timestamps. Test an empty repository and a detached checkout. Keep this code independent of the UI toolkit.
3. **Draw and inspect.** Render compact rows and rounded lanes. Select a commit, switch between Tree and List, then open a file diff. Use this same example to compare toolkit scrolling, keyboard navigation and text rendering. See [[Rust architecture#Prototype questions]].

The first demo passes when a reviewer can trace both parents of a merge and inspect a file while HEAD, refs, index and working files stay unchanged. Use [[Acceptance scenarios#Graph and inspection|G1 and G2]] as the starting checks. Defer repository writes and hosting credentials until their own workflows are ready.

## 1 · Read a repository

Open a local checkout, traverse a paged commit graph and inspect a revision in either the changed-file tree or the [[File list]]. Compare both parents of a merge. Include empty history, detached HEAD and external refresh.

**Exit check** — A reviewer can locate the Folio split, distinguish local and remote tips, select Share, adjust lane spacing, move the inspector, switch from Tree to List without losing the diff and return to HEAD without switching branches. Run [[Acceptance scenarios#Graph and inspection|G1–G26]]. Select a UI toolkit using the [[Rust architecture#Prototype questions|prototype questions]].

## 2 · Try the toolbar and branch gestures

Show the [[Top toolbar]] above both layouts. Distinguish single-click selection, double-click branch checkout and the [[Checkout|commit context menu]]. Branch drops open the [[Drag and drop|operation menu]]. Wire up previews, cancellation, stale-state checks and keyboard access before enabling writes.

**Exit check** — The same branch pair produces opposite update directions for Merge and Rebase. Run [[Acceptance scenarios#Gestures and planning|P1–P8]] and the toolbar layout check T1.

## 3 · Switch branches and complete a merge

Enable local and detached checkout, fast-forwards and reviewable two-parent merges. Include text resolution, explicit save, staging, final review and recovery. Establish the trust policy before running repository-configured tools in unfamiliar checkouts.

**Exit check** — Complete [[The Folio merge]], abort a separate attempt and recover a saved result after restarting. Run [[Acceptance scenarios#Toolbar and checkout|T2–T4]] and [[Acceptance scenarios#Merge and recovery|M1–M8 and M10]].

## 4 · Set work aside, replay and sync

Enable Stash, Apply and Pop with conflict handling. Add the [[Rebase preview|replay workflow]] with Continue, Skip and Abort. Connect Fetch, Pull and Push with credential support, progress and rejection handling. Use a disposable local remote before testing a hosted remote. Verify the [[Hosting accounts#Repository account|repository account]] before enabling one-click publishing.

**Exit check** — The same work survives a conflicted Pop, an aborted rebase and a rejected push in separate fixtures. Run [[Acceptance scenarios#Toolbar and checkout|T5–T7]] and [[Acceptance scenarios#Merge and recovery|M9]].

## What comes afterwards

| Candidate | What it enables | Decision needed first |
| --- | --- | --- |
| Staging, partial hunks, regular commits and new branch creation | Finish day-to-day local work in LuXoGit | How to handle unsaved and partially staged work |
| Clone by URL | Start from an HTTPS or SSH address without linking an account | How to select credentials and recover an interrupted clone |
| [[Hosting accounts]] | Browse GitHub, GitLab.com and self-hosted GitLab projects | How to register the app on private instances and handle expired access |
| Structural conflict tools | Resolve renames, deletions and binary choices inside the client | How to preserve both content and path intent |
| Cherry-pick, squash merge and revert | Copy a patch, combine work or undo a published merge | Explicit source and parent selection plus operation-specific recovery |

Keep unsupported menu choices visibly disabled with an explanation. Keep forced updates and destructive resets outside drag gestures.
