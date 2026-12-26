---
name: commit-after-request
description: Finish each LuXoGit request that changes project files with a local Git commit. Skip read-only requests, unchanged work and explicit opt-outs.
---

# Commit after a request

1. Compare the final changes with the starting status. Verify the working directory, worktree and active chat branch. Keep follow-ups on the same branch.
2. Run checks appropriate to the work and review the diff. Stage only changes made for this request. Preserve unrelated work, including any previously staged changes. If a file contains mixed edits, isolate the requested hunks before committing.
3. Check the intended commit with `git diff --cached --check` and review its contents. Commit the verified changes with a concise message describing the outcome. For whole files, use explicit paths with `git commit --only -m "…" -- <paths>`. For partial files, use an isolated index so unstaged edits stay out of the commit.
4. Verify the resulting commit and working tree. Report its short ID, the checks run and any remaining changes or blockers. If the branch or requested edits cannot be isolated safely, preserve the work and explain the blocker.

Keep commits local unless the user asks to publish them. Avoid empty commits and preserve existing history.
