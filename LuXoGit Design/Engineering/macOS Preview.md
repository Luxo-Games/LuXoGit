---
tags:
  - luxogit
  - engineering
---
# macOS Preview

The first target is Apple silicon (`aarch64-apple-darwin`) on macOS 15.0 or later. Treat 15.0 as provisional until a real installation passes on that version and on the current supported release. The app ID is `games.luxo.LuXoGit`. The only Mac package is `LuXoGit-v<VERSION>-macos-arm64.dmg`. The release remains on hold until [the rehearsal](https://github.com/Luxo-Games/LuXoGit/issues/211) passes and a maintainer approves the exact bytes.

## What users need

See the [installation and recovery guide](../../README.md#try-a-mac-preview) and [instructions on the disk image](../../tools/tester-guide-macos.txt). This is a direct download with a local ad-hoc signature. It has no Developer ID, notarization or App Store distribution. The signature seals the contents. It does not establish a trusted publisher. Compare the final image against a digest from an independently trusted release notice or the existing signed Preview feed before mounting it.

Gatekeeper may block the first open. Follow [Apple's per-app procedure](https://support.apple.com/en-us/102445) only if the download is trusted, the digest matches and device policy permits it. A malware or damage alert, a digest mismatch or a policy denial stops the test. Keep quarantine and system security settings intact. A replacement can prompt for approval and Keychain access again.

The app keeps `graph.json`, `session.json`, `setup.json`, `updates.json` and `commit-drafts/` under `~/Library/Application Support/LuXoGit`. It leaves older XDG development profiles alone. Finish old work in the previous build. Keep the profile path and original Keychain for recovery. A per-profile Keychain entry named **LuXoGit commit drafts v1** protects the existing encrypted draft format. A lost key cannot be recovered from the DMG.

## Check a development build

On an Apple silicon Mac with a graphical login, Xcode tools, Git 2.45+ supporting `--no-lazy-fetch`, native Rust with Clippy and rustfmt, and Python 3.11+, run the following in a clean checkout.

```sh
export MACOSX_DEPLOYMENT_TARGET=15.0
export TMPDIR="$(cd "${TMPDIR:-/tmp}" && pwd -P)"
sw_vers
uname -m
xcodebuild -version
xcrun --show-sdk-version
rustc -vV
git --no-lazy-fetch --version
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets --all-features -- -D warnings
cargo test --workspace --locked -- --test-threads=1
python3 -B -m unittest discover -s tools -p test_macos_preview.py
python3 -I tools/macos_preview.py build v0.1.0-local.1 --smoke
```

The [packager](../../tools/macos_preview.py) takes the full revision from HEAD, builds with `cargo build --release --locked -p luxogit --target aarch64-apple-darwin` and takes the executable and cup icon set from the same Cargo build. It checks the numeric bundle versions, full Preview version, revision, architecture, minimum OS and linked libraries. The final app has one executable. The packager signs the bundle with `codesign --sign -` and checks the ad-hoc signature and identifier before imaging, on the read-only mount and on the installed copy. It checks the mounted file list, guide and release notes, copies the app and sample out, then ejects the image.

With `--smoke`, the installed executable opens the Folio checkout under an isolated home with a minimal PATH. The check requests Quit through AppKit by process ID. It launches again with a linked checkout containing staged and unstaged edits, then returns to the original checkout. Each launch must change the saved tab list or focus and each quit must save the session again and exit cleanly. The check compares HEAD, the index tree and working file before and after. Git then resolves the Folio conflict and verifies both merge parents. Finally, changing the installed icon must break the signature. The desktop test suite separately waits for background tabs to load and exercises the graph, conflict editor and partial staging.

The local result stays under `target/macos-local/` with the feed disabled. Candidates use the workflow run number and attempt for the numeric [bundle build version](https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleversion), so two builds of the same prerelease can be distinguished. Use a separate test account for interactive work. The Rust suite uses a test key instead of the login Keychain. An isolated command-line launch cannot verify Finder, native dialogs, Gatekeeper or Keychain prompts.

## Make a private candidate

**Blocked in this public repository.** Run [Check macOS Preview](../../.github/workflows/check-macos.yml) with the tag input blank. Confirm the reader job reports zero artifacts. A successful local check gives no approval to distribute its image. Keep the rollout variable unset. The private procedure below requires a private repository and reviewed readers, while the current GitHub Releases publisher requires a public repository. Do not change visibility to move a candidate between them. [#260](https://github.com/Luxo-Games/LuXoGit/issues/260) tracks the restricted handoff and [#210](https://github.com/Luxo-Games/LuXoGit/issues/210) tracks promotion. See [retained build review](../../docs/retained-builds.md).

1. Check available [GitHub runner capacity](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) and [private repository usage](https://docs.github.com/en/billing/concepts/product-billing/github-actions). The [Mac workflow](../../.github/workflows/check-macos.yml) uses an arm64 `macos-15` runner. It reports tool versions and elapsed seconds. Pull request checks on relevant changes run only with repository variable `LUXOGIT_MACOS_PR_CHECKS=true`. Leave it unset to run manually. No Apple account is involved.
2. With the reviewed revision on `main`, check the public feed URL, public verification key and curated notes in [Desktop updates](Desktop%20updates.md). Choose a fresh future Preview tag. In **Actions → Check macOS Preview → Run workflow**, select **main** and enter that tag. An empty tag runs local checks only. This workflow has read access, creates no tag and receives no signing key or upload credentials.
3. Save the successful run URL, revision, package size and full SHA-256 from the job and `macos-candidate` artifact. The artifact includes the DMG, checksum and `candidate.json` for 14 days. The DMG contains only the app, an Applications link, tester instructions, curated changelog and isolated Folio repository. Inspect the mounted contents. Keep the receipt and logs private.
4. Rehearse the same DMG below. Supply a private browser download and share the hash through a separately trusted channel. Confirm the downloaded image carries normal browser quarantine so the first-open check is meaningful. A copy with quarantine lost in transit is insufficient evidence.
5. After sign-off, set the repository variable `LUXOGIT_MACOS_PREVIEW` to the exact `run_id:sha256` from the successful manual run ID and independently verified digest. Keep this value stable through publication. Complete [Preview release authorization](Preview%20release%20authorization.md) as well. Mac approval alone cannot lift the release hold. A missing, stale or mismatched approval must stop a Mac-enabled release. Any new build needs a new digest and rehearsal.

## Candidate rehearsal

Before sharing the test image, extract the candidate artifact into an empty directory on a trusted machine. Set the expected public feed URL and verification key as for the release job. From the reviewed checkout run `python3 -I tools/macos_preview.py verify DIRECTORY TAG FULL_COMMIT SHA256` using the SHA-256 recorded separately from the successful private build in step 3. This checks the single DMG, its checksum file, byte count, release settings, bundle ID, target and minimum OS in the receipt. Older receipts missing those fields require a new candidate and rehearsal. The declared minimum remains provisional until tested.

In the private test record, tie that digest to the native run URL and attempt, actual Mac model family and OS version, previous app version, browser download and first launch, Folio merge, upgrade and recovery results. Note who owns recovery and when to refresh the feed. A matching receipt alone cannot establish that the app ran. If evidence is missing or the bytes change, keep distribution on hold.

Keep the full record private. Post only a redacted summary in [#211](https://github.com/Luxo-Games/LuXoGit/issues/211). Repeat on the proposed minimum OS and the current supported OS. Use disposable worktrees and a test remote. Replace paths, account names and identifiers with neutral labels before posting results. Never include a token, Keychain contents or private commit text.

| Record | Evidence |
| --- | --- |
| Candidate | Future tag, full revision, private workflow URL, DMG filename, bytes and SHA-256 |
| Host | Mac model and CPU, exact OS, volume type, Git path and version, Xcode and SDK, Rust version |
| Each check | Pass, fail or blocked, expected and observed behavior, redacted failure details and issue |
| Decision | Windows and Linux test links, reviewer, go or hold, date, recovery owner and Preview refresh date |

- [ ] In a fresh account, verify a browser download, install with Finder, copy the writable sample and eject. Record the exact first-open message and whether per-app approval works. Check the Dock icon, version and revision. Start offline too.
- [ ] Test absent Git, an unavailable Apple shim, older Git and compatible Git from Finder and Terminal. Recheck after installation without replaying a failed operation. Compare setup with the actual Git executable. Try Unified without optional tools, the pinned and wrong Difftastic versions, an invalid override, missing GCM, cancelled sign-in, reconnect and fetch with a disposable account.
- [ ] Open and cancel the native picker. Try a denied directory. Use two linked worktrees under paths with spaces and accents on default APFS. Compare graph and refs with Git. Check external editing, case-only rename, ref refresh and selection. Check Retina, minimum-size layout, menus, secondary click and trackpad scrolling.
- [ ] Check ⌘O, ⌘F in history and a file, ⌘S, undo, copy and paste. Stage one of two changed lines and commit locally with ⌘Return. Compare HEAD, `git diff --cached`, `git diff` and remote refs. Verify a symlink and executable mode survive unrelated staging.
- [ ] In a fresh sample follow the [Folio merge](../Reference/The%20Folio%20merge.md). Verify the only conflict is `config/toolbar.toml`, both buttons survive and `git show -s --format=%P` lists the original main then feature tip. Clone, fetch and push against a separate disposable remote.
- [ ] Run independent terminal jobs in both tabs. Change directory and set a variable in one. Verify ⌘C with and without a selection, focused Control+C, repeated idle interrupts and typing outside the terminal. Only the intended foreground job should stop. The next command must run once in the same shell. Hide, reopen and cancel close. End one session and verify its child exits while the other continues.
- [ ] Exercise window close, menu Quit, repeated ⌘Q and Dock Quit, including hidden and minimized windows. Try unsaved files and messages, edited conflicts, a running job and a hidden shell. Cancel and continue. Confirm a reviewed quit and verify restored tabs and focus.
- [ ] Save different multiline messages in linked worktrees. Interrupt and reopen. Check original context, branch changes, discard, commit, damaged ciphertext, stale windows, denied Keychain access and Retry. Verify prior encrypted bytes survive access failure. Compare HEAD, index and worktree before and after recovery.
- [ ] From a previous ad-hoc build test Preview discovery, notes, Later, Skip, opt-out, manual checks, **Copy SHA-256** and **Download in browser**. Try unavailable and invalid feeds. Replace the whole app manually and test reauthorization and denial. Verify preferences, tabs, staged work, drafts and sample edits. Rehearse a failed replacement by restoring the previous trusted app with all windows closed.

## Publish and recover

Keep the Windows and Linux path by leaving the approval variable unset before the first Mac rollout. With approval, [the tag workflow](../../.github/workflows/portable-prerelease.yml) checks the manual workflow, revision, release settings, tag and digest. It reuses the tested DMG and adds its checksum to the GitHub prerelease. It checks the package set again before signing Preview. A stale variable blocks the next release until replaced. Prepare a new approval for every later Preview. After a Mac entry goes live the publisher refuses a two-package downgrade.

Follow [GitHub publication and recovery](Desktop%20updates.md#configure-a-release). Before attaching the signed Preview, the publisher downloads every selected package and its `.sha256` anonymously. The checksum must match the signed digest and exact filename in `sha256sum` format. A retry checks them again and verifies the existing feed without replacing it. On success, record the tag, run, public URL, size, hash and feed expiry in [#201](https://github.com/Luxo-Games/LuXoGit/issues/201). Verify a fresh anonymous browser download and the three client selections. Refresh before the 90-day expiry. On failure keep previous downloads available, inspect the live feed before retrying and issue a newer reviewed Preview for any changed bytes. Leave Stable untouched.
