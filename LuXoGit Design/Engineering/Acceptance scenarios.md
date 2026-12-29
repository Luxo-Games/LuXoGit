---
tags:
  - luxogit/engineering
  - testing
---
[[Start Here]]  /  [[Delivery plan]]  /  [[The Folio merge]]

# Acceptance scenarios

These are proposed checks for the future Rust client. Run write scenarios in independent, disposable repositories. Capture the source and destination tips, symbolic HEAD, status, index entries and relevant file contents before each action. Compare Git’s state directly with what the interface claims.

## Graph and inspection

| ID | Set up and act | Pass condition |
| --- | --- | --- |
| G1 | Open an empty repository. Then create its first commit externally and refresh. | The empty state becomes a single root. Selecting it reveals all initial files. |
| G2 | Open Folio. Select `afef898` and then `config/toolbar.toml`. Close details and select `8157287`. | The graph starts without a details pane. The first click shows two files, the second reveals a diff. The merge offers both parents. HEAD stays on `main`. |
| G3 | Put a fork on the final row of one page and its parents on the next. Scroll back and refresh. | Each edge reaches its own parent. Selection stays on the same ID. |
| G4 | Load the two-lane and 256-lane fixtures with 100,000 commits and 2,001 refs each. Select two commits quickly while loading. See [[Working set and frame pacing#Repeat on Windows]]. | The newest selection wins. Scrolling and cancellation remain available. Record first paint, input delay, frame intervals, CPU time, working set and private bytes on the test machine. |
| G5 | Inspect a rename, a filename with spaces, a Unicode name and a binary file. | Both rename paths survive, each path is selectable and the binary file stays out of the text editor. |
| G6 | Select the toolbar in Tree, filter by path, switch to List, expand Files and return to History. | The comparison, path, filter, diff line and graph position survive. With the filter cleared both layouts show the same two paths. |
| G7 | Add two files with the same name in different folders and a partially staged path. Sort, filter and reopen the repository. | Full paths disambiguate the names. The staged and unstaged diffs remain separate. The chosen layout and sort return on reopen. |
| G8 | Move the inspector from right to bottom in both Tree and List. Resize the panes, then reopen. | Each layout remembers its sizes. Moving the inspector preserves the selected ID, file, filter, diff line and keyboard focus. HEAD stays put. |
| G9 | Read the Folio graph and conflict editor in grayscale and with increased text size. | The checked-out branch checkmark, selected row, named merge sides and warning symbols still identify each role. The cup and text stay separate at both widths. |
| G10 | Compare local-only, remote-only, matching and diverged refs. Repeat with no avatar and with two remotes sharing a tip. | The laptop stays on the local tip. The avatar represents the repository owner. Only a matching tracked pair combines. The globe and remote name work offline. |
| G11 | With a long history at normal text size and the first row aligned, switch between Dense, Compact and Comfortable. Try 27 px. | A 576 px graph shows 28, 24, 18 and 21 full commits respectively. A 288 px graph shows 14, 12, 9 and 10. Only the graph rows resize. |
| G12 | Select a commit halfway down a long history. Preview 20 px, cancel, then apply 27 px. Switch layouts, repositories and restart. | The commit stays anchored while previewing. Cancel restores the old scroll and height. The applied value persists everywhere. Invalid input cannot be applied. |
| G13 | At minimum spacing double-click a label, drag to the adjacent branch, and right-click a commit. Repeat with enlarged text. | Targets track the visible rows. Each gesture acts on the intended ref or commit. Large text raises the effective height as needed and leaves the saved preference intact. |
| G14 | Open a commit with different author, committer and remote owner. Show Committer, then turn off avatar access. | Author and Committer show the correct names. Author uses initials offline when no picture is cached. The owner icon stays in the branch label. |
| G15 | Move Author before Subject, change its width and hide Commit ID. Cancel, repeat and apply. Switch repositories, resize, then reset columns. | Cancel restores the original arrangement. Applied settings persist. Temporary hiding reverses on widening. Reset preserves the row height, selected commit, lane order and diff. |
| G16 | At 20 px try each author display mode. Scroll quickly while portraits load. Use the keyboard to move a column and activate an avatar. | Avatars fit, stay with the right author and never displace a row. A full name is accessible in avatar-only mode. The avatar selects the commit and cannot trigger a branch action. |
| G17 | Set the clock to 10 January 2026 at 10:37 UTC. Set `dd.mm.yyyy HH:mm`. Give a commit a different author date and a committer time of 08:34 UTC. Switch the Date header from Relative to Date and time and back. | “2 hours ago” and “10.01.2026 08:34” identify the same instant. Focus and details show seconds and zone. The graph order, row height, scroll and selection stay fixed. |
| G18 | Preview a date change in Graph columns. Cancel, repeat and apply. Hide Date, reopen in another repository and show Date. Advance the clock, then change time zones. | Cancel restores the old format. The applied format survives hiding, restart and layout changes. Relative labels refresh without a Git read. Local dates reflect the new zone and the elapsed duration stays correct. |
| G19 | At 23:07:05 UTC on 5 November 2026, try `dd.mm.yyyy HH:mm` and `MM/dd/yyyy hh:mm:ss A` on the same commit. Apply, switch to Relative and back, then reopen. | The preview and row show `05.11.2026 23:07` and `11/05/2026 11:07:05 PM` respectively. The saved pattern survives both changes. |
| G20 | Preview a different pattern, then try a blank, an unknown field and an unfinished quote. Cancel. Repeat in Graph columns and cancel the outer panel. | Invalid edits explain the issue and cannot be applied. Both cancellation paths restore the saved mode, pattern, selection and row height. |
| G21 | Freeze time at 10 January 2026, 10:37 UTC. Apply Hybrid with seven days and `dd.mm.yyyy HH:mm`. Compare commits from 3 January at 10:38, 10:37 and 10:36 UTC. Advance one minute. | The first shows “6 days ago”. The next two show their calendar timestamps. After one minute the first becomes `03.01.2026 10:38` without scrolling, reloading or moving other columns. |
| G22 | Preview one day and a different pattern. Cancel. Try zero, negative, fractional and blank cutoffs. Apply a valid three-day cutoff and a new pattern. Switch modes, reopen and change time zones. | Invalid settings cannot be applied. Cancel restores both values. The saved pattern and cutoff survive mode changes and restart. Time zones affect calendar text while elapsed age decides the format. |
| G23 | Open a fresh profile with the G21 clock. Customize the cutoff and pattern, then reopen. Preview Reset columns, cancel and repeat with Apply. | First launch and confirmed reset select Hybrid, 7 days and `dd.mm.yyyy HH:mm`. Reopening and cancelling respect saved values. Reset leaves row height and curves intact. |
| G24 | Open a fresh profile and select a commit. Preview S-shaped Bézier with the arrow keys, press Escape, then select it by mouse. Restart and open another repository. | Rounded 90° is selected on first launch and restored by Escape. The saved Bézier choice survives the restart and repository change. Only the paths change. Parents, nodes, selection, dates and drop targets stay in place. |
| G25 | Trace the Folio fork and the two connections into Parse heading levels at 20, 24 and 56 px. Move the inspector and scroll across a page boundary. | The Bézier path stays smooth. Rounded turns have a straight crosspiece and distinct corners. No line changes parent, hides an adjacent node or breaks at the page boundary. |
| G26 | Set lane spacing to 14, 29 and 56 px with each curve style. Change row height and reopen. Drop feature/share on main, then on its subject. | Adjacent lane centers stay the chosen distance apart. The first lane stays fixed. Switching curves or resetting columns keeps the spacing. The label opens branch actions and the subject opens comparison. |

## Gestures and planning

| ID | Set up and act | Pass condition |
| --- | --- | --- |
| P1 | Drop `feature/share` onto the `main` pill. Dismiss the menu. Repeat and choose Merge, then repeat by keyboard. | The drop alone opens a menu and writes nothing. Both Merge previews name main as the target and show two incoming commits, three paths and one predicted conflict. |
| P2 | Release over a commit row, a remote ref or empty space. Try Escape mid-drag. | Only comparisons or cancellation are possible. No branch moves. |
| P3 | Advance the source in a terminal after preview. In a separate run edit a working file. | The old confirmation is refused in both cases. Refresh explains what changed. |
| P4 | Try a detached checkout, an active rebase, a staged file and an untracked file separately. | Each blocker is named. Browsing remains available. No implicit switch or stash occurs. |
| P5 | Repeat P1 with the keyboard and high-contrast settings. | Focus, direction, conflict count and disabled reasons are identifiable without color or a pointer. |
| P6 | Drop `feature/share` onto `main`, choose Rebase, then reverse the drag. | The dragged branch is always the branch to replay. Name both refs. Checkout is separate when required. Revalidate after switching. |
| P7 | Drop one local branch on another while a third is checked out. Change one tip externally with the menu open. | The operation choices remain discoverable for inactive destinations. A stale selection cannot start or switch branches. |
| P8 | Drop a commit row on a local branch, then drop a branch label on that same branch. | The commit offers Cherry-pick or Compare. The branch offers Merge, Rebase, Squash merge and Compare. Neither gesture performs an immediate write. |

## Toolbar and checkout

| ID | Set up and act | Pass condition |
| --- | --- | --- |
| T1 | Browse, inspect beside and below, expand files, then narrow the window. Open More with the keyboard. | Pull, Push, Stash and Pop remain visible at the top with labels and focus states. More offers New branch, Merge and Rebase. |
| T2 | Single-click a local branch. Double-click it in the graph and repeat in the sidebar. Try a drag during the double-click interval. | A single click selects. The label stays under the pointer until the gesture resolves. A double-click switches exactly once. Dragging only opens the drop menu on a valid target. |
| T3 | Right-click a different commit from the selected one. Try checkout of its branch and checkout of the exact ID separately. | The menu follows the clicked commit. Branch checkout moves the checkmark in both the graph and sidebar. Confirming detached checkout clears both. Cancelling keeps the previous state. |
| T4 | Attempt checkout with conflicting local edits or a branch held by another worktree. | Offer View changes and, when possible, Stash… for edits. Show the holding worktree’s path and offer to open or focus its tab. No forced switch, discarded edit or automatic stash. |
| T5 | Stash tracked edits and opt in to an untracked file. Insert another stash externally while the picker is open. | Preview lists the saved paths. A stale selector never pops a different entry. Apply retains the entry. A successful Pop removes the selected entry. |
| T6 | Pop a stash onto conflicting changes in a test fixture. | The stash is retained, conflicts are visible, and the next step offers resolution without repeating Pop. |
| T7 | With a disposable local remote, try a fast-forward Pull, a diverged Pull and a rejected Push. Select a different branch in the graph first. | Show the actual branch pair. Divergence requires a decision. A rejected push offers comparison and never retries with force. |
| T8 | Complete the clean merge on main. Select a feature commit and press Push twice. | The toolbar shows origin/main throughout. The first click advances only that remote branch without a dialog. The second reports that it is up to date. |
| T9 | Check out a branch without an upstream. Open Push, cancel, then publish to an explicit destination. Switch tabs and return. Narrow the window until the destination clips. | Cancelling leaves the remote unchanged. The chosen destination follows the correct branch and worktree. A clipped or ambiguous destination requires a full review before sending. |
| T10 | Push with an account name too long for the toolbar. Repeat with an unverified SSH identity and with a rejected push. | Review shows the full account or explains the unknown identity alongside the host and destination. Cancelling leaves both tips unchanged. Rejection names the account and preserves the local commit. |
| T11 | Save Merge and Rebase in two disposable repositories with diverged branches. Restart, pull in each, switch reviews and close. Restore Ask every time. Repeat on a clean fast-forward with Pull immediately, then with Always preview merges. | Each repository opens its saved preview. Closing preserves the branch tip, index, working files and saved choice. Ask every time offers both choices. Clean fast-forwards follow the confirmation settings. |

## Branch management

These checks cover the [[Branch management]] menu. Start with a disposable copy of [[The Folio merge]], a second local branch at the same tip as `feature/share` and a disposable remote named `origin`. Use separate copies for independent write scenarios. The other [[Desktop feature roadmap|roadmap items]] each include a check alongside the action.

| ID | Set up and act | Pass condition |
| --- | --- | --- |
| B1 | With `main` active, open the menu on `feature/share` in the graph and use Shift+F10 on the same label in the sidebar. Copy its name and cancel deletion. | Both menus identify `feature/share`, even with another branch at the same tip. The clipboard contains its name. No ref, file or index entry moves. |
| B2 | After merging the feature into `main`, confirm **Delete local branch**. | Only the chosen local branch disappears. The other label, server branch, checked-out tip, staged changes and working files survive. The graph, sidebar and picker agree. |
| B3 | Try deleting the current branch, then a branch checked out in a second worktree. | Both attempts are blocked. The second names the folder and offers to open or focus its tab. |
| B4 | Publish a feature branch before merging it into `main`. Review a deletion against `main`. In a separate merged case, advance the feature tip externally during review. | The first review shows the commits outside `main` even when the upstream matches. The second refuses the stale confirmation and offers a new comparison. |
| B5 | Review **Delete remote branch**. Push a competing update from a second clone, then confirm. Repeat on a fresh fixture with an unchanged tip. | The competing update survives. The successful attempt removes only the chosen server branch and refreshes its local tracking record. The local feature branch remains. |
| B6 | Remove one branch on `origin` externally. Preview pruning with a same-named local branch, tag and branch on a second remote. Repeat while offline. | Only the stale record for `origin` is removed after confirmation. A failed remote lookup removes nothing. |
| B7 | Rename the active branch, try a conflicting name, set its upstream to a different branch and then unset it. | The active name follows the successful rename. A collision preserves both tips. Counts and Pull reflect the new tracking state. No server branch moves. |
| B8 | Review a batch containing merged, unmerged and occupied branches. Advance one eligible tip externally before confirmation. | Remove only eligible, unchanged selections. Show the outcome and reason for each skipped or failed branch. |

## Merge and recovery

| ID | Set up and act | Pass condition |
| --- | --- | --- |
| M1 | Merge an already contained tip, then try a descendant tip in a fresh fixture. | The first case is a no-op. The second moves only the target after confirmation and creates no commit. |
| M2 | Merge two diverged branches with disjoint edits. Repeat with Always preview merges enabled. | The named action runs a verified clean merge directly. With the preference enabled, confirm once in the preview. The target advances to a two-parent commit without opening the resolver or commit panel. The source stays fixed. |
| M3 | Follow [[The Folio merge]]. Save the combined array, then stage it. | Save alone leaves index stages unresolved. Staging clears them. The final result contains each button once, both Rust files and the expected parent order. |
| M4 | While editing a draft, modify the same file on disk. | Save pauses, the draft remains exportable and the external version is preserved. |
| M5 | Abort the Folio merge immediately after the conflict. Retry after editing a resolution. | The first run returns to a clean target. The second explicitly warns about lost work before abort. |
| M6 | Close after saving a partial resolution. Reopen, stage it and simulate a rejected commit. | The saved work survives reopening. A failed commit leaves the observed Git state visible and the message available to edit. |
| M7 | Open add/add, modify/delete, binary and rename conflicts. | Missing inputs are identified. Unsupported cases offer inspection and external resolution without staging a guessed result. |
| M8 | Make the forecast unavailable, then test an ignored file that the merge would overwrite. | The first case cannot be presented as clean. The second preserves the ignored file and reports the obstruction. |
| M9 | Rebase the two Folio commits onto main. Resolve the second step, then repeat from a fresh fixture and abort. | The result includes both buttons. Main stays fixed. The successful run rewrites the feature commits. Abort restores the old feature tip. |
| M10 | Toggle individual lines from both panes. Edit an included line and an unchanged line below. Toggle a different line. Undo, redo and save. | Source files stay aligned and unchanged. Selected lines appear once, the changed text survives and undo covers both kinds of edit. The saved file matches the draft, including blank lines. |
| M11 | Try an invalid save, then save the combined Folio toolbar. Stage it in the [[Commit panel]], clear the summary, restore it and finish. | A failed save keeps the draft open. Success closes the editor and selects the unstaged file. Both Rust files are staged. Only the final action moves the target, with both parents and the reviewed message. |
| M12 | Stage the saved file, edit the message, visit History and return to Changes. Reopen via **Edit result**. First discard a new edit, then reopen, change and save again. | Original inputs and line choices survive reopening. Discard preserves the saved version and staging. A changed save requires staging again. The message and other staged paths survive. |
| M13 | Merge into `main` while a linked worktree holds it. Choose **Review in main’s worktree**. Repeat with the target tab open, with local edits and after moving a tip. | One target tab shows the same merge for confirmation. The source checkout stays intact. Target edits block the merge. A moved tip requires a fresh review. |
| M14 | Merge two renames of `notes.txt` to `guide.txt` and `manual.txt`. Try each path with the other side’s contents. Cancel, save and separately stage. Repeat after changing a destination externally. | One review shows all three names and the removals. Cancel preserves disk and index. Save leaves the index alone. Stage resolves only these entries. External changes block saving and offer a fresh review. Uncertain matches retain **Copy details**. |

## Staging

| ID | Set up and act | Pass condition |
| --- | --- | --- |
| S1 | Drag a file in either direction in Tree and List. Try an empty group, a same-group drop, Escape and a drop outside. | Only a drop into the opposite group changes the index. The working file stays intact. The file buttons produce the same result. |
| S2 | Stage one addition from a replacement. Compare the two entries for the file. Unstage that line, then stage and unstage a hunk. | The staged view includes only the selected changes. The unstaged view includes the rest. Reversing the action restores the original diff. |
| S3 | Commit a single line from a file with two hunks. Check the commit and reopen Changes. | Only the chosen line enters the commit. The remaining lines stay unstaged and the second hunk survives unchanged. |
| S4 | Save a conflict resolution and stage only some of its lines. Stage the rest using a file drop. | Finishing is blocked until the complete resolution is staged. Reopening the editor restores all saved text. |
| S5 | Open Folio and select Working Changes. Move a file to Staged, switch Tree to List, write a summary and switch repositories. | The row comes first in history. The graph stays visible beside the panel. No file is preselected. The count changes from 3 files and 1 staged to 3 files and 2 staged. The summary survives the round trip. |
| S6 | Select a file, stage a line, then use Back to graph. Press Escape and reopen the row with Enter. Repeat on a narrow window. | Only a file selection replaces the graph with a diff. The panel retains the summary and partial staging. The split path counts once. On small screens the panel sits below the graph. |
| S7 | Commit a subset from the graph. Stage and commit the remaining edits. Pop a stash and stash it again. | The dashed line follows the new tip after a partial commit. The top row disappears when clean, returns on Pop and disappears after Stash. It has no commit ID and offers no checkout or branch actions. |
| S8 | Open the commit menu before entering a summary. Choose Commit & Push, enter a summary, switch tabs and return. Then click the main button. | Choosing an action alone creates no commit. The menu and button show the full route. Only staged work enters the commit. The remote advances to the new tip. The next draft defaults to Commit. |
| S9 | On a branch with no upstream, cancel the picker, then choose a diverged remote branch and commit. | Cancel leaves the index and draft intact. Rejection reports the local commit ID and remote branch. The local commit remains and no force push occurs. |
| S10 | Choose Commit & Push on a branch tracking a differently named remote branch. Narrow the window, change branches and then detach the checkout. | The entire actual destination stays readable. Changing branches resets the choice. A detached checkout permits a local commit and explains why publishing is disabled. |
| S11 | Choose Commit & Push and change the selected account. Repeat after unlinking it from another tab. | The menu and button show the account before submission. A change resets the draft to Commit and keeps the message and staged files. Saving a replacement never initiates a push. |
| S12 | Check out an older commit, save two stashes and edit another file. Scroll down to the checkout, then return to the top. | Working Changes has its own first row. The dashed line ends at the checked-out commit. Purple dots match each stash icon and stop at its original base. Selecting either stash opens the correct saved files without applying them. |
| S13 | With separate stash lines (the default), save two stashes on an older checkout. Leave the worktree clean, then edit a file and refresh. | Only the newest stash based on the checked-out commit uses the first lane when clean. A solid line connects each stash label to its icon. Purple dots run straight down from the first icon to the checked-out commit. After the edit, Working Changes gets the first lane and the stashes keep their original bases. |
| S14 | Save three stashes on one commit and one on a different commit. Turn on **Layout → Share stash lines by commit**. Cancel, then enable it again, apply and reopen. | The three icons share one dotted line and retain individual clickable rows. The fourth stash connects to its own base. Cancel restores separate lines. Apply keeps sharing across restarts. Working Changes still takes the first lane when edits appear. |

## Repository tabs

| ID | Set up and act | Pass condition |
| --- | --- | --- |
| R1 | Open two repositories, choose one again, open a linked worktree, then switch with the keyboard. | Each worktree has one tab. The active branch, history selection and toolbar belong to that worktree. |
| R2 | Partially stage a file and write a summary. Switch tabs, check out another branch there and return. | Staged and unstaged diffs, summary, selected file and branch are unchanged in the first tab. |
| R3 | Type into a conflict draft. Complete a clean merge in another tab. Return to the draft and undo an edit. Close and reopen the first tab. | The original merge remains pending with its own inputs and undo history. Its branch is unchanged. The other tab shows the completed merge. |
| R4 | Open more repositories than fit, then close the active tab and the remaining tabs. | The selected tab scrolls into view. Closing the active tab focuses a neighbor. Closing the last tab opens the picker. |
| R5 | Drag an inactive tab past two neighbors. Move the active tab with Shift+Left. Cancel a drag with Escape and another by dropping outside the strip. | The order changes only on a valid drop or keyboard move. The active repository and its drafts stay in place. |
| R6 | Select Folio commit `afef898`. Double-click `toolbar.toml`, edit the working copy and switch tabs. Return and press Escape. Repeat using Enter in List. | The read-only commit shows Share. The editable file on main starts with Print. The draft survives switching tabs. Closing offers save, discard or continued editing. |
| R7 | Partially stage a file. Open it from Unstaged and save an edit. Open it from Staged, then choose Edit working copy. | The staged snapshot is byte-for-byte unchanged. Only the working copy includes the new edit. The commit message and selection survive. |
| R8 | Use + to open a sample folder, then open the same folder again. Close all tabs and reopen it from the chooser. | The existing tab receives focus. The reopened tab restores its session without duplicating it. |
| R9 | Try cloning Beacon into Folio’s folder. Choose a free folder, clone, then close and reopen the new tab. | A collision preserves the existing checkout. The sample clone opens on main tracking origin/main. The original tab retains its draft. No network or disk operation occurs in the mockup. |
| R10 | Paste HTTPS, `ssh://` with a port and `git@host:group/repo.git` addresses. Override the suggested folder and edit the URL. Try a URL containing a password. | The last path component supplies the default folder without `.git`. A manual name persists. Invalid input cannot create a tab. A valid URL becomes the sample origin without an account link. |
| R11 | Link GitHub, GitLab.com and a self-hosted instance in the demo. Select a nested project, change the instance port or path, then return, clone and unlink. | Only the matching connection shows projects. The clone uses the selected namespace and instance. Unlinking leaves other connections, existing tabs, push destinations and URL cloning intact. |
| R12 | Save `D:/Work` as the default in Settings → Cloning. Clone Beacon with `C:/Personal` as the parent, then start a second clone. | The preview shows `C:/Personal/Beacon` for the first clone. The next clone starts in `D:/Work`. Empty and relative parent paths cannot create a checkout. |
| R13 | Clone Beacon under both parents from R12. Reorder, close and reopen both tabs by path. Try cloning to `d:\work\BEACON`. | Both tabs identify the parent and resume independently. Alternate slash direction and casing cannot overwrite the existing Windows checkout. |
| R14 | Link two users on each provider. Change the default, override it for one clone, add another account during cloning, then unlink a default in Settings. | Only the selected account’s projects appear. The destination survives the trip through Settings. Duplicate links on the same host are blocked. Removing the default selects a remaining account on that host and leaves existing remotes alone. |
| R15 | Open Folio and Atlas on the same host with different accounts. Change one repository, change the host default, close both tabs and reopen them. | Each checkout remembers its explicit account. The toolbar follows the active tab. The commit author, repository owner and push destination stay unchanged. |
| R16 | Clone using a nondefault account, then clone a repository by URL on the same server. Try a second GitLab installation on a different path. | The provider clone uses the chosen account. The URL clone asks before assigning an identity. The picker offers only accounts from the matching provider and instance. |
| R17 | In the desktop app, open Folio, Atlas and a linked worktree. Reorder the tabs, inspect an older commit in the middle tab and restart. | All three tabs return in order. The middle tab is active with the same commit, file and graph position. |
| R18 | Quit, switch Folio to another branch externally and move Atlas out of its saved folder. Restart. | Folio shows the current branch and edits. LuXoGit identifies the missing folder and opens the remaining worktrees without switching branches. |
| R19 | Type a summary, close the last tab and choose **Discard and quit**. Restart and press **Ctrl+Shift+T**. | The welcome screen appears first. The shortcut reopens the last tab with its selection and an empty summary. |

## Evidence to retain

Record the build, Git version, platform, fixture, before and after IDs, unexpected paths and the first screen where the user’s expectation diverged from Git. Attach a redacted screenshot only if it explains a layout or wording problem.
