# LuXoGit

LuXoGit is a read-only desktop viewer for local Git checkouts. Open a repository to follow branches through a commit graph, then select a commit and file to see its patch. This build implements the first demo in the [delivery plan](LuXoGit%20Design/Product/Delivery%20plan.md).

## Run on Windows

Install Git and stable Rust with Cargo. For the Windows GNU toolchain, put MinGW-w64 on PATH so Rust can find `dlltool` and `as`. This build was tested with Git for Windows 2.51.2, Rust 1.101.0 and WinLibs POSIX/MSVCRT.

From the workspace root, run `cargo run --locked` for the folder chooser or `cargo run --locked -- .` to open this checkout. To make a standalone desktop executable, run `cargo build --release --locked` and open `target\release\luxogit.exe`. The app uses Git from PATH at runtime.

## Browse history

- Use **Open repository**, **Ctrl+O** or a dropped folder. Each checkout opens in its own tab.
- Click a branch or tag to find its tip. The green checkmark stays on the checked-out branch. Click the branch in the toolbar to return to HEAD.
- Click a row, or use **Up**, **Down** and **Enter** to inspect a commit. **Esc** closes the inspector.
- Choose a parent to compare a merge against it. Select a changed file to see the patch. Switch between **Tree** and **List** without losing the comparison.
- Use **Layout** to adjust the row height and lane spacing for this session. Use **F5** to refresh after changing the checkout elsewhere.

This preview displays committed history. It reads local branches, remote-tracking refs, tags and HEAD without fetching. Checkout, staging, merges and other write operations are unavailable. Patch previews have a 512 KiB limit. Use trusted local checkouts for this prototype.

## Development

`core` runs Git, parses history and file records, and assigns graph lanes. `desktop` uses egui as the first toolkit experiment. It requests 256 commits at a time and draws visible rows. The [design vault](LuXoGit%20Design/Start%20Here.md) covers the intended workflows beyond this build.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The tests create disposable repositories, including a merge on a page boundary. They compare Git state before and after inspection. For a manual check, follow the [Folio example](LuXoGit%20Design/Reference/The%20Folio%20merge.md) through file selection and compare both parents of the earlier merge.
