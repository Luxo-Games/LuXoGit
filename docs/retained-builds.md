# Release output review

Do not change repository visibility until an owner has cleared the retained outputs. [Actions history and logs become public](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/setting-repository-visibility) and [signed-in readers can download artifacts](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/download-workflow-artifacts). Expiry limits storage time. It does not restrict current readers.

## Inventory on 31 December 2026

The [initial audit](https://github.com/Luxo-Games/LuXoGit/issues/221) identified a Windows alpha.4 candidate with no matching release. After checking every artifact and confirming the current release list, the maintainers removed only that artifact from [run 52172198237](https://github.com/Luxo-Games/LuXoGit/actions/runs/52172198237). The tag, run and published downloads were preserved.

The other 16 artifacts retained their original digests. Their 19 archive entries matched published GitHub assets. The three Preview manifests passed signature verification and referenced matching packages. The maintainers chose to retain these outputs through normal expiry. The 13 portable build artifacts expire by 5 January 2027 and the three signed artifacts by 29 March 2027. GitHub reported zero caches. Recheck all new outputs, live access and historical logs before publication.

## Before publication

1. Pause new candidates. Immediately before a proposed switch, inventory **all** releases including notes and source links, artifacts and expiry dates, caches and every workflow attempt including failures and reruns. Compare actual file digests with official downloads. Inspect logs, summaries, source archives and unmatched files privately. Resolve unavailable logs and record each owner's retain, wait-for-expiry or approved removal decision privately.
2. Keep the unapproved Mac image and receipt in a restricted repository only. Review its members before dispatch. Test access with a harmless dummy and a read-only account, including an unauthorised reader. Confirm the latter cannot download it. Resolve retained artifacts and logs **before** a switch. Disabling future uploads does not hide earlier ones.
3. Treat portable and signed workflow artifacts as staging output visible to repository readers. Keep observations, screenshots, approval notes and private evidence out of artifacts and summaries. A signed feed in an artifact can precede a failed upload. Only the official distribution channel establishes which version was offered to clients.
4. For a private Mac rehearsal check the workflow run, reviewed revision, digest and package set before promotion. On a public repository the candidate path and promotion from old private storage are blocked. To resume, approve a storage and reader model and retest it. Never silently omit a platform already present in Preview.

**Negative rehearsal.** With no tag input, run the local smoke path with no retained image. For public or unknown visibility, confirm the candidate job fails before checkout and the upload step is excluded. In an isolated private project test a disposable package, a mismatched revision, a changed digest and an extra image. Verify that only the exact approved selection reaches a simulated publisher. Do not tag a live release for this check.
