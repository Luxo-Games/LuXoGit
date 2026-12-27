---
tags:
  - luxogit/engineering
  - testing
---
[Start Here](../Start%20Here.md) / [Rust architecture](Rust%20architecture.md) / [Acceptance scenarios](Acceptance%20scenarios.md)

# Linux build

**Proposed first release** · A Linux x86-64 `.tar.gz` alongside the Windows ZIP. The Linux build and desktop checks are still pending. The [desktop manifest](../../desktop/Cargo.toml) already enables OpenGL, X11 and Wayland. [Startup](../../desktop/src/main.rs) selects Direct3D only on Windows.

## 1 · Build on Linux

- [ ] Choose the oldest Linux distribution and glibc version to support. Build there and record the distribution, architecture, glibc, Rust and Git versions with the tested commit.
- [ ] Install stable Rust with Cargo, Git and the native build tools. On Ubuntu, start with `build-essential`, `pkg-config`, `libwayland-dev`, `libxkbcommon-dev`, `libxcb-render0-dev`, `libxcb-shape0-dev`, `libxcb-xfixes0-dev` and `libssl-dev`. Confirm the list on a clean machine against the [eframe 0.33.3 instructions](https://github.com/emilk/egui/blob/0.33.3/crates/eframe/README.md).
- [ ] Check the Git executable on the runner and the tester’s machine. The [Git adapter](../../core/src/git.rs) passes `--no-lazy-fetch` even when opening a repository. [Git 2.45](https://github.com/git/git/blob/master/Documentation/RelNotes/2.45.0.adoc) introduced that option. [Ubuntu 24.04 packages Git 2.43](https://packages.ubuntu.com/source/noble/all/git). If the probe below fails, install a newer Git. Test the lowest supported version and document it before release.

Run from the full checkout. The [build script](../../desktop/build.rs) reads the prototype HTML and cup SVG from the design vault.

```sh
git --no-lazy-fetch --version
cargo test --workspace --locked -- --test-threads=1
cargo build --release --locked -p luxogit
```

## 2 · Check the desktop

Run `./target/release/luxogit` in both X11 and Wayland sessions. For the [Folio merge](../Reference/The%20Folio%20merge.md), extract a fresh `SampleRepository` from the Windows pre-release ZIP for each run. Use a separate repository created on Linux for file permission and case checks.

- [ ] Open the sample with **Ctrl+O**. Verify the [XDG file chooser](https://docs.rs/rfd/0.15.4/rfd/#xdg-desktop-portal-backend), clipboard, fonts and scaling. Run `pwd` in the built-in shell and check the worktree path.
- [ ] Merge `feature/share` into `main`. Expect two incoming commits and one conflict in `config/toolbar.toml`. Keep Print and Share, save, stage and finish. Verify both parents and a clean working tree.
- [ ] Edit and stage an executable script. Check that `git ls-files --stage` still reports mode `100755`. Verify that files differing only by case remain distinct and that editing a symlink cannot overwrite its target.
- [ ] Restart with tabs open. Check that tabs and layout return from `session.json` and `graph.json` under `$XDG_CONFIG_HOME/LuXoGit` or `~/.config/LuXoGit`.
- [ ] Test local operations without account tools. Separately verify hosted sign-in with `curl`, Git Credential Manager and a [Secret Service provider on the session bus](https://github.com/git-ecosystem/git-credential-manager/blob/main/docs/credstores.md). Check optional structural diffs with `difft` 0.72.0 on PATH.

## 3 · Package and publish

- [ ] Add a Linux build and test job alongside the Windows job in the [tag workflow](../../.github/workflows/portable-prerelease.yml). Validate the Linux archive as a CI artifact before adding it to the release.
- [ ] Adapt the [Windows packaging script](../../tools/package-portable.ps1) to generate the same sample on Linux. Create `LuXoGit-<tag>-linux-x86_64.tar.gz` with executable `luxogit`, Linux instructions, the build ID and changelog, and `SampleRepository` including its hidden `.git` directory.
- [ ] Extract on a clean supported desktop with Git and no Rust toolchain. Check `test -x luxogit`, `git -C SampleRepository fsck --strict`, no remotes and a clean status. Launch the extracted binary and repeat the merge.
- [ ] Have the existing publish job attach both archives and their SHA-256 checksums to one pre-release. Document tested distributions, runtime requirements and known issues in the README. Consider AppImage, Debian or Flatpak packages after the archive passes.
