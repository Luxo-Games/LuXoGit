---
tags:
  - luxogit
  - engineering
---
# Preview release authorization

**Release hold.** The owners paused the [Preview workflow](../../.github/workflows/portable-prerelease.yml) on 31 December 2026. Leave it disabled and keep `LUXOGIT_PREVIEW_APPROVAL` unset. Do not create or rerun release tags until the owners verify the controls below. Existing downloads and the signed feed stay available during the hold.

## What was verified

On 2026-12-31 the private repository reported two administrators, one read-only collaborator and `protected: false` for `main`. The branch protection and ruleset endpoints returned HTTP 403. The effective tag restrictions and bypass permissions remain unverified. The `updates` environment reported a deployment branch/tag policy only. The default workflow token had read permissions and could not approve pull requests.

The current plan limits which controls can be inspected or enabled. If the hold cannot be enforced through GitHub yet, have the owners agree to freeze releases, disable the release workflow and cancel pending runs. Keep the freeze through any visibility change. [GitHub describes how visibility changes affect rulesets](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/setting-repository-visibility#changing-from-private-to-public). Recheck effective branch, tag and environment controls immediately afterwards, including organization rules and bypasses.

## Setup before lifting the hold

1. **Verify access.** Review collaborators, teams, installed apps, automation identities and administrator bypass permissions. Record who may merge release-sensitive changes, create tags and approve each deployment. Check repository and organization secret scopes. Leave the token read-only by default and keep workflow PR approval disabled.
2. **Protect main.** Block deletion and force pushes, require a pull request and an independent approval of the latest changes, and dismiss stale approvals. Require [code owner review](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches) for the paths in [CODEOWNERS](../../.github/CODEOWNERS), including that file itself. Confirm that GitHub recognizes both reviewers. Listing them does not enforce approval.
3. **Choose required checks.** Require [pr-review](../../.github/workflows/check-workspace.yml) and [hosted-runners](../../.github/workflows/check-runners.yml) from GitHub Actions once both have reported on a PR. Every PR runs the publisher tests. Only changes confined to Markdown at the root, in `docs/` or in `LuXoGit Design/` skip the Windows and Linux workspace checks. All other changes require both platforms, including formatting, Clippy and tests. The Mac check remains optional. Requiring individual path-filtered workflows can [leave checks pending](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#onpushpull_requestpull_request_targetpathspaths-ignore). Verify a documentation PR can finish and a failing applicable test blocks a code PR.
4. **Protect tags.** Target release tags with an active tag ruleset covering `v*`. Restrict creation to approved release maintainers or automation. Use separate restrictions on updates and deletions so permission to create a tag does not grant permission to move or remove it. Review all [ruleset bypasses](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets). A tag push can supply the workflow definition itself. The [protected-ref indicator](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#github-context) alone cannot establish which rules apply.
5. **Configure both environments in advance.** Create `preview-release` for GitHub publication with no secrets. Retain `updates` for signing and storage credentials. For both, allow only deployment tags matching `v[0-9]*.[0-9]*.[0-9]*`, remove branch allowances, require an approved reviewer, prevent self-review and disallow administrator bypass. [GitHub may create a missing environment without protections](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments), and reviewer availability depends on visibility and plan. Keep the hold if either gate is unavailable.

## Selecting a release

Once the owners lift the hold, re-enable the Preview workflow and identify the approved PR, successful checks and **current** full `main` commit ID. For an optional Apple silicon package, follow [macOS Preview](macOS%20Preview.md) for the corresponding manual run on that same commit and the separate `LUXOGIT_MACOS_PREVIEW` selection. Leave that variable empty for Windows and Linux only.

Set the repository variable `LUXOGIT_PREVIEW_APPROVAL` to `<version-tag>:<40-character-lowercase-main-SHA>` for this release only. This selects the candidate. The independent environment decisions authorize publication. Have an approved maintainer create that new tag at the selected revision. Keep main and the tag fixed through distribution. The read-only [policy](../../tools/release_authorization.py) accepts lightweight and annotated tags resolving to the selected commit. It rejects branch events, forks, tag changes and unprotected refs.

Review the run, source commit, package set and notes before approving `preview-release` for package publication. Review the published assets before approving `updates` for signing. Approve `preview-release` again to verify public downloads and attach the signed metadata. Only these two GitHub publication jobs receive `contents: write`. Neither receives the signing key or storage credentials.

The [first GitHub-enabled Preview](Desktop%20updates.md#upgrade-existing-installations) needs one more `updates` approval for the R2 copy used by older installations. Verify this copy before authorizing a later tag. Only that step receives R2 credentials. The workflow rechecks visibility, the live tag and main after each approval.

When finished, clear the selection. To revoke a pending release, cancel the run, reject pending deployments and clear the selection. Do not rely on variable edits to stop a queued run. If a ref changes, stop and review the new state. Never move a published tag. A failed distribution can leave a GitHub pre-release already visible.

## Non-publishing verification

Run `python3 -B -m unittest discover -s tools -p test_release_authorization.py -v`. The fixtures supply push events and server responses in memory. They cover approved stable-form and prerelease tags for Preview, missing or mismatched selection, malformed tags, forks, ordinary branch pushes, tag updates and deletions, unprotected refs, stale main and missing or moved tags. They also check job ordering, action pins and separation of publication permissions. They create no Git refs, contact no publisher and do not prove live reviewer or bypass settings.
