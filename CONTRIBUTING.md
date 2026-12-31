# Contributing to LuXoGit

You can [report a bug](#report-a-bug), [test a local build](#build-from-source) or [propose a change](#open-a-pull-request). Start with a trusted, disposable repository. LuXoGit can edit files, move branches and contact remotes.

## Security reports

Keep suspected vulnerabilities out of public issues, pull requests, discussions and attachments. Check [SECURITY.md](SECURITY.md) for the current private reporting route and what to redact. If no verified route is available, wait for confirmation before sharing details. Never include a live token, account secret or private checkout.

## Rights and licensing

Submit original code under the [Mozilla Public License 2.0](LICENSE) only if you have permission to do so. Identify the source and terms of any third-party code, fonts or assets. Check the [third-party notices](tools/THIRD_PARTY.md) and agree on permission for new artwork or documentation with the maintainers before submitting it.

LUXO Games reserves the LuXoGit name, logo and artwork. You can build and test LuXoGit with the existing artwork. Read [the terms for redistribution and forks](RIGHTS.md) before publishing a build.

## Report a bug

1. Check [security reports](#security-reports) first. Search existing issues for the symptom and add new evidence to a matching report. Otherwise, choose **New issue → Bug report** when the tracker is available.
2. Include your OS, architecture, LuXoGit version and build ID from **Settings → Updates** or the source commit, and `git --version`. Mention whether you used a download or a local build.
3. Give short steps using invented sample data. Include the starting branch, any staged or untracked changes, the expected result and what actually happened. For example, “In a fresh repository, stage `sample.txt`, edit it again and open Changes. I expected two versions and saw only the staged one.”
4. Share only the smallest redacted error or screenshot that explains the problem. Replace real paths with `<checkout>/sample.txt`, private URLs with `https://example.org/team/project.git` and personal details with placeholders. Omit credentials, headers, raw traces, session files and repository archives.

## Build from source

Use Git 2.45 or newer on PATH and [stable Rust with Cargo](https://rust-lang.org/tools/install/), including rustfmt and Clippy. The first Cargo build needs access to its dependencies or a populated cache.

- **Windows** — For the default MSVC toolchain, install the Visual Studio C++ Build Tools and Windows SDK when prompted. For GNU, see [Run on Windows](README.md#run-on-windows).
- **Linux** — Install the [Linux development packages](LuXoGit%20Design/Engineering/Linux%20build.md#build-from-source). Check the installed Git version separately. Desktop use also requires graphics libraries and a working file chooser.
- **Apple silicon** — Native Preview validation is pending. See [local Mac builds](README.md#build-a-local-mac-image) for the experimental path.

When you have access, fork the repository on GitHub and clone your fork. Replace `YOUR-ACCOUNT` with its owner. For local testing alone you can use any full source checkout of the revision.

```sh
git clone https://github.com/YOUR-ACCOUNT/LuXoGit.git
cd LuXoGit
git switch -c fix/short-description
git --no-lazy-fetch --version
cargo build --workspace --locked
```

Keep the full checkout. The desktop build embeds the license and third-party notices and renders the cup and icon atlas. The [icon tests](desktop/tests/icon_atlas.rs) also read the prototype HTML in the design vault. Leave release and updater variables unset. Local development needs no hosting account in the app, administrator access to the project, assignment privileges or signing keys.

## Test a change

Start with the [Folio merge](LuXoGit%20Design/Reference/The%20Folio%20merge.md). These tests exercise a preview, a desktop merge and the icons used in both the desktop and prototype. Check that the two exact filters each run one test.

```sh
cargo test --locked -p luxogit-core --test repository folio_preview_keeps_objects_index_refs_and_files_intact -- --exact --test-threads=1
cargo test --locked -p luxogit --bin luxogit tests::workflows::folio_combines_print_and_share_then_commits_the_three_reviewed_files -- --exact --test-threads=1
cargo test --locked -p luxogit --test icon_atlas
```

For manual testing, create a new empty directory outside this checkout, run `git init -b main` there and add only sample files. From the LuXoGit source root, run `cargo run --locked` and open the sample with **Ctrl+O** on Windows or Linux, or **⌘O** on Mac. Check the selected path before working because the app can restore existing tabs. Use a disposable local remote for transfer tests.

Run the [workspace checks](README.md#development) for code changes. Run one test thread at a time to reduce contention between Git fixtures. For documentation changes, verify the links, examples and affected steps. Record what you ran, failures and any platform you could not check.

## Open a pull request

1. Search for related issues and pull requests before starting. Comment on a matching issue with your plan if you can. A maintainer can coordinate assignments. You can work on your fork without assigning yourself.
2. Keep the change focused. Include a regression test for a bug when practical. Review `git diff`, run `git diff --check` and check for generated files, secrets and personal data before committing.
3. Push your branch to your fork and open a pull request against `Luxo-Games/LuXoGit` on `main`. Link the issue, describe the user-visible result and list your checks. Include redacted before-and-after screenshots for visual changes when useful.
4. Review the diff and CI results. A maintainer may need to approve a fork workflow. If a check cannot run, say which one and why. Address review feedback by pushing follow-up commits to the same branch.

The [agent instructions](AGENTS.md), optional Codex skills, release tagging and distribution workflows are maintainer tools. You can contribute through ordinary Git and GitHub without running them or obtaining project credentials.
