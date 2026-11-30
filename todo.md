# Native Matrix client acceptance checklist

## Verified

- [x] Build GTK, GtkSourceView, libspelling and Matrix Rust SDK 0.20 together. Run conventional sync, local search and focused history against disposable Synapse.
- [x] Sign in two accounts sharing a room, select each identity separately, keep account-specific drafts, supersede a stale search and route a notification action to a historical event. Verify a GTK-composed message arrives on a separate client.
- [x] Restore the remembered device ID and cached room with a private Secret Service and encrypted SQLite. Complete SAS comparison on two independent SDK devices, enable and recover a backup, and receive a decrypted message.
- [x] Search encrypted messages, resolve edits to their original events, remove old terms and redacted events, check account files for a plaintext marker, and purge the account store on logout.
- [x] Build native release and development Flatpak packages.

## Remaining acceptance work

- [x] Complete browser SSO through Synapse, a disposable loopback CAS identity provider, the SDK redirect listener and Matrix token login.
- [ ] Verify OAuth-only authorization and browser cancellation.
- [x] Restore cached room and account pause/mute flags with the saved homeserver pointed at an unreachable loopback endpoint.
- [ ] Exercise reconnect, independent homeserver failure and duplicate sign-in cleanup.
- [ ] Exercise custom group rename, reordering, collapse, sort and filter across restart.
- [ ] Verify focused forward pagination, read behavior, threads, retry, emoji selection, spelling dictionaries and grammar service failures through the composer and timeline.
- [x] Upload an encrypted file, receive its encrypted media descriptor on a second device, download it through the app and compare the decrypted bytes.
- [ ] Exercise drop, paste, confirmation, cancellation and oversized downloads.
- [ ] Exercise desktop preferences across restart, notification delivery and suppression, cold activation, portal denial and login autostart.
- [ ] Exercise light and dark themes, keyboard navigation and accessibility.
- [ ] Record release measurements for initial sync, idle/background and two accounts with 1,000 rooms. Compare PSS, CPU, disk, frame times and navigation/search latency with the design targets.
- [ ] Rebuild the final Flatpak and smoke-test its installed entry point. Rerun format, all-target checks, Clippy, unit tests and both Synapse integration tests after final edits.

The first two-account debug run measured 31.8 ms to room display, 3.9 ms to the search overlay and 247.9 ms to message results including debounce. The first 1,000-room fixture hit Synapse's room-creation rate limit during setup. The harness now configures that limit on the disposable server.
