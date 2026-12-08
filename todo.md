# Native Matrix client acceptance checklist

## Verified

- [x] Open a live room, automatically backfill three days of available history, and receive a new message while viewing it. The debug Synapse fixture checked delivery from a second device and an unread room moving to the top of its group.
- [x] Follow the GNOME notification action into the correct account’s live room and verify its sidebar highlight. Hovering a reaction lists sender IDs, and clicking another person’s reaction updates the count and sender list.

- [x] Select sidebar conversations individually with Ctrl-click or as a range with Shift-click, then drag the selection together. Verified using pointer input against two accounts sharing the same room on headless Mutter.

- [x] Bulk-move conversations from two accounts into one group, including two account-specific copies of the same room. Search selections survive filter changes. The picker opened in 26.6 ms on the 1,000-room headless Mutter release fixture.

- [x] Remove the dedicated expired-sign-in workflow while preserving token renewal and compatibility with previously archived sessions.

- [x] Request and renew refresh tokens for password and Matrix SSO sign-ins on disposable Synapse. Verify password token rotation reaches the keyring and archived accounts are skipped at startup while the old encrypted store remains available.

- [x] Place the read-receipt eye at the top right of each message and open it in the encrypted DM test. Grouped messages retain individual controls.
- [x] Profile the blinking sidebar on the installed client. GTK repeatedly replaced rows and rebuilt avatars. Before the sync changes, three settled 10-second samples measured 22.4%, 23.1% and 26.1% of one core. After restarting the updated release with the same accounts, six samples measured 2.2%, 0.8%, 1.0%, 0.8%, 1.0% and 0.8%. The reported 100% peak was not captured.
- [x] Run the headless Mutter release fixture with two accounts and 1,000 seeded rooms. First room switch took 61.8 ms, scroll frame p95 was 16.67 ms and 30-second idle CPU averaged 2.20% of one core. One-account foreground/minimized PSS was 226,890 KiB, and two-account foreground PSS was 250,438 KiB. The fixture passed with a headless accessibility-registry warning.

- [x] Open a message’s read-receipt list in an encrypted direct chat and verify the peer’s Matrix ID. Reader lists are computed when opened.
- [x] Compare read-receipt rendering with commit `3215851` on the same headless Mutter release fixture with 24 rooms, one run per version. First room switch went from 82.1 to 91.4 ms. One-account foreground and minimized PSS both went from 167,692 to 177,852 KiB. Two-account foreground PSS went from 178,056 to 196,452 KiB. Scroll frame p95 was 16.67 ms in both runs. Search p95 including debounce went from 248.1 to 249.5 ms, and idle CPU over 30 s from 2.20% to 2.23% of one core. Both runs completed with an accessibility registry warning on the headless host. A single pair does not establish how much of the memory difference comes from the receipt control.

- [x] Resize the room list by dragging its divider on a headless GNOME desktop. Remove a populated group in the GTK interface and verify its rooms remain available.

- [x] Jump to the original message and open its thread in an encrypted direct chat. Highlight mentions in message text, provide a tab-free layout and import untagged conversations into People and Rooms.

- [x] Reserve the outgoing bubble tint, divide speaker groups in classic mode, enlarge inline images on activation and close chat tabs with the middle button.
- [x] Expose thread navigation beside replies, search invitees by name, server or room tag, and invite multiple people while creating a private encrypted room.
- [x] Import synced Matrix room tags, spaces and room order into local placements while preserving existing manual placements.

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

- [x] Apply font family and point size across the GTK client, adjust the size with Ctrl++ and Ctrl+−, reload the saved font and restore the GNOME default.
- [x] Build the Premium grammar POST with the documented form fields and fixed HTTPS destination. Verify that custom endpoints receive no Premium credentials and exercise save, restore and forget through the GTK controls and a private keyring.

- [x] Add system, light and dark appearance preferences, native minimize controls, a compact room header and wider message bubbles.
- [x] Reorder rooms within a group by dragging above or below another room. Verify the drop in GTK. The Ungrouped section also collapses and saves its state.
- [x] Send Matrix Markdown from the composer and verify the formatted body on another device. Expose reply, edit and other available actions beside messages.
- [x] Show inline JPEG previews and a download button for attachments. Verify a dropped JPEG produces a mapped GTK picture with a paintable.
- [x] Align the empty composer hint with the text and hide it while typing. Add a persisted scroll-after-send preference.
- [x] Provide a disposable interactive demo with seeded accounts, rooms and messages.

- [x] Add independent, persisted Appearance switches for classic messages and compact room and chat layouts. Keep account identity available in each room tooltip.

- [x] Start or reopen a DM by Matrix ID, create an encrypted private room, choose the sending account, accept or decline an invitation, invite a user and leave a room.
- [x] Preserve Markdown link destinations, linkify plain web URLs and route Matrix room, user and event links from the receiving account. Show a linked excerpt of a reply’s parent, fetching missing parent details when available.

## Current daily-use milestone

- [x] Add per-room notification modes, member completion, intentional Matrix mentions, and a manual unread flag.
- [x] Persist room and thread drafts, tabs, active thread and message position for remembered accounts. Add navigation to the first unread message.
- [x] Verify a full process restart through GTK, including restoration of both drafts.
- [x] Measure release performance after reducing sync-time room scans and sidebar grouping work. With 24 rooms, first room display took 22.5 ms, scrolling p95 was 30.7 ms, idle CPU averaged 1.83% of a core, and two-account PSS was 270,456 KiB. Search p95 was 1,077 ms with concurrent test activity.
- [x] With 1,000 rooms and roughly 10,000 seeded messages on the i7-1185G7, first room display was 53.7 ms, warm reopen 4.6–22.3 ms, and search p50/p95 251/294 ms. Scrolling p50/p95/max was 16.7/33.4/47.5 ms, idle CPU 1.30%, two-account PSS 345,398 KiB, and stored account data 69,388 KiB. These release timings precede the inline composer and menu redesign.
- [x] Measure the final UI in release mode on headless Mutter with 24 rooms, using the GLib main loop for frame and idle sampling. First room display was 47.4 ms, search including debounce was 240.2/248.8 ms p50/p95, and sidebar frame intervals were 16.672/16.677/33.330 ms p50/p95/max. Idle CPU was 1.43% of one core. PSS was 298,254 KiB for one account, 298,321 KiB immediately after hiding the window, and 314,175 KiB with two accounts. A Flatpak build ran concurrently.
- [x] Repeat the final release benchmark with 1,000 rooms and roughly 10,000 seeded messages. First login to room list took 6.31 s, first room display 35.4 ms, and warm windows 3.9–14.7 ms. Search including debounce took 259.2/269.8 ms p50/p95. Sidebar frames were 16.676/16.755/33.412 ms p50/p95/max. Idle CPU was 2.33% of one core. PSS was 381,861 KiB for one account and 418,992 KiB for two. Account data used 69,180 KiB.
- [x] Build the final native release and Flatpak. Launch the installed bundle using a temporary Flatpak user directory, verify its exported window actions and quit through D-Bus.
- [x] Move each invitation into a top-level sidebar group and open the review for its exact account and room. Add account-scoped room and people pickers with local suggestions and homeserver directory search.
- [x] Bring downloads inside the attachment header and align the bubble edges. Add room identity to the conversation and thread headers, colored tab avatars, date dividers and unread accents.
- [x] Reuse the most recently viewed SDK thread timeline and prepare one thread with known replies in the selected room. Defer the full searchable emoji catalog until requested.
- [x] Compare renderers on the same release binary and 24-room fixture. Default GTK one-account foreground/background PSS was 254,261/254,511 KiB and idle CPU 1.73%. Cairo used 184,670/184,916 KiB and 1.06%. Both figures are for a headless compositor. Renderer choice accounted for about 68 MiB of the foreground difference in these runs.
- [x] Measure first thread open (90.5 ms to visible content with sending enabled) and reopen after a reply (55.4 ms) in the final GTK integration run on loopback Synapse. Verify selecting a suggested person and room, reviewing the exact invitation from the sidebar, and editing a message while its local echo becomes a confirmed Matrix event.
- [x] Test glibc arena retention with the default renderer and two arenas. One-account foreground/background PSS measured 225,749/225,943 KiB and idle CPU 1.23%. The frame p95 rose to 120 ms during concurrent builds, so this run does not justify a global allocator change.
- [x] Measure the signed-out native release after five seconds with empty data and settings on the same headless display. The GTK window used 98,512 KiB PSS with the default renderer and 53,135 KiB with Cairo before opening any Matrix account. The signed-in figures above additionally include account data, rendered room widgets and the test harness.
- [x] Restore the minimized test window through the headless Wayland compositor with Alt+Escape. Verify eight consecutive minimize/restore cycles with a private virtual input seat.
- [ ] Reduce typical-account steady-state memory and idle CPU to the provisional targets. Background PSS exceeds the 100 MB goal under both renderers. Attribute the remaining heap to SDK and GTK allocations before changing cache limits.
- [x] Render Markdown headings and tables, use inline reply/edit controls, a reusable emoji palette, file highlighting and one sidebar menu. Publish cached thread messages before fetching additional history.
- [x] Send a 60-line message with bubbles off, verify that the insertion cursor scrolls and the timeline reaches its bottom, edit the message inline and verify a thumbs-up reaction on the rendered message in a disposable room.
- [x] Verify the same edit and reaction in an encrypted DM, then restart in a separate process and restore the active conversation and both drafts.

- [x] Install the native release, desktop launcher, icon and activation service under the user prefix. Verify desktop launch, Matrix notification targeting and GNOME Shell acceptance for the installed app ID.
- [x] Move DM, create and join into tooltip-labeled sidebar icons. Render syntax colors for explicitly labeled Markdown fences using the installed GtkSourceView language definitions.

- [x] Give browser SSO and password sign-in separate actions. Prompt newly signed-in accounts about recovery, expose account-specific sync and notification switches, and list verification devices in a scrollable picker.
- [x] Create and reopen recovery through the GTK dialog on disposable Synapse. On a fresh device, recover with the saved key and decrypt a message sent before that device signed in. Run the full integration suite and verify a fresh-process restart.

- [x] Separate Close from Minimize to tray in the native client. Expose Open Matrix and Quit Matrix through the GNOME AppIndicator host and install a PNG launcher icon.
- [x] Publish the installed PNG and accessible name to the native tray host. Check the Matrix item in the GNOME Shell panel accessibility tree.
- [x] Remove row hover shading, allow drag-copy across timeline events, and distinguish writer names and highlighted code in light, dark and high-contrast themes.
- [x] Join consecutive messages from each sender, preserve individual message actions, add speaker tints and an outgoing color picker, and display file-type icons in both timeline layouts.

## Planned distribution work

- [x] Build and install the Fedora 44 x86_64 RPM, activate both launchers, invoke Open and Quit through the registered tray menu, and verify removal preserves the grouped-room fixture.
- [ ] Verify the Fedora title-bar minimize button and window reappearance on a full desktop. The local headless accessibility registry exposed only the indicator helper. CI retains the full window assertions by default.
- [x] Build a Debian 13 amd64 package, install and launch it in a clean Debian userland, reopen it from the tray, and verify that removal preserves grouped-room data.
- [x] Implement the version-tag and manual GitHub workflows, pinned build images, dependency audit and preflight installer in the [release guide](docs/release-plan.md).
- [ ] Run the workflow on GitHub and publish the reviewed first version tag. Exercise an upgrade from a previous public package once one exists.

## Remaining verification

- [ ] Verify a paid LanguageTool response with a valid Premium API account. The request-contract and credential-storage tests use synthetic credentials.

## Integration and performance checks

- [x] Complete browser SSO through Synapse, a disposable loopback CAS identity provider, the SDK redirect listener and Matrix token login.
- [x] Complete OAuth dynamic registration, browser login, consent, PKCE token exchange and logout against Synapse 1.166 and MAS 1.30 with TLS and a temporary CA.
- [x] Cancel remembered browser sign-in and verify removal of the provisional store.
- [x] Restore cached room and account pause/mute flags with the saved homeserver pointed at an unreachable loopback endpoint.
- [x] Stop one of two loopback Synapse homeservers, send on the healthy server and observe connectivity recover on restart. Sign into an already-active identity and verify cleanup of its provisional account directory.
- [x] Create, assign, collapse, rename and reopen a group containing one identity’s shared room while keeping the other identity visible.
- [x] Drag a group ahead of another, choose alphabetical order and the unread filter, and load a fresh sidebar from the saved SQLite layout.
- [x] Open a historical notification before sign-in finishes and paginate forward from its target. Insert an emoji by keyboard, exercise the supplied English dictionary and recover from an unreachable LanguageTool endpoint without losing the draft.
- [x] Observe a public live-room read receipt on another device. Retry a queued message that actually failed while a second homeserver was offline and observe its remote echo.
- [x] Upload an encrypted file, receive its encrypted media descriptor on a second device, download it through the app and compare the decrypted bytes.
- [x] Exercise file drop, upload confirmation and cancellation, and image paste from an isolated compositor clipboard. Reject a real Synapse download exceeding 32 MiB.
- [x] Restore desktop settings in a new settings instance, create and remove the native login launcher, capture a real notification and route its historical event.
- [x] Verify active-room notification suppression. Run an isolated Background portal that explicitly rejects access, and verify that the UI clears the requested setting.
- [x] Inspect light and dark layouts and the narrow view. Use a single native title bar and contrast-aware chat bubbles.
- [x] Query the running application through a private AT-SPI registry and verify its tab role, named timeline and composer.
- [x] Measure 1,000 disposable rooms and 10,000 seeded messages with encrypted persistent stores. Foreground PSS reached 317,769 KiB after one account and 359,925 KiB after two. Search including debounce was 247.6 ms p50 and 307.6 ms p95. The fixture used 69,040 KiB on disk. CPU averaged 2.10% of one core during a 30-second idle interval. These measurements predate the redesign.
- [x] Release run on an i7-1185G7, two accounts, 1,000 disposable rooms and roughly 10,000 seeded messages. First login to room list 5.54 s. First room display 179 ms. Warm reopen 3–12 ms. Palette 16 ms. Search including debounce 259 ms p50 and 267 ms p95. Room-list scroll intervals 18.6 ms p50, 34.4 ms p95 and 47.4 ms maximum. Foreground PSS 393,858 KiB with one large account and 399,063 KiB with two. Immediately after hiding the first account, PSS was 394,172 KiB. CPU averaged 3.57% of one core over 30 s idle. Account data used 68,816 KiB. Search and reopening met the design targets. First display and scroll timing exceeded the 100 ms room and 16.7 ms frame budgets. Idle CPU exceeded 1%. Both memory figures exceeded the typical-account targets on this stress fixture. Measured before the final title-bar and bubble styling.
- [x] Rebuild the development Flatpak and smoke-test its installed entry point on a private session bus. Format, all-target checks, Clippy, six unit tests and all four Synapse integration tests pass.

The first two-account debug run measured 31.8 ms to room display, 3.9 ms to the search overlay and 247.9 ms to message results including debounce. The first 1,000-room fixture hit Synapse's room-creation rate limit during setup. The harness now configures that limit on the disposable server.
