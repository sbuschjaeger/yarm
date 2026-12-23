# Native Matrix Client for Linux — Design and Implementation Specification

**Status:** Initial design / coding-agent handoff  
**Target:** Linux desktop, with GNOME and Wayland as the primary environment  
**Product name:** TBD

## 1. Product intent

Build a fast, lightweight, native Matrix client for everyday desktop communication. Its main differentiators are a unified, customizable room list spanning multiple accounts, fast keyboard-driven navigation and search, a capable message composer, and unobtrusive background operation with native GNOME notifications.

The application should feel at home on GNOME without being constrained by the GNOME Human Interface Guidelines. Prefer an information-dense, desktop-oriented layout, consistent spacing, system typography, light/dark appearance, and simple interaction patterns. Do not imitate a web application or use a browser-based UI.

The client must be thin in architecture and resource consumption, not in its core messaging capabilities. Matrix protocol details, encryption, synchronization and timeline semantics should be delegated to the Matrix Rust SDK wherever possible.

### Initial scope

- Multiple simultaneous Matrix accounts, including accounts on different homeservers.
- Unified room sidebar, custom groups, manual ordering and configurable sorting.
- Message timeline with history pagination, formatted text, inline images and basic message actions.
- Drag-and-drop uploads and clipboard image pasting.
- Keyboard-first global Ctrl+K overlay for finding rooms and messages and jumping directly to them.
- Native composer with emoji shortcode completion, spelling suggestions and optional LanguageTool integration.
- Background synchronization, notifications and notification activation in GNOME Shell.
- Encrypted rooms, persistent sessions, device verification and key recovery.
- Support for threads in a thread-UI

**Out of initial scope:** calls, a custom Matrix server, a separate background daemon, GNOME Shell extensions, plugins, mobile clients, full rich-text/WYSIWYG editing, semantic/vector search, and feature parity with Element or Fractal. Advanced room administration can follow later; preserve enough SDK metadata to avoid blocking them.

## 2. Technology stack

| Responsibility | Preferred technology |
|---|---|
| Application | Rust, Cargo, stable toolchain |
| Native GUI | GTK4 / gtk4-rs; GIO and GLib |
| GNOME appearance | Selective libadwaita components, GTK CSS, system icons |
| Matrix | `matrix-sdk`, `matrix-sdk-ui`, compatible Ruma types |
| Async execution | Tokio; GLib main context for GUI |
| Persistent Matrix state | SDK-managed encrypted SQLite stores, where supported/configured |
| Local preferences | Small application-owned SQLite DB (`rusqlite` or existing compatible dependency) |
| Credentials / store keys | Secret Service / GNOME Keyring via `oo7` or an appropriate maintained binding |
| Message composer | GtkSourceView 5 / sourceview5 bindings |
| Spellcheck | libspelling / compatible Rust bindings |
| Emoji data | `emojis` crate and GTK EmojiChooser as optional secondary UI |
| Grammar | Optional LanguageTool HTTP API; local endpoint preferred |
| Images | GTK `GdkTexture` / `GtkPicture`; bounded decoding via Glycin or suitable library |
| Background / notifications | GApplication, GNotification, GAction, XDG Background Portal (`ashpd` if needed) |
| Distribution | Native Linux build first, Flatpak thereafter |

Use Fractal as the primary reference for real-world Matrix/GTK integration (see ~/projects/fractal). Start with a new, small frontend unless inspection reveals a compelling reason to adapt Fractal directly. Do not reimplement protocol operations or cryptography. Inspect licensing before copying code; Fractal is GPL-licensed, so code reuse may constrain the project's license. Record provenance and preserve notices. Do not choose a final product name, reverse-DNS application ID or license on behalf of the project owner; use clearly temporary development identifiers as needed.

**Dependency policy:** inspect current released APIs and system library availability before implementing. Choose one mutually compatible released GTK/GLib/libadwaita/sourceview/libspelling family and one aligned Matrix SDK release family. Commit Cargo.lock for the application, but avoid arbitrary dependency restrictions and git-main dependencies unless required and documented. Do not invent API calls based on this specification.

## 3. User interface

### 3.1 Main window

Use a desktop-first two-pane layout with a resizable sidebar and conversation view. An optional room-details pane may be added later.

```text
┌──────────────────────────────────────────────────────────────────┐
│ Matrix             [ Search…                 Ctrl+K ]     [⋯]    │
├───────────────────────┬──────────────────────────────────────────┤
│ [ Filter rooms…     ] │ Research team                      [⋯]   │
│                       │ account A · room details                 │
│ ▾ Favorites           ├──────────────────────────────────────────┤
│   Alice            2  │                                          │
│   Research team    3  │ Alex · 14:32                             │
│ ▾ Work                │ Here are the updated results.            │
│   Project A           │ [ inline image / thumbnail ]              │
│   Infrastructure      │                                          │
│ ▾ Personal            │ Sam · 14:36                              │
│   Friends             │ Looks good!                              │
│ ▾ Ungrouped           │                                          │
│   Community           ├──────────────────────────────────────────┤
│                       │ [ + ]  Write a message…          [Send] │
│ ● 2 accounts     [⚙] │                                          │
└───────────────────────┴──────────────────────────────────────────┘
```

Use compact message rows with clear author, timestamp, content and status. Consecutive messages may share a visual author heading. Use a native split pane, virtualized GTK list views, and small reusable row widgets. Prefer GTK CSS classes over ad hoc widget-specific drawing. Support system light/dark appearance, text scaling, focus visibility, keyboard navigation and accessible names. Do not create a bespoke window compositor, theme engine or widget toolkit.

### 3.2 Sidebar and accounts

The sidebar is a unified view across all enabled accounts. A room is identified by `(AccountId, RoomId)`, never its display name or room ID alone. Account identity and connectivity should be visible without requiring a separate workspace per server.

- Custom groups can contain rooms from any account. Groups are local organizational constructs, not Matrix Spaces; do not change server-side membership or tags as a side effect of rearranging the sidebar.
- Create, rename, reorder and collapse groups; drag rooms between groups and reorder them in manual mode. Initially, a room belongs to at most one custom group; unassigned rooms appear in Ungrouped.
- Support manual ordering, recent activity, alphabetical ordering and unread-first sorting. Make the effective sort mode explicit; dragging within a sorted group must not silently change its order policy.
- Show unread counts, mention indicators, mute state and account identity where needed to disambiguate similar rooms. Provide a local sidebar filter and an unread filter.
- Account settings: add, select, enable/disable, inspect connectivity, sign out and remove local data. Account-specific failures must not stop other accounts.

Use `GtkListView`, `GtkTreeListModel` or a flattened grouped model, `GtkSortListModel`, `GtkFilterListModel` and native drag/drop controllers as appropriate. Do not instantiate a widget for every room.

### 3.3 Ctrl+K: global quick switcher and message search

Ctrl+K opens a centered, modal-in-effect search overlay over the current conversation, with the search field already focused. Implement as native GTK overlay or dialog; no separate OS window or browser UI is required. This is a first-class navigation feature, not just the sidebar filter.

```text
┌──────────────────────────────────────────────────────────┐
│ 🔍  deployment                                  [Esc]   │
│     All     Rooms     Messages                          │
├──────────────────────────────────────────────────────────┤
│ ROOMS                                                    │
│ > Deployment team                         Work · A      │
│   Edge deployment                         Projects · B  │
│ MESSAGES                                                 │
│   Alex · Research team · A                     26 Nov   │
│   … deployment pipeline is ready for testing …          │
│   Sam · Infrastructure · B                     21 Nov   │
│   … check the deployment configuration …                │
├──────────────────────────────────────────────────────────┤
│ ↑↓ Navigate   Enter Open   Esc Close                    │
│ Searching locally available history                     │
└──────────────────────────────────────────────────────────┘
```

**Interaction contract**

- Empty query: show recent rooms and pinned/favorite rooms, deduplicated. A query searches both rooms and messages across all enabled accounts by default; tabs or scope controls restrict to Rooms or Messages. Room matching includes name, alias and group; use case-insensitive fuzzy matching for room navigation. Message search uses the supported SDK full-text semantics, not fuzzy room matching or an LLM.
- Room results appear immediately from in-memory metadata. Message results arrive asynchronously after a short debounce (~150–250 ms). Keep typing and selection responsive; cancel superseded requests where possible and reject stale results by query generation ID. Show independent loading, no-results and error states.
- Results include account, room and timestamp for messages, author where available, and a short safely rendered text excerpt with matched terms emphasized. Keep result lists bounded and virtualized; offer pagination or More results rather than eagerly loading all matches.
- Up/Down moves selection; Enter activates it; Escape closes and restores previous focus without switching rooms. Ctrl+K works even in the composer. Preserve unsent drafts when navigating. An optional scope picker for current room or account may be added without inventing a complex query language.
- Selecting a room opens its live timeline. Selecting a message opens the exact account/room/event, scrolls to the event and briefly highlights it. If it is not in the live window, use an SDK event-focused timeline with surrounding context and pagination in both directions. Show an explicit **Jump to latest** control. If unavailable (redaction, access change, missing key, network failure), show a clear error or placeholder; do not silently jump to the newest message.
- A focused historical view must not mark all newer messages as read. Navigation, search and background events must not overwrite current drafts or unexpectedly move the scroll position.

**Implementation and privacy**

First inspect the released `matrix-sdk` message-search builders, `matrix-sdk-search` and any compatible `matrix-sdk-ui` helpers. Recent SDK releases provide local search and focused timelines; prefer these over a custom index or a second copy of message history. Search independently per account and merge bounded result batches (room navigation first, messages grouped by relevance/recency). Raw SDK scores from different account corpora need not be comparable; use a simple documented merge strategy rather than pretending they are calibrated.

Verify the SDK's indexing coverage, encryption-at-rest configuration, edit/redaction handling, index lifecycle and resource costs with actual tests. Never enable a persistent plaintext index of encrypted-room content by default. If secure persistent indexing is unavailable, use a bounded in-memory index of already decrypted history for the initial implementation, or disable encrypted message search with an explicit explanation. Only consider a separate FTS5 index if the SDK cannot satisfy requirements and an adequately protected storage design has been established.

Search is local-first: it cannot promise access to every historical message on every server. Index only messages accessible to this account and successfully decrypted; do not silently crawl entire room histories. Indicate partial coverage, and index newly available events through SDK facilities. Any optional server-side search for unencrypted rooms must be separately indicated and never receive encrypted-room query text by default. Edits must replace old indexed text, redactions remove it, and sign-out/account deletion must remove the corresponding local index. Do not log queries or excerpts.

### 3.4 Timeline and message actions

Use `matrix-sdk-ui` timelines and their incremental updates as the source of truth. Support text and safe formatted text, images, file attachments, timestamps, replies, edits, reactions, redactions, delivery/failure states and retry. Use placeholders for unsupported event types; do not silently drop meaningful events.

Virtualize via `GtkListView`; apply incremental model changes rather than rebuild the list. Preserve scroll position when prepending history and auto-scroll only when already near the bottom or explicitly requested. Bound retained timeline models and decoded images. Render supported Matrix HTML into native GTK widgets/text tags through a vetted parser and strict allowlist; no WebKit, executable HTML, unsafe markup or automatic external resource loads. Use SDK local echoes/send queue, receipts and pagination rather than duplicating them.

### 3.5 Composer and media

Use GtkSourceView as a plain-text multiline composer. Enter sends, Shift+Enter inserts a newline; provide a setting for alternate behavior. Respect IME composition and let an active completion popover consume Enter before the send action. Preserve unsent drafts per account and room in memory; if persisted, protect them appropriately or explicitly opt in. Show sending/uploading/failure state and support retry/cancel when SDK operations permit.

- Typing `:roc` triggers a nonmodal completion list, navigable with arrows and Enter/Tab, containing emoji and shortcodes. Replace only the active token with Unicode. Avoid triggering in ordinary URLs, and support Escape. A native emoji chooser button is optional. Reuse the completion mechanism later for mentions; do not build a generic plugin system.
- Accept files from Nautilus and other applications using native GTK drag/drop and clipboard APIs. Support multiple files, previews, captions where supported, progress and cancellation. Show confirmation before sending dropped/pasted data. Use SDK upload/encrypted media mechanisms. Do not read arbitrary local files referred to by message content.
- Display inline image thumbnails with preserved aspect ratio; load lazily, open full images on demand, and offer save/open actions. Bound file sizes, decode dimensions, concurrent downloads and memory cache. Store encrypted-room media/cache securely; avoid leaving decrypted temporary files or plaintext thumbnails behind by default. Validate MIME/size and handle corrupt files without blocking GTK.
- Use libspelling with GtkSourceView for immediate local spellcheck, language choice (at least English and German where dictionaries exist), underlines and context-menu replacements. Missing dictionaries or unavailable optional bindings must not break messaging.
- Implement LanguageTool as an optional debounced asynchronous provider (~600–1000 ms idle). Prefer a user-managed localhost server; do not bundle Java or start it automatically. External endpoints require explicit opt-in and explanation that unsent text is transmitted outside Matrix encryption. Do not transmit drafts to remote endpoints by default. Map LanguageTool offsets to GTK character positions correctly, including non-BMP Unicode/emoji; discard results on stale revisions. Provide independent grammar highlights and safe replacement actions.

## 4. Architecture and state ownership

One application process, two execution contexts. Keep the Matrix layer independent of GTK types; do not introduce IPC or a service daemon until a measured requirement warrants it.

```text
 GTK / GLib main thread
 ┌─────────────────────────────────────────────────┐
 │ Window · Sidebar · Timeline · Composer · Search │
 │ GTK view models + application navigation state  │
 └────────────────────┬────────────────────────────┘
          typed commands / incremental updates
 ┌────────────────────┴────────────────────────────┐
 │ Tokio runtime                                   │
 │ Account manager · search · media · sync lifecycle│
 │ SDK client A     SDK client B     SDK client C  │
 └──────────┬─────────────┬──────────────┬───────────┘
     SDK stores /       homeservers     Secret Service
     event caches       via HTTPS
```

Use simple typed messages and bounded channels, SDK subscriptions/streams and GLib main-context tasks. Coalesce high-frequency room updates where safe; never block the GTK thread on network, database, image decoding or index work. Avoid wrapping every operation in a new trait or service abstraction; add test seams at the backend/GUI and external-provider boundaries.

Suggested contracts (illustrative names, not a requirement to implement these exact signatures):

```rust
struct RoomKey { account_id: AccountId, room_id: OwnedRoomId }
struct EventKey { room: RoomKey, event_id: OwnedEventId }
enum NavigationTarget { Room(RoomKey), Event(EventKey) }
enum TimelineMode { Live, Focused(EventKey) }
// UI -> backend: login, logout, send, load/paginate timeline,
// search(query_id, scope, text), upload, mark_read, retry.
// Backend -> UI: account state, room deltas, timeline diffs,
// search results(query_id), upload progress, recoverable errors.
```

Store only application-owned preferences, grouping metadata, navigation state and optional protected drafts in application storage. SDK stores own room state, sessions' cryptographic material, event cache, queue and supported search index. Do not access or mutate SDK database tables directly. Use account-specific directories and credentials; protect tokens and encryption store keys with Secret Service. No plaintext fallback for credentials if keyring is unavailable; report the failure or offer a nonpersistent session.

Create one SDK client per account, with supervised synchronization and cancellation on disable/logout. Use SDK discovery and supported login flows (password and browser-based SSO/OIDC where available), including correct callback handling. Prefer Simplified Sliding Sync when supported. Probe actual server capability; investigate the SDK's conventional `/sync` support as a fallback without two conflicting sync owners. If fallback cannot provide required functionality, document the minimum homeserver requirements and show an actionable incompatibility error. Do not assume all homeservers implement sliding sync.

Use SDK flows for encrypted-room sending, key import/backup/recovery, device verification and trust state. Never silently weaken SDK security settings or store passwords. Do not claim E2EE support is complete merely because a message can be sent.

## 5. GNOME integration and application lifecycle

Use `GtkApplication`/`GApplication` with a stable development application ID and corresponding `.desktop` and D-Bus activation metadata. Use GActions for navigation and quit. A notification click should open or recreate the window and navigate using the same account/room/event route as search.

Closing the final window should, when background mode is enabled and permitted, destroy/release its graphical resources while retaining account synchronization; hold the application using `GApplication::hold` (retain the Rust guard). Explicit Quit stops synchronization and releases the hold. Make the difference visible in settings and provide a clear stop/quit action. When no account is enabled, background operation is not needed.

Request XDG Background Portal permission where applicable, especially for Flatpak. Handle denial, unavailable portals, offline/reconnect, suspend/resume and session logout gracefully. Autostart at login is a separate user-controlled option. Do not promise notifications when the machine sleeps or the app has quit.

Use `GNotification` and SDK push-rule semantics. Honor muted rooms, mentions-only settings and per-account preferences; avoid duplicate notifications on initial sync/history pagination or across reconnects. Suppress notifications for currently viewed and focused messages as appropriate. Provide notification privacy (generic text instead of decrypted previews), and do not implement a tray icon or Shell extension as a prerequisite.

## 6. Repository layout

Start with one Cargo application package; split into crates only when justified by testability or reuse.

```text
Cargo.toml
Cargo.lock
README.md
DESIGN.md
src/
  main.rs
  application.rs       # lifecycle, actions, navigation
  matrix/
    mod.rs
    accounts.rs
    session.rs
    sync.rs
    timeline.rs
    media.rs
    search.rs
  ui/
    mod.rs
    window.rs
    sidebar.rs
    timeline.rs
    composer.rs
    search_overlay.rs
    settings.rs
  editor/
    mod.rs
    completion.rs
    spelling.rs
    languagetool.rs
  desktop/
    mod.rs
    notifications.rs
    background.rs
  storage.rs
resources/
  ui/                  # GtkBuilder .ui or Blueprint, choose one
  icons/
  style.css
data/                  # desktop/metainfo files, packaging
  ...
tests/                 # targeted cross-component and protocol tests
```

Adjust names to existing code if the repository is nonempty. Prefer small cohesive modules, plain Rust types and GTK models, not Relm4 or a custom reactive framework initially. Use existing Rust crates for protocol, parsing, data and desktop integration instead of cloning functionality. Keep setup instructions and design deviations concise.

## 7. Implementation sequence and verification

Deliver working vertical slices rather than all UI mockups first. Each milestone must compile and have a runnable path. Do not present fake backend responses as working functionality.

| Milestone | Deliverable and acceptance gate |
|---|---|
| 0. Feasibility | Inspect existing repo and Fractal; select compatible dependencies; compile GTK application, SDK login/sync spike, focused timeline/search spike, and GtkSourceView/libspelling integration spike. Check availability of encrypted indexing and conventional sync. Record any blockers before committing architecture. |
| 1. Messaging | Native window, one real test account, persistent session, room list, timeline, send/receive and history pagination. Verify restart and offline failure. Include an encrypted-room send/receive test with two devices and recovery/verification workflow before declaring encryption complete. |
| 2. Accounts/sidebar | Two test accounts (preferably distinct homeservers), unified grouping, sorting, filtering, persistence and isolated sync failures. Test same room joined through both accounts. |
| 3. Quick search | Ctrl+K overlay, instant room results, asynchronous message results, exact historical jump, return-to-live, no stale results, correct draft preservation. Test both accounts and encrypted-room search according to privacy policy. |
| 4. Composer/media | Upload files by drag/drop, paste images, inline thumbnails, emoji completion, replies/edits/reactions, spellchecking and optional LanguageTool. Verify Unicode offsets, failures and cancellation. |
| 5. Desktop lifecycle | Background sync after last window closes, GNOME notifications, click-to-open correct target, explicit quit, reconnect, muted-room behavior, privacy and portal handling. |
| 6. Hardening | Measure resource usage, fix bottlenecks, accessibility pass, document reproducible setup and package a Flatpak/native build. |

Use an existing local Matrix test server or a disposable Synapse instance (two if testing independent homeservers); never require production credentials for tests. Fixtures and mocked responses are appropriate for deterministic UI/model tests but are not substitutes for actual Matrix interoperability and GNOME integration smoke tests. Use temporary storage for tests and clean it up. Do not automatically deploy, contact production homeservers, or send test messages to real users.

**Verification commands:** `cargo fmt --check`, `cargo check --all-targets`, `cargo clippy --all-targets -- -D warnings` (document deliberate exceptions), `cargo test`, and a documented launch command. Add a small set of high-value tests for identity isolation, sidebar persistence, search ranking/scoping/cancellation, stale results, edit/redaction/index removal, focus routing, notification deduplication, Unicode replacements, session restart and logout cleanup. Where GTK integration requires a display, use a suitable test compositor or actual GNOME session; distinguish manual checks from automated tests. Test with light/dark themes and keyboard-only navigation.

## 8. Performance requirements

These are provisional engineering targets, not measured capabilities or guarantees. Use PSS rather than summed RSS for process memory reporting. Measure on a documented Linux/GNOME machine, recording accounts, room counts, message counts, sync/index state and cache sizes. Start with one typical account, then stress two accounts with roughly 1,000 total rooms and substantial cached history.

| Metric | Initial target / measurement |
|---|---|
| Warm window reopening with backend running | < 300 ms to usable window |
| Cached room switch | < 100 ms to first visible messages |
| Ctrl+K opening and local room suggestions | < 50 ms preferred; no perceptible typing lag |
| Cached message search | < 300 ms after debounce for representative indexed queries, report p50/p95 |
| UI frame responsiveness | Smooth scrolling at 60 Hz; investigate long main-thread stalls |
| Idle CPU, network stable and indexing finished | < 1% of one core, measured over a representative idle interval |
| Background memory | Aim for < 100 MB PSS for one typical account |
| Foreground memory | Aim for < 200 MB PSS for one typical account |
| Scaling | Virtualized 1,000+ rooms, bounded active timelines/image cache/search batches; report incremental per-account costs |

Use a release build, `/proc/<pid>/smaps_rollup` or equivalent for memory, `pidstat`/`perf` and Sysprof or GTK frame timing where appropriate. Include initial sync and indexing separately from steady-state idle measurements; report disk footprint and transient peaks. Profile before adding complexity. SDK/index memory may exceed the provisional targets for large accounts; document evidence and trade-offs instead of compromising correctness or privacy to hit an arbitrary number.

## 9. Instructions to the coding agent

1. Inspect the repository and current upstream APIs before writing code. Reuse compatible implementations and packages first. Verify any borrowed code's license and provenance.
2. Start at milestone 0, then build a real minimal messaging slice. Prefer straightforward, small, reviewable changes. Run verification after each slice; if git is available, commit coherent milestones or smaller logical changes.
3. Keep user-facing behavior and architecture above as the contract. Where a dependency cannot meet a requirement, investigate supported alternatives, record the limitation and choose the smallest safe implementation. Do not silently replace native components with web UI, add a daemon, weaken encryption, or claim incomplete features work.
4. Use actual build/test output as evidence. If system dependencies, display, homeserver or credentials prevent a test, state exactly what was not verified and provide reproducible instructions. Do not fabricate logs or benchmarks.
5. Keep README short: prerequisites, build/run/test, account setup, known limitations and optional LanguageTool setup. Maintain a brief implementation checklist with completed, partial and blocked items. Avoid excessive markdown, speculative framework layers and unnecessary generated files.

## 10. Upstream references

Consult these before choosing dependencies or API signatures; use documentation matching the selected release, not blindly the latest or main branch.

- Fractal: https://gitlab.gnome.org/World/fractal
- Matrix Rust SDK: https://github.com/matrix-org/matrix-rust-sdk
- SDK release history: https://github.com/matrix-org/matrix-rust-sdk/releases
- SDK client and synchronization: https://docs.rs/matrix-sdk/latest/matrix_sdk/struct.Client.html
- SDK message search source: https://docs.rs/crate/matrix-sdk/latest/source/src/message_search.rs
- SDK search crate: https://docs.rs/matrix-sdk-search/latest/matrix_sdk_search/
- Timeline API: https://docs.rs/matrix-sdk-ui/latest/matrix_sdk_ui/timeline/struct.Timeline.html
- GTK Rust bindings: https://gtk-rs.org/gtk4-rs/stable/latest/docs/gtk4/
- libadwaita: https://gnome.pages.gitlab.gnome.org/libadwaita/doc/main/
- GtkSourceView: https://gnome.pages.gitlab.gnome.org/gtksourceview/gtksourceview5/
- libspelling: https://gitlab.gnome.org/GNOME/libspelling
- XDG Background Portal: https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Background.html
- LanguageTool HTTP API: https://languagetool.org/http-api/

**Definition of done:** a user on GNOME can securely sign into multiple Matrix accounts, organize and switch rooms, find and jump to historical messages with Ctrl+K, send messages and files with a native composer, and receive appropriately routed notifications with the main window closed. The app has a documented build, tested core behavior, explicit limitations and measured resource use. It does not require a bundled browser, custom server or companion daemon.
