# Native Matrix client for GNOME

Build and launch with `cargo run --locked`. Enter the homeserver URL and username, then sign in. **Remember session** stores the Matrix session and the key for its encrypted SQLite store and search index in Secret Service. Clear the checkbox for a temporary session. Additional sign-ins add accounts to the same sidebar.

Select a room to read and send messages. Use **Ctrl+K** for room and local message search. Activate a message to reply, edit, react or open its thread. Desktop settings control background sync and notification previews. LanguageTool is opt-in under **Grammar**. Its default endpoint is a user-managed service at `http://127.0.0.1:8081/v2/check`.

## Prerequisites

Stable Rust, Cargo, a C/C++ toolchain, pkg-config, GTK 4.12 or newer, GtkSourceView 5 and libspelling development files. Install a spelling dictionary for each desired language. Remembered sessions need a running Secret Service and `secret-tool`. Browser-based OAuth registration uses `MATRIX_NATIVE_CLIENT_URI` for the deployment's public client homepage. The development application ID is `org.example.MatrixNativeDev`.

## Build and verification

- `make test` runs formatting, all-target compilation, Clippy and unit tests.
- `tests/run-local.sh` requires a display, uv, dbus-run-session and gnome-keyring-daemon. It creates disposable loopback Synapse accounts and a private keyring.
- `make install PREFIX="$HOME/.local"` installs the release binary and desktop activation files. The prefix's bin directory must be on PATH.
- `packaging/flatpak.sh` builds a bundle under target using the GNOME 50 SDK and the Rust stable SDK extension for 25.08.
- `cargo run --locked --example local_sync` probes an existing disposable loopback server. Set MATRIX_TEST_PORT, MATRIX_TEST_USER and MATRIX_TEST_PASSWORD. Optional MATRIX_TEST_ROOM, MATRIX_TEST_EVENT and MATRIX_TEST_QUERY exercise historical navigation and local search.

The [acceptance checklist](todo.md) records remaining work and test coverage. The [design](matrix-client-design.md) specifies behavior and provisional performance targets.
