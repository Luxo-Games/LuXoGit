# LuXoGit Docker runners

Run **Start runners.cmd** from the installed runner directory after signing in to Windows. Leave both consoles open. Docker Desktop may ask you to review its agreement. The first launch imports Ubuntu, installs Docker Engine inside WSL and builds both toolchains. Allow time and disk space for the Windows SDK and Visual Studio Build Tools.

Check [repository runners](https://github.com/Luxo-Games/LuXoGit/settings/actions/runners) for **Idle** or **Active** and [workspace checks](https://github.com/Luxo-Games/LuXoGit/actions/workflows/check-workspace.yml) for jobs. Once this workflow is on the default branch, **Run workflow** starts both platforms. Press **Ctrl+C** in each console when idle to stop. If a console closes unexpectedly, check for a surviving container with `docker ps` or `wsl -d LuXoGit-CI -u root -- docker ps` before restarting. Use `docker stop <name>` on the corresponding engine only for that runner.

| Job label | Engine | Image |
| --- | --- | --- |
| `luxogit-docker-windows` | Docker Desktop in Windows container mode with Hyper-V isolation | Windows Server Core 2025, MSVC and Rust |
| `luxogit-docker-linux` | Docker Engine in the dedicated `LuXoGit-CI` WSL 2 distribution | Debian trixie with Rust and desktop libraries |

Each container accepts one job and is removed. The launcher requests the next registration while its console stays open. GitHub removes unused [just-in-time runners](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/remove-runners) automatically. An expired registration is replaced on launch. Preparing runners in advance leaves them **Offline** until the containers start.

The workspace workflow runs shell steps directly in each runner. GitHub container actions and service containers would need a separate Docker setup.

## Host requirements and updates

Use a private repository with trusted workflow authors. Anyone who can modify a workflow can target a runner by label. The containers have outbound network access. They receive no host directory, Docker socket or Git Credential Manager token. The launcher reads the single signed-in GitHub account from Git Credential Manager and requires repository admin access. A prepared configuration is encrypted for the Windows user outside the build context.

Use Windows 11 Pro x64 24H2 or later with Hyper-V, Windows Containers, Virtual Machine Platform and WSL 2. Install Docker Desktop for all users in Windows container mode. Reserve a private directory outside the checkout with these files.

- Put portable PowerShell 7.3 or later at `pwsh\pwsh.exe`.
- Save the [Ubuntu 24.04.5 x64 WSL image](https://releases.ubuntu.com/24.04.5/ubuntu-24.04.5-wsl-amd64.wsl) as `install\ubuntu.wsl`. The launcher verifies it before import. Keep `LuXoGit-CI` dedicated to this installation.
- Copy this reviewed folder as `runners` and copy `Start runners.cmd` to the installation root. Repeat this step after reviewing changes to the launcher or images. Running from a separate copy keeps branch switches from changing the host program.

Optional staging downloads and verifies the runner packages and creates the first two registrations before the engines are ready. Run from the installation root in PowerShell.

```powershell
foreach ($platform in 'Linux', 'Windows') {
    .\pwsh\pwsh.exe -NoProfile -File .\runners\Start-Runner.ps1 -Platform $platform -DataRoot . -Prepare
}
```

## Restart just the Windows runner

The launcher checks the Windows engine directly. If it cannot reach the engine, it starts Docker Desktop and waits up to ten minutes. If startup fails, check Docker Desktop for prompts and switch to Windows containers if needed. Linux uses its own engine and can stay running.

After checking for a surviving Windows container as described above, retry from the installation root in PowerShell.

```powershell
.\pwsh\pwsh.exe -NoProfile -File .\runners\Start-Runner.ps1 -Platform Windows -DataRoot .
```
