# Source and notices for earlier LuXoGit releases

These downloads predate the in-app license panel. Find the version in the archive name, then use the corresponding source link below. Each archive link retrieves the **source code** at the full commit, including the build scripts and Cargo.lock. To obtain the locked Rust dependencies, run `cargo fetch --locked` in the extracted source tree.

| Release | Retained packages | Rust | Source revision and archive |
| --- | --- | --- | --- |
| v0.1.0-alpha.2 | Windows x64 (MSVC) | 1.100.1 | [2fc0f1f853](https://github.com/Luxo-Games/LuXoGit/tree/2fc0f1f853b9941563dc29cce3ad5e79c20a004c) · [tar.gz](https://github.com/Luxo-Games/LuXoGit/archive/2fc0f1f853b9941563dc29cce3ad5e79c20a004c.tar.gz) |
| v0.1.0-alpha.3 | Windows x64 (MSVC), Linux x86-64 | 1.100.1 | [3dfc47d80a](https://github.com/Luxo-Games/LuXoGit/tree/3dfc47d80a62b7f84434a0e084522f24642f2c31) · [tar.gz](https://github.com/Luxo-Games/LuXoGit/archive/3dfc47d80a62b7f84434a0e084522f24642f2c31.tar.gz) |
| v0.1.0-alpha.5 | Windows x64 (MSVC) | 1.100.1 | [45ddf0d9c4](https://github.com/Luxo-Games/LuXoGit/tree/45ddf0d9c41fd6b9adad3f76878e0c1cb737e238) · [tar.gz](https://github.com/Luxo-Games/LuXoGit/archive/45ddf0d9c41fd6b9adad3f76878e0c1cb737e238.tar.gz) |
| v0.1.0-alpha.6 | Windows x64 (MSVC) | 1.100.1 | [c729300c5f](https://github.com/Luxo-Games/LuXoGit/tree/c729300c5f359535b6a4c103c5462913d4d0bc58) · [tar.gz](https://github.com/Luxo-Games/LuXoGit/archive/c729300c5f359535b6a4c103c5462913d4d0bc58.tar.gz) |
| v0.1.0-alpha.7 | Windows x64 (MSVC) | 1.100.1 | [43ac81a19b](https://github.com/Luxo-Games/LuXoGit/tree/43ac81a19be7ca5dfbf8ca41ac8251abb225e216) · [tar.gz](https://github.com/Luxo-Games/LuXoGit/archive/43ac81a19be7ca5dfbf8ca41ac8251abb225e216.tar.gz) |
| v0.1.0-alpha.8 | Windows x64 (MSVC) | 1.100.1 | [0d86c7125c](https://github.com/Luxo-Games/LuXoGit/tree/0d86c7125c72ce715684af3c195142413799a796) · [tar.gz](https://github.com/Luxo-Games/LuXoGit/archive/0d86c7125c72ce715684af3c195142413799a796.tar.gz) |
| v0.1.0-alpha.9 | Windows x64 (MSVC) | 1.100.1 | [1d38e05b86](https://github.com/Luxo-Games/LuXoGit/tree/1d38e05b86a76c054dbd76cf3173e22eb807de25) · [tar.gz](https://github.com/Luxo-Games/LuXoGit/archive/1d38e05b86a76c054dbd76cf3173e22eb807de25.tar.gz) |
| v0.1.0-alpha.10 | Windows x64 (GNU) | 1.101.0 | [57fa5c8ef3](https://github.com/Luxo-Games/LuXoGit/tree/57fa5c8ef3df5eb670c73446a902911de2bd852b) · [tar.gz](https://github.com/Luxo-Games/LuXoGit/archive/57fa5c8ef3df5eb670c73446a902911de2bd852b.tar.gz) |
| v0.1.0-alpha.11 | Windows x64 (GNU), Linux x86-64 | 1.101.0 | [c0be4e9edb](https://github.com/Luxo-Games/LuXoGit/tree/c0be4e9edbc8dad35ea90d147c3f1f5eb60a7a4f) · [tar.gz](https://github.com/Luxo-Games/LuXoGit/archive/c0be4e9edbc8dad35ea90d147c3f1f5eb60a7a4f.tar.gz) |

## Terms and dependencies

The contributors make the original LuXoGit source at the listed revisions available under the [Mozilla Public License 2.0](../LICENSE). The old source archives predate the inclusion of that file. Keep this notice and the license with your copy. LUXO Games reserves the artwork and branding. See the [separate permissions](../RIGHTS.md) for builds, unmodified releases, documentation, samples and forks. Third-party material keeps its own terms.

The [reviewed catalog](https://github.com/Luxo-Games/LuXoGit/blob/778778a9fd725ccc4b72dd6f4c35fbea99c483f5/desktop/THIRD_PARTY_NOTICES.txt) covers all 452 registry package versions across these nine lockfiles. It also lists other versions, tools and platforms. For a particular release, use its Cargo.lock for versions and the catalog for source links and notice texts. Search the [local catalog](../desktop/THIRD_PARTY_NOTICES.txt) for a package name and then for the bracketed notice identifiers. Platform labels in the catalog describe the newer build configuration.

All 11 executables contain Ubuntu Light, Noto Emoji, Hack and emoji-icon-font. Their license and attribution texts appear under `epaint_default_fonts 0.33.3`. Windows fonts read from the operating system stay on the host.

## Toolchain notices

**Rust.** The standard library has a separate copyright report. In the official compiler archives for [1.100.1](https://static.rust-lang.org/dist/2026-11-27/rustc-1.100.1-x86_64-unknown-linux-gnu.tar.xz) and [1.101.0](https://static.rust-lang.org/dist/2026-12-24/rustc-1.101.0-x86_64-unknown-linux-gnu.tar.xz), extract the file ending in `share/doc/rust/COPYRIGHT-library.html`. The two versions have different reports. The corresponding [1.100.1 manifest](https://static.rust-lang.org/dist/channel-rust-1.100.1.toml) and [1.101.0 manifest](https://static.rust-lang.org/dist/channel-rust-1.101.0.toml) list the compiler archive checksums.

**Windows.** The seven MSVC builds used the static C runtime. The two GNU builds used MinGW-w64 and import the system `msvcrt.dll`. No Windows release in this table ships a separate runtime DLL. The [MinGW-w64 runtime notice](release-notices/MinGW-w64-runtime.txt) and [supplemental winpthreads credits](release-notices/winpthreads.txt) come from [MinGW-w64 14.0.0](https://github.com/mingw-w64/mingw-w64/tree/9b3dd0125792fe94d16cacdc596dbd42fca1b369). For applicable GCC runtime components see the [GNU GPL version 3](release-notices/GPL-3.0.txt) and the [GCC Runtime Library Exception 3.1](release-notices/GCC-exception-3.1.txt). These credits include possible static dependencies. The exact linker inputs were not preserved.

**Linux.** Both releases use Wayland bindings. The [wayland-protocols-plasma 0.3.12 source archive](https://crates.io/api/v1/crates/wayland-protocols-plasma/0.3.12/download) includes the protocol definitions and license files. Check its SHA-256 against Cargo.lock. For the blur protocol by Martin Gräßlin and Marco Martin, see `blur.xml` in that archive, catalog entry `[0cda18b847a0bd27]` and the LGPL text `[ff84f1fb44b20822]`. The [Weston 1.5.0 notice](release-notices/Weston.txt) supplements the fullscreen-shell protocol credits in the source package.
