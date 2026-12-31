---
tags:
  - luxogit
  - engineering
---
# Hosted runner policy

**Keep the repository private until owners verify runner isolation.** A passing label check cannot prevent another job from starting first, prove who owns a machine or establish whether a runner group can receive work. Treat changes to workflows and the checker as review-sensitive. See [GitHub’s guidance on untrusted workflows and self-hosted runners](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners).

## Read-only findings on 2026-12-31

- The repository listed three direct self-hosted registrations. Two were online and all three were idle. An offline entry may reconnect. Owner consent, effective organization or enterprise group access, and fork approval settings remain unconfirmed.
- A fresh audit copy covered 49 GitHub branch heads. There were no open pull requests. The six workflows on main used hosted labels. `codex/docker-runners` and `codex/windows-runner-start` used dynamic runner selectors. Resolve those branches with their owners before allowing new runs.
- The [hosted runner check](../../.github/workflows/check-runners.yml) adds a separate read-only workflow for branch pushes and pull requests. The inventory above predates this change.

## Before changing visibility

1. **Find the owners.** In Settings → Actions → Runners, reconcile every registration with its operator, service, startup task or container controller. Keep machine identifiers and infrastructure details in a private admin record. Obtain permission for the retirement or isolation plan.
2. **Prevent re-registration and drain.** Coordinate a pause on new work. With each owner’s approval, stop automated registration and scaling, then let active jobs finish. Recheck running and queued jobs before stopping services. Remove the direct registrations using [GitHub’s removal procedure](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/remove-runners). If a machine must stay available for private work, isolate it in a separate private scope with no access to this repository.
3. **Verify effective access.** An organization or enterprise administrator must check every [runner group](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/manage-access), including default groups and inherited policies. Exclude this repository from all self-hosted groups and check that public repository access is disabled. Recheck after the owners restart their machines or controllers. Require zero eligible self-hosted runners, including offline registrations.
4. **Rescan all active refs.** Refresh the branch and open PR inventory, including changes since the audit. Review workflows for dependencies on local services, custom labels, runner variables and reusable workflows. Have branch owners migrate or retire affected refs. Run the trusted checker against each candidate workflow directory as data. Avoid executing scripts from untrusted refs. Confirm harmless branch push and pull request runs actually use GitHub-hosted machines by inspecting each job’s runner details.
5. **Set the public fork policy.** Require approval for all outside contributors wherever available, keep workflow permissions read-only by default and withhold write tokens and secrets from fork PR jobs. Verify organization or enterprise overrides. Use [GitHub’s fork approval guidance](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/approve-runs-from-forks) to review the complete changes before authorizing a run. Keep untrusted code out of privileged triggers.

## After changing visibility

Recheck direct registrations, group access and fork approval settings immediately. Have an outside contributor submit a harmless documentation-only fork PR. Verify that it waits for review. After reviewing the diff, approve the test and inspect the hosted runner details and read-only token permissions in the run log. Do not print or probe secrets. Record the run link, approval outcome and runner scope privately. Pause new jobs and escalate to the owners if any self-hosted runner is eligible or the expected approval is missing.

## Offline verification

Use Python 3 and PyYAML 6. The [checker](../../.github/runner-policy/check_hosted.py) reads every job in every `.yml` and `.yaml` workflow regardless of event, path filters or job conditions. It allows only the reviewed [hosted labels](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) `ubuntu-24.04`, `ubuntu-latest`, `windows-2025` and `macos-15`. A direct `matrix.os` expression or another single matrix axis must resolve entirely to these labels within the same job. Each include row must supply its own approved runner value. The policy rejects runner groups, label arrays, custom labels, dynamic selectors and reusable workflow calls until reviewed.

```sh
python3 -I -B -m unittest discover -s .github/runner-policy -v
python3 -I -B .github/runner-policy/check_hosted.py
```

For another branch, pass its isolated `.github/workflows` directory as the checker’s final argument. Run from a trusted copy of the checker. The tests use temporary YAML fixtures and require no registration, credentials or GitHub connection.
