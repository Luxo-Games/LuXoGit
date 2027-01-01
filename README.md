# LuXoGit

LuXoGit is a desktop client for Git. Follow branches through a commit graph, stage individual lines, commit changes, resolve conflicts and sync a checkout with a remote.

The [interactive mockup](LuXoGit%20Design/Prototype/LuXoGit.html) uses sample data. The desktop client runs Git against real files and refs. Use a trusted checkout and try the [Folio merge](LuXoGit%20Design/Reference/The%20Folio%20merge.md) in a disposable repository first.

## License and branding

LuXoGit’s source code is available under the [Mozilla Public License 2.0](LICENSE). LUXO Games reserves the LuXoGit name, logo and artwork. You may build LuXoGit and redistribute the unmodified artwork with the original project. See [artwork permissions and guidance for forks](RIGHTS.md) and [third-party notices](tools/THIRD_PARTY.md).

Builds from this source tree include the license offline under **Updates… → LuXoGit source and license**. Official builds with this panel show the source URL for their exact revision. If you distribute a modified build, provide recipients with its corresponding source.

## Download the Preview

These official downloads are for **v0.1.0-alpha.11**. They predate the license panel described above. See [source code and notices for these and earlier downloads](docs/historical-releases.md). This branch may describe newer features. You need Git 2.45 or newer on PATH. The [Mac Preview](#try-a-mac-preview) is on hold.

| Platform | Download | SHA-256 of the archive |
| --- | --- | --- |
| [Windows x64](#try-a-windows-pre-release) | [Windows ZIP](https://downloads.luxo.games/luxogit/LuXoGit-v0.1.0-alpha.11-win64.zip) | `9f0fae152fb9402259909f0e4379e8bb6f2ba7db931efa4328e8d1916f08c2ba` |
| [Linux x86-64](#try-a-linux-build) | [Linux tar.gz](https://downloads.luxo.games/luxogit/LuXoGit-v0.1.0-alpha.11-linux-x86_64.tar.gz) | `58eeb80d5992073d8d3bd2386bda4ffad9b95ac6575bd54c2a678ee2597822ef` |

Both applications are **unsigned**. Before extracting, run the command for your platform in the download folder. Compare all 64 hexadecimal digits with the matching row above, ignoring letter case. Stop if the values differ or you don’t trust the source.

**Windows PowerShell**

```powershell
(Get-FileHash -Algorithm SHA256 -LiteralPath .\LuXoGit-v0.1.0-alpha.11-win64.zip).Hash
```

**Linux**

```sh
sha256sum LuXoGit-v0.1.0-alpha.11-linux-x86_64.tar.gz
```

For in-app updates, LuXoGit verifies the Ed25519 signature on the channel metadata, then checks the downloaded archive against the signed size and SHA-256. The [Preview feed for alpha.11](https://downloads.luxo.games/luxogit/preview.json) stays on the original download host during the transition.

Already using LuXoGit? Read the [upgrade instructions](#check-for-desktop-updates), especially for Linux through alpha.10 and Windows through alpha.7. For a suspected vulnerability, follow the [private reporting instructions](SECURITY.md). The [contributor guide](CONTRIBUTING.md) explains how to [report a bug](CONTRIBUTING.md#report-a-bug) or [build from source](CONTRIBUTING.md#build-from-source).

## First launch and dependency checks

On Windows and Linux, extract LuXoGit into a folder you want to keep. On first launch, **Set up LuXoGit** checks Git, desktop requirements and optional account sign-in. It also checks for Difftastic 0.72.0, which enables **Structural** view. You can use local Git features and Unified diffs without signing in or installing Difftastic.

- If setup lists missing packages, choose **Review installation…** to see the proposed changes in a separate window. Confirm there to run WinGet on Windows or the distribution’s package manager on Linux. For requirements that need manual setup, follow the instructions in the check results. Restart LuXoGit after changes to PATH.
- On Linux, **Review installation…** also offers a separate, optional download of Git Credential Manager for account sign-in if it’s missing. Confirm in the terminal and choose **Check again** when it finishes.
- On Windows and Linux, choose **Install Difftastic** to download and verify it for your account. The button disappears once the tool is detected. Setup reports any incompatible version or invalid override so you can correct it.
- On Windows and Linux, choose **Add LuXoGit to search** to create or update a personal shortcut. Press the Windows key or open your Linux applications menu and type **LuXoGit**. An older launcher may ask you to locate your original extracted folder.
- Choose **Continue** to finish or skip setup. LuXoGit records completion in `setup.json` beside `session.json`. Both installation and the shortcut are optional.

Use **Check dependencies** on the welcome screen or in the **+** menu. A shortcut also appears when an error identifies a missing or unusable dependency, such as an unsupported Git version. Checks start when you choose the shortcut. Choose **Check again** after a fix. Closing the check returns to the previous screen without repeating the failed operation.

If LuXoGit cannot open a window, run `.\setup.cmd --check` on Windows or `./setup.sh --check` on Linux. In packages with the `--shortcut` option, you can also run it from the extracted folder to add the shortcut without opening the app.

In-app updates keep using the original launcher. After a manual upgrade or move, add the shortcut again from the new folder. To remove it, delete `LuXoGit.lnk` from `shell:Programs` on Windows or `applications/luxogit.desktop` under `$XDG_DATA_HOME` (normally `~/.local/share`) on Linux.

## Check for desktop updates

Open **Updates…** on the welcome screen or **+ → Settings → Updates** in a workspace. A configured build checks a signed feed once a day while running. **Check for updates** works with daily checks off. Choose **Preview** for the test builds above. **Stable** uses a separate feed and currently has no published download. Development builds and packages without a configured feed make no update requests.

**Moving to GitHub Releases.** If you use alpha.11, install the next Preview from the usual update prompt. That build checks [GitHub Releases](https://github.com/Luxo-Games/LuXoGit/releases) for all future updates and downloads packages there. You need no GitHub account or changes to your repository remotes. If you skip that first upgrade, choose **Check for updates** again after installing it to get any newer releases. If the original feed has expired, download a newer Preview manually and verify its checksum.

For browser downloads offered in the app, use **Copy SHA-256** for the version shown. The table above applies only to the listed archives.

Select **Update available** to review the release notes and size. **Later** pauses the reminder for a day. **Skip this version** hides that release until you undo the choice or a newer release arrives.

**Linux users on v0.1.0-alpha.10 or earlier need one manual upgrade.** Older launchers expect bundled credential files. Choose **Download in browser**, compare `sha256sum` with **Copy SHA-256**, extract into a fresh folder and quit the old app. Run `./luxogit` there and update your shortcut. Open **Check dependencies** for account sign-in, even if you previously completed setup.

On Mac, choose **Preview** and follow the [manual replacement steps](#try-a-mac-preview). When there is no Mac package, the app offers no download for that version.

On supported Windows and Linux versions, you can install the update from LuXoGit.

1. Select **Download update**. You can cancel, retry or discard the verified download. Keep working until you're ready to restart.
2. Finish Git operations and unsaved edits, including drafts in recently closed tabs. Use **End session** in each terminal, even hidden ones. Close other LuXoGit windows.
3. Choose **Install and restart**. The old window stays open until the new version has restored the same settings, accounts and tabs. If it fails, keep working in the original window. Keep using the same shortcut. Your repositories, sample edits, staged files and OS credentials stay in place.

For Windows builds through v0.1.0-alpha.7, or if installation cannot restore your workspace, choose **Download in browser**. Compare the archive with **Copy SHA-256**, extract into a fresh folder and quit the old app before launching the new one.

The checker uses system curl and sends no Git account or checkout details. Preferences and the signed response are stored in `updates.json` beside `session.json`. See [Desktop updates](LuXoGit%20Design/Engineering/Desktop%20updates.md) for distribution setup, signing and testing.

## Try a Mac Preview

**Public Mac downloads are on hold pending native validation.** The following instructions are for testers with an approved candidate for Apple silicon and macOS 15 or later. Intel Macs are outside this Preview. The app is ad-hoc signed. Apple has not verified the developer or notarized the app.

1. When a candidate is available, download `LuXoGit-v<VERSION>-macos-arm64.dmg` from the official release. Get the expected SHA-256 from the trusted release announcement or **Updates → Copy SHA-256**. Type `shasum -a 256 ` in Terminal, drag in the DMG and press Return. Compare the full value. Stop if the source is uncertain or the values differ.
2. Open the image, drag **LuXoGit.app** to **Applications** and copy **SampleRepository** to a writable folder. Eject the image. Keep the sample separate from your own projects.
3. Open the installed app in Finder. If macOS cannot verify the developer, [Apple describes a per-app Open Anyway option](https://support.apple.com/en-us/102445) under **System Settings → Privacy & Security**. Use it only after verifying and trusting the download. Stop if policy blocks it or macOS reports damage or malware. Leave Gatekeeper and quarantine intact.
4. Open **Check dependencies**. You need [Git 2.45+](https://git-scm.com/install/mac) with `--no-lazy-fetch`. LuXoGit looks for Git in Apple silicon Homebrew, the selected Apple developer tools and `/usr/local/bin`. Install missing tools separately and choose **Check again**. HTTPS curl and Git Credential Manager support account sign-in. Difftastic 0.72.0 enables Structural diffs.
5. Press **⌘O** to open your copy of the sample and follow the [Folio merge](LuXoGit%20Design/Reference/The%20Folio%20merge.md). Use **⌘F** to find, **⌘S** to save and **⌘Return** in a message field for a local commit. In the terminal, **⌘C** copies and **Control+C** interrupts the foreground job.

**Terminal limits.** The Mac prompt uses a separate Bash session for each worktree. Control+C targets external foreground jobs. Shell builtins, detached processes and background jobs may continue running. End background work explicitly before closing a session.

**Upgrade manually.** Choose **Download in browser**, verify the digest, finish active work, save edits and quit all windows. Keep the previous verified copy until the new one works. Replace the whole app in Applications. You may need to approve the app and grant Keychain access again. If replacement fails, quit and restore the previous trusted app. Copy any unsaved message to a safe place before quitting if draft protection is unavailable.

**Remove the app** by quitting and moving it to the Trash. Your repositories, sample, Keychain items and profile remain. Settings, tabs, update choices, setup and encrypted drafts live in `~/Library/Application Support/LuXoGit`. Keep that directory and the original Keychain for draft recovery. Older development profiles under `~/.config/LuXoGit` or `$XDG_CONFIG_HOME/LuXoGit` stay untouched. Reopen those checkouts manually and finish any remaining drafts in the original build.

## Try a Windows pre-release

[Download and verify the Windows ZIP](#download-the-preview). Extract the entire ZIP into a new folder, launch `LuXoGit.exe` and open `SampleRepository` with **Ctrl+O**. Follow `README.txt` to try a merge. The sample has no remote. Rust is only needed to build from source.

If the ZIP includes `setup.cmd`, double-click it to check Git. From PowerShell in the extracted folder, use `.\setup.cmd --install` to review an interactive [Git for Windows](https://git-scm.com/install/windows) install or upgrade via WinGet. Reopen the terminal after installation. Use `.\setup.cmd --accounts` to check optional sign-in. If GCM is missing, rerun the Git for Windows installer and select [Git Credential Manager](https://github.com/git-ecosystem/git-credential-manager/blob/main/docs/install.md#windows).

Include the build ID from **Settings → Updates** in bug reports. Settings and saved tabs are shared across builds under `%LOCALAPPDATA%\LuXoGit`.

## Run on Windows

Install Git and stable Rust with Cargo. For the Windows GNU toolchain, put MinGW-w64 on PATH so Rust can find `dlltool` and `as`. This build was tested with Git for Windows 2.51.2, Rust 1.101.0 and WinLibs POSIX/MSVCRT.

From the workspace root, run `cargo run --locked` to resume your last session. On first launch you’ll see the folder chooser. Use `cargo run --locked -- .` to open or focus this checkout alongside your saved tabs. To make a standalone desktop executable, run `cargo build --release --locked` and open `target\release\luxogit.exe`. The app uses Git from PATH at runtime.

On Windows, LuXoGit uses Direct3D 11 with precompiled egui shaders. It tries the Windows software renderer (WARP) if hardware initialization fails. To use the previous OpenGL renderer for a launch, set `$env:LUXOGIT_RENDERER = 'glow'` in that PowerShell session before running LuXoGit. Other platforms continue to use OpenGL.

## Try a Linux build

[Download and verify the Linux archive](#download-the-preview). You need an x86-64 desktop with glibc 2.39 or newer, OpenGL on X11 or Wayland, and Git 2.45 or newer on PATH. The folder picker uses the XDG desktop portal and your desktop's file chooser backend. Rust is only needed to build from source.

Run these commands in the download directory, replacing the example version with the one in your filename. Extract into a fresh directory to keep previous samples intact.

```sh
build=LuXoGit-v0.1.0-alpha.11-linux-x86_64
tar -xzf "$build.tar.gz" &&
  cd "$build" &&
  ./setup.sh --check &&
  ./luxogit SampleRepository
```

From a desktop terminal, `./setup.sh` checks the CPU, glibc, Git, graphics libraries and file chooser. Use `./setup.sh --install` to review missing packages and confirm before installation. It uses `pacman -S --needed` on CachyOS and Arch, APT on Debian and Ubuntu, or DNF on Fedora. It leaves software sources and system upgrades to you. Add `--accounts` to either command for optional sign-in checks. On KDE, make sure your existing keyring provides [Secret Service](https://wiki.archlinux.org/title/KDE_Wallet) before using sign-in.

If Git rejects `--no-lazy-fetch`, [upgrade Git](https://git-scm.com/install/linux) before opening a checkout. This unsigned build changes real files and history. Follow `README.txt` to try the included merge first. The sample has no remote. LuXoGit stores settings and tabs in `$XDG_CONFIG_HOME/LuXoGit` or `~/.config/LuXoGit`.

Linux account sign-in can use an existing `git credential-manager`. If it’s missing, run `./setup.sh --install --accounts` and confirm the optional [Git Credential Manager 3.0.2](https://github.com/git-ecosystem/git-credential-manager/releases/tag/v3.0.2) download. Setup verifies the archive and license with SHA-256 and installs under `$XDG_DATA_HOME/LuXoGit/tools/gcm/3.0.2` (normally `~/.local/share/LuXoGit/tools/gcm/3.0.2`). LuXoGit uses this copy across updates and leaves your shell and Git configuration alone. Sign-in still uses `curl`, libsecret and an unlocked [Secret Service keyring](https://github.com/git-ecosystem/git-credential-manager/blob/main/docs/credstores.md) in the desktop session.

The extracted binary launched on Debian 13 with Git 2.47.3 under virtual X11 and Wayland displays using Mesa software rendering. Hardware acceleration, interactive portal dialogs and hosted sign-in still need desktop testing. See the [Linux build and validation notes](LuXoGit%20Design/Engineering/Linux%20build.md) for native build commands and remaining checks.

## Use existing Git credentials

Ordinary HTTPS transfers use Git on PATH and can reuse a global or system [credential helper](https://git-scm.com/docs/gitcredentials). LuXoGit disables interactive prompts during transfers and refuses repository-local helper overrides. If prompted to choose a repository account, **Add account** records an expected username and lets Git supply credentials. Explicit sign-in adds provider identity verification and account features. Linked HTTPS transfers use the verified login exclusively.

To compare terminal Git with the app, run these read-only queries in the affected checkout on Linux. Keep the output private.

```sh
git ls-remote origin HEAD
GIT_TERMINAL_PROMPT=0 GCM_INTERACTIVE=never git \
  -c credential.interactive=false -c http.followRedirects=false ls-remote origin HEAD
```

If only the first works, check whether Git needs a prompt or the remote redirects. Save the login using your existing helper or update the clone URL as appropriate. If both work, try launching the app from the same terminal to check whether the desktop session has a different PATH or keyring environment.

## Connect self-hosted GitLab in a browser

In **Settings → Accounts → + Add account → Self-hosted GitLab**, enter the HTTPS instance URL including any port and installation prefix, then your username. Choose **Browser sign-in** and open **Setup guide** beside Application ID. The guide links to your server and lets you copy the redirect URI.

1. If your team has registered LuXoGit, ask for its public **Application ID** and skip to step 3. Otherwise, [add a user-owned application](https://docs.gitlab.com/integration/oauth_provider/#create-a-user-owned-application) in **Edit profile → Access → Applications → Add new application**. An administrator can instead [register it for everyone](https://docs.gitlab.com/integration/oauth_provider/#create-an-instance-wide-application) in **Admin → Applications → New application**.
2. Name the application **LuXoGit**. Set the redirect URI to `http://127.0.0.1/` including the trailing slash. Leave **Confidential** and **Trusted** off if shown. Select `read_user`, `read_repository` and `write_repository`. Save the application.
3. Select **Back to sign-in**, paste only the public **Application ID** and choose **Continue in browser…**. Authorize on the same computer. For an existing account, start with **Reconnect…**. Choose the verified login under **More → Repository account**.

If registration is restricted or you prefer a personal token, choose **Personal access token → Token guide** on the sign-in form. In GitLab, open **Edit profile → Access → Personal access tokens**. [Generate a token](https://docs.gitlab.com/user/profile/personal_access_tokens/) with `read_user` and `read_repository` for Fetch. Add `write_repository` to push or `read_api` to list private projects. Choose **Sign in with token…** and paste the token only in Git Credential Manager. You can leave the Application ID empty.

If GitLab reports an unknown client, cancel and check that the Application ID belongs to this exact instance. Check the redirect URI and scopes if authorization is rejected.

LuXoGit uses [authorization code with PKCE](https://docs.gitlab.com/api/oauth2/#authorization-code-with-proof-key-for-code-exchange-pkce) and a temporary loopback port. No client secret or Git configuration change is needed. The public ID is saved with the account. Git Credential Manager stores the token pair in the OS credential store. LuXoGit renews it as needed before operations and verifies the username and numeric ID. These browser permissions cover identity and Git transfers.

## Open or clone a checkout

- Choose **+ → Open repository**, press **Ctrl+O** (**⌘O** on Mac) or drop a folder. Each worktree has one tab. Drag a tab to reorder it. With a tab focused, use **Left/Right** to switch, **Shift+Left/Right** to reorder and **Delete** to close. Use **Ctrl+Tab** and **Ctrl+Shift+Tab** to cycle between tabs while editing. Save or discard file and conflict edits before closing a tab.
- Choose **Create repository** on the welcome screen or under **+**. Pick an existing folder outside any checkout and name the initial branch. Existing files stay unstaged.
- Press **Ctrl+Shift+T** to reopen the last closed tab. **+ → Recently closed** and the welcome screen let you choose a worktree. LuXoGit remembers the five most recently closed tabs across restarts.
- A pencil marks a commit draft or unsaved editor text. A dot marks changes on disk and a diamond marks a Git operation in progress. Hover over the tab or focus it with a screen reader for the status. **Recently closed** labels worktrees with a retained **Commit draft** without showing the message.
- Choose **+ → Clone repository** and enter an HTTPS or SSH address or an absolute local path. Check the destination before starting. The parent must exist and the new folder must be free. **Settings → Cloning** sets a default parent for future clones.
- Choose **Settings → Accounts → + Add account**, select GitHub, GitLab.com or self-hosted GitLab, then enter your username. GitHub, GitLab.com and token sign-in open [Git Credential Manager](https://github.com/git-ecosystem/git-credential-manager/blob/main/docs/environment.md). LuXoGit uses `curl` to verify your provider ID. Enter credentials only in the provider or Credential Manager window.
- For **Self-hosted GitLab**, enter the instance URL including any port or installation prefix. Choose **Personal access token → Sign in with token…** and enter a [personal access token](https://docs.gitlab.com/user/profile/personal_access_tokens/) in Credential Manager. Use [`read_user` for identity verification and `read_repository` for Fetch](https://docs.gitlab.com/security/tokens/access_token_scopes/). Push needs `write_repository` and browsing private projects needs `read_api`. Alternatively, [sign in with your instance's public Application ID](#connect-self-hosted-gitlab-in-a-browser).
- Under **Use Git’s existing credentials**, **Add account** saves just the expected username. **Load projects** uses the connected provider or, for a name-only account, a matching `gh` or `glab` login. You can also enter a namespace manually or clone a URL. Unlinking clears LuXoGit’s account selection and project cache. Credentials in the OS store and provider grants must be removed separately.
- Choose **More → Repository account** for this checkout. LuXoGit rechecks the linked login and numeric ID with the credential used for each connected HTTPS transfer. If the project address changes, choose the account again. SSH and name-only accounts use Git’s configured access. The commit author and remote URL stay the same.
- Choose **Load owner picture** in the repository account picker to request the remote owner’s public image. For a local image, open **…** on the remote in the sidebar or focus it and press **Shift+F10**. Choose a PNG or JPEG up to 4 MiB and 2048 × 2048 px. LuXoGit saves a thumbnail for this checkout and remote. A globe appears when no matching thumbnail is available.

## Resume your workspace

LuXoGit saves the open worktrees, their order and the active tab as you change tabs. Launch without a folder argument to resume where you left off. Quitting through the window also saves the latest window size or maximized state and view settings. Each tab remembers its sidebar sections, history scope, selected commit, graph position and Back history. The inspector remembers the comparison parent, file, filters and patch position. Working Changes returns to the selected file and staging side when available.

LuXoGit reads each checkout from Git again. If you switched branches, detached HEAD or edited files elsewhere, you’ll see that state. Unavailable worktrees are skipped with a notice. Close all tabs before quitting to start at the welcome screen next time.

LuXoGit keeps `session.json` under `%LOCALAPPDATA%\LuXoGit` on Windows and `$XDG_CONFIG_HOME/LuXoGit` or `~/.config/LuXoGit` on Linux. The quit prompt still covers unsaved edits and commit messages. Drafts, file contents and pending Git actions stay out of the session file.

Choosing **Cancel** while restoring tabs keeps the tabs that already opened and leaves the saved session intact. Automatic session saves pause after cancellation, an incomplete restore or a newer save from another window. At quit, choose **Keep working**, **Quit without saving session** to retain the disk copy, or **Back up, replace session and quit** to save this window and keep the previous file beside it as `session-backup-*.json`.

## Browse history

- Use **Find** in the toolbar or press **Ctrl+F** in the graph to search subjects, branches, authors and commit IDs. Choose **All branches** in the graph header to limit the walk to a local branch or restore the full graph. Changing the history scope leaves the checkout in place.
- **All branches** includes commits reachable only through a stash’s base. **Find** searches the same snapshot until refresh.
- Reopen **Find** to resume the last search in this worktree. LuXoGit keeps the query, filters and position in memory for the session. It checks the selected commit against the current history and warns if the match is gone. Press **Down** and **Enter** to inspect the next match or choose **Clear search** to start over.
- With a text diff or file focused, **Ctrl+F** searches the displayed lines for literal, case-sensitive text. This includes unsaved edits in **Full file**. Press **Enter** for the next match or **Shift+Enter** for the previous one. **Esc** returns to the document and keeps your edits.
- Click a branch or tag to find its tip. During a long jump, choose **Cancel jump**, press **Esc** or select another commit to stop the jump. The green checkmark stays on the checked-out branch. Click the branch in the toolbar to return to HEAD.
- Click a row, or use **Up**, **Down** and **Enter** to inspect a commit. **Esc** closes the inspector.
- Choose a parent to compare a merge against it. The inspector previews the first file. Select another path to see its patch, or expand the file list to compare addition and deletion counts. Use the **Tree** and **List** icons to switch views without losing the comparison.
- Drag across a diff and press **Ctrl+C** to copy the selection. Right-click for **Copy selection** or **Copy diff**. In Working Changes, clicking a changed line stages or unstages it by default. Turn on **Layout → Use buttons for line staging** to make clicks in the text safe for selection. Use the adjacent **Stage line** or **Unstage line** button to move one logical line, even when it wraps.
- After following a branch, search result or parent, use **← Back** or **Alt+Left** to return to the previous selection and scroll position. A missing selection keeps its ID available to copy or find.
- Click the description below a commit subject to read or copy it. Filter a rename by either path. For a binary file, the patch pane shows its type and size when available.
- Hover or focus a tracked branch for local ahead and behind counts. A recorded fetch time comes from the remote branch’s reflog. A fetch that moved no tips may leave no record.
- The active tab refreshes after local edits, staging and commits settle. Switching tabs checks that worktree again. These checks never fetch from a remote. Press **F5** for a manual refresh.
- If another editor changes a file while you type, LuXoGit keeps your draft and flags the disk change. Choose **Reload from disk** to compare versions before replacing your text.
- Open **Browse** in the inspector to explore every tracked path at the selected revision. In a partial clone, **Unavailable locally** marks files whose contents are missing. You can filter paths and read local files offline.
- **File history** follows Git’s rename detection. **Blame** links lines to the commit that last changed them. **Shallow** marks lines whose last change is unknown. Run `git fetch --deepen=1` and refresh history to look further back. **Patch** uses the first parent. **Back** returns to the previous path and revision. Supported PNG and JPEG comparisons share zoom and show both dimensions.
- In **Find → Filters**, combine inclusive UTC commit dates, a literal path and case-sensitive text added or removed in a patch. **Find → Reflog** lists this worktree’s HEAD movements. Create a recovery branch at a surviving commit without switching branches.
- File history and patch-text searches show merge changes relative to the first parent.

Browsing reads local branches, remote-tracking refs, tags and HEAD without fetching. Patch previews and the whole-file viewer have a 512 KiB limit.

### Review code with Difftastic

Select **Structural** beside the filename in a commit, branch comparison or merge preview. A narrow header puts the choice in the **Unified** dropdown. Wide panes align the two revisions side by side. Narrow panes show changes inline. The highlights follow syntax, so reformatting a call and changing one argument can highlight just that argument.

**Unified** is the default and shows the complete Git patch, including whitespace and final newlines. LuXoGit remembers the choice per worktree. Counts always come from Git. Working Changes, staging and conflict resolution use their existing views.

Choose **Install Difftastic** on first launch or in **Check dependencies** to get [Difftastic 0.72.0](https://github.com/Wilfred/difftastic/releases/tag/0.72.0) for Windows x64 or Linux x86-64. The installer verifies the SHA-256 before extraction. On Windows, the same installer is available as `./tools/install-difftastic.ps1` from the source checkout. On Linux, use `./setup.sh --install --difftastic` from the extracted folder.

LuXoGit checks `LUXOGIT_DIFFT` first, then its private copy under `%LOCALAPPDATA%\LuXoGit\tools\difftastic\0.72.0` or `$XDG_DATA_HOME/LuXoGit/tools/difftastic/0.72.0`, then PATH. Set the override to an absolute executable path or unset it and restart. The version is pinned because the JSON format is experimental.

Structural compares two local Git snapshots in a temporary directory, up to 512 KiB per side. The Git patch stays available during loading and takes over for unsupported files, formatting-only edits, a missing helper or a timeout. Switch back to Unified to inspect every change.

## Stage, edit and commit

- Open **Working Changes** at the top of history, or choose **Changes**. A dashed line runs from the plus sign to the checked-out commit, even when other branches have newer commits. Select a file to inspect its patch. **Esc** returns to the graph, then closes the panel. **Enter** reopens the focused row.
- In **Tree**, choose **Stage folder** or **Unstage folder**, or drag a folder to the other group. The count includes changes in subfolders, even when collapsed. Click the folder name to expand or collapse it. Clear the path filter and save any conflict resolutions in the folder before staging it.
- Drag a path between **Unstaged** and **Staged**, use the file buttons or choose **Stage all** or **Unstage all**. With an eligible text file selected, click a changed line or hunk heading to move just that change. Press **Space** on a focused file to stage or unstage it. A partially staged file appears in both groups and counts once in the graph. Use **Show staged** and **Show unstaged** above its patch to compare the two versions.
- If **Stage all** or **Stage folder** finds nested Git repositories, review the excluded paths and confirm **Stage remaining paths** to stage only the other changes in that group or folder. Review local edits inside each nested repository and use Git in the parent to stage any intended commit pointer changes. Explicit file selections still succeed or fail together.
- In Tree or List, **Ctrl-click** or **Ctrl+Space** toggles a file in the selection. **Shift-click** selects a range of visible files. Use **Stage selected** or **Unstage selected**, or press **Space** on a selected file. Check the count before applying the selection.
- A path filter changes which files you see. **Commit**, **Ctrl+Enter** and **Commit & Push** include every staged file. When the filter hides staged paths, choose **Review all** beside the message to reveal them and keep your draft.
- For PNG and JPEG files, **Staged** compares HEAD with the index and **Unstaged** compares the index with your working copy. Zoom and **Fit** apply to both sides. Image actions affect the whole file. Previews have a 12 MiB limit per version and a decoded image size limit.
- Double-click a file, press **Enter** or choose **Open large viewer** in history to open its **Diff**. The comparison uses the selected parent in history, HEAD and the index in **Staged**, or the index and disk in **Unstaged**. Unsaved edits stay out of the diff. Choose **Full file** to read or edit. Clicking another filename keeps the current mode. Closing and reopening starts in **Diff**.
- In **Full file**, green lines show additions and red marks show deletions. From a historical or staged snapshot, **Edit working copy** loads the file on disk. **Create working copy** can restore an absent file from the snapshot. **Ctrl+S** saves to disk. Stage the resulting edits separately.
- **Read only · Path unavailable** means you can still read the snapshot, but LuXoGit cannot safely create, edit or restore a file at that path. This can happen when a folder replaces a file or a file replaces one of its parent folders.
- To recover an existing text file, open its historical **Full file** and choose **Restore this version…**. Compare the disk contents with the source commit, then confirm **Restore working file**. Staged changes stay in the index. If the file, staging or checkout changes, compare again before restoring.
- If the working file changed while you were editing, a failed save keeps the draft open. Use **Copy draft**, **Export draft** to a new file, or **Reload from disk** to compare the changes. After accepting a reload, **Ctrl+Z** restores your previous text while the editor stays open.
- Enter a summary and optional description. If a merge, cherry-pick or revert needs its own message, LuXoGit sets your draft aside and restores it when you finish or abort. **Commit** records only staged work. With a message field focused, **Ctrl+Enter** submits an ordinary local commit. The shortcut is disabled for Commit & Push and operation-specific actions. For a local branch, use the arrow beside Commit to choose **Commit & Push** and review the remote and branch. Selecting the action leaves the index intact until you click the main button. A rejected push leaves the new commit local.

## Stash and sync

- Select a purple **stash@{n}** row in history or expand **Stashes** in the sidebar to review a saved entry. **All branches** shows stashes by save time. Each purple dotted line leads to the stash’s base commit. When the working tree is clean, the newest stash based on the checked-out commit uses the first lane, with a straight dotted line down to that commit. A single-branch view shows matching stashes just above their bases. If a newer stash appears, the review follows your selection by object ID. If that ID disappears or becomes ambiguous, refresh and choose again.
- **Delete stash…** removes the reviewed entry after confirmation. The working files and index stay untouched. A stash retained after a conflict still uses **Drop saved copy…**.
- In **Stash**, check the files to set aside. Each selected file includes its staged and unstaged changes. **Tracked** selects or clears all eligible tracked files. Untracked files are opt-in. Rows marked **Keep** stay in the checkout.
- Nested repositories stay on disk. **Staged pointer only** saves the commit ID staged in the parent and resets that index entry. The child keeps its checkout and edits. Stash edits inside the child repository separately.
- If restoring a tracked path would overwrite an untracked file marked **Keep**, move the file out of the way and review the stash again.
- Git can hide edits on paths marked `assume-unchanged` or `skip-worktree`. Stashing all visible files leaves unrelated hidden paths alone. If a save, Apply or Pop could touch a flagged path, LuXoGit stops so you can review the file and its flags in Git. This includes possible rename destinations when the checkout has changed since the stash. You can still inspect the stash.
- Select a file in a saved stash to see what was staged, what changed afterward and any untracked additions. This preview works even with local edits. To restore, open **Pop** on a clean checkout and select a stash. **Apply** keeps it. **Pop stash** removes it after successful application. If a conflict occurs, the saved copy remains available while you resolve the files in Changes.
- **Fetch immediately**, **Pull immediately** and **Push immediately** are on by default. You can turn each one off independently in **Settings → Git → Confirmations**. Saved choices stay in effect. Hold **Shift** while clicking Pull or Push to review once.
- **Fetch** updates all branches on the selected remote, or just the configured branch for a remote added with `git remote add -t <branch>`. With a single hosted remote and a selected account, it skips connection review by default.
- **Settings → Repository → Fast-forward branches on manual fetch** is off by default for each checkout. Turn it on to advance local branches strictly behind their configured upstream on that remote. Fetch skips diverged branches and branches checked out in other worktrees. The current branch needs a clean checkout, **Pull immediately** on and **Always preview merges** off. Scheduled fetches still update only remote-tracking refs.
- **Pull** fetches the tracked upstream and applies clean fast-forwards by default. **Always preview merges** still requires review before updating files. In the review, check incoming and outgoing counts, choose **Compare** to inspect both tips or **Fast-forward** to take a clean update.
- Under **Settings → Repository → When branches diverge on pull**, choose **Ask every time** (default), **Merge** or **Rebase**. LuXoGit stores the choice in your desktop profile. Linked worktrees can each use a different preference.
- With **Ask every time**, choose **Merge** to keep both histories or **Review rebase** to see how local commits would replay on the fetched tip. Hold **Shift** when choosing Merge to preview once. Conflicts and blockers always open a preview.
- A saved **Merge** or **Rebase** choice opens that review when the branches diverge. Switch with **Review rebase** or **Review merge** for this pull only. **Start merge** or **Start rebase** confirms the operation. **Close** leaves the local branch and your files untouched. The fetch may already have updated remote-tracking branches.
- **Push** shows where the current branch will go. One click sends commits to a known, fully visible tracked destination on a local remote or with a connected HTTPS account. A clipped destination or account, an unverified login or a new branch requires review. **Push** and **Commit & Push** only create a new branch or fast-forward an existing one. If the server branch changes or disappears during review, fetch and compare again before retrying.
- A first push sets tracking only when the branch has no tracking settings. An existing upstream, including a local branch, stays in place. If tracking changes during review, refresh and check the destination again.
- After a successful push with a verified GitHub or GitLab account, choose **Create or view request…** to inspect requests for the published branch. Check the target or enter one if the project has no known default. To create a request, enter a title, review the account and branches, then confirm.

## Switch local branches

- Open the branch dropdown in the toolbar to switch branches or start a new one. **Filter branches…** searches local branches and known remote-tracking branches without fetching. Choose a remote result to review its local tracking branch. **All branches** controls the history scope separately.
- When branches share a commit, open **+N** in the graph. Click a local branch once to check it out. Right-click a name or focus it and press **Shift+F10** to open its actions without switching.
- **Double-click a local branch label** in the graph or sidebar to switch the working tree to that branch. You can also focus the label, press **Shift+F10** and choose **Checkout** followed by the branch name. After Git confirms the switch, the toolbar, sidebar and graph show the checked-out branch.
- A single click inspects the tip. Starting a drag cancels a pending double-click. Dropping a branch opens a menu or a comparison. Expand a remote under **Remotes** and double-click its branch to choose an existing tracking branch or create a local one.
- LuXoGit uses `git switch` without forcing, stashing or updating submodules. Git can carry unrelated edits across a switch. Overlapping changes, ignored files that would be overwritten, active operations, moved tips and branches held by other worktrees can block checkout.
- If local edits block checkout, choose **View changes** or **Stash…**. Stashing still requires review. Retry checkout when ready.
- If another worktree already has that branch checked out, LuXoGit shows its folder. Choose **Open in new tab** or **Switch to tab** if it’s already open. **Dismiss** leaves you in the current worktree. Opening the other worktree leaves both branches and their edits in place.
- For a hook that might run, choose **View hook**, **Cancel**, **Allow once** or **Always allow for this repository**. Allow once applies to the whole operation, including repeated calls during a rebase. Cancelling a later step leaves earlier steps in place.
- **Settings → Repository → Git hooks** lists each hook separately. Choose **Ask before running** to clear approval or **Block** to stop operations that may run it. Local approvals apply to the worktree, hook name, path and contents. Existing checkout approvals carry over.
- Hooks can run arbitrary programs and access credentials available to Git. Review scripts they call too. Changes to those dependencies do not trigger another prompt. LuXoGit checks the approved file again before execution and reports failures even when Git keeps the completed change.
- Supported files in the Git hooks directory or `core.hooksPath` include `post-checkout`, `pre-commit`, `prepare-commit-msg`, `commit-msg`, `post-commit`, `pre-merge-commit`, `post-merge`, `pre-rebase`, `post-rewrite`, `pre-push`, `reference-transaction` and `post-index-change`. Git determines which hooks fire. Previews never grant approval. Amend stops if a hook changes the reviewed tree or message.
- Use Git outside LuXoGit for config-defined hook events, hook files larger than 1 MiB or affected content filters. The active tab refreshes after the operation.

### Manage branches

Right-click a label in the graph or sidebar, or focus it and press **Shift+F10**. Choose **Rename branch**, **Set upstream**, **Unset upstream** or **Push branch** for that specific name. A rename keeps its tip and leaves the server name alone. Tracking and publishing are separate actions.

**Delete local branch** checks reachability against your chosen integration target and honors Git’s normal deletion rules. **Bulk branch cleanup** excludes checked-out and unmerged branches and reports each result. A remote-tracking label offers **Delete remote branch** with a server-tip check and **Prune stale branches** for obsolete local records on that remote. See [Branch management](LuXoGit%20Design/Experience/Branch%20management.md).

## Discard changes and correct commits

- In **Changes → Unstaged**, right-click a file and choose **Discard changes…**. Use **Ctrl-click** to select several files or **Shift-click** to select a range. Review the paths before confirming. Tracked files return to their staged versions. Deleting untracked files permanently requires a separate checkbox.
- To discard only part of a file, open its diff and choose **File → Discard hunks or lines…**, then select a hunk or changed line.
- Right-click a single file in Changes and choose **Ignore file** or **Ignore containing folder** to review a rule for the root `.gitignore`. **Stop tracking** stages the file’s removal and keeps it on disk. **Delete and ignore** requires confirmation and permanently deletes only the selected untracked file. If a nested rule overrides the new rule, the file stays on disk and the root rule stays in place.
- Under **Changes → Actions**, amend the latest message with or without staged work, undo a clean unpublished single-parent tip, or revert it. Undo restores the previous message to the composer and leaves the patch staged. Amend refuses signed or specially encoded commits.
- In a shallow clone, fetch more history before amending, reverting, cherry-picking or exporting a patch for a commit whose parents are missing. This also applies to every commit in a cherry-pick sequence. Run `git fetch --deepen=1` in the checkout and refresh. **Force push with lease** needs the complete history to list displaced commits. Run `git fetch --unshallow` against a complete source before reviewing it.
- Right-click a graph commit to **Revert** it in a new commit or **Reset** the current branch. Choose a mainline parent for a merge revert. **Soft** preserves staged and working changes. **Mixed** replaces the index too. **Hard** also updates files and can destroy local edits. Read the affected paths and obstructions before confirming. Publication warnings use local remote-tracking refs.

## Repository tools

Open **More → Repository tools…** in the current tab. The review shows the worktree and inputs. A changed checkout or destination may require a new review.

| Section | Workflows |
| --- | --- |
| **Repository** | Add, rename, redirect or remove remotes. Create lightweight or annotated tags, push one tag, or delete a tag locally or remotely. Inspect author settings and their sources. Set or clear local overrides. Opt into automatic fetch for a named destination while the checkout is open. Pause it here. |
| **Repository** | Create a linked worktree on a free local branch. Close its tab before requesting removal. Local edits, ignored files and pending operations block removal. So do paths marked `assume-unchanged` or `skip-worktree` in that worktree, because Git can hide edits to them. **Commit signing** uses your configured Git signing format and a selected key. Verify a signature by revision. |
| **Repository** | Export a staged or committed patch, optionally limited to one file. **Apply patch** changes working files only. Review refuses the whole patch if it contains submodule pointer updates, executable-bit changes the checkout cannot represent, or hunks without enough context to place safely. For a context warning, export the patch again with surrounding lines. |
| **Advanced** | **Force push with lease** shows the total number of displaced commits and lists up to 64 per page with full IDs and shortened subjects. Use **Previous page** and **Next page** to inspect the list. Confirming applies to the entire range. An intervening fetch cannot change the approved server ID. **Bisect** checks out candidates for manual testing. Mark each good, bad or skipped, then finish to return to the original checkout. **Git Flow** previews feature and release branches with editable names and prefixes. Finish keeps the source branch. Completed steps remain if a later step stops. |
| **Advanced** | **Interactive rebase** accepts up to 256 linear commits. Load the rows, reorder them and change the leading verbs. **Edit** and **reword** pause for **Amend stopped commit**. **Cherry-pick sequence** accepts 2–256 non-merge IDs in order. If a pick is already applied and Git pauses with no changes, review **Skip empty pick** to keep earlier picks and continue with the rest. Resolve conflicts in Changes, save and stage, then return to the same tool for **Continue** or **Abort**. While paused, **Edit result** reopens the original comparison even if staging left no changed file. Stage any edits again before continuing. |
| **Integrations** | Inspect Git LFS pointers and the standard object cache, review tracking a pattern or fetch objects. Inspect and update individual HTTPS or SSH submodules. These tools use their own Git credentials. Choose trusted external programs that wait until closed. Diff receives two temporary copies. Merge receives base, current, incoming and result paths. Review the result before saving and stage it separately. |
| **Integrations** | Save a named custom action with an absolute executable and one argument per line. Use `{file}`, `{ref}` and `{commit}` for the displayed selection. Arguments are stored in the local profile, so leave credentials out. Review the expanded command before running it. |
| **Integrations** | Select a verified HTTPS account to open a GitHub pull request or GitLab merge request between published branches in one project. Under **Pull / merge requests → Inspect and review**, choose **Browse open requests**. Use **Next** and **Previous** to change pages. Select a row or enter a number to load its diff. Posting a comment requires preview and confirmation. **Branch protection** reads existing rules. With appropriate permission you can change administrator enforcement on GitHub or force-push restrictions on GitLab. |

**More → Terminal** opens a shell in the active worktree. Type after `>` and press **Enter** to run a command. Click beside the prompt to resume typing. Use **Up** and **Down** to recall and edit earlier commands. Moving past the newest command restores your unfinished line.

On Windows and Linux, select text and press **Ctrl+C** to copy it. With the prompt focused and nothing selected, **Ctrl+C** interrupts the foreground command and keeps the shell in its current folder. On Mac, use **⌘C** to copy and **Control+C** to interrupt. On Windows this includes commands running inside `cmd.exe`, such as a **FOR** loop. Programs can handle or ignore the interrupt. LuXoGit refreshes local changes automatically. Press **F5** to refresh immediately. Full-screen terminal programs and interactive credential prompts require a separate terminal.

**Hide** keeps the shell, history and unfinished command in that tab. **End session** clears them. Closing a tab or quitting lists the affected terminals, including hidden ones. Choose **Return to terminal** to resume typing, **Cancel** to keep working, or explicitly end the session to close.

See the [desktop roadmap and verification notes](LuXoGit%20Design/Product/Desktop%20feature%20roadmap.md) for scope and remaining checks.

## Check out a commit

- Right-click a graph row or focus it and press **Shift+F10**. The menu follows that row even if you’re inspecting a different commit. Choose a local branch by name to switch to it, **Compare with HEAD** to review changes, or **Copy commit ID** for the full ID.
- Choose **New branch in worktree…** on a graph row or branch label to leave this checkout and its edits in place. Enter a new branch name, choose the parent folder and adjust the suggested subfolder. Review the starting commit and destination before creating the checkout. The new tab opens on that commit. Closing the tab leaves the worktree on disk.
- When adding a worktree, LuXoGit checks the entire destination tree for content filters. Use Git outside LuXoGit for filtered checkouts.
- Choose **Checkout commit…** or double-click a tag to see the snapshot and its short ID. Confirm with **Checkout commit** to enter detached HEAD. **Esc** cancels before switching.
- To keep working on a branch, choose **New branch here…**, enter a local name and select **Create and switch**. Clear **Checkout after creation** to create the branch and remain on the current one.
- While detached, new commits belong to no branch. Use **Create branch here** in the toolbar to keep them before switching away. Double-click a local branch to return to it.
- Before removing a detached worktree, make sure a branch or tag still reaches its tip.

## Compare branches and review a merge

- Drag a branch label in the graph or sidebar onto another local branch. You can also drop it on the checked-out branch in the toolbar. Right-click a label, press **Shift+F10** with it focused, or use **More** to pick an operation and both refs. **Esc** cancels a drag, dismisses the menu or returns from a review to history.
- Dragging `feature/share` onto `main` makes `feature/share` the source and `main` the target. **Compare branches** shows the patch from the target tip to the source tip. **Swap sides** reverses the comparison. **Commits** lists the commits unique to each side. Select one to inspect it in history.
- For two local branches, choose **Mark reviewed** on each file you finish. **Unreviewed only** hides marked files. Use **Mark unreviewed** to undo one mark or **Clear marks** to reset that comparison. Progress stays in this worktree’s local preferences and follows the exact tips, direction and range. Opening a patch alone leaves the count unchanged.
- Choose **Merge feature/share into main** to apply a clean fast-forward or two-parent merge immediately when `main` is checked out in this tab. Conflicts, an uncertain forecast, a blocked checkout or an inactive target open the preview. Hold **Shift** when choosing Merge for a one-time preview. Enable **Settings → Merges → Always preview merges** to review every merge.
- If another worktree has `main` checked out, choose **Review in main’s worktree**. LuXoGit opens or focuses that tab, carries over the preview and rechecks both branch tips and the target’s local changes. Your original checkout stays in place. Choose **Fast-forward main** or **Start merge** there to confirm.
- In the preview, **Incoming files** compares the common ancestor with `feature/share`. **Target changes** compares it with `main`. These views require a single verified merge base. Select a file in either view to read its patch.
- In a compact comparison, choose **Previews** or press **F2**. Use the arrow keys and **Enter** to preview a merge into the target or a rebase of the source onto the target. **Esc** closes the menu.
- Press **F1** or choose **Details** to read the full branch names, commit IDs, conflict forecast and any blockers. **Esc** returns to the preview.
- The preview distinguishes an up-to-date branch, a fast-forward, a two-parent merge and histories without a verified common ancestor. **Conflicts** lists paths Git predicts would conflict. A missing forecast is reported separately. Local edits and in-progress operations appear as warnings. **Recheck** reruns the review. If a tip moved, use **F5** and choose the pair again.
- Drop a branch on a commit row outside a label, a tag or a remote-tracking ref for comparison only. A drop by itself never moves a branch.

Conflict prediction uses Git’s `merge-tree --write-tree` with a temporary object directory. Unsupported Git versions and custom merge drivers can prevent a forecast. The [Folio example](LuXoGit%20Design/Reference/The%20Folio%20merge.md) demonstrates why a tip diff and the incoming files can differ.

### Fast-forward a local branch

1. To review a fast-forward first, drag the source onto the target and hold **Shift** while choosing **Merge**. If the target is an ancestor of the source, the preview shows the current and proposed commit IDs. **Already up to date** means there is nothing to apply.
2. If a different branch is active, choose **Review in main’s worktree** when available. Otherwise, **Checkout main** switches this worktree to the target and rebuilds the preview. If you cancel after switching branches, **Return to** offers a normal checkout of your previous branch.
3. Review the incoming files and choose **Fast-forward main** to confirm. LuXoGit uses `git merge --ff-only` with the reviewed commit ID, selects the new tip and shows the old and new IDs. The source stays in place. No merge commit is created.

Fast-forwarding requires a clean index and worktree, including no untracked files. An active operation, an ignored file in the way, affected content filters, merge hooks or custom merge settings can block the action. LuXoGit checks again at confirmation and never automatically stashes or forces the update. If a branch moved, choose **Refresh preview** to reload the pair and review it again.

### Merge diverged branches

- Check out the target when prompted and review the refreshed preview. **Start merge** can create a two-parent commit immediately if Git merges cleanly. When Git pauses, LuXoGit opens the first supported unresolved text file. You can also choose **Changes → Resolve**. Use **F7** and **Shift+F7** to move between changes in the file.
- Choose **Use hunk** above either side to take that block, or **Use deletion** to take the empty side. This replaces only the selected source lines in that block and preserves manual edits. Use the line checkboxes to mix both sides or edit **Merged file** directly. One **Undo** reverses a whole hunk choice.
- For a text conflict in an existing file, the draft starts with **Current** inside each marked block and keeps Git’s automatic changes elsewhere. **Save result** can keep an old reference if you leave a block unchanged. Review **Incoming** for each block and edit the result as needed.
- For Folio’s simple toolbar array, **Combine items** joins independent additions. Ambiguous changes require manual editing. **Save result** writes the working file and leaves staging to you. **Edit result** reopens it. After changing a saved result, stage it again.
- Changes shows unresolved files and saved results awaiting staging separately. **Next unresolved file** or **Alt+N** reveals the next conflict, clearing a path filter when necessary. With only saved results left, **Review saved results** takes you to the next Stage button. **F7** and **Shift+F7** navigate changes inside a file. **F5** refreshes file counts while preserving the open draft.
- If another editor changes a conflicted file, **Reload from disk** shows the disk changes, your draft and the proposed result. **Keep editing** preserves the draft. After confirming a reload, **Undo** brings your previous draft back. **Copy draft** and **Export draft** let you keep a separate copy. Export requires a new filename.
- Check every staged path, both parents and the message before **Finish merge**. LuXoGit uses Git’s configured comment prefix to remove conflict notes from the suggested message. Lines you type in the composer stay in the commit even if they start with that prefix. After the merge, **Inspect commit** opens the result and **Compare changes** compares the actual old and new tips.
- If both branches renamed one file to different paths, choose **Resolve** to open **Competing renames**. Choose the destination and file contents independently. **Review removals…** lists what stays and what goes. **Cancel** leaves the files and index untouched. **Save result** updates the working files. Use **Edit result** to change your choice before staging, then **Stage** the chosen file to resolve all three paths together. If a destination changes, choose **Start fresh review**.
- **Abort merge** lists the paths at risk. **Export work…** creates a new JSON file outside the checkout with tracked text, staging status and the edited message. It excludes untracked files. Binary or unsupported content, snapshots over 512 KiB and combined text over 16 MiB can prevent export. Keep the file private and use it for manual recovery.
- When both sides add ordinary text, the editor shows the two additions without a common version. For binary files, other encodings and modify/delete conflicts, choose **Use current** or **Use incoming**. **Export version…** copies the original bytes to a new file outside the checkout. **Save deletion…** requires a second confirmation. Save first, then stage in Changes.
- The whole-file chooser accepts regular, non-executable PNG and JPEG files beyond the 8 MiB limit that applies to other files. For ambiguous renames, links, submodules, unsupported modes, unsafe transformations or unexpected disk changes, use **Copy details** to keep the list of unmerged paths, stages and file modes. Resolve externally and refresh.
- Compare image conflicts under **Current** and **Incoming**. Each preview shows its original pixel dimensions. **Fit**, **−** and **+** control both images together. Click the percentage for actual size. Previews are unavailable above 32 MiB or when decoded images exceed the display limits. You can still use **Export version…** to inspect the original bytes, choose **Use current** or **Use incoming**, and **Save result**. Stage separately after checking the result. **Back to Changes** cancels the selection.

#### Check references after a back-merge

When merging `main` back into a feature branch, search for old paths and run the application’s tests, even after a clean merge. In a [back-merge regression test](core/tests/resolve.rs), moving a rules file to a server updated the shared client. A consumer added only on the feature branch still referred to the removed file. LuXoGit and native Git produced identical trees. Neither can infer how the new consumer should fetch rules.

In a second test, the shared client had a conflict on another line. The automatic reference update survived editing, saving, staging and committing.

If the rules line itself conflicts, keeping **Current** can leave the old path in place even as Git updates `mode`. Compare **Incoming** with **Merged file** and verify the rules path before saving. Without the original commits and resolution steps, the cause of a particular stale reference remains unknown.

### Squash or cherry-pick

- Choose **Squash merge** after dropping a branch on a local target. Review the combined changes and message in Changes before **Create squash commit**. The resulting commit has one parent.
- Drag a commit row to a local branch or choose **Cherry-pick** from its context menu. Select the comparison parent for a merge commit. Confirming a clean cherry-pick creates the commit immediately. For conflicts, save and stage the results before continuing. Pending squash merges and conflicted cherry-picks also offer an abort action.
- For a sequence, focus a graph row, press **Shift+F10** and choose **Add to cherry-pick sequence**. Close the list to collect more commits in this tab. Choose **Edit cherry-pick sequence** to remove or reorder entries. Review 2–256 distinct non-merge commits in replay order and check the destination before starting. If the branch or its tip changes, return to that destination or clear the sequence. Manual ID entry remains available in Repository tools.

## Review and run a rebase

- Drag one local branch onto another and choose **Rebase feature/share onto main…**. The dragged branch would move onto `main`, which stays in place. The dashed lane shows the proposed replay. Opening the preview leaves the checkout and refs unchanged.
- Read the original commits oldest first. Select a row to inspect that commit in history. **Published** means a local remote-tracking ref contains it. LuXoGit never fetches to check this. **Already applied** marks an equivalent nonempty patch on the target. Git keeps commits that were empty when created.
- The preview checks up to 32 candidates at first. **Show more commits** adds up to 32 more and resumes from the last checked step if the replay inputs are unchanged. Git applies each change to temporary trees using `merge-tree --merge-base`. The first predicted conflict lists the affected paths. Later changes stay unchecked because their result depends on the resolution. Unsupported Git versions or custom merge drivers can prevent prediction.
- **Swap sides** reverses the plan. **Recheck** checks the pinned tips and local state again. Use **Compare** for histories without a single verified base or when the source range includes merge commits.

- For a supported linear replay, check out the source when prompted and review the plan again. **Start rebase** can rewrite local commits. If Git stops, save and stage each resolution before **Continue rebase**. Review the warning before **Skip commit** or **Abort rebase**. Publishing is a separate action.
- If an ignored file appeared during a pause, **Continue rebase** and **Skip commit** stop when a later commit would overwrite it. Move the named file aside and try again.
- If a patch becomes empty during replay, for example after an upstream squash, Git pauses. Review the commit in Changes. **Skip commit** omits it and replays the remaining commits. **Abort rebase** restores the original branch. Both actions require confirmation.

## Move the inspector

- Choose **Layout → Beside** for a tall graph or **Layout → Below** for a wide diff. Drag the dividers to resize the graph, file list and patch. **Layout → Reset pane sizes** restores the responsive proportions for this repository while keeping the dock, sidebar visibility, file view and sort order. Small windows fold the sidebar and use the full workspace for details when neither split fits.
- Folders start expanded in **Tree** view. Turn on **Layout → Collapse folders by default** to start with folders closed in Working Changes, commit details and comparisons for this worktree. Click a folder to toggle it. Filters temporarily open matching folders.
- Filter by path or change status in **Tree** or **List**. **Expand files** gives the files and diff the whole workspace. Choose **History** or press **Esc** to return. Your commit, comparison parent, file, filters and diff position follow you between layouts.
- **Right** enters details from the graph. Select a file to read its patch. In List, click **Path** or **Status** to sort and click again to reverse the order. **Left** returns from a file or patch to the graph. **Layout → Hide details** or **Esc** closes details. Reopen the same commit to resume reading.

LuXoGit remembers the split, pane sizes, sidebar, Tree or List preference and list sorting separately for each worktree. When you quit, LuXoGit checks all tabs for unsaved file edits, conflict resolutions and typed commit messages, including messages in recently closed tabs. Choose **Review** or **Reopen** to return to a draft, or copy a commit message directly. Save file and conflict edits first to enable **Keep drafts and quit** for messages. **Discard and quit** clears the listed drafts. Wait for any active writes to finish before quitting.

After a short typing pause, LuXoGit encrypts commit messages and their original branch and commit in the `commit-drafts` folder next to `session.json`. Windows uses your account’s Data Protection API. Linux stores the encryption key in your desktop’s Secret Service keyring. macOS stores it in your default Keychain. Keep the original account, profile and keyring available for recovery.

LuXoGit upgrades older drafts when it opens your profile, including drafts from closed worktrees. If protection is unavailable, new messages stay in memory and older files may still contain plain text. Unlock your keyring and choose **Retry**, or copy your message before quitting. Damaged files are left untouched.

Switching branches or entering detached HEAD sets your message aside and opens a fresh composer. Choose **Review draft** to check the original and current branches, then **Keep aside** or **Use here**. **Next draft** cycles through messages for the worktree.

If you undo another commit or start a conflicted merge with a draft already paused, LuXoGit keeps the older draft under **Review draft** with its original branch and commit.

A receipt with a commit ID confirms that Git created the local commit even if the push or history reload failed. Press **F5** to refresh a stale view without submitting the commit again.

On reopening a worktree, select **Review saved draft** to see its original branch and commit. Choose **Restore draft**, **Replace current text** or **Discard saved draft**. Restoring resets the action to a local commit and leaves the index untouched. Committing or clearing a message removes its saved copy.

## Customize the graph

- **Layout → Accessibility…** previews high contrast and 80–200% interface zoom. Use **Ctrl+Shift+H** for contrast, **Ctrl+Plus** or **Ctrl+Minus** for zoom and **Ctrl+0** to restore 100%. A small window temporarily limits zoom to keep a 760 × 480 working area.
- Choose **Layout → Graph columns** or right-click a heading. Reorder columns, toggle optional fields, set widths in pixels and choose how to show authors. The graph stays on the left and Subject fills the remaining space. Sample authors have local portraits. Other authors use initials.
- Drag a heading or use **Shift+Left/Right** with the heading focused. Drag a divider to resize or double-click it to fit visible values. Header gestures save on release. Narrow windows temporarily hide columns without changing the saved layout.
- Use the **Date** heading for **Relative**, **Date and time**, **Hybrid** or **Customize**. Hybrid shows relative time for seven elapsed days by default, then switches to `dd.mm.yyyy HH:mm`. Try `yyyy-MM-dd HH:mm:ss` or `ddd, d MMM yyyy 'at' H:mm`. Dates use the committer’s timestamp in your local time zone. Hover the row for its recorded offset.
- In the editors, **Apply** keeps the preview and **Cancel** or **Esc** discards it. A pattern edited inside Graph columns stays in preview until you apply the whole panel. **Reset columns** also resets the date format.
- Stashes use separate dotted lines by default. Turn on **Layout → Share stash lines by commit** to stack stashes saved on the same commit along one line. Each row still opens its own stash. Choose **Apply** to save this across repositories or **Cancel** to undo the preview.
- Choose **Layout → Graph curves** for **Rounded 90°** or **S-shaped Bézier**. Click a style or preview with the arrow keys and press **Enter** to save. **Esc** cancels. Preview row height from 20–56 px and lane spacing from 14–56 px under **Layout**. Check the full row count, then choose **Apply** to keep both values. **Cancel** or **Esc** restores the original position and spacing.

The desktop app shares graph settings across repositories and restarts. On Windows, `%LOCALAPPDATA%\LuXoGit\graph.json` holds both the shared graph settings and per-worktree layout preferences keyed by checkout path.

If another window changes the profile or the file fails to load, LuXoGit pauses saving and keeps your edits in this window. Choose **Review profile…** to **Load disk copy** and discard your unsaved settings, or **Back up and replace** to save this window’s entire profile. The backup sits beside `graph.json` as `graph-backup-*.json`. You can also repair the file and review it again. For a temporary write failure, choose **Retry save** after fixing the problem.

## Development

Read [CONTRIBUTING.md](CONTRIBUTING.md) for the source checkout, platform prerequisites, a first test, [rights and licensing](CONTRIBUTING.md#rights-and-licensing) and the pull request process. Local builds and tests need no maintainer permissions or release credentials.

`core` runs Git, parses history and file records, and assigns graph lanes. `desktop` uses egui as the first toolkit experiment. It requests 256 commits for normal browsing and up to 2,048 at a time for distant jumps and refreshes. The graph and sidebar draw only visible rows. The [design vault](LuXoGit%20Design/Start%20Here.md) covers the intended workflows beyond this build.

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked -- --test-threads=1
```

[Check Rust workspace](.github/workflows/check-workspace.yml) checks Windows and Linux on pushes that change the workspace or its build inputs. A feature-branch push can defer to a PR testing the proposed merge of the same repository, branch and commit. All three Rust jobs must be queued, running or successful. If coverage cannot be confirmed, the push runs its own checks. New commits cancel superseded runs for that PR or feature branch. Default-branch pushes run independently.

Every pull request runs the publisher tests. Only changes confined to Markdown at the root, in `docs/` or in `LuXoGit Design/` skip the Rust checks on pull requests. Linux runs the full serial command above. Windows uses one runner for the desktop and a second for core. Only the core integration tests use two threads. Run the commands one at a time locally because competing Git jobs can cause desktop tests to time out.

```powershell
cargo test --locked --workspace --exclude luxogit-core -- --test-threads=1
cargo test --locked -p luxogit-core --lib -- --test-threads=1
cargo test --locked -p luxogit-core --doc -- --test-threads=1
cargo test --locked -p luxogit-core --test '*' -- --test-threads=2
```

If a desktop test fails, keep the original log and rerun that test alone with its full name from the failure report. For example, to inspect the draft recovery test, run

```powershell
cargo test --locked -p luxogit --bin luxogit tests::restart::finish_or_abort_after_undo_restores_only_the_checkpoint_for_a_later_commit -- --exact --test-threads=1 --nocapture
```

Check that the harness ran one test. A passing rerun can help diagnose contention, but the original failure still warrants investigation.

The tests create disposable repositories, including a merge on a page boundary. They exercise desktop input against local Git fixtures and check the resulting files, index, refs and commit parents. Transfer tests use disposable local remotes. Hosted account tests use synthetic Credential Manager and provider replies. For a manual check, follow the [Folio example](LuXoGit%20Design/Reference/The%20Folio%20merge.md) through the final merge and inspect both parents.

Edit shared icons in [desktop/icons.svg](desktop/icons.svg). The desktop build rasterizes the required symbols in [icon_atlas.rs](desktop/icon_atlas.rs). Run `python tools/sync-icons.py` to refresh the inline copy in the standalone mockup, then `cargo test --locked -p luxogit --test icon_atlas` to compare names and pixels.

### Build a local Mac image

On Apple silicon with macOS 15+, Xcode tools, Git 2.45+, stable Rust and Python 3.11+, run `python3 -I tools/macos_preview.py build v0.1.0-local.1 --smoke` from the repository root in a graphical session. This builds the locked release, signs it locally, checks the mounted image, launches a copy and tests the Folio merge. The image and checksum under `target/macos-local/` are for local testing only. No Apple account, release secrets, tags or uploads are involved. See [macOS Preview](LuXoGit%20Design/Engineering/macOS%20Preview.md) for private candidates and manual checks.

### Publish a Windows and Linux pre-release

**Release hold.** Before tagging, follow [Preview release authorization](LuXoGit%20Design/Engineering/Preview%20release%20authorization.md). Protect main and the release tag, configure both approval environments and set `LUXOGIT_PREVIEW_APPROVAL` to the exact reviewed tag and main commit.

Once authorized, release maintainers use a fresh `vMAJOR.MINOR.PATCH` tag with an optional suffix such as `-alpha.1`. The [release workflow](.github/workflows/portable-prerelease.yml) runs the workspace tests and checks the extracted packages. The Linux job launches the desktop under Xvfb and completes the sample merge. After validation and `preview-release` approval, GitHub Actions creates a GitHub **pre-release** with the Windows ZIP, Linux tarball, their `.sha256` files and release notes. Even a tag without a suffix leaves Stable unchanged.

After `updates` approval, a separate job signs `preview.json`. A second `preview-release` approval permits the publisher to check the anonymous GitHub downloads and attach the signed file to that release. The [first GitHub-enabled Preview](LuXoGit%20Design/Engineering/Desktop%20updates.md#upgrade-existing-installations) also needs one final `updates` approval to serve the same files to existing R2 clients. Later Previews use GitHub alone. Keep the links and hashes above together when updating the recommended Preview. Stable requires separate publication.

To package locally, run `cargo build --release --locked` and then `pwsh -File tools/package-portable.ps1 -Tag v0.1.0-local.1` from the workspace root with PowerShell 7.4 or newer. Look in `target/portable` for the host platform's archive and checksum. This command creates no Git tag.

### Performance checks

The [desktop feature benchmarks](LuXoGit%20Design/Engineering/Feature%20benchmarks.md) cover local Git operations, desktop interactions, simulated GitHub and GitLab responses, graph performance and update trials. Use the [coverage index and measurements](tools/benchmarks/2026-12-29/README.md) to find a workflow and repeat the test.

The [100,000-commit benchmark](LuXoGit%20Design/Engineering/Large%20history%20benchmark.md) includes the G4 test results and instructions for measuring first paint, scrolling, selection and memory on Windows.

The [wide graph benchmark](LuXoGit%20Design/Engineering/Wide%20graph%20benchmark.md) repeats G4 with 256 simultaneous branches and an empty-window startup control. Use [`$luxogit-stress-test`](tools/skills/luxogit-stress-test/SKILL.md) in Codex to repeat both workloads or compare builds. To install it on another machine, copy `tools/skills/luxogit-stress-test` into your Codex skills directory.

To check [first-launch memory](LuXoGit%20Design/Engineering/First%20launch%20memory.md), run `./tools/measure.ps1 -StartupOnly -FreshPath -Runs 3 -Label <new-label>` after building the benchmark. The runner copies the executable once and reuses it for the group. `python tools/summarize.py <new-label>` compares the first working set and private memory peaks with the medians of the repeats.

The [working set and frame pacing investigation](LuXoGit%20Design/Engineering/Working%20set%20and%20frame%20pacing.md) breaks down resident pages and slow redraws. For graph runs, the summary includes the longest frame in each sweep and counts frames over 33.33 ms. The raw `slow_frames` events include intervals above 25 ms and their Direct3D presentation timings.
