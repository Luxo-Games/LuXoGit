# LuXoGit licensing and artwork

[LUXO Games](https://github.com/Luxo-Games) publishes [LuXoGit](https://github.com/Luxo-Games/LuXoGit). The source code and the artwork have different terms.

## Source code

The [Mozilla Public License 2.0](LICENSE) (SPDX `MPL-2.0`) covers LuXoGit’s original source code. This includes the Rust crates, build and packaging scripts, automation, tests, and the HTML, CSS and JavaScript code of the interactive prototype. The artwork embedded in that prototype is covered separately below.

> This Source Code Form is subject to the terms of the Mozilla Public
> License, v. 2.0. If a copy of the MPL was not distributed with this
> file, You can obtain one at http://mozilla.org/MPL/2.0/.

You may use, modify and distribute the covered code under the MPL. When distributing binaries, make the corresponding covered source, including your changes to covered files, available to recipients and tell them how to get it. Preserve the license and applicable notices. The [full license](LICENSE) governs.

## Artwork and branding

**LUXO Games owns and reserves the LuXoGit name, logo, original icons and design artwork.** This includes the [cup](LuXoGit%20Design/Figures/LuXoGit%20cup.svg), [shared icon atlas](desktop/icons.svg), original figures and screenshots in the design vault, and copies embedded in the prototype, launchers and packages.

LUXO Games permits you to copy and display this artwork when building, running and testing LuXoGit, including local development builds. You may redistribute the artwork unchanged with LuXoGit’s unmodified source or releases. Technical resizing, rasterization, embedding and format conversion for those builds are allowed when they preserve the design.

This permission does not cover standalone redistribution, altered artwork or using the branding for a different product. Obtain separate permission from LUXO Games for those uses. You may identify LuXoGit as the upstream project. Do not imply that LUXO Games publishes or endorses your fork.

If you distribute a modified application, use your own product name and replace the reserved artwork unless LUXO Games grants separate permission. For example, a mirror of an official release can keep the cup icon. A fork that changes the update server needs its own name and artwork. These conditions concern the artwork and marks only. They do not restrict your rights in the MPL-covered code.

## Other material

- Third-party code, fonts and other third-party material retain their own terms. See the [notice catalog](desktop/THIRD_PARTY_NOTICES.txt) and [distribution notes](tools/THIRD_PARTY.md).
- Documentation, design prose, benchmark data and standalone sample content, including the Folio example, are outside the source-code grant unless separately marked. Check with the rights holders before redistributing this material. The scripts that generate the sample are covered code.
- Earlier releases may have different terms. Check the notices supplied with the revision you use.

## Building and distributing a fork

The [desktop build](desktop/build.rs) reads the cup SVG and the shared icon atlas. Linux setup and the platform packages also use the artwork. Replace the artwork and any embedded copies in the prototype together. Preserve the required SVG symbol IDs when substituting new designs. Then run the following from the repository root.

```sh
python3 -I tools/sync-icons.py
python3 -I tools/sync-icons.py --check
cargo build --workspace --locked
cargo test --locked -p luxogit --test icon_atlas
```

Check the executable, launcher, installer, sample and prototype for remaining branding. Point users to your own matching source and distribution channel. For official builds, **Updates… → LuXoGit source and license** shows the MPL text and the source location for that build. Before distributing a build, check that its recipients can access the exact source revision.
