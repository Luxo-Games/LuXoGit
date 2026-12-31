# Repository publication decision

**Hold.** The repository remains private and Preview publishing is paused. The owners chose to [keep the existing history](https://github.com/Luxo-Games/LuXoGit/issues/213#issuecomment-8266761092). The [source license](../LICENSE) and [artwork terms](../RIGHTS.md) are separate. These decisions do not authorize a visibility change or a new release. Use [the publication tracker](https://github.com/Luxo-Games/LuXoGit/issues/221) to coordinate the work. Record sensitive evidence separately.

## Progress since the baseline

On 31 December 2026 the owner confirmed contributor permission for MPL 2.0 and publication of the accompanying material. The [history review](publication-history.md) found no additional identities requiring consent. The team retired the [direct runners](../LuXoGit%20Design/Engineering/Hosted%20runner%20policy.md), disabled [Preview publishing](../LuXoGit%20Design/Engineering/Preview%20release%20authorization.md) and reviewed the [retained outputs](retained-builds.md). The [security policy](../SECURITY.md) describes the shared mailbox and the preferred GitHub reporting route. Test receipt and reply before relying on either.

## Review snapshot

On 31 December 2026 the read-only review used `a3e392ff95f05e6945b51a706da57e6cfde2593e`. This is a baseline for comparison, **not** a proposed public revision. The additional commit since the [initial audit](https://github.com/Luxo-Games/LuXoGit/issues/221) merged the opt-in Mac Preview. No public Mac download was approved. The following counts precede the review branches and comments themselves.

| Surface | Observed | Review still needed |
| --- | --- | --- |
| Git | 49 branches, 11 tags, 74 PR heads, 455 distinct commits | Compare the final refs and metadata against the later approved history. |
| Conversations | 147 issues, 74 PRs, 349 conversation comments, 8 inline review comments. Discussions disabled. | Review additions and edits, attachments, reviews and links. Unchanged totals cannot detect edits. |
| Automation | 199 runs, 204 attempts, 17 retained artifacts, zero reported caches | Inspect every new attempt and recheck inaccessible logs, expiry, unlisted candidates and access. |
| People and infrastructure | Three repository runner entries. Organization groups and detailed rules were unavailable to this check. | Confirm owners, stop re-registration, verify isolation after restart and establish protected releases. |
| Distribution | Nine GitHub pre-releases. The alpha.6 and alpha.7 notes include contributor mentions. Official alpha.11 Preview serves Windows x64 and Linux x86-64. | Clear names and historic content, preserve immutable files, review notices, verify recovery and current signed clients. |

## Private decision record

Create a restricted record for each candidate. Include the date, owner, destination repository, full commit, exact source and tag inventory, retained GitHub surfaces and a link to each private decision. Do not copy addresses, access details, scanner output or contracts into issues. Require a separate sign-off for each row below. Missing evidence means hold.

| Decision | Required evidence |
| --- | --- |
| [History](https://github.com/Luxo-Games/LuXoGit/issues/213) | Consent for historical metadata or an approved alternative covering tags, PRs, caches, links, signatures and rollback. Decide this first. |
| [Runners](https://github.com/Luxo-Games/LuXoGit/issues/214) | Owner-confirmed isolation from repository and organization hosts after restart. Review all active workflow branches. |
| [Release authority](https://github.com/Luxo-Games/LuXoGit/issues/215) | Verified writers, reviewers, bypasses, main and tag rules, credential scopes and denial tests. Name the freeze and recovery owners for controls unavailable before launch. |
| [Rights](https://github.com/Luxo-Games/LuXoGit/issues/216) | Verify contributor permissions, scope of reserved artwork, documentation and sample terms, and a clean build from the exact published files. Check that recipients can obtain the matching MPL source for every distributed binary, including installed updates. |
| [Notices](https://github.com/Luxo-Games/LuXoGit/issues/217) | Reviewed platform inventories and notices, previous-client package compatibility, upgrade checks and a plan for prior distributions. |
| [Outputs](https://github.com/Luxo-Games/LuXoGit/issues/218) | Explicit retention or removal decisions for historical outputs and tests of candidate access with an independent reader. |
| [Reporting](https://github.com/Luxo-Games/LuXoGit/issues/219) | Monitored private route, harmless end-to-end report, triage ownership and reviewed scans against the final refs. |
| [Launch guidance](https://github.com/Luxo-Games/LuXoGit/issues/220) | Verified downloads and support scope, accurate license display, working contributor instructions and templates. |

## Handoff

1. Freeze publication work and record the full candidate and recovery plan. Re-fetch the agreed refs into a fresh private mirror. Compare object IDs and rescan after **any** change. Review issue and PR edits, logs, attachments, release notes, retained artifacts, caches and any newly enabled surfaces up to the decision time.
2. Record the owner's explicit go or hold decision, date, exact destination and revision. A PR merge is not a visibility change. If the proposed destination or revision changes, reopen the decision.
3. After an authorized change, keep releases paused while rechecking access, main and tag protections, environment reviewers, runner groups, fork approvals and confidential reporting. From an independent account verify anonymous clone, downloads and license display. Submit a harmless fork PR and confirm read-only permissions, hosted machines, no release credentials and no deployments.
4. Verify the signed channel and a recovery rehearsal without advancing it. Resume releases only after independent review. If a check fails, retain the hold and involve the recovery owner. Changing visibility back cannot recall copies already obtained.
