# Native Matrix client acceptance checklist

## Verified

- [x] Build GTK, GtkSourceView, libspelling and Matrix Rust SDK 0.20 together. Run conventional sync, local search and focused history against disposable Synapse.
- [x] Sign in two accounts sharing a room, select each identity separately, keep account-specific drafts, supersede a stale search and route a notification action to a historical event. Verify a GTK-composed message arrives on a separate client.
- [x] Restore the remembered device ID and cached room with a private Secret Service and encrypted SQLite. Complete SAS comparison on two independent SDK devices, enable and recover a backup, and receive a decrypted message.
- [x] Search encrypted messages, resolve edits to their original events, remove old terms and redacted events, check account files for a plaintext marker, and purge the account store on logout.
- [x] Build native release and development Flatpak packages.

- [x] Move account, desktop and composer settings out of the conversation, rename groups in place and paginate backwards at the top edge. The native GTK test exercises identity-specific room selection and inline group rename.
- [x] Render a raised Ctrl+K palette over a dimmed conversation, with grouped scope buttons, distinct selected results and explicit dismissal. Embed the new application icon and install it under the desktop application ID.

- [x] Show all accounts in one grouped room list with account labels and per-account offline styling. Open rooms in closable tabs, retain account-specific drafts and prioritize the conversation on narrow windows.
- [x] Open a Matrix thread in a right-hand pane with its own timeline, history fetch and reply composer.

- [x] On disposable Synapse, open the same room under two identities, send a reply in the thread pane, confirm its parent event on another device, resize to 520 px, reopen the room drawer and select a room. [Wide GTK screenshot](docs/chat-wide.png).

## Remaining acceptance work

- [x] Complete browser SSO through Synapse, a disposable loopback CAS identity provider, the SDK redirect listener and Matrix token login.
- [x] Complete OAuth dynamic registration, browser login, consent, PKCE token exchange and logout against Synapse 1.166 and MAS 1.30 with TLS and a temporary CA.
- [x] Cancel remembered browser sign-in and verify removal of the provisional store.
- [x] Restore cached room and account pause/mute flags with the saved homeserver pointed at an unreachable loopback endpoint.
- [ ] Exercise reconnect, independent homeserver failure and duplicate sign-in cleanup.
- [x] Create, assign, collapse, rename and reopen a group containing one identity’s shared room while keeping the other identity visible.
- [ ] Verify group reordering, sort and filter across restart.
- [ ] Verify focused forward pagination, read behavior, retry, emoji selection, spelling dictionaries and grammar service failures through the composer and timeline.
- [x] Upload an encrypted file, receive its encrypted media descriptor on a second device, download it through the app and compare the decrypted bytes.
- [ ] Exercise drop, paste, confirmation, cancellation and oversized downloads.
- [ ] Exercise desktop preferences across restart, notification delivery and suppression, cold activation, portal denial and login autostart.
- [ ] Exercise light and dark themes, keyboard navigation and accessibility.
- [x] Measure 1,000 disposable rooms and 10,000 seeded messages with encrypted persistent stores. Foreground PSS reached 317,769 KiB after one account and 359,925 KiB after two. Search including debounce was 247.6 ms p50 and 307.6 ms p95. The fixture used 69,040 KiB on disk. CPU averaged 2.10% of one core during a 30-second idle interval. These measurements predate the redesign.
- [ ] Record release measurements for initial sync, idle/background and two accounts with 1,000 rooms. Compare PSS, CPU, disk, frame times and navigation/search latency with the design targets.
- [x] Rebuild the development Flatpak and smoke-test its installed entry point on a private session bus. Format, all-target checks, Clippy, five unit tests and all three Synapse integration tests pass.

The first two-account debug run measured 31.8 ms to room display, 3.9 ms to the search overlay and 247.9 ms to message results including debounce. The first 1,000-room fixture hit Synapse's room-creation rate limit during setup. The harness now configures that limit on the disposable server.
