---
tags:
  - luxogit/experience
  - design
---
[[Start Here]]  /  [[Workspace layouts#Open or clone a repository|Open or clone]]  /  [[Branch indicators]]

# Hosting accounts

If you already have the clone address, choose **+ → Clone repository… → URL**. If you know the project by name, choose its host to browse the repositories your account can access.

## Try a self-hosted project

1. In the [offline mockup](../Prototype/LuXoGit.html), choose **+ → Clone repository… → Self-hosted GitLab**.
2. Enter the instance address, such as `https://git.team.example`. Include a custom port or installation path if needed. Leave out the project path.
3. Select **Link demo account**. Pick `engineering/tools/Compass` and check the full address above the proposed local folder.
4. Choose **Clone & open**. Return to the same host in the clone dialog and select **Unlink**. The project list disappears. Compass stays open with its original remote.

![[Linked repositories.png]]

**GitHub** and **GitLab.com** already have their service addresses. Each provider and each self-hosted instance has its own demo connection. Switch between them to try different projects. One sample identity is available per connection until reload. The preview never signs in, contacts a server or writes a checkout.

## Desktop sign-in proposal

Keep the account browser optional. Use the system browser to authorize access and show the host and signed-in identity when the user returns. List accessible projects with their full namespace so forks and projects with the same name are easy to tell apart.

| Provider | Sign-in flow |
| --- | --- |
| GitHub | Enable [device flow for the GitHub App](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app). Show the short code and open GitHub for approval. |
| GitLab.com | Register LuXoGit as a public client and use [OAuth authorization code with PKCE](https://docs.gitlab.com/api/oauth2/). |
| Self-hosted GitLab | Use the same flow against the chosen instance. It needs an [OAuth application registered on that instance](https://docs.gitlab.com/integration/oauth_provider/). Where registration is restricted, point the user to the administrator and keep URL cloning available. |

Store account credentials in the operating system credential store, scoped to the provider, instance URL and account ID. On a host change, clear the project list immediately and discard late responses from the previous host. If authorization expires, offer to reconnect or continue by URL. Unlinking removes the saved connection and cached project list while leaving open tabs, Git remotes and local files intact.

## Git access

Browsing projects and transferring Git data are separate operations. A private repository still requires authorized [HTTPS credentials or an SSH key](https://docs.gitlab.com/topics/git/clone/). Use the clone URL supplied by the host for the selected transport. An SSH endpoint may have a different host or port from the web interface.

Keep the [[Top toolbar#Push destination|push destination]] tied to the checked-out branch and configured remote. Linking another account must never change where **Push** or [[Commit panel#Commit or Commit & Push|Commit & Push]] sends commits.
