---
name: commit-after-request
description: Commit changes after each LuXoGit request and push the chat branch to GitHub. Skip read-only requests, unchanged work and explicit opt-outs.
---

# Commit and push after a request

Skip both steps if the user asks to skip the commit. If the user asks to skip the push, commit locally and skip all remote operations.

1. Compare the final changes with the starting status. Verify the working directory, worktree and active chat branch. Keep follow-ups on the same branch.
2. Run checks appropriate to the work and review the diff. Stage only changes made for this request. Preserve unrelated work, including any previously staged changes. If a file contains mixed edits, isolate the requested hunks before committing.
3. Check the intended commit with `git diff --cached --check` and review its contents. Commit the verified changes with a concise message describing the outcome. For whole files, use explicit paths with `git commit --only -m "…" -- <paths>`. For partial files, use an isolated index so unstaged edits stay out of the commit.
4. Verify the resulting commit and working tree. Confirm that `git remote get-url --push --all origin` points only to `Luxo-Games/LuXoGit` on GitHub and that pushing would not publish unrelated local commits.
5. Push only the verified chat branch to the same name on GitHub with `git push --set-upstream --no-follow-tags origin HEAD:refs/heads/<branch>`. Use the current branch name for `<branch>`. Confirm that `git ls-remote origin refs/heads/<branch>` matches `git rev-parse HEAD`.
6. Report the short commit ID, checks run, GitHub branch or push status, and any remaining changes or blockers.

Avoid empty commits and preserve existing history. If the changes cannot be isolated safely, stop before committing. If the destination is unclear or GitHub rejects the push, keep the local commit and explain the blocker. Never force-push.
