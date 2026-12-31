# Review the history before publication

The [owner's decision in #213](https://github.com/Luxo-Games/LuXoGit/issues/213#issuecomment-8266761092) is to keep the existing Git history. The 31 December 2026 review at `9a2a63a` covered 59 branches, 11 annotated tags, 84 pull request heads and 479 distinct commits. All six name and email pairs matched approved identities. Keep the identities, individual responses and raw output private.

Recheck the exact refs before publication. This decision covers the reviewed history only. It does not authorize publication or establish permission to license contributed work.

## Decision and evidence

1. Ask each affected person privately about the exact historical name and address, including tagger records. Record consent, scope, revision and date outside this repository. An unanswered request is not consent. The repository owner decides which history to publish.
2. With complete consent, review an in-place switch. Otherwise evaluate a separate sanitized public history, keeping the original private. Include old branches, nested tags, PR refs, cached views, forks, release links, issue links and shared clones in that review. A mailmap only changes presentation.
3. Before any migration, agree on a restricted backup and tested restore, old-to-new commit mapping, how to handle broken signatures and release provenance, contributor clone replacement and rollback. Obtain explicit owner approval for the plan. This check neither rewrites history nor changes visibility.

## Repeat on an isolated candidate

Start in a private directory outside the source checkout. Use a fresh destination every time so that stale refs cannot affect the result. Fetch the intended refs of the actual candidate, including PR heads. For an in-place review run the following against the original.

```sh
git init --bare candidate.git
git -C candidate.git fetch --no-tags https://github.com/Luxo-Games/LuXoGit.git \
  'refs/heads/*:refs/heads/*' 'refs/tags/*:refs/tags/*' 'refs/pull/*/head:refs/audit/pull/*'
git -C candidate.git rev-parse refs/heads/main
git -C candidate.git rev-list --all --count
python3 -I /path/to/checkout/tools/review_identities.py candidate.git --approved /private/decisions.json
```

Compare the received refs with the host's current inventory. The private JSON file is a list of exact two-string arrays, name then email. The tool reports counts only. Without a list it treats every identity as unapproved. A nonzero exit blocks sign-off. Check tags pointing to other tags, signatures, trailers, commit messages and non-Git content separately. The check covers raw author and committer fields and taggers on directly referenced annotated tags. It cannot establish consent or prove that the host exposed all references.

For new commits and tags, contributors may select their [GitHub no-reply address](https://docs.github.com/en/account-and-profile/how-tos/email-preferences/setting-your-commit-email-address) and set it with `git config --local user.email "YOUR_NOREPLY_ADDRESS"` in this checkout. Check the effective author and committer privately before committing or tagging. This has no retroactive effect.
