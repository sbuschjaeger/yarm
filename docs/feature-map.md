# YARM Feature Map & UI Selector Reference

This document maps YARM's GTK4 / libadwaita screens, main user flows, keyboard shortcuts, and stable `widget_name` selectors so automated tests and agents can reliably navigate the interface.

---

## 1. Screens & Major Surfaces

| Screen / Surface | How to Reach | Key `widget_name` Selectors |
| --- | --- | --- |
| **Main Window & Sidebar** | App launch (`yarm`) | `room-navigation` (`adw::OverlaySplitView`), `room-list`, `room-list-divider`, `room-order`, `rooms-unread-only`, `pending-invitations`, `show-rooms` (narrow layout button) |
| **Welcome / Sign-In Form** | Signed-out launch, or **Preferences → Accounts → Add account** | `homeserver`, `username`, `password`, `sign-in`, `sso-sign-in`, `remember-session`, `connection-status` |
| **Chat Tabs** | Open any room (when **Use chat tabs** is enabled) | `chat-tabs` |
| **Active Conversation Timeline** | Select a room from sidebar or `Ctrl+K` switcher | `timeline`, `history-backward`, `history-forward`, `first-unread`, `reply-quote`, `reaction-chip`, `read-by`, `receipt-readers`, `<event_id>` or `local-message` |
| **Message Composer** | Bottom of active conversation | `compose-row`, `composer-scroll`, `composer`, `send-message`, `emoji-suggestions`, `mention-choice`, `grammar-results` |
| **Message Action Popover** | Activate / click ellipsis on a message | `message-reply`, `message-edit`, `message-react`, `message-delete`, `message-thread`, `reaction-picker`, `emoji-choice-<index>` |
| **Thread Side Pane** | Choose **Open thread** on a message | `thread-pane`, `thread-messages`, `thread-reply`, `thread-send`, `thread-close` |
| **Quick Switcher & Search (`Ctrl+K`)** | Press `Ctrl+K` | `search-backdrop`, `search-palette`, `search-query`, `search-scopes`, `search-results` |
| **Room Details & Notifications** | Room header details button | `room-details-text`, `room-notifications`, `mark-room-unread` |
| **New DM / Create Room / Join Directory** | Sidebar header buttons | `directory-backdrop`, `conversation-account`, `conversation-input`, `create-invite-people`, `create-invite-query`, `directory-results`, `directory-result-<id>`, `conversation-status`, `conversation-<op>` |
| **Sidebar Group Management** | Sidebar menu / inline group controls | `room-group-<name>`, `group-inline-name`, `group-inline-rename`, `group-remove`, `group-name`, `group-create`, `import-room-layout` |
| **Bulk Move Conversations Dialog** | Sidebar menu → **Move conversations to group…** | `bulk-move`, `bulk-search`, `bulk-list`, `bulk-destination`, `bulk-apply` |
| **Encrypted History Recovery** | Post-login prompt or **Preferences → Accounts → Message history** | `history-recovery-key`, `recovery-later`, `unlock-history`, `setup-recovery` |
| **Preferences Window** | Sidebar menu → **Preferences** | **Accounts:** `active-account`, `account-sync`, `account-notifications`, `account-recovery`<br>**Appearance:** `color-scheme`, `font-family`, `font-size`, `system-font`, plus layout switches (`bubbles`, `compact`, `tabs`)<br>**Composer & Grammar:** `scroll-after-send`, `follow-live`, `grammar-toggle`, `grammar-endpoint`, `grammar-premium`, `premium-email`, `premium-key`, `premium-save`, `premium-forget`, `premium-status`<br>**Desktop:** `background-toggle`, `autostart-toggle`, `notification-previews` |
| **About YARM** | Sidebar menu → **About YARM** (`win.about` action) | `adw::AboutWindow` (version, icon `org.example.MatrixNativeDev`) |
| **System Tray Icon** | Title-bar **Minimize to tray** (`data/tray.py`) | StatusNotifier menu: **Open YARM**, **Quit YARM** |

---

## 2. Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+K` | Open quick room switcher and message search palette |
| `Ctrl+Page Up` / `Ctrl+Page Down` | Switch to previous / next chat tab |
| `Ctrl+W` | Close current chat tab |
| `Middle-click` on tab | Close clicked chat tab |
| `Ctrl++` / `Ctrl+=` / `Ctrl+Numpad+` | Increase UI font size by 1 pt |
| `Ctrl+-` / `Ctrl+Numpad-` | Decrease UI font size by 1 pt |
| `Ctrl+Click` on sidebar room | Toggle room in multi-selection |
| `Shift+Click` on sidebar room | Select range of rooms in sidebar |
| `Enter` in composer | Send message (when **Enter sends** is checked) |
| `@` in composer | Trigger member mention autocomplete (`mention-choice`) |
| `:<prefix>` in composer | Trigger emoji autocomplete (`emoji-suggestions`) |

---

## 3. Core User Flows Verified by Automated UI Tests

1. **Welcome & Responsive Chrome (`gui_tests::ui_layout_snapshot`, offline deterministic):**
   - Launches real YARM GTK4 window under `GSK_RENDERER=cairo` at fixed `960x640` (light & dark) and `520x640` (narrow responsive breakpoint).
   - Verifies sign-in controls (`homeserver`, `username`, `password`, `sign-in`, `sso-sign-in`, `remember-session`) are mapped, aligned, and pixel-identical to committed baselines under `tests/ui-baselines/`.
2. **End-to-End Messaging, Navigation & Appearance (`gui_tests::native_send_and_history`, disposable Synapse):**
   - Password sign-in → initial room sync → send Markdown & plain messages → reply, edit, react, delete → open thread pane and reply → upload/preview attachments → `Ctrl+K` room & message search → light/dark/Lamarr theme switch → classic vs bubble messages & compact mode → narrow window collapse (`show-rooms`) → bulk move & Element layout import.
   - Captures `chat-light.png`, `chat-dark.png`, `chat-narrow.png`, and `search-overlay.png` into `artifacts/ui/screenshots/`.
3. **Desktop & Session Lifecycle (`desktop::tests::tray_disconnect_keeps_hidden_window_hidden`, `session::tests::browser_sso`, `session::tests::encrypted_restart_and_recovery`, `backend::tests::independent_servers`):**
   - Verifies hidden-window tray disconnect, browser OAuth/SSO login, encrypted SQLite restart + key backup recovery, and multi-homeserver isolation.
