---
tags:
  - luxogit
  - engineering
---
# Desktop updates

Milestone A covers discovery and manual downloads for Windows x64 and Linux x86-64. Milestone B adds verified staging and a separate **Install and restart** action. Builds through v0.1.0-alpha.7 need one manual upgrade to a configured build with Milestone B.

The [macOS Preview](macOS%20Preview.md) supports discovery and manual replacement on Apple silicon. The optional schema 1 field `macos_arm64` binds the final DMG size and SHA-256 to the signed Preview payload. Earlier feeds work without it. A Mac client with no matching entry offers no download and never starts the portable launcher. The project's Ed25519 signature on the feed is independent of the app's local ad-hoc signature.

Linux launchers through v0.1.0-alpha.10 require seven bundled GCM files. They reject new archives during extraction and would reject a one-file installation on restart. The tag workflow puts a Linux migration notice above custom notes in the signed feed, package changelog and GitHub release. Keep it for users who skip releases. They must use **Download in browser** once, verify the SHA-256, extract to a fresh folder, quit the old app and launch the new copy. **Check dependencies** can update the shortcut and install optional tools. Windows keeps the same package layout. The restart check uses the saved workspace fields so profiles from alpha.9 and alpha.10 can both restore. If alpha.10 opened an older profile without saving it, the two versions may disagree on the settings during restart. The current window remains open. Use **Download in browser** and extract to a fresh folder in that case.

## Installation and recovery

- **Download update** refreshes the signed channel and requires the same reviewed release. A worker downloads the platform archive with system curl, caps its size at 128 MiB, checks its length and SHA-256, then verifies the signed release again. Cancellation and retry leave the active version alone. An uninstalled download lasts for this app session.
- The original portable executable stays at the same path. It selects a per-user folder under `versions/<hash of original executable path>/` beside `session.json`. Moving that original executable changes the installation identity. No administrator access, writable package directory or helper service is needed. Use **Download in browser** if profile storage is read-only, execution is blocked or a package exceeds the limits.
- Extraction writes only the platform executable into a fresh version folder. The extractor rejects links, unexpected files, incompatible executable headers and packages declaring more than 384 MiB of expanded content. It skips setup scripts, documentation and the sample. Per-user tools, repositories, OS credentials and settings stay outside the replacement path.
- **Install and restart** rechecks the signed selection, excludes other updater-aware windows using profile locks, and checks the ordinary quit guards. Unsaved drafts, hidden shells, restore errors and unsuccessful settings or session saves block restart. Older versions without these locks must be closed manually.
- The current process checks staged file hashes and starts the candidate with no repository argument. During its trial the candidate only restores tabs and displays progress. It must report the same version, profile, update preferences, tab order, active tab and recently closed roots. Only a digest is exchanged. A crash, mismatch or 120-second timeout leaves the original window and settings in place. The candidate cannot edit them during the trial.
- The original process commits the version selection by atomically replacing `current.json` and then exits. On a normal launch the original executable checks each runtime file against the stored digests before forwarding command-line arguments. If the selected files are missing, changed or cannot start, it tries the previous version and then the original executable. The version store is trusted local application data. Old version folders are retained. The installer does not migrate profile schemas or replay Git operations.

## Distribution and repository visibility

**Release hold.** Complete [Preview release authorization](Preview%20release%20authorization.md) before creating or rerunning a release tag. The workflow requires protected main, a protected new tag at its tip and an exact `LUXOGIT_PREVIEW_APPROVAL` selection. GitHub publication and distribution require separate approvals.

The [tag workflow](../../.github/workflows/portable-prerelease.yml) embeds `https://github.com/Luxo-Games/LuXoGit/releases/download/` and the public verification key in the build. The repository must be public and allow the signed metadata to be attached after package publication. Leave Mac promotion on hold while its candidate storage requires a private repository.

The client reads the [public release list](https://docs.github.com/en/rest/releases/releases#list-releases) without signing in. It selects the highest semantic version with an uploaded `preview.json` or `stable.json` across up to three pages of 30 entries, each limited to 2 MiB. Drafts, invalid tags and incomplete metadata uploads do not qualify. Stable also excludes prereleases. The client uses the tag to construct the metadata URL and checks the Ed25519 signature, version, channel, schema and expiry. It builds package URLs from the signed version and platform. For example, the Windows package for `v1.2.3` is under `releases/download/v1.2.3/LuXoGit-v1.2.3-win64.zip`.

Linux and macOS use `/usr/bin/curl` and Windows uses `System32\curl.exe`. GitHub release assets may follow up to two HTTPS redirects. API requests and custom static feeds prohibit redirects. The updater sends no account credentials, repository paths or Git tokens. It ignores download URLs and notes in the API response. It rechecks cached metadata and verifies the archive bytes against the signed size and SHA-256.

## Configure a release

1. Keep the existing Ed25519 key pair through the transition. A key change requires a manually distributed build. Store the private PEM only as the `LUXOGIT_UPDATE_SIGNING_KEY` secret in the protected `updates` environment. Set the repository variable `LUXOGIT_UPDATE_KEY` to standard Base64 of the raw 32-byte public key. Keep a secure backup.
2. Follow [Preview release authorization](Preview%20release%20authorization.md) for the two protected environments and the per-tag selection. The official build ignores the old `LUXOGIT_UPDATE_BASE` repository variable. An optional `LUXOGIT_UPDATE_NOTES` variable supplies public plain text. The complete notes including the Linux migration notice must fit in 8,192 UTF-8 bytes. Clear the variable after use.
3. After the release hold is lifted, follow the [tag instructions](../../README.md#publish-a-windows-and-linux-pre-release). Approve package publication in `preview-release`, then review the public files and approve signing in `updates`. The `signed-preview` artifact contains only the approved packages and manifest for seven days.
4. Approve `github-feed` in `preview-release`. The [publisher](../../tools/publish_github.py) checks the signature and local packages, downloads each GitHub package anonymously and verifies it before uploading `preview.json`. It reads the manifest back and checks the exact bytes. A retry accepts an identical manifest. Conflicting bytes require a fresh tag. A published package alone never activates an update.

## Upgrade existing installations

The first published GitHub release with an uploaded `preview.json` is the transition build. Its tag can be any approved version newer than `v0.1.0-alpha.11`. The [publisher](../../tools/publish_github.py) checks all pages of releases for other published Preview manifests, ignoring the current tag on retry. Only this first release runs `legacy-bridge`.

1. Retain the `LUXOGIT_R2_BUCKET=luxo-downloads` repository variable and the `R2_ACCOUNT_ID`, `R2_ACCESS_KEY_ID` and `R2_SECRET_ACCESS_KEY` secrets in `updates` for the bridge. Keep `https://downloads.luxo.games/luxogit/` publicly readable without redirects. Never redirect the old feed to GitHub. Legacy clients reject redirects.
2. After GitHub verification succeeds, approve the final `updates` deployment. The [R2 publisher](../../tools/publish_r2.py) copies the exact same packages, verifies them publicly and conditionally replaces `preview.json` last. The transition executable itself uses GitHub from its first start.
3. Verify both public copies and an upgrade from alpha.11 before authorizing a later tag. If the bridge fails, correct the storage configuration and rerun the failed job on the same approved run. A later tag skips R2 even if the bridge failed. Leave the transition release and its GitHub metadata in place.
4. Keep the bridge files available for users who update late. The signed metadata expires after 90 days. To extend the window, re-sign only the original transition packages under the same key and publish the refreshed metadata to R2 under maintainer approval. Otherwise direct remaining users to a verified manual download. Later builds never check R2.

## Stable and custom builds

The tag workflow always targets Preview. For Stable, review a final version with a plain tag and publish the matching packages on a full GitHub release. In a protected signing environment set `LUXOGIT_UPDATE_NOTES`, `LUXOGIT_UPDATE_KEY` and `LUXOGIT_UPDATE_SIGNING_KEY`, then run `python3 -I tools/update-feed.py <archive-directory> v1.0.0 --channel stable` with the actual version. Verify anonymous package downloads before attaching `stable.json`. Publish a new signed release before each active channel expires.

For local release builds set `LUXOGIT_RELEASE_TAG`, the full commit ID in `LUXOGIT_REVISION`, `LUXOGIT_RELEASE_CHANNEL`, `LUXOGIT_UPDATE_BASE` and `LUXOGIT_UPDATE_KEY`. Local development builds work without these inputs. Distributors using a different canonical HTTPS directory ending in a slash retain the flat layout. Put immutable archives first and the channel JSON last. The standalone `tools/publish_r2.py --https-put` option requires `UPLOAD_TOKEN`, strong ETags and conditional writes. The official workflow never sends a token to a custom host.

For a separate distribution, generate a dedicated key in a private directory outside the checkout with OpenSSL 3. The second command prints the public key for the build.

```sh
umask 077
openssl genpkey -algorithm ED25519 -out updates.pem
openssl pkey -in updates.pem -pubout -outform DER | tail -c 32 | openssl base64 -A
```

## Acceptance checks

- Run `python3 -B -m unittest discover -s tools -p 'test_publish*.py' -v` with Python 3.11+ and OpenSSL 3 to test GitHub and legacy publishing offline.
- The [updater workflow](../../.github/workflows/check-updater.yml) runs the recovery tests and launches a disposable desktop profile on each OS. Run `cargo test --locked -p luxogit -- --test-threads=1 updates tests::restart tests::exit` locally. For the desktop smoke test, build a configured binary and run `python3 tools/test-update-startup.py <executable>` in a graphical session. The test uses temporary repositories and a synthetic account.
- For offline package validation set `LUXOGIT_PACKAGE_DIR` to a directory with both archives and their signed Preview feed, configure the build with the corresponding public key, then run `cargo test --locked -p luxogit extract_published_packages -- --ignored`. To exercise a live configured Preview feed and the native download worker use `cargo test --locked -p luxogit download_preview_without_installing -- --ignored`. Neither test starts downloaded code.

- With daily checks enabled, launch a previous configured build. From the welcome screen, verify **Update available** opens the correct version and notes. Repeat with a checkout open. Check that the reminder never interrupts editing.
- Select **Later** and restart. The reminder stays hidden for 24 hours. **Skip this version** suppresses only that release. Both choices can be undone in **Settings → Updates**.
- Turn daily checks off, change channels, restart and use **Check for updates**. Confirm that Stable rejects prereleases. Go offline and check again. A connection error belongs in Settings and browsing local history still works.
- Try a modified signature, the wrong channel and an expired feed with a clean profile. None can create a download link. Cached results are reverified on launch.
- On every participating platform, use **Download in browser** and **Copy SHA-256**. Compare the download with `Get-FileHash`, `sha256sum` or `shasum -a 256` on Mac. Check the package changelog for the approved text and verify existing worktrees and sample edits remain untouched.
- Run `cargo test --locked -p luxogit updates`. For the real signer round trip, run `cargo test --locked -p luxogit publisher_and_client_agree_on_signed_bytes -- --ignored` with OpenSSL 3 and Python 3.11+ available. Set `PYTHON` to the interpreter path if it isn't called `python3`. The test generates a disposable key and synthetic packages.
