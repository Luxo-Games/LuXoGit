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

The signed update feed works independently of the source repository's visibility. A public source repository also exposes its GitHub Releases and workflow history. Treat all retained output as potentially public before a switch. The [tag workflow](../../.github/workflows/portable-prerelease.yml) also produces a signed distribution when configured. LuXoGit uses a public R2 bucket. Other distributors can use a static HTTPS directory. The client must be able to read the JSON directly without redirects or authentication. The app never sends checkout paths, GitHub tokens or saved Git credentials.

Automatic checks fetch only `preview.json` or `stable.json` with system curl. Linux and macOS use `/usr/bin/curl`. Windows uses `System32\curl.exe`. The client checks the signature over the exact payload bytes with the embedded Ed25519 public key. It checks the channel, schema, version and expiry before offering the matching archive. It constructs the download URL from the built-in directory, version and platform. Release notes are plain text. The archive digest is available for manual comparison.

## Configure a release

1. Choose a distribution directory controlled by the project. Limit writes to release maintainers. Use a URL ending in a slash, such as `https://downloads.example.org/luxogit/`. Keep credentials out of the URL.
2. On a trusted signing machine, create a dedicated Ed25519 key outside the checkout. For example, in a private directory on a Unix system with OpenSSL 3, run the following once. The last line prints the public key for the build.

   ```sh
   umask 077
   openssl genpkey -algorithm ED25519 -out updates.pem
   openssl pkey -in updates.pem -pubout -outform DER | tail -c 32 | openssl base64 -A
   ```
3. Set the repository variables below before tagging. Configure the secret-free `preview-release` environment for GitHub publication and `updates` for signing and storage. Restrict both to tags matching `v[0-9]*.[0-9]*.[0-9]*`. Restrict creation of release tags to trusted maintainers. Store the PEM and upload credentials only in `updates`. Keep a secure backup of the signing key. Changing the public key requires a manually distributed build that trusts the new key.
4. For a Mac-enabled Preview, [rehearse and approve the candidate](macOS%20Preview.md#make-a-private-candidate) before tagging. Once the hold is lifted, push the reviewed tag using the [release instructions](../../README.md#publish-a-windows-and-linux-pre-release). Each configured build embeds the tag, revision, Preview channel, HTTPS directory and public key. Without a configured feed, authorized Windows and Linux builds can still be published on GitHub and make no update requests.

| Setting | Where | Value |
|---|---|---|
| `LUXOGIT_UPDATE_BASE` | Repository variable | Canonical HTTPS directory for metadata and packages |
| `LUXOGIT_MACOS_PREVIEW` | Optional repository variable | Approved `run_id:sha256` for exactly one candidate. Leave unset until the first Mac rollout. Replace for each new Preview. |
| `LUXOGIT_UPDATE_KEY` | Repository variable | Standard Base64 of the raw 32-byte public key |
| `LUXOGIT_UPDATE_NOTES` | Optional repository variable | Public plain text for this tag. The complete notes including the Linux migration notice must fit in 8,192 UTF-8 bytes. Clear it after use. The default names the release and platforms without including private commit subjects. |
| `LUXOGIT_UPDATE_SIGNING_KEY` | Environment secret | Dedicated Ed25519 private PEM, including header and footer |
| `LUXOGIT_R2_BUCKET` | Repository variable | `luxo-downloads` enables R2 publishing for the LuXoGit distribution URL |
| `R2_ACCOUNT_ID` | Environment secret | Cloudflare account ID from R2 Overview, 32 hex characters |
| `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` | Environment secrets | S3 access key pair for the release bucket |
| `LUXOGIT_UPLOAD_TOKEN` | Optional environment secret | For other distributions only, a bearer token scoped to HTTPS PUT. Ignored when R2 is configured. |

## Publish to Cloudflare R2

1. In the account managing `luxo.games`, connect `downloads.luxo.games` to the Standard bucket `luxo-downloads`. Use the default jurisdiction. Everything in this bucket is public through the custom domain. Keep release credentials and source archives out of it.
2. In [R2 Overview](https://dash.cloudflare.com/?to=/:account/r2/overview), open **Manage API Tokens** and create an account token with **Object Read & Write** scoped to **luxo-downloads**. Store the [S3 access key pair](https://developers.cloudflare.com/r2/api/tokens/) and account ID under **GitHub → Settings → Environments → updates → Environment secrets**. This token has access to the whole bucket. Use a dedicated token so it can be revoked independently.
3. In **Settings → Secrets and variables → Actions → Variables**, set the public verification key, `LUXOGIT_UPDATE_BASE=https://downloads.luxo.games/luxogit/` and `LUXOGIT_R2_BUCKET=luxo-downloads`. The trailing slash matters. After GitHub publication succeeds, review the exact package set before approving distribution in `updates`.
4. The [publisher](../../tools/publish_r2.py) verifies the new signature against the public key. It uses the Ubuntu runner's AWS CLI v2 to write only the versioned packages and `luxogit/preview.json`. Every public package must return HTTP 200 without credentials or redirects and match the signed size and digest before the conditional feed write. It reads back the feed too. Keep the feed uncached and let browsers cache immutable packages.

If publication fails, check the **distribution** log. Confirm the live feed state, resolve configuration errors and repeat the authorization checks. Retry the failed jobs only if the release is still approved and main and the tag still identify the same reviewed commit. Identical archives can be reused. A conflicting archive requires a new release tag. The publisher rejects older versions and a concurrent feed change. If only the last public check failed, the feed may already be live. Verify it before retrying. Keep the last working archives available to clients with cached notices.

Run `python3 -B -m unittest discover -s tools -p test_publish_r2.py` with Python 3.11+ and OpenSSL 3 for the offline publishing tests. They use a disposable signing key and simulated storage and HTTP responses.

### Manual distribution and other HTTPS hosts

The workflow creates a `signed-preview` artifact retained for seven days. It can contain a signed manifest before upload completes. Keep it free of private review evidence. Only a verified channel on the configured distribution host establishes availability. With `LUXOGIT_R2_BUCKET` and `LUXOGIT_UPLOAD_TOKEN` unset, copy the following files from it into the configured directory in order. Never mirror the source repository, GitHub-generated source archives, private release notes or workflow logs. Set only the upload token to enable automatic HTTPS PUT for a compatible host. Use write-once archive names and publish the channel file atomically.

1. `LuXoGit-v<VERSION>-win64.zip`
2. `LuXoGit-v<VERSION>-linux-x86_64.tar.gz`
3. `LuXoGit-v<VERSION>-macos-arm64.dmg` if approved
4. `preview.json` after anonymously verifying each package against the signed payload

Pass `--macos-arm64` to both `tools/update-feed.py` and `tools/publish_r2.py` for an approved three-package Preview. A later Preview must retain the Mac entry. Adding it to an already published version requires a fresh tag. The GitHub pre-release includes separate SHA-256 files. Public clients read the hashes from the signed feed.

The alternative HTTPS publisher uses `--https-put` and an `UPLOAD_TOKEN` scoped to that step. The server must support anonymous GET, a strong quoted ETag on the existing feed, HTTP 404 for a missing feed, and conditional PUT with `If-None-Match: *` for new files and `If-Match` for an existing feed. Successful PUTs return 200, 201 or 204. A 412 on a package is safe only when the public bytes match. A 412 on the feed stops publication. Use manual distribution on hosts without these guarantees.

The authorized tag workflow targets Preview, including tags without a suffix. Stable is an independent opt-in channel. To publish a reviewed stable version, use a plain version tag, set the three signing inputs in a protected process environment (`LUXOGIT_UPDATE_NOTES`, `LUXOGIT_UPDATE_KEY`, `LUXOGIT_UPDATE_SIGNING_KEY`) and run `python3 -I tools/update-feed.py <archive-directory> v1.0.0 --channel stable` with the actual version. Publish all approved archives before `stable.json`. A stable-only build can use `LUXOGIT_RELEASE_CHANNEL=stable`. The signer rejects prerelease tags for Stable. Refresh each active channel before its 90-day expiry by signing the same artifacts again or releasing a newer version.

For local release builds set `LUXOGIT_RELEASE_TAG` and `LUXOGIT_REVISION` to the tag and full 40-character commit ID before building. Use the same public settings as CI. Reserve the private key for the signing step. Local development builds work without these inputs.

## Acceptance checks

- The [updater workflow](../../.github/workflows/check-updater.yml) runs the recovery tests and launches a disposable desktop profile on each OS. Run `cargo test --locked -p luxogit -- --test-threads=1 updates tests::restart tests::exit` locally. For the desktop smoke test, build a configured binary and run `python3 tools/test-update-startup.py <executable>` in a graphical session. The test uses temporary repositories and a synthetic account.
- For offline package validation set `LUXOGIT_PACKAGE_DIR` to a directory with both archives and their signed Preview feed, configure the build with the corresponding public key, then run `cargo test --locked -p luxogit extract_published_packages -- --ignored`. To exercise a live configured Preview feed and the native download worker use `cargo test --locked -p luxogit download_preview_without_installing -- --ignored`. Neither test starts downloaded code.

- With daily checks enabled, launch a previous configured build. From the welcome screen, verify **Update available** opens the correct version and notes. Repeat with a checkout open. Check that the reminder never interrupts editing.
- Select **Later** and restart. The reminder stays hidden for 24 hours. **Skip this version** suppresses only that release. Both choices can be undone in **Settings → Updates**.
- Turn daily checks off, change channels, restart and use **Check for updates**. Confirm that Stable rejects prereleases. Go offline and check again. A connection error belongs in Settings and browsing local history still works.
- Try a modified signature, the wrong channel and an expired feed with a clean profile. None can create a download link. Cached results are reverified on launch.
- On every participating platform, use **Download in browser** and **Copy SHA-256**. Compare the download with `Get-FileHash`, `sha256sum` or `shasum -a 256` on Mac. Check the package changelog for the approved text and verify existing worktrees and sample edits remain untouched.
- Run `cargo test --locked -p luxogit updates`. For the real signer round trip, run `cargo test --locked -p luxogit publisher_and_client_agree_on_signed_bytes -- --ignored` with OpenSSL 3 and Python 3.11+ available. Set `PYTHON` to the interpreter path if it isn't called `python3`. The test generates a disposable key and synthetic packages.
