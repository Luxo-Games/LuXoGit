---
tags:
  - luxogit/engineering
  - testing
---
[Start Here](../Start%20Here.md) / [Rust architecture](Rust%20architecture.md) / [Acceptance scenarios](Acceptance%20scenarios.md)

# Linux build

The portable Linux x86-64 build uses glibc 2.39 as its baseline. The [desktop manifest](../../desktop/Cargo.toml) enables OpenGL, X11 and Wayland. [Startup](../../desktop/src/main.rs) selects Direct3D only on Windows. The [tag workflow](../../.github/workflows/portable-prerelease.yml) builds on Ubuntu 24.04. Publishing the Linux archive and Windows ZIP requires [release approval](Preview%20release%20authorization.md).

## Build from source

Install current stable Rust with Cargo and Git 2.45 or newer on PATH. The [Git adapter](../../core/src/git.rs) passes `--no-lazy-fetch` even when opening a repository. [Git 2.45](https://github.com/git/git/blob/master/Documentation/RelNotes/2.45.0.adoc) introduced that option. [Ubuntu 24.04 ships Git 2.43](https://packages.ubuntu.com/source/noble/all/git), so check the executable and upgrade Git if the first command fails.

Run from the root of a full checkout. The [build script](../../desktop/build.rs) renders the [cup](../Figures/LuXoGit%20cup.svg) and [icon atlas](../../desktop/icons.svg) and checks the third-party notices. The [icon tests](../../desktop/tests/icon_atlas.rs) compare the rendered icons with the [prototype HTML](../Prototype/LuXoGit.html).

These Ubuntu 24.04 packages match the [workspace checks](../../.github/workflows/check-workspace.yml).

```sh
git --no-lazy-fetch --version
sudo apt-get update
sudo apt-get install build-essential pkg-config libwayland-dev libxkbcommon-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libssl-dev \
  libgl1-mesa-dri libglx-mesa0 libegl1 libegl-mesa0 libxkbcommon-x11-0 \
  libxcursor1 libxi6 libxrandr2 fonts-dejavu-core
cargo test --workspace --locked -- --test-threads=1
cargo build --release --locked -p luxogit
```

In a graphical session, run `./target/release/luxogit` and open a disposable repository with **Ctrl+O**. The file chooser needs the XDG desktop portal and a backend for your desktop.

## Package and verify

Build on Ubuntu 24.04 for distribution. A newer build host may introduce newer glibc requirements. The [packaging script](../../tools/package-portable.ps1) needs PowerShell 7.4 or newer and tar. After the build steps above, install the additional packages and run the local smoke test. It downloads optional tools over HTTPS and creates no release tag.

```sh
sudo apt-get install xvfb xauth xdotool curl \
  libsecret-1-0 libfontconfig1 libice6 libsm6 libicu74 \
  xdg-desktop-portal xdg-desktop-portal-gtk
pwsh -File tools/package-portable.ps1 -Tag v0.1.0-local.1
archive=LuXoGit-v0.1.0-local.1-linux-x86_64.tar.gz
(cd target/portable && sha256sum -c "$archive.sha256")
xvfb-run -a sh tools/test-linux-package.sh "target/portable/$archive"
```

For an existing cross-build, pass `-Platform linux-x86_64 -Executable target/x86_64-unknown-linux-gnu/release/luxogit` to the same packager. It checks the ELF header, writes the executable with mode 0755, and checks its hash after extraction. The enclosing folder contains `README.txt`, `CHANGELOG.txt` with the Git revision, and `SampleRepository` including its hidden Git history.

Packaging works offline. Optional tools live in `$XDG_DATA_HOME/LuXoGit/tools` or `~/.local/share/LuXoGit/tools`. The desktop embeds the same [setup script](../../tools/setup.sh) that ships in the archive. Checks leave the tools folder untouched. Installations verify pinned SHA-256 hashes before extraction and move a complete, private version folder into place without replacing an existing copy.

- For sign-in, `./setup.sh --install --accounts` offers the [GCM 3.0.2 Linux x64 tarball](https://github.com/git-ecosystem/git-credential-manager/releases/tag/v3.0.2) and [license](https://github.com/git-ecosystem/git-credential-manager/blob/v3.0.2/LICENSE) when the helper is missing. LuXoGit looks for `gcm/3.0.2/git-credential-manager` under the tools folder and otherwise uses `git credential-manager`. Git configuration and PATH stay unchanged.
- For Structural view, choose **Install Difftastic** when missing or use `./setup.sh --install --difftastic`. LuXoGit checks the explicit override, then `difftastic/0.72.0/difft` under the tools folder, then PATH.
- When changing pins, update the runtime paths, script versions, hashes and smoke tests together. Review the upstream files and notices. The [desktop update notes](Desktop%20updates.md) explain the manual upgrade for Linux users through alpha.10.

The [setup script](../../tools/setup.sh) checks runtime dependencies in the extracted folder. Run `./setup.sh --install` from the desktop to review missing packages before invoking pacman, APT or DNF. Add `--accounts` only for verified account sign-in. The check can detect a Secret Service provider on the session bus. The user still needs to unlock it.

The [smoke test](../../tools/test-linux-package.sh) runs `./setup.sh --check` in a fresh extraction. It checks refusal, checksum failure and system helper discovery, then downloads both optional tools into a disposable profile. It needs HTTPS access to GitHub. Under Xvfb it opens a GitLab prompt for a reserved test host with storage disabled and closes it without submitting credentials. It launches the app, waits for the sample tab in `session.json`, sends a terminal hangup and verifies the relaunch through Git’s setup trace. It then verifies the sample conflict, resolution, commit parents and clean status. See [publishing instructions](../../README.md#publish-a-windows-and-linux-pre-release).

## Validation record

The first local build used Rust 1.101.0 on Windows, the `x86_64-unknown-linux-gnu` target and Zig 0.14.1 as the linker targeting glibc 2.39. Tests ran under QEMU with a Debian 13 x86-64 kernel and userspace, Git 2.47.3 and Mesa software rendering. The Ubuntu runner, physical desktops and Git 2.45 remain unverified.

- The extracted app opened the sample under Xvfb and submitted a frame to Weston on Wayland without a Rust installation. On X11, closing the window and relaunching with no arguments restored the sample tab from `session.json`.
- The Linux packager ran under PowerShell 7.7.1. The extracted sample passed `git fsck --strict` and the merge check.
- The 196 desktop and 136 core tests passed across the Linux runs, including the three optional tests with Difftastic 0.72.0 on PATH. The external editor test needs `rustc` to compile its fixture. To run just those Difftastic tests, use `cargo test --workspace --locked -- --ignored --test-threads=1 structural`. Without the filter, the suite also runs update tests that need signed packages or network access.
- Regression tests cover executable files, partial staging, restoring a deleted script, case-distinct names, refusing a symlink substituted during editing, XDG fallback and same-size edits with timestamps matching the Git index.

An earlier build with bundled GCM opened the GitLab prompt under Xvfb on a Debian 13 VM without networking or a system GCM installation. It stored and retrieved a dummy credential through a disposable GNOME keyring. The test stopped before submitting credentials to a provider.

## Manual desktop checks

Run `./luxogit` from a fresh extraction on each desktop. Record the build ID from `CHANGELOG.txt`, distribution, `getconf GNU_LIBC_VERSION`, Git version, session type and graphics driver.

- [ ] Open the sample with **Ctrl+O**. Verify the [XDG file chooser](https://docs.rs/rfd/0.15.4/rfd/#xdg-desktop-portal-backend), clipboard, fonts and scaling. Run `pwd` in the built-in shell and check the worktree path.
- [ ] Follow the [Folio merge](../Reference/The%20Folio%20merge.md) in the app. Expect two incoming commits and one conflict in `config/toolbar.toml`. Keep Print and Share, save, stage and finish. Verify both parents and a clean working tree.
- [ ] Restart with tabs open. Check that tabs and layout return from `session.json` and `graph.json` under `$XDG_CONFIG_HOME/LuXoGit` or `~/.config/LuXoGit`.
- [ ] Test local operations without account tools. Separately verify hosted sign-in with the per-user helper, `curl`, libsecret and a [Secret Service provider on the session bus](https://github.com/git-ecosystem/git-credential-manager/blob/main/docs/credstores.md). Test the prompt under X11 and Wayland with XWayland available.
