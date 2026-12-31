# Source, design and brand review

**Decision pending.** The maintainers have not selected a project license or approved public redistribution in this review. This document records review work and grants no permissions. See [GitHub's licensing guidance](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/customizing-your-repository/licensing-a-repository). Third-party notices and terms apply separately.

| Material | What to confirm with its rights holders |
| --- | --- |
| Rust crates, build scripts, packaging, tests and workflows | Contributor permission for the chosen terms and any excluded files. Check both manifests, bundled dependencies and source availability. |
| Design vault, prose, prototype and screenshots | Permission for each original or supplied asset, documentation terms, embedded images and third-party material. Review sample accounts and visible data separately. |
| Cup artwork and name | The [visual identity record](LuXoGit%20Design/Product/Visual%20identity.md) identifies supplied work. Obtain permission for the original, derivative platform icons and distribution in installers. Document separately whether forks can use the name or must rebrand. |
| Shared icon atlas, fonts and other imagery | Check provenance, modification terms and applicable notices separately from the project license. The prototype contains a copy of the atlas. |
| Folio sample and tester material | Confirm the generated repository, example content, release instructions and changelog scope for each package. |

Keep contracts, personal details and approval evidence in restricted storage. Record approved scope, exclusions and the effective revision without publishing private evidence. The owner must name the exact license and any exceptions. When approved, publish the full applicable texts, consistent Cargo metadata in both crates, scoped notices and links from the README. Verify GitHub's displayed license and explain any multiple-license arrangement there.

## Test a proposed source tree

The build uses `desktop/icons.svg` and `LuXoGit Design/Figures/LuXoGit cup.svg`. The latter also goes into Linux setup and package scripts. The shared icon test needs `LuXoGit Design/Prototype/LuXoGit.html`. Removing the vault without replacements breaks these dependencies. A fork replacing artwork needs to update the references in the build, setup, package scripts, prototype and tests together.

From a clean checkout containing exactly the intended public files, run the following before approving that scope.

```sh
python3 -I tools/sync-icons.py --check
cargo build --workspace --locked
cargo test --locked -p luxogit --test icon_atlas
git status --short
```

Package and inspect the resulting application on each supported platform using the local rehearsal instructions. Check the icon in the executable, installer and application menu and verify the included sample and notices offline. Repeat after any scope or asset change. A successful build establishes technical completeness only.
