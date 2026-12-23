# Working on YARM

YARM is a native GTK Matrix client. Prioritize a responsive chat window, low idle CPU and bounded memory as accounts and rooms accumulate. Favor the simplest maintainable implementation that meets those goals. Start with the [README](README.md) for build dependencies, the [usage guide](docs/usage.md) for user-visible behavior, the [feature map](docs/feature-map.md) for UI selectors and flows, the [verification plan](docs/verification-plan.md) for all verification gates, and the [acceptance checklist](todo.md) for open work and measured baselines.

## Mandatory verification rules

- **A change is done only when `just verify` passes** (or `make verify`, which runs the same Tier 1 gates as CI).
- **Never delete, `#[ignore]`, or weaken a failing test, and never edit a snapshot or UI baseline to make a test pass**, without saying so explicitly in the PR description and explaining why.
- **Never add `#[allow(...)]` without a `reason = "..."`, and never raise a ratchet baseline** under `scripts/ratchets/baselines/`. Lowering a baseline after removing violations is encouraged.
- **New behavior needs a test that fails without the change:** show the failing run before the fix and the passing run after.
- **For UI changes, run `scripts/verify-ui.sh` and attach the screenshots** (and diff images if baselines were updated with `--update-baselines`).
- **Every PR description must include:**
  - Commands run and their results (`just verify`, `scripts/verify-ui.sh`, etc.)
  - Mutation testing results for the diff (`cargo mutants --in-diff` / `scripts/check-mutants-diff.sh`, plus any entry added to `.cargo/mutants-exceptions.md`)
  - Snapshot diffs (`insta`) and UI screenshot diffs, if any
  - A plain-English list of the invariants that the new tests check (written for a reviewer who reads C/C++ and Python rather than Rust)

## Repository map

| If you are changing… | Start here |
| --- | --- |
| Application startup, window actions or how a sync update reaches the screen | [src/main.rs](src/main.rs) wires the GTK application to Tokio. [src/backend.rs](src/backend.rs) defines updates and watches Matrix timelines. Trace an action through both ends before changing its behavior. |
| Accounts, keys or restored state | [src/accounts.rs](src/accounts.rs) handles account UI, [recovery.rs](src/accounts/recovery.rs) handles recovery UI, [src/verification.rs](src/verification.rs) handles verification, [src/session.rs](src/session.rs) owns session storage and [src/resume.rs](src/resume.rs) persists workspace state. Preserve account scoping when two identities share a room. |
| Room navigation and discovery | [src/sidebar.rs](src/sidebar.rs) owns groups, ordering and the room list. [src/chats.rs](src/chats.rs) owns tabs. [src/search.rs](src/search.rs) handles the switcher. [src/conversations.rs](src/conversations.rs) and its [directory module](src/conversations/directory.rs) handle room and people workflows. |
| Messages and composition | [src/timeline_view.rs](src/timeline_view.rs) renders rows, [selection.rs](src/timeline_view/selection.rs) handles cross-message selection and [src/thread_view.rs](src/thread_view.rs) owns the thread pane. See [src/actions.rs](src/actions.rs) for message actions, [src/editor.rs](src/editor.rs) for the composer, [src/formatting.rs](src/formatting.rs) for markup and [src/media.rs](src/media.rs) for transfers. |
| Pure core logic & verification harnesses | [src/verify.rs](src/verify.rs) and [src/lib.rs](src/lib.rs) host pure, UI-free logic shared by the binary, [src/snapshot_tests.rs](src/snapshot_tests.rs), [src/property_tests.rs](src/property_tests.rs), `fuzz/`, and `#[cfg(kani)]` proofs. |
| Desktop or appearance | [src/desktop.rs](src/desktop.rs), [data/tray.py](data/tray.py) and [src/attention.rs](src/attention.rs) cover desktop integration and notifications. [src/appearance.rs](src/appearance.rs) and the CSS in [data](data) control appearance. The launcher, activation service and metainfo are also in that directory. Preserve the existing application ID (`org.example.MatrixNativeDev`) across upgrades. |
| Building and distributing | The [Makefile](Makefile) owns build and install paths. [build.rs](build.rs) embeds the icon. [packaging/flatpak.sh](packaging/flatpak.sh) builds the development bundle. The [Linux release plan](docs/release-plan.md) maps the GitHub workflows, Debian and RPM builds, package smoke tests and source installer. |
| Verification & test coverage | [Justfile](Justfile) runs Tier 1 (`just verify`) and Tier 2 (`just verify-full`). [scripts/ratchets/](scripts/ratchets/) enforces static and strict-Clippy ratchets. [scripts/verify-ui.sh](scripts/verify-ui.sh) runs deterministic GTK4 screenshot checks. [src/gui_tests.rs](src/gui_tests.rs) exercises the real GTK interface with [tests/local_synapse.py](tests/local_synapse.py), [tests/local_mas.py](tests/local_mas.py), and [tests/compositor.py](tests/compositor.py). |

## Commands from the repository root

| Task | Command |
| --- | --- |
| Build and run a checkout | `cargo run --locked` |
| Install pinned verification CLI tools locally | `packaging/ci/tools.sh ~/.local/bin lint && packaging/ci/tools.sh ~/.local/bin verify` |
| Run all Tier 1 verification gates (matches PR CI) | `just verify` (or `make verify`) |
| Run deterministic GTK4 UI screenshot verification | `scripts/verify-ui.sh` (add `--update-baselines` only for intentional UI changes) |
| Run Tier 2 thorough verification | `just verify-full` (or `make verify-full`) |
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
