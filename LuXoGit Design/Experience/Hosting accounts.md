---
tags:
  - luxogit/experience
  - design
---
[[Start Here]]  /  [[Workspace layouts#Open or clone a repository|Open or clone]]  /  [[Branch indicators]]

# Hosting accounts

If you already have the clone address, choose **+ → Clone repository… → URL**. If you know the project by name, choose its host to browse the repositories your account can access.

## Manage multiple accounts

Open **Settings → Accounts** in the sidebar. If the sidebar is hidden, use **+ → Settings…** beside the repository tabs. [Open account settings](../Prototype/LuXoGit.html#accounts) to try personal and work accounts on GitHub and one account on each GitLab host.

![[Account settings.png]]

- **Add account** lets you choose GitHub, GitLab.com or self-hosted GitLab. In the mockup, enter a fictional username and select **Link demo account**. You can use the same name on different hosts.
- **Make default** selects the account offered first when you next clone from that host. Each GitLab instance keeps a separate default. Choosing another account for one clone leaves the default unchanged.
- **Unlink** asks for confirmation. Removing the default selects the first remaining account for future clones. Repositories using the removed account require a fresh selection. Removing the last account hides the project list until you link another. Local checkouts and remotes stay in place.

The [mockup](../Prototype/LuXoGit.html) starts with fictional accounts. Reloading resets the demo to its starting state. The preview never signs in or accesses your repositories.

## Repository account

The handle beside **Push** identifies the account for the active repository. Click the handle, choose **Settings → Repository**, or open the active tab’s menu and choose **Repository account…**. Each route opens the same picker. Check the local folder and remote before you save.

![[Repository account.png]]

1. In the [push walkthrough](../Prototype/LuXoGit.html#push), Folio shows `origin/main` and `@alex`. Switch to Atlas. The destination still reads `origin/main`, but the account is `@sam-work`.
2. Return to Folio. Open **@alex**, choose **@sam-work** and select **Save account**. This changes Folio’s preference without sending anything. The draft keeps its message and staged files. Select **Commit & Push** again to review the new account.
3. Close and reopen Folio. Its selection survives for the session. Changing a host default affects future clones only. The author of a commit and the owner shown beside a remote branch are separate identities.

Cloning through a provider remembers the account chosen in the clone dialog. A pasted URL has no selected account. For a known host, choose a linked account on that host before the first push. The picker filters by provider and instance, including an installation path and port. **Add account…** opens the matching provider. Saving an account never changes the remote URL or tracked branch.

If you unlink a selected account, the affected repositories show **Choose account**. A click opens the picker. Local commits remain available. Once a replacement is saved, press **Push** separately. If a URL has no matching host, show the credential method and explain that the identity is unknown. For SSH, show the expected account and flag that the actual login is unverified. Review the full route before proceeding.

## Try a self-hosted project

1. Choose **+ → Clone repository… → Self-hosted GitLab**.
2. Enter an instance address, such as `https://git.team.example`. Include a custom port or installation path if needed. Leave out the project path.
3. If the host has no linked accounts, select **Add account…** and link the demo user `alex`. Otherwise select **@alex** in **Account**. Pick `engineering/tools/Compass`.
4. Choose a [[Workspace layouts#Clone location|parent folder]] and check the full destination. Open **Manage accounts** and add `sam-work` to the same instance. The dialog returns to the new account and keeps your destination. Switch back to **@alex**, check the remote address and select **Clone & open**.

![[Linked repositories.png]]

## Current desktop workflow

Select a provider and username. [Git Credential Manager](https://github.com/git-ecosystem/git-credential-manager/blob/main/docs/environment.md) handles prompts for GitHub, GitLab.com and personal tokens. **Add account** by itself keeps a username for Git’s existing credentials.

For self-hosted GitLab, enter the instance address, username and public Application ID, then choose **Browser…**. [Register the application on that instance](../../README.md#connect-self-hosted-gitlab-in-a-browser) with the loopback redirect `http://127.0.0.1/` and scopes `read_user`, `read_repository` and `write_repository`. LuXoGit uses PKCE and checks the callback state before exchanging the code. Git Credential Manager stores the access and refresh tokens together in the OS credential store. The app renews them before expiry on use or after an unauthorized identity check.

Without an Application ID, choose **Sign in with token…**. Give the personal access token [`read_user` for identity verification and `read_repository` for Fetch](https://docs.gitlab.com/security/tokens/access_token_scopes/). Push needs `write_repository` and browsing private projects needs `read_api`.

A check marks connected accounts. Connecting verifies the username with the host and binds the returned numeric ID to this instance. LuXoGit checks the stored credential against the same identity before each connected HTTPS transfer. If a connected remote changes its HTTPS address, select an account for the new address. A cancelled browser exchange cannot replace the saved login. **Load projects** requests up to 2,000 projects on demand. **Reconnect…** is available if access expires. Unlinking clears local selections and cached projects. It leaves the OS credential and provider authorization in place.

**Settings → Repository → Load owner picture** requests the project owner and downloads a public thumbnail without credentials on the image request. The remote menu also accepts a local PNG or JPEG. Browsing history never downloads pictures. A change to the remote URL hides the old thumbnail.

## Review published work

Open **More → Repository tools… → Integrations** with a verified HTTPS account. Select **Pull / merge requests** and choose the project remote. To create a request, specify two published branches in the same project and review the title and direction. To inspect an existing request, enter its project number, load the diff and check the source commit. Review comments use [GitHub pull request reviews](https://docs.github.com/en/rest/pulls/reviews) or [GitLab merge request notes](https://docs.gitlab.com/api/notes/). The confirmation includes the reviewed commit and text.

Use **Branch protection** to read an existing rule. Review the required checks, restrictions and host response. Accounts with sufficient project permissions can change [GitHub administrator enforcement](https://docs.github.com/en/rest/branches/branch-protection) or [GitLab force-push access](https://docs.gitlab.com/api/protected_branches/). LuXoGit requests the rule again after saving. If the result is uncertain, read the rule again before retrying.

## Original proposal for dedicated provider applications

Keep the account browser optional. Use the system browser to authorize access and show the host and signed-in identity when the user returns. List accessible projects with their full namespace so forks and projects with the same name are easy to tell apart.

| Provider | Sign-in flow |
| --- | --- |
| GitHub | Enable [device flow for the GitHub App](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app). Show the short code and open GitHub for approval. |
| GitLab.com | Register LuXoGit as a public client and use [OAuth authorization code with PKCE](https://docs.gitlab.com/api/oauth2/). |
| Self-hosted GitLab | Use the same flow against the chosen instance. It needs an [OAuth application registered on that instance](https://docs.gitlab.com/integration/oauth_provider/). Where registration is restricted, point the user to the administrator and keep URL cloning available. |

Store account credentials in the operating system credential store, scoped to the provider, instance URL and stable account ID. Use the same key for the project cache. When the user switches accounts or hosts, clear the list and discard late responses from the previous selection. If authorization expires, offer to reconnect that account or continue by URL. Unlinking removes only the chosen connection and its cached projects.

## Git access

Browsing projects and transferring Git data are separate operations. A private repository still requires authorized [HTTPS credentials or an SSH key](https://docs.gitlab.com/topics/git/clone/). Use the clone URL supplied by the host for the selected transport. An SSH endpoint may have a different host or port from the web interface.

Keep the [[Top toolbar#Push destination|push destination]] tied to the checked-out branch and configured remote. Linking another account must never change where **Push** or [[Commit panel#Commit or Commit & Push|Commit & Push]] sends commits. If the account used for an existing remote is unavailable, ask which identity to use before transferring data. Keep the Git commit author independent of hosting accounts.
