# Working on YARM

YARM is a native GTK Matrix client. Prioritize a responsive chat window, low idle CPU and bounded memory as accounts and rooms accumulate. Favor the simplest maintainable implementation that meets those goals. Start with the [README](README.md) for build dependencies, the [usage guide](docs/usage.md) for user-visible behavior and the [acceptance checklist](todo.md) for open work and measured baselines.

## Repository map

| If you are changing… | Start here |
| --- | --- |
| Application startup, window actions or how a sync update reaches the screen | [src/main.rs](src/main.rs) wires the GTK application to Tokio. [src/backend.rs](src/backend.rs) defines updates and watches Matrix timelines. Trace an action through both ends before changing its behavior. |
| Accounts, keys or restored state | [src/accounts.rs](src/accounts.rs) handles account UI, [recovery.rs](src/accounts/recovery.rs) handles recovery UI, [src/verification.rs](src/verification.rs) handles verification, [src/session.rs](src/session.rs) owns session storage and [src/resume.rs](src/resume.rs) persists workspace state. Preserve account scoping when two identities share a room. |
| Room navigation and discovery | [src/sidebar.rs](src/sidebar.rs) owns groups, ordering and the room list. [src/chats.rs](src/chats.rs) owns tabs. [src/search.rs](src/search.rs) handles the switcher. [src/conversations.rs](src/conversations.rs) and its [directory module](src/conversations/directory.rs) handle room and people workflows. |
| Messages and composition | [src/timeline_view.rs](src/timeline_view.rs) renders rows, [selection.rs](src/timeline_view/selection.rs) handles cross-message selection and [src/thread_view.rs](src/thread_view.rs) owns the thread pane. See [src/actions.rs](src/actions.rs) for message actions, [src/editor.rs](src/editor.rs) for the composer, [src/formatting.rs](src/formatting.rs) for markup and [src/media.rs](src/media.rs) for transfers. |
| Desktop or appearance | [src/desktop.rs](src/desktop.rs), [data/tray.py](data/tray.py) and [src/attention.rs](src/attention.rs) cover desktop integration and notifications. [src/appearance.rs](src/appearance.rs) and the CSS in [data](data) control appearance. The launcher, activation service and metainfo are also in that directory. Preserve the existing application ID across upgrades. |
| Building and distributing | The [Makefile](Makefile) owns build and install paths. [build.rs](build.rs) embeds the icon. [packaging/flatpak.sh](packaging/flatpak.sh) builds the development bundle. The [Linux release plan](docs/release-plan.md) maps the GitHub workflows, Debian and RPM builds, package smoke tests and source installer. |
| Test coverage | [src/gui_tests.rs](src/gui_tests.rs) exercises the real GTK interface. [src/backend/tests.rs](src/backend/tests.rs) and tests alongside the modules cover backend and unit behavior. [tests/local_synapse.py](tests/local_synapse.py) provisions the disposable homeserver, [tests/local_mas.py](tests/local_mas.py) handles the OAuth fixture and [tests/compositor.py](tests/compositor.py) drives pointer and keyboard input. |

## Commands from the repository root

| Task | Command |
| --- | --- |
| Build and run a checkout | `cargo run --locked` |
| Format check, all-target compile, Clippy and unit tests | `make test` |
| Explore the GUI with sample accounts and messages | `./tests/run-demo.sh` |
| Test a GUI change with disposable Synapse and headless Mutter | `MATRIX_TEST_HEADLESS=1 tests/run-local.sh gui_tests::native_send_and_history --nocapture` |
| Run all ignored interoperability tests with the fixture | `MATRIX_TEST_HEADLESS=1 tests/run-local.sh --nocapture` |
| Build a release or install into the current user's prefix | `make build` or `make install-user` |

The [integration runner](tests/run-local.sh) uses uv, D-Bus and a private keyring. Its headless path also uses Mutter and Python GObject. Use the fixture for tests involving account recovery, messages or uploads. For a regression, follow the feature’s normal entry point and check the outcome a user or second device observes.

## Performance review

For changes to sync, room grouping, timeline binding, search, images or background tasks, compare the affected operation before and after on the same machine and renderer. A starting fixture is:

```sh
MATRIX_TEST_RELEASE=1 MATRIX_TEST_HEADLESS=1 MATRIX_TEST_SCALE=24 \
  tests/run-local.sh gui_tests::native_send_and_history --nocapture
```

Record the fixture size, build profile and relevant measurements. For memory, compare proportional set size (PSS) with the window open and hidden. For CPU, use the idle sample after sync settles. For interactive changes, compare room-open latency, search or scrolling as appropriate. Use the 1,000-room fixture when the change affects scaling. The checklist records previous results and their measurement conditions. Keep builds and other heavy workloads out of timing runs.

## Code-quality review cadence

- **Each behavior change:** review the diff before handoff. Trace ownership of tasks, signal handlers, caches and media buffers across room switches, logout and window close. Check failure, retry and stale-update paths. Add a focused regression test when existing coverage misses the failure.
- **Each pull request:** review the affected module in context. Look for duplicated logic, unnecessary full-room scans, repeated widget construction and blocking work on the GTK thread. Prefer a local simplification over an unrelated rewrite. Report what was tested and which performance claims were measured.
- **Before each release:** review changes since the previous tag together. Check persisted-data compatibility, dependency changes, resource use and the install/upgrade cases in the release plan. Fix regressions or record a specific follow-up with reproduction steps in [todo.md](todo.md).
