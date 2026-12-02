# Native Matrix client for GNOME

Build and launch with `cargo run --locked`. Choose **Add account** on the welcome screen or open **Preferences** from the sidebar menu. Enter the homeserver URL and username, then sign in. **Remember session** stores the Matrix session and the key for its encrypted SQLite store and search index in Secret Service. Clear the checkbox for a temporary session. Additional sign-ins add accounts to the same sidebar.

Use **+** beside the **Rooms** heading to start a direct message, create a private encrypted room, or open a room ID, alias, or Matrix link. Choose the account that should act. Pending invitations appear above the room filter. Open **Room details** to invite someone or leave the room.

Web links open in your browser. Matrix room and event links open under the account that received the message. For a room you have yet to join, review the account and confirm. Click a reply excerpt to jump to the original message.

The sidebar shows rooms from every active account together. Each room names its account, and a dimmed row indicates an offline server. Opening a room adds a tab. **Ctrl+Page Up** and **Ctrl+Page Down** switch tabs. **Ctrl+W** closes the current tab. On narrow windows, **Show rooms** opens the sidebar over the conversation. Drag rooms between groups and use the pencil beside a group to rename it. Select a room to read and send messages. Scrolling to the top loads older history. Use **Ctrl+K** for room and local message search. Activate a message to reply, edit, react or open its thread alongside the conversation. Each thread has its own reply field. Desktop settings control background sync and notification previews. LanguageTool is opt-in under **Grammar**. Its default endpoint is a user-managed service at `http://127.0.0.1:8081/v2/check`.

Under **Preferences → Appearance**, choose System, Light or Dark, change the font family and point size, or select **Use system font** to follow GNOME again. **Ctrl++** and **Ctrl+−** change size by one point. **Ctrl+=** and the numeric keypad also work.

In **Preferences → Appearance**, turn off **Show message bubbles** for a plain timeline, or enable **Compact mode** for tighter spacing and single-line room entries. Hover over a room to see its account. The two options work independently and are saved between sessions.

For LanguageTool Premium, open **Preferences → Composer → Grammar**, enable grammar checking, select **Use LanguageTool Premium**, enter your LanguageTool email and API key, then allow external draft checking. **Save to keyring** makes the credentials available after restart. **Forget credentials** removes them. Premium always uses LanguageTool’s official HTTPS endpoint. [LanguageTool API](https://languagetool.org/http-api/)

Drop a room on the upper or lower half of another room to place it before or after that room. The sidebar menu also offers **Move room up** and **Move room down**. Moving a room this way selects manual ordering.

The composer supports Markdown, including **bold**, *italic* and inline code. The ellipsis beside a message opens reply, edit and reaction actions. Attachments have a download button. Under **Preferences → Composer**, you can choose whether sending jumps to the newest message.

The search palette in the running GTK client: [light appearance](docs/search-light.png) and [dark appearance](docs/search-dark.png).

## Prerequisites

Stable Rust, Cargo, a C/C++ toolchain, pkg-config, GTK 4.12 or newer, libadwaita 1.4 or newer, GtkSourceView 5 and libspelling development files. Install a spelling dictionary for each desired language. Remembered sessions need a running Secret Service and `secret-tool`. Browser-based OAuth registration uses `MATRIX_NATIVE_CLIENT_URI` for the deployment's public client homepage. The development application ID is `org.example.MatrixNativeDev`.

## Build and verification

For an interactive demo, run `./tests/run-demo.sh` from a graphical session. Use **Add account** with the loopback homeserver and temporary credentials printed in the terminal. The two users share **Design room**, with seeded messages, an image and a reaction. Quit the app to discard the demo.

- `make test` runs formatting, all-target compilation, Clippy and unit tests.
- `tests/run-local.sh` requires a display, uv, dbus-run-session and gnome-keyring-daemon. It creates disposable loopback Synapse accounts and a private keyring.
- `make install PREFIX="$HOME/.local"` installs the release binary and desktop activation files. The prefix's bin directory must be on PATH.
- `packaging/flatpak.sh` builds a bundle under target using the GNOME 50 SDK and the Rust stable SDK extension for 25.08.
- `cargo run --locked --example local_sync` probes an existing disposable loopback server. Set MATRIX_TEST_PORT, MATRIX_TEST_USER and MATRIX_TEST_PASSWORD. Optional MATRIX_TEST_ROOM, MATRIX_TEST_EVENT and MATRIX_TEST_QUERY exercise historical navigation and local search.

The [acceptance checklist](todo.md) records remaining work and test coverage. The [design](matrix-client-design.md) specifies behavior and provisional performance targets.
