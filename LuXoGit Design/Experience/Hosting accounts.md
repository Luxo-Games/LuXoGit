---
tags:
  - luxogit/experience
  - design
---
[[Start Here]]  /  [[Workspace layouts#Open or clone a repository|Open or clone]]  /  [[Branch indicators]]

# Hosting accounts

If you already have the clone address, choose **+ → Clone repository… → URL**. If you know the project by name, choose its host to browse the repositories your account can access.

## Manage multiple accounts

Open **Settings → Accounts** in the sidebar. If the sidebar is hidden, use **+ → Settings…** beside the repository tabs. [Try the account walkthrough](../Prototype/LuXoGit.html#accounts) to start with personal and work accounts on GitHub and one account on each GitLab host.

![[Account settings.png]]

- **Add account** lets you choose GitHub, GitLab.com or self-hosted GitLab. In the mockup, enter a fictional username and select **Link demo account**. You can use the same name on different hosts.
- **Make default** selects the account offered first when you next clone from that host. Each GitLab instance keeps a separate default. Choosing another account for one clone leaves the default unchanged.
- **Unlink** asks for confirmation. Removing the default selects the first remaining account on that host. Removing the last account hides the project list until you link another. Local checkouts and remotes stay in place.

The [regular mockup](../Prototype/LuXoGit.html) starts with no linked accounts. Reloading resets the demo to its starting state. Neither example signs in or accesses your files.

## Try a self-hosted project

1. Choose **+ → Clone repository… → Self-hosted GitLab**.
2. Enter an instance address, such as `https://git.team.example`. Include a custom port or installation path if needed. Leave out the project path.
3. If the host has no linked accounts, select **Add account…** and link the demo user `alex`. Otherwise select **@alex** in **Account**. Pick `engineering/tools/Compass`.
4. Choose a [[Workspace layouts#Clone location|parent folder]] and check the full destination. Open **Manage accounts** and add `sam-work` to the same instance. The dialog returns to the new account and keeps your destination. Switch back to **@alex**, check the remote address and select **Clone & open**.

![[Linked repositories.png]]

## Desktop sign-in proposal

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
