---
tags:
  - luxogit
  - engineering
---
# Preview release authorization

The [Preview workflow](../../.github/workflows/portable-prerelease.yml) requires one independent deployment approval per release, after the builds pass and before signing or publication. Code review and selection of the exact tag and commit remain mandatory. Keep `LUXOGIT_PREVIEW_APPROVAL` unset between releases.

[Alpha.12](https://github.com/Luxo-Games/LuXoGit/actions/runs/53190151805) completed the one-time transition to GitHub under the previous four-review workflow. Finish [installed upgrade verification](https://github.com/Luxo-Games/LuXoGit/issues/262) before the next tag. Retain the original release and downloads.

## Checks before tagging

Pause releases if the controls below cannot be verified. Disable the workflow and cancel pending runs during a hold. [Visibility changes can affect rulesets](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/setting-repository-visibility#changing-from-private-to-public). Recheck effective branch, tag and environment controls after any change, including organization rules and bypasses.

1. **Verify access.** Review collaborators, teams, installed apps, automation identities and administrator bypass permissions. Record who may merge release-sensitive changes, create tags and approve the deployment. Check repository and organization secret scopes. Leave the token read-only by default and keep workflow PR approval disabled.
2. **Protect main.** Block deletion and force pushes, require a pull request and an independent approval of the latest changes, and dismiss stale approvals. Require [code owner review](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches) for the paths in [CODEOWNERS](../../.github/CODEOWNERS), including that file itself. Confirm that GitHub recognizes both reviewers. Listing them does not enforce approval.
3. **Choose required checks.** Require [pr-review](../../.github/workflows/check-workspace.yml) and [hosted-runners](../../.github/workflows/check-runners.yml) from GitHub Actions once both have reported on a PR. Every PR runs the publisher tests. Only changes confined to Markdown at the root, in `docs/` or in `LuXoGit Design/` skip the Windows and Linux workspace checks. All other changes require both platforms, including formatting, Clippy and tests. The Mac check remains optional. Requiring individual path-filtered workflows can [leave checks pending](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#onpushpull_requestpull_request_targetpathspaths-ignore). Verify a documentation PR can finish and a failing applicable test blocks a code PR.
4. **Protect tags.** Target release tags with an active tag ruleset covering `v*`. Restrict creation to approved release maintainers or automation. Use separate restrictions on updates and deletions so permission to create a tag does not grant permission to move or remove it. Review all [ruleset bypasses](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets). A tag push can supply the workflow definition itself. The [protected-ref indicator](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#github-context) alone cannot establish which rules apply.
5. **Protect the signing environment.** Configure `updates` before any tag push. Allow only deployment tags matching `v[0-9]*.[0-9]*.[0-9]*`, remove branch allowances, require an independent reviewer, prevent self-review and disallow administrator bypass. [GitHub can create a missing environment without protections](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments). Stop if any protection is missing. Keep the signing key in `updates`. The new workflow never references storage credentials or uses the historical `preview-release` environment. Leave protections in place for historical runs.

## Selecting a release

1. Identify the reviewed PR, passing checks and **current** full `main` commit ID. For an optional Apple silicon package, follow [macOS Preview](macOS%20Preview.md) for the corresponding manual run on the same commit and the separate `LUXOGIT_MACOS_PREVIEW` selection. Leave that variable empty for Windows and Linux only.
2. Set `LUXOGIT_PREVIEW_APPROVAL` to `<version-tag>:<40-character-lowercase-main-SHA>` for this release only. Have an approved maintainer create that new tag at the selected revision. Keep main and the tag fixed through distribution. The read-only [policy](../../tools/release_authorization.py) accepts lightweight and annotated tags resolving to the selected commit. It rejects branch events, forks, tag changes, private repositories and unprotected refs.
3. After the builds pass, a different maintainer checks the run, tag, source commit, package set, artifact contents and notes. In **Review deployments**, approve `updates` once to authorize both signing and publication. Reject the deployment if any check fails.

## What the approval permits

- **Sign** runs in `updates` with `contents: read`. It downloads the build artifacts by ID, rechecks the live refs, visibility and Mac selection, and passes the signing key only to the signing step. It uploads the selected packages and signed manifest as a single artifact.
- **Publish** runs only after successful signing. This fresh runner has `contents: write` and no environment secrets. It downloads the specific artifact ID returned by `sign`, verifies the signature and packages, and checks the live release policy before each write. It publishes the packages with checksums and notes, verifies anonymous downloads and attaches the signed manifest last. A rejected or skipped signing job cannot publish.

Verify the public downloads and signed manifest, then clear the selection and release notes. To revoke a pending release, cancel the run, reject any pending deployment and clear the selection. Variable edits alone cannot stop a queued run. Stop on changed refs and never move a published tag. A failed publication can leave a visible pre-release. Follow the [retry procedure](Desktop%20updates.md#configure-a-release) before rerunning anything.

## Non-publishing verification

Run `python3 -B -m unittest discover -s tools -p test_release_authorization.py -v`. The fixtures supply push events and server responses in memory. They cover approved stable-form and prerelease tags for Preview, missing or mismatched selection, malformed tags, forks, ordinary branch pushes, tag updates and deletions, unprotected refs, stale main and missing or moved tags. They also check job ordering, action pins and separation of publication permissions. They create no Git refs, contact no publisher and do not prove live reviewer or bypass settings.
