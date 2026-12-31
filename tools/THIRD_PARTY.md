# Third-party notices for desktop builds

Open **Updates… → Third-party notices** in the running app. This also works
with no account, repository, update feed or network. **Copy all notices**
copies the complete searchable text. To export from the executable alone,
choose a new path. Existing files are never replaced.

```text
LuXoGit.exe --third-party-notices notices.txt
./luxogit --third-party-notices notices.txt
/Applications/LuXoGit.app/Contents/MacOS/luxogit --third-party-notices notices.txt
```

Omit the path to use standard output on a console build. Use a file on
Windows, where the release app runs without a console. The export runs
before opening any workspace, profile, graphics device or update service.

## What goes into a build

The [catalog](../desktop/THIRD_PARTY_NOTICES.txt) indexes the 455 registry
package versions in this lockfile, including other targets, optional crates
and tools. Each package lists its declared expression, versioned source
link, original notice paths and references into the shared texts. Find
`Notice [id]` using the bracketed identifier beside a path.

| Default desktop target | Normal dependencies | Build-only dependencies for this target | Other packaged content |
| --- | ---: | ---: | --- |
| Windows x64 MSVC | 142 | 45 | ZIP with LuXoGit.exe, setup.cmd, tester guide, changelog and Folio sample repository |
| Linux x86-64 GNU | 247 | 60 | Tarball with luxogit, setup.sh including the launcher icon, guide, changelog and Folio |
| macOS Apple silicon | 168 | 40 | Preview DMG with LuXoGit.app, Applications link, guide, changelog and Folio |

These are Cargo graph counts generated with Cargo 1.101 on Windows for
the targets in [third_party.py](third_party.py). Normal edges exclude
procedural macros. Build-only means the additional packages reached by
including build edges and procedural macros. Generated code may survive
linking. Totals overlap between targets. There are 94 additional packages
outside all three graphs. The local workspace crates are excluded. Compare
the graph and linked libraries on the actual release hosts when changing
features, targets, toolchains or packaging.

- All three binaries use eframe's default fonts. In
  `epaint_default_fonts 0.33.3/fonts`, Ubuntu-Light.ttf uses UFL.txt,
  NotoEmoji-Regular.ttf uses OFL.txt, Hack-Regular.ttf has Hack-Regular.txt
  including its Bitstream and DejaVu terms, and emoji-icon-font.ttf has
  emoji-icon-font-mit-license.txt. Keep the four texts with the binaries.
  The generator also checks the copyright lines recorded in the first
  three fonts. The icon font credits its author in the MIT text.
- On Windows [theme.rs](../desktop/src/theme.rs) additionally reads
  segoeui.ttf, seguisb.ttf, consola.ttf and seguisym.ttf from the system
  Fonts directory if present. No copies of these fonts are packaged.
- [build.rs](../desktop/build.rs) rasterizes [icons.svg](../desktop/icons.svg)
  and the [cup artwork](../LuXoGit%20Design/Figures/LuXoGit%20cup.svg).
  Check their provenance and permission for icons, launcher graphics and
  app branding separately. The macOS bundle adds Info.plist and LuXoGit.icns.
- Git, curl and OS services come from the host or separate installers.
  Windows setup can invoke winget for Git. Linux setup can fetch Git
  Credential Manager 3.0.2 with its LICENSE and NOTICE, or Difftastic
  0.72.0, on request. Those downloads are separate from the current
  portable archives. Review their licenses again before bundling any tool.

## Regenerate and verify

Use Python 3.11 or newer and Cargo with its ordinary crates.io cache.
Run at the workspace root. Only the fetch step needs network access.

```sh
cargo fetch --locked
python -I -B tools/third_party.py --write
python -I -B tools/third_party.py
cargo test --locked --offline -p luxogit --test third_party
cargo test --locked --offline -p luxogit --bin luxogit -- updates:: --test-threads=1
```

Review the diff, including each added, changed or removed package. The
generator verifies the raw archive digest against Cargo.lock and reads
the packaged manifest, license, author, notice and font files. It also
collects copyright notices from Wayland and Khronos XML elements and
comments. Both copies of `egl.xml` in `khronos_api 3.1.0` carry the same
2013–2017 Khronos notice in a comment. The catalog indexes both paths
and stores the text once. The generator normalizes line endings and
trailing whitespace. File-name matching cannot detect every attribution
in source code.

The catalog includes the Independent JPEG Group acknowledgment and the
complete opening comments from `image 0.25.10/src/codecs/jpeg/transform.rs`
and `futures-channel 0.3.34/src/mpsc/queue.rs`. When either crate changes,
review the original source and any new notices before updating
`SOURCE_HEADERS` in the generator. Each digest covers the raw bytes from
`/*` through the first `*/`, including both delimiters. A missing or
changed header stops regeneration. The desktop test checks the acknowledgment
and both source references against the complete embedded notices.

For archives missing their repository-level notices,
[upstream.json](notice_sources/upstream.json) maps the revision from
`.cargo_vcs_info.json` to pinned source URLs and local copies. Verify the
revision and contents when updating these packages. Generic supplemental
MIT and Apache texts are from the pinned ndk files. The CC0 text comes
from `wayland-protocols-plasma 0.3.12/plasma-wayland-protocols/LICENSES/CC0-1.0.txt`.
These supplements are labeled separately from original package notices.

Every desktop build checks the four font entries and a SHA-256 digest
over the lockfile, workspace and crate manifests, and reviewed catalog
with LF line endings. Commit the generated text and digest together. No
Python, registry scan or network access is needed for this check. The
integration tests deliberately omit each font entry, remove attribution
and a package, change the lockfile and export from a standalone binary.

## Release review still required

1. Review attribution and source availability with the release owner.
   The catalog preserves supplied license alternatives and source links.
   Confirm which terms apply to the code and data actually included,
   any modifications, any required source offers or corresponding sources
   and any notices in generated bindings. Inspect the release toolchain's
   Rust standard-library copyright report, native libraries and Windows
   static CRT separately. These fall outside Cargo.lock.
2. Resolve remaining upstream questions before widening distribution.
   The `dispatch 0.2.0` archive declares MIT and names its author without
   a copyright notice. The [objc2 notice](notice_sources/objc2-LICENSE.md.txt)
   discusses Apple SDK derivatives. The `security-framework` THIRD_PARTY
   file identifies Apple documentation under APSL. Check the actual
   Wayland protocol inputs against their individual licensing and the
   accompanying COPYING and LICENSES files. Catalog coverage alone does
   not settle these questions.
3. Use the actual candidate ZIP and tarball with previously shipped updater
   readers. Check extraction, then export from the installed executable
   and compare with the reviewed catalog after normalizing line endings.
   Keep the existing manual Linux transition for alpha.10 and earlier.
   Updaters discard README and CHANGELOG and reject unexpected files.
   The notice data travels inside the executable without changing this
   allowlist. For #207 also check the installed app copied from the DMG
   after ejecting the image and after manual replacement.
4. Review historical distribution separately. On 31 December 2026 all
   17 archives across nine GitHub pre-releases matched their checksum
   files. Both public download URLs for each of alpha.7, .8, .9 and .11
   matched GitHub. The other nine URLs returned HTTP 404. This checks
   those URLs only. Compare the complete storage inventory before sign-off.
   The six Linux archives from alpha.5 through alpha.10 carried the pinned
   GCM 3.0.2 files, license and notice. Check native library attributions
   separately. None of the 17 archives included a general notice bundle.
   Review the companion notices against each historical revision and link
   approved copies separately from each release or download page. Keep
   archives, signatures, manifests and checksums immutable. Issue a new
   signed release for any replacement binary.
