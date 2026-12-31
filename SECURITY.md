# Reporting a security problem

**Please report suspected vulnerabilities privately.** Keep details and evidence out of public issues, pull requests and discussions. If a credential is exposed, contact its issuer immediately to revoke or rotate it.

1. On [Luxo-Games/LuXoGit](https://github.com/Luxo-Games/LuXoGit), open **Security → Advisories → Report a vulnerability** if available. Use the private form and include only the redacted details below.
2. If the form is unavailable, email [office@luxo.games](mailto:office@luxo.games) with the subject **LuXoGit security report**. This mailbox is shared by the two maintainers. Start with the affected version, a brief description of the impact and a way to contact you. Wait for a reply before sending sensitive evidence.

## Versions and scope

Reproduce on the latest official Windows x64 or Linux x86-64 Preview where possible. Mention the version and operating system even if the issue only occurs on an older build. Stable and the Apple silicon candidate are not current public releases. No backport schedule has been established.

Use trusted local checkouts. Repository configuration, hooks, external tools and shell commands can execute code with your account's access. Avoid opening an unfamiliar sample on a machine with credentials. Include the action, expected and actual behavior, impact and the shortest reproduction you can provide using a disposable repository.

Replace account and repository names, email addresses, checkout paths, private URLs, remotes, object IDs and filenames with neutral examples. Remove token values, headers, cookies, keys, credential helper output, environment dumps, command history and unrelated source text. Inspect screenshot tabs, notifications and metadata. Start with a new sample without prior Git history. Do not send a real checkout, signing material or a complete log.

## Maintainer checklist before inviting reports

- The two maintainers share triage. Agree who will respond and who will cover absences. Test mailbox delivery and reply with a harmless message. When the repository becomes public, [enable private reporting and subscribe to security alerts](https://docs.github.com/en/code-security/how-tos/report-and-fix-vulnerabilities/configure-vulnerability-reporting/configure-for-a-repository). Verify a harmless report and reply from a separate account. Keep the mailbox available as a fallback.
- Recheck GitHub private reporting, secret scanning and push protection in repository settings after any visibility or plan change. Record the date, coverage and gaps privately. Keep publication on hold while those decisions are open.
- Keep signing keys, local token files and cloud credentials outside the repository. The ignore rules cover specific accidental paths. Tracked content, forced adds and renamed files bypass them. Check the staged diff and scan a fresh restricted copy containing the exact candidate branches, tags and PR refs.

```sh
gitleaks git --log-opts="--all --full-history -m" --ignore-gitleaks-allow --redact=100 --exit-code 23 candidate.git
```

Use a current [Gitleaks release](https://github.com/gitleaks/gitleaks) from a trusted directory. Use default rules without project overrides, ignores or a baseline. Include merge diffs. Compare the reported coverage with `git -C candidate.git rev-list --all --count`. Review findings in private, including duplicates. A nonzero exit requires investigation. Separately review metadata, issues, logs, attachments and packaged builds. Pattern checks cannot certify that all sensitive content has been found.

## If a credential was exposed

Immediately disable or revoke it with the provider. Pause affected publication, isolate access and notify the responsible owners privately. Review provider logs for use and preserve restricted evidence. Issue a replacement with minimum scope, update protected stores and verify the replacement and old credential's revocation. For an update signing key, hold publication until maintainers have a trusted client recovery and key transition plan. Removing a file or rewriting history cannot revoke credentials or recall copies. Record only the affected service, timing, response and verification status in ordinary tracking.
