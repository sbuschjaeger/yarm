<img src="icon.svg" width="88" height="88" alt="YARM icon">

# YARM: Yet Another Rust Matrix Client

**A native Matrix client. Because apparently we needed another one.**

YARM brings work, personal, and community conversations into one GTK window on Linux. Keep a direct message and a project room open side by side in the tab bar, even when they belong to different homeservers.

![Two Matrix accounts in one sidebar, with open room tabs, an attachment, and a conversation thread](docs/chat-wide.png)

## Features

- **Multiple accounts in one view.** Rooms and direct messages share a sidebar. Each entry identifies its account, offline accounts are dimmed, and invitations appear at the top.
- **Sortable, groupable rooms.** Drag rooms into your own collapsible groups and reorder them within each group. Choose manual order, recent activity, alphabetical order, or unread first.
- **Fast navigation.** Press **Ctrl+K** to switch rooms or search local message history. In the 1,000-room test, the switcher opened in 16 ms and local message search took 259 ms at the median, including debounce. The timeline renders visible rows, loads earlier messages as you scroll, and reuses cached thread replies when you reopen a thread.
- **Markdown in chat.** Write headings, tables, lists, quotations, links, emphasis, inline code, and fenced code blocks. Give a fence a language such as `rust` or `python` for syntax highlighting. Messages also carry a plain-text fallback for other clients.
- **Native tray icon.** Choose **Minimize to tray** to hide the window while accounts keep syncing. The panel menu offers **Open YARM** and **Quit YARM**. Closing the main window quits the app.
- **Everyday messaging.** Reply, edit, react, attach files, preview images, and open a thread beside the conversation. Choose colored bubbles or a classic timeline, copy text across messages, and switch between light, dark, system, and Lamarr appearance.

![Dark appearance with account labels, message bubbles, and a thread beside the room](docs/chat-dark.png)

## Install on Linux

You need stable Rust and Cargo, Make, a C/C++ toolchain, pkg-config, and the development files for GTK 4.12+, libadwaita 1.4+, GtkSourceView 5, libspelling, and SQLite. The build also uses GLib’s `glib-compile-resources`. Install a spelling dictionary for the languages you write in.

From the repository root, install for your user:

```sh
./install.sh --check
./install.sh
```

Open **YARM: Yet Another Rust Matrix Client** in GNOME Activities. The installer places the release binary in `~/.local/bin` and the desktop entry, icons, D-Bus service, and license under `~/.local/share`. Run the same command to update. The existing app ID and account storage are preserved for upgrades from **Matrix (Development)**.

For a system-wide install, run `sudo make install` (default prefix `/usr/local`). To try the app from a checkout, use `cargo run --locked`.

**Desktop integration.** Remembered logins require a running Secret Service and `secret-tool`. The native tray requires Python 3, PyGObject, the GTK 3 and AyatanaAppIndicator3 typelibs, and a StatusNotifier host. On GNOME, enable **AppIndicator and KStatusNotifierItem Support**. The title-bar tray button appears when the host connects.

## First sign-in

Choose **Add account**, enter your homeserver, and sign in with a password or through the browser. Enable **Remember session** to keep your login across restarts. If you have an encrypted history backup, enter the recovery key when prompted. Add another account from **Preferences → Accounts** to see both in the sidebar. Homeservers using OAuth dynamic registration require `MATRIX_NATIVE_CLIENT_URI` to point to your deployment’s public client homepage.

For a disposable room with test contacts and messages, run `./tests/run-demo.sh` from a graphical session and use the homeserver and credentials printed in the terminal. The demo needs uv, D-Bus, and gnome-keyring.

The [usage guide](docs/usage.md) covers notifications, backups, keyboard shortcuts, attachments, and LanguageTool Premium. Run `just verify` (or `make verify`) for the full Tier 1 verification suite (formatting, Clippy, unit/snapshot/property tests, `cargo-deny`, static ratchets, diff-scoped mutation testing, and shell/workflow/AppStream validation), and `scripts/verify-ui.sh` for deterministic GTK4 screenshot baseline checks. See [docs/verification-plan.md](docs/verification-plan.md) and [docs/feature-map.md](docs/feature-map.md) for all verification gates, UI selectors, and evidence artifacts. Performance measurements and outstanding work are in the [acceptance checklist](todo.md).

## Verification dependencies

Install the exact pinned Linux x86_64 verification tools (identical to CI, SHA-256 verified) into `~/.local/bin`:

```sh
packaging/ci/tools.sh ~/.local/bin lint
packaging/ci/tools.sh ~/.local/bin verify
```

| Tool | Pinned Version | Used By |
| --- | --- | --- |
| Rust toolchain (`rust-toolchain.toml`) | `1.100.0` (`clippy`, `rustfmt`) | All builds, lints, tests |
| `cargo-nextest` | `0.9.154` | `just verify`, CI unit/snapshot/property test runner |
| `cargo-deny` | `0.22.3` | `just verify`, advisory/license/ban/source checks |
| `cargo-mutants` | `27.1.0` | `just verify` (`--in-diff`), weekly full mutation score |
| `cargo-insta` | `1.49.0` | Snapshot review (`cargo insta review`) |
| `just` | `1.59.0` | Single-command `just verify` / `just verify-full` |
| `shellcheck` / `actionlint` / `appstreamcli` | `0.12.0` / `1.7.12` / distro | Shell, workflow, and AppStream metadata checks |
| `mutter` (or `xvfb-run` + `openbox`), `dbus-run-session`, Python 3 + Pillow (`uv`) | distro / `uv 0.9.18` | `scripts/verify-ui.sh` and disposable Synapse GUI suite |
| `kani-verifier`, `cargo-fuzz` (+ Rust nightly) | CI Tier 2 | Nightly formal proofs (`cargo kani --locked --lib`) and fuzzing |

For Debian 13 amd64 and Fedora 44 x86_64, tagged [GitHub Releases](https://github.com/sbuschjaeger/yarm/releases) are the distribution point. Install the matching downloaded file with `sudo apt install ./yarm_<version>_debian13_amd64.deb` or `sudo dnf install ./yarm-<version>-1.fc44.x86_64.rpm`. The [release guide](docs/release-plan.md) covers qualification, rehearsals, and checksums.

When switching from a per-user source install to a distribution package, quit YARM and move the old `org.example.MatrixNativeDev.desktop` in `~/.local/share/applications/` and matching `.service` in `~/.local/share/dbus-1/services/` to a backup directory. Otherwise the desktop may keep launching the older user binary. Both installs use the same account data and keyring entries.

## License

YARM is released under the [MIT License](LICENSE). You may use, modify, and redistribute it, including commercially, provided you retain the copyright and license notice. The software is provided without warranty.
