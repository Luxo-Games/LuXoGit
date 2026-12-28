---
tags:
  - luxogit
  - engineering
---
# Desktop updates

Milestone A covers discovery and manual downloads for Windows x64 and Linux x86-64. The user chooses when to download, quit and launch the new copy. Existing builds need one manual upgrade to a configured version. Installation, restart and rollback belong to Milestone B.

## Private distribution

Keep the source repository and its GitHub Releases private. The [tag workflow](../../.github/workflows/portable-prerelease.yml) can also produce a separate, signed distribution for a static HTTPS directory. A server on the testers’ VPN works. The client must be able to read the JSON directly without redirects or authentication. The browser can handle a separate login for the archives. The app never sends checkout paths, GitHub tokens or saved Git credentials.

A configured build fetches only `preview.json` or `stable.json` with system curl. On Linux this is `/usr/bin/curl`. On Windows it is `System32\curl.exe`. The client checks the signature over the exact payload bytes with the embedded Ed25519 public key. It checks the channel, schema, version and expiry before offering the matching archive. It constructs the download URL from the built-in directory, version and platform. Release notes are plain text. The archive digest is available for manual comparison. The app does not read or execute the downloaded file.

## Configure a release

1. Choose a distribution directory controlled by the project. Limit writes to release maintainers. Use a URL ending in a slash, such as `https://downloads.example.org/luxogit/`. Keep credentials out of the URL.
2. On a trusted signing machine, create a dedicated Ed25519 key outside the checkout. For example, in a private directory on a Unix system with OpenSSL 3, run the following once. The last line prints the public key for the build.

   ```sh
   umask 077
   openssl genpkey -algorithm ED25519 -out updates.pem
   openssl pkey -in updates.pem -pubout -outform DER | tail -c 32 | openssl base64 -A
   ```
3. Set the repository variables below before tagging. Configure an `updates` GitHub Actions environment for trusted release tags and review the job before approval. Store the PEM and any upload credential as environment secrets available only to that job. Keep an offline backup. Changing the public key requires a manually distributed build that trusts the new key.
4. Push a fresh release tag using the [release instructions](../../README.md#publish-a-windows-and-linux-pre-release). The two builds embed the tag, revision, Preview channel, HTTPS directory and public key. With no feed variables set, the original private release process still works and the app makes no update requests.

| Setting | Where | Value |
|---|---|---|
| `LUXOGIT_UPDATE_BASE` | Repository variable | Canonical HTTPS directory for metadata and both archives |
| `LUXOGIT_UPDATE_KEY` | Repository variable | Standard Base64 of the raw 32-byte public key |
| `LUXOGIT_UPDATE_NOTES` | Repository variable | Reviewed plain text for this tag, up to 8,192 UTF-8 bytes. Replaces commit subjects in the portable changelog. |
| `LUXOGIT_UPDATE_SIGNING_KEY` | Environment secret | Dedicated Ed25519 private PEM, including header and footer |
| `LUXOGIT_UPLOAD_TOKEN` | Optional environment secret | Bearer token scoped to HTTPS PUT in this distribution directory. Leave unset for manual distribution. |

### Publish only the distribution files

The workflow creates a private `signed-preview` artifact. For manual distribution, copy the following three files from it into the configured directory in order. Never mirror the source repository, GitHub-generated source archives, private release notes or workflow logs. For automatic distribution, the optional upload step sends those same three files to the configured endpoint. Use write-once archive names and publish the channel file atomically.

1. `LuXoGit-v<VERSION>-win64.zip`
2. `LuXoGit-v<VERSION>-linux-x86_64.tar.gz`
3. `preview.json`

The tag workflow always publishes to Preview, including tags without a suffix. Stable is an independent opt-in channel. To publish a reviewed stable version, use a plain version tag, set the three signing inputs in a protected process environment (`LUXOGIT_UPDATE_NOTES`, `LUXOGIT_UPDATE_KEY`, `LUXOGIT_UPDATE_SIGNING_KEY`) and run `python3 -I tools/update-feed.py <archive-directory> v1.0.0 --channel stable` with the actual version. Publish both archives before `stable.json`. A stable-only build can use `LUXOGIT_RELEASE_CHANNEL=stable`. The signer rejects prerelease tags for Stable. Refresh each active channel before its 90-day expiry by signing the same artifacts again or releasing a newer version.

For local release builds set `LUXOGIT_RELEASE_TAG` and `LUXOGIT_REVISION` to the tag and full 40-character commit ID before building. Use the same public settings as CI. Reserve the private key for the signing step. Local development builds work without these inputs.

## Acceptance checks

- With daily checks enabled, launch a previous configured build. From the welcome screen, verify **Update available** opens the correct version and notes. Repeat with a checkout open. Check that the reminder never interrupts editing.
- Select **Later** and restart. The reminder stays hidden for 24 hours. **Skip this version** suppresses only that release. Both choices can be undone in **Settings → Updates**.
- Turn daily checks off, change channels, restart and use **Check for updates**. Confirm that Stable rejects prereleases. Go offline and check again. A connection error belongs in Settings and browsing local history still works.
- Try a modified signature, the wrong channel and an expired feed with a clean profile. None can create a download link. Cached results are reverified on launch.
- On both platforms, use **Download in browser** and **Copy SHA-256**. Compare the downloaded archive with `Get-FileHash` or `sha256sum`. Check the package changelog for the approved text and verify existing worktrees and sample edits remain untouched.
- Run `cargo test --locked -p luxogit updates`. For the real signer round trip, run `cargo test --locked -p luxogit publisher_and_client_agree_on_signed_bytes -- --ignored` with OpenSSL 3 and Python 3.11+ available. Set `PYTHON` to the interpreter path if it isn't called `python3`. The test generates a disposable key and synthetic packages.
