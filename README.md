# Native Matrix client for GNOME

Build and launch with `cargo run --locked`. Choose **Add account** on the welcome screen or open **Preferences** from the sidebar menu. Enter your homeserver, then choose **Sign in with browser (SSO)** or enter your username and password and choose **Sign in with password**. **Remember session** stores the Matrix session and the key for its encrypted SQLite store and search index in Secret Service. Clear the checkbox for a temporary session. Additional sign-ins add accounts to the same sidebar.

After sign-in, **Unlock encrypted history** asks for your saved Matrix recovery key or passphrase. You can choose **Later**. To return on an existing login, open **Preferences → Accounts**, select the account, and choose **Message history**. An encrypted room with missing keys also offers **Unlock history** above the conversation. When backup keys are available, the client downloads backed-up room keys and decrypts matching events. Accounts without recovery can set it up and save a new key. **Verify this device** starts a three-number comparison with another signed-in device.

**Sync this account** controls whether the client receives updates for the selected account. Turning it off hides that account’s rooms until it is turned back on. **Desktop notifications** controls alerts independently of syncing.

Use the three icons beside the sidebar menu to start a direct message, create a private encrypted room, or open a room ID, alias, or Matrix link. Choose the account that should act. The open/join picker lists joined rooms and searches the homeserver’s public directory. The DM picker suggests existing contacts and room members, and searches the user directory as you type. Select a result and confirm, or enter a Matrix address directly. Invitations appear as individual rooms in a group above the ordinary room list. Select one to accept or decline it. Open **Room details** to invite someone or leave the room.

In **Room details → Notifications**, choose **Account default**, **All messages**, **Mentions only**, or **Mute** separately for each account and room. **Mark unread** keeps the room flagged while you continue to view it. **Jump to first unread** uses the read receipt from when you opened the room. When the server has no receipt, the client uses the unread count and loaded history.

Type `@` followed by a member’s name or Matrix ID in the room composer and select a suggestion to insert an intentional mention. The recipient’s notification rules determine whether it alerts them.

With **Remember session** enabled, the client saves room and thread drafts, open tabs, and the reading position in an encrypted workspace file under that account. Temporary accounts keep these details in memory. A restored history position points to the message you were reading.

Web links open in your browser. Matrix room and event links open under the account that received the message. For a room you have yet to join, review the account and confirm. Click a reply excerpt to jump to the original message.

The sidebar shows rooms from every active account together. Each room names its account, and a dimmed row indicates an offline server. Opening a room adds a tab. **Ctrl+Page Up** and **Ctrl+Page Down** switch tabs. **Ctrl+W** closes the current tab. On narrow windows, **Show rooms** opens the sidebar over the conversation. Drag rooms between groups and use the pencil beside a group to rename it. Select a room to read and send messages. Scrolling to the top loads older history. Use **Ctrl+K** for room and local message search. Activate a message to reply, edit, react or open its thread alongside the conversation. Each thread has its own reply field. In the native installation, enable **Preferences → Desktop → Minimize to the taskbar and keep syncing on close** to keep a running Matrix icon in the GNOME Dash while an account is syncing. Click the icon to return to your chats, or right-click it and choose **Quit Matrix**. LanguageTool is opt-in under **Grammar**. Its default endpoint is a user-managed service at `http://127.0.0.1:8081/v2/check`.

Under **Preferences → Appearance**, choose System, Light or Dark, change the font family and point size, or select **Use system font** to follow GNOME again. **Ctrl++** and **Ctrl+−** change size by one point. **Ctrl+=** and the numeric keypad also work.

In **Preferences → Appearance**, turn off **Show message bubbles** for a plain timeline, or enable **Compact mode** for tighter spacing and single-line room entries. Hover over a room to see its account. The two options work independently and are saved between sessions.

For LanguageTool Premium, open **Preferences → Composer → Grammar**, enable grammar checking, select **Use LanguageTool Premium**, enter your LanguageTool email and API key, then allow external draft checking. **Save to keyring** makes the credentials available after restart. **Forget credentials** removes them. Premium always uses LanguageTool’s official HTTPS endpoint. [LanguageTool API](https://languagetool.org/http-api/)

Drop a room on the upper or lower half of another room to place it before or after that room. Dragging selects manual ordering. Click any group heading, including **Ungrouped**, to collapse or expand it.

The composer supports Markdown headings, tables, lists, quotations, links and inline or fenced code. Add a language after the opening triple backticks (for example, `rust` or `python`) for syntax highlighting. Unknown languages and blocks over 8 KiB use plain monospace. Use the ellipsis beside a message to reply or edit in the composer, react with an emoji, or delete your own message. Attachments have a highlighted card and a download button in both timeline styles. Under **Preferences → Composer**, choose whether sending jumps to the bottom and whether new messages always scroll a live chat. Historical views have compact controls in the room header for later messages and returning to live chat.

See the conversation and thread in [light appearance](docs/chat-wide.png) or [dark appearance](docs/chat-dark.png), and the [Ctrl+K search palette](docs/search-dark.png).

## Prerequisites

Stable Rust, Cargo, a C/C++ toolchain, pkg-config, GTK 4.12 or newer, libadwaita 1.4 or newer, GtkSourceView 5 and libspelling development files. Install a spelling dictionary for each desired language. Remembered sessions need a running Secret Service and `secret-tool`. Browser-based OAuth registration uses `MATRIX_NATIVE_CLIENT_URI` for the deployment's public client homepage. The development application ID is `org.example.MatrixNativeDev`.

## Build and verification

For an interactive demo, run `./tests/run-demo.sh` from a graphical session. Use **Add account** with the loopback homeserver and temporary credentials printed in the terminal. The two users share **Design room**, with seeded messages, an image and a reaction. Quit the app to discard the demo.

- `make test` runs formatting, all-target compilation, Clippy and unit tests.
- `tests/run-local.sh` requires a display, uv, dbus-run-session and gnome-keyring-daemon. It creates disposable loopback Synapse accounts and a private keyring.
- `make install-user` installs the release binary and desktop activation files. Launch **Matrix (Development)** from GNOME Activities.
- `packaging/flatpak.sh` builds a bundle under target using the GNOME 50 SDK and the Rust stable SDK extension for 25.08.
- `cargo run --locked --example local_sync` probes an existing disposable loopback server. Set MATRIX_TEST_PORT, MATRIX_TEST_USER and MATRIX_TEST_PASSWORD. Optional MATRIX_TEST_ROOM, MATRIX_TEST_EVENT and MATRIX_TEST_QUERY exercise historical navigation and local search.

The [acceptance checklist](todo.md) records remaining work and test coverage. The [design](matrix-client-design.md) specifies behavior and provisional performance targets.
