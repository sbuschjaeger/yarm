# Verification Plan for YARM (`yarm`)

This document records the Phase 0 baseline inspection, implemented verification architecture, pinned tool dependencies, frozen ratchets, and Phase 6 gate-verification evidence for YARM. It is written so a maintainer familiar with C/C++ and Python (but not Rust) can inspect what is checked, where the evidence appears, and what remains unverified.

> **Status:** Phases 1–6 implemented on `main` (after folding `release/0.1.1` into `main` and renaming the crate/binary from `matrix-native-dev` to `yarm`, while preserving `org.example.MatrixNativeDev` and `~/.local/share/matrix-native-dev` / `~/.config/matrix-native-dev` for upgrade compatibility).

---

## 1. Repository Inspection Summary

| Property | Finding |
| --- | --- |
| **Crate / workspace layout** | Single-package Cargo repository (no `[workspace]`), package `matrix-native-dev` v0.1.1, Rust edition 2024, `MIT` license. Contains `src/main.rs` + 28 submodules under `src/`, one build script (`build.rs` invoking `glib-compile-resources`), and one example (`examples/local_sync.rs`). |
| **Binary vs library** | **Binary crate only** (`publish = false`, no `src/lib.rs`). Because nothing is published as a library crate, `cargo-semver-checks` does not apply and will be **skipped**. |
| **Lockfile & toolchain** | `Cargo.lock` is already committed and enforced with `--locked`. There is **no `rust-toolchain.toml`** yet. Local host runs `rustc 1.100.1` (Arch package); CI Docker image (`packaging/ci/Dockerfile`) pins `rust:1.100.0-trixie`. |
| **`unsafe` code** | **0 `unsafe` blocks** across the entire repository (both production and test code). This allows enforcing `unsafe_code = "forbid"` immediately. |
| **UI stack** | Native Linux desktop application built with **GTK 4.12+**, **libadwaita 1.4+**, **GtkSourceView 5**, and **libspelling** (not web/Tauri/egui/ratatui), plus a Python GTK3/AyatanaAppIndicator3 tray helper (`data/tray.py`). Widgets already expose stable `widget_name` selectors across the app, and `src/gui_tests.rs` already captures PNG screenshots via `gtk::WidgetPaintable` (`MATRIX_TEST_SCREENSHOT`, `MATRIX_TEST_DARK_SCREENSHOT`, `MATRIX_TEST_NARROW_SCREENSHOT`, `MATRIX_TEST_OVERLAY_SCREENSHOT`). |
| **How the app is launched** | Development: `cargo run --locked`. Disposable demo with local Synapse: `./tests/run-demo.sh`. User install: `./install.sh` or `make install-user` (installs `matrix-native-dev`, `.desktop`, icons, and D-Bus `.service` under `org.example.MatrixNativeDev`). |
| **Existing tests** | 24 Rust tests total: **19** fast in-memory unit tests + **5** `#[ignore]` integration/GUI tests run via `tests/run-local.sh` against disposable local Synapse/MAS homeservers, private D-Bus/Secret Service, and headless Mutter (`tests/compositor.py`) or Xvfb + Openbox. |
| **Existing CI** | `.github/workflows/ci.yml` builds a pinned Debian Trixie Docker image and runs `packaging/ci/test.sh`: `make test`, `shellcheck`, `actionlint`, `cargo-deny --locked check advisories licenses`, `appstreamcli validate`, `tests/install.sh`, and headless Xvfb + Openbox GUI tests (screenshots uploaded only on failure; full suite + restart + MAS OAuth on nightly/release). |
| **Existing `deny.toml`** | Present, but currently only configures `[licenses]`. Advisories, bans/duplicates, and sources policies are not yet configured, and CI only runs `check advisories licenses`. |
| **Missing local CLI tools** | Not yet installed on this machine: `cargo-nextest`, `cargo-deny`, `cargo-mutants`, `cargo-insta`, `cargo-fuzz`, `cargo-kani`, `just`. Available locally: `rustc`, `cargo`, `clippy`, `rustfmt`, `mutter`, `python3`, `uv`, `make`. |

> **Working-tree note:** At inspection time, branch `release/0.1.1` has uncommitted local changes in `docs/usage.md`, `src/backend.rs`, `src/backend/tests.rs`, `src/main.rs`, `src/search.rs`, `src/session.rs`, `src/timeline_view.rs`, and untracked `matrix-client-design.md`. All baseline measurements below were taken on this checkout without modifying any of those files.

---

## 2. Measured Baseline

### 2.1 Core Counts (Ratchet Candidates)

| Metric | Measured Baseline | Scope & Breakdown |
| --- | ---: | --- |
| **`unsafe` blocks** | **0** | 0 in production, 0 in tests, 0 in `build.rs`, 0 in `examples/`. |
| **`unwrap()` / `expect()` / `panic!` in non-test code** | **85** | **83** in `src/` non-test (`80` `.unwrap()`, `3` `.expect()`, `0` `panic!`) + **2** in `build.rs` (`1` `.unwrap()`, `1` `.expect()`). Verified against Clippy's AST-level `unwrap_used` + `expect_used` + `panic` on `--bins --examples`. (Test code separately has 252 `unwrap`, 1 `expect`, 4 `panic` — excluded by the production ratchet.) |
| **`#[ignore]` tests** | **5** | `backend::tests::independent_servers`, `desktop::tests::tray_disconnect_keeps_hidden_window_hidden`, `gui_tests::native_send_and_history`, `session::tests::browser_sso`, `session::tests::encrypted_restart_and_recovery`. |
| **`#[allow(...)]` attributes** | **3** | 1 in non-test code (`src/media.rs:46`, has `reason`); 2 in test code (`src/gui_tests/attachments.rs:4` with `reason`, `src/gui_tests.rs:938` missing `reason`). |
| **Rust test count** | **24** | **19** default unit tests pass; **5** ignored integration/GUI tests. |
| **`cargo test --locked` runtime** | **0.37 s** | Warm build wall-clock (`0.29 s` cargo link/check + `0.01 s` executing 19 unit tests). |
| **`cargo fmt --check`** | **0 issues** | Passes cleanly. |
| **Current default `cargo clippy --all-targets -- -D warnings`** | **0 warnings** | Passes cleanly. |

### 2.2 Clippy Baseline with the Proposed Strict Lint Set

Measured with `cargo clippy --locked --all-features` enabling:
`unsafe_code`, `clippy::pedantic`, `clippy::unwrap_used`, `clippy::expect_used`, `clippy::panic`, `clippy::todo`, `clippy::unimplemented`, `clippy::dbg_macro`, `clippy::allow_attributes_without_reason`, `clippy::undocumented_unsafe_blocks`.

| Target Scope | Total Diagnostics | Strict-Deny Lints | Pedantic Warnings |
| --- | ---: | ---: | ---: |
| **Non-test (`--bins --examples`)** | **290** | `85` (`81 unwrap_used`, `4 expect_used`, `0 panic`, `0 todo`, `0 unimplemented`, `0 dbg_macro`, `0 allow_attributes_without_reason`, `0 unsafe_code`, `0 undocumented_unsafe_blocks`) | **205** |
| **All targets (`--all-targets`)** | **596** | `338` (`328 unwrap_used`, `5 expect_used`, `4 panic`, `1 allow_attributes_without_reason`, `0` of the rest) | **258** |

Top non-test breakdown (290 total):
- `clippy::unwrap_used`: 81 (largest hotspots: `src/sidebar.rs` 23, `src/main.rs` 9, `src/timeline_view.rs` 8, `src/appearance.rs` 7, `src/chats.rs` / `src/desktop.rs` / `src/search.rs` / `src/sidebar/bulk_move.rs` 5 each)
- `clippy::cast_possible_truncation`: 40
- `clippy::too_many_lines`: 25
- `clippy::redundant_closure_for_method_calls`: 22
- `clippy::cast_possible_wrap`: 17
- `clippy::map_unwrap_or`: 16
- `clippy::needless_pass_by_value`: 11
- `clippy::similar_names`, `clippy::items_after_statements`, `clippy::ignored_unit_patterns`: 10 each
- `clippy::cast_precision_loss`: 9; `clippy::semicolon_if_nothing_returned`: 8; `clippy::default_trait_access`: 6; `clippy::cast_sign_loss`: 5; `clippy::expect_used`, `clippy::format_push_string`, `clippy::cast_lossless`: 4 each; 8 single-occurrence pedantic lints.

Because existing violations exceed ~30 (290 non-test / 596 all-targets), we will **not** mass-rewrite the codebase. Instead we fix only the 1 zero-cost violation (`allow_attributes_without_reason` in `src/gui_tests.rs:938`) and **ratchet** the remaining counts so they can only go down.

### 2.3 Test Determinism Audit (Phase 1)

- **19 default unit tests:** All 19 are self-contained and deterministic. None access the network (`grammar::tests::premium_credentials_only_go_to_premium` builds a `reqwest::Request` purely in memory), none read wall-clock time, none use RNG, and none depend on shared mutable state or test execution order.
- **5 `#[ignore]` integration/GUI tests (flagged, not silently rewritten):**
  - `backend::tests::independent_servers`: uses loopback disposable Synapse servers (`MATRIX_TEST_PORT`, `MATRIX_TEST_SECOND_PORT`), wall-clock `sleep` polling, and `Uuid::new_v4()` for a disposable password.
  - `desktop::tests::tray_disconnect_keeps_hidden_window_hidden`: requires a graphical session, private D-Bus, and wall-clock `Instant::now()` / `sleep` polling.
  - `gui_tests::native_send_and_history`: requires disposable Synapse, graphical session, `MATRIX_TEST_*` env vars, and wall-clock `Instant::now()` / `sleep` polling.
  - `session::tests::browser_sso`: requires disposable Synapse CAS fixture and loopback HTTP.
  - `session::tests::encrypted_restart_and_recovery`: requires disposable Synapse, Secret Service, `sleep` polling, and `Uuid::new_v4()` message marker.

These 5 tests remain isolated from the fast deterministic unit suite and continue running in the disposable headless fixture.

---

## 3. Planned Verification Gates & CI Cost Budget

### Phase 1: Determinism

1. **`rust-toolchain.toml`**: Pin exact stable toolchain (`1.100.0` matching `packaging/ci/Dockerfile`, or `1.100.1` updating both — see Open Decisions) with `components = ["clippy", "rustfmt"]`.
2. **`Cargo.lock`**: Already committed; enforce `--locked` across every cargo command.
3. **`cargo-nextest`**: Adopt `cargo nextest run --locked --all-features` with `.config/nextest.toml` (per-test process isolation, JUnit XML report output for CI review, deterministic test timeout).

### Phase 2: Tier 1 Gates (Every PR — Target < 15 Minutes)

| Gate | Command / Implementation | Evidence Produced | Est. CI Time (warm cache) |
| --- | --- | --- | --- |
| **Formatting** | `cargo fmt --check` | Exact diff on failure | ~2 s |
| **Core lints & compile** | `cargo clippy --locked --all-targets --all-features -- -D warnings` with `[lints]` in `Cargo.toml` enforcing `unsafe_code = "forbid"`, `todo/unimplemented/dbg_macro/undocumented_unsafe_blocks/allow_attributes_without_reason = "deny"` | Compiler/Clippy diagnostics | ~30–60 s (cold: ~3 min) |
| **Strict Clippy ratchet + diff check** | `scripts/ratchets/check-clippy-strict.py`: runs `cargo clippy --locked --bins --examples --all-features --message-format=json` with `-W clippy::pedantic -W clippy::unwrap-used -W clippy::expect-used -W clippy::panic`. Fails if (a) total count rises above baseline **290**, or (b) **any** diagnostic appears on a line added/modified in `git diff main...HEAD`. | JSON summary + exact file:line list of any new violations | ~15–30 s (reuses build cache) |
| **Unit tests** | `cargo nextest run --locked --all-features` | Pass/fail table + JUnit XML report | ~5 s |
| **Dependency & license audit** | `cargo-deny --locked check` with expanded `deny.toml` (`[advisories]`, `[licenses]`, `[bans]` including duplicate crates policy, `[sources]`) | Structured advisory/license/ban report | ~5 s |
| **Static ratchet suite** | `scripts/ratchets/check-all.py` checking committed baselines in `scripts/ratchets/baselines/`:<br>• `unwrap_expect_panic` (non-test `src/` + `build.rs`, properly lexing Rust comments/raw strings and excluding `#[cfg(test)]` modules/files, `tests/`, `benches/`, `examples/`): **85**<br>• `ignored_tests`: **5**<br>• `allow_attributes`: **3**<br>• `unsafe_blocks`: **0**<br>Includes a unit self-test proving test modules are excluded and production hits are counted. | Current vs baseline table; exact file:line diff when exceeded | ~2 s |
| **Snapshot tests (`insta`)** | `INSTA_UPDATE=no cargo nextest run --locked --all-features` (and `cargo insta test --check`) covering:<br>• `formatting::markup` (Markdown/HTML → Pango markup, sanitization)<br>• `formatting::plain` (mentions & autolinks)<br>• `search::tantivy_query` & `highlight_excerpt`<br>• `attention::message` (Markdown → Matrix JSON)<br>• `grammar::Service` request serialization<br>• `resume::Saved` serialized schema | Human-readable `.snap` diffs on mismatch | < 1 s (inside nextest) |
| **Diff-scoped mutation testing** | `cargo mutants --in-diff <diff>` configured via `.cargo/mutants.toml` (using `nextest`, skipping `#[ignore]` integration tests, scoped to unit-tested pure code; exceptions documented with reasons in `.cargo/mutants-exceptions.md`). | Surviving / caught / unviable mutant report per changed line | ~1–4 min (proportional to PR diff; capped with timeout) |
| **Shell / workflow / metadata lints (existing)** | `shellcheck`, `actionlint`, `appstreamcli validate --no-net`, `tests/install.sh` | Tool logs | ~15 s |
| **Skipped: `cargo-semver-checks`** | Skipped — binary crate (`publish = false`), no public library semver surface. | — | 0 s |

**Total Tier 1 PR time estimate:** **~3–7 minutes** (with Cargo cache) / **~8–11 minutes** (cold build) — comfortably under the 15-minute ceiling.

> **Handling existing disposable-Synapse GUI tests in PR CI:** Currently `.github/workflows/ci.yml` runs `gui_tests::native_send_and_history` sequentially after unit checks in the same job (with a 150-minute timeout). To keep Tier 1 fast and deterministic while preserving GUI coverage, we will split CI into:
> 1. **`tier1-verify`** (required PR gate, < 15 min): everything in the table above.
> 2. **`ui-verify`** (parallel PR job, ~6–10 min): deterministic `scripts/verify-ui.sh` with screenshot baseline comparison and uploaded `artifacts/ui/` screenshots & diff images.
> 3. **`tier2-nightly`** (nightly/weekly schedule + `workflow_dispatch`): full suite below.

### Phase 3: Tier 2 Gates (Nightly / Weekly + On-Demand)

| Gate | Scope & Targets | Evidence Produced | Est. CI Time |
| --- | --- | --- | --- |
| **Property tests (`proptest`)** | Committed `proptest-regressions/` testing:<br>• `formatting::markup` & `formatting::plain` (no panics, no `javascript:`/`file:` URLs, valid UTF-8)<br>• `search::find_ci_span` & `highlight_excerpt` (valid UTF-8 char-boundary spans, no slicing panics)<br>• `sidebar::changed_runs` (equivalence to a simple set-based reference implementation)<br>• `grammar::char_offset` (UTF-16 round-trip invariant)<br>• `appearance::speaker_index` & `readable_name_color` (bounded index, valid `#rrggbb` hex)<br>• `backend::needs_recent_history` (page cap & monotonicity)<br>• `resume::Saved` (JSON round-trip) | Shrunk minimal failing inputs saved to `proptest-regressions/` | ~10–30 s (can also run a small case count in Tier 1, higher `PROPTEST_CASES` in Tier 2) |
| **Fuzzing (`cargo-fuzz`)** | `fuzz/` targets for untrusted remote inputs (requires thin `src/lib.rs` re-export — see Open Decisions):<br>• `fuzz_formatting_markup` (remote Matrix HTML)<br>• `fuzz_formatting_plain` (remote Matrix text)<br>• `fuzz_search_highlight` (query + message body)<br>• `fuzz_image_decode` (remote image bytes → `timeline_view::decode`) | Crash artifacts / corpus stats | 5–10 min nightly (time-boxed per target) |
| **Formal proofs (`cargo-kani`)** | 3 small `#[kani::proof]` harnesses with plain-English invariants:<br>1. `sidebar::changed_runs`: output ranges are sorted, disjoint, non-empty, and exactly partition changed indices without overflow.<br>2. `grammar::char_offset`: never panics on valid UTF-8 + arbitrary `utf16: usize`; exact UTF-16 code-unit equivalence.<br>3. `appearance::speaker_index` (or `backend::needs_recent_history`): return value always `< SPEAKERS.len()`, never panics. | Kani verification summary (SUCCESS / counterexample trace) | ~2–5 min nightly |
| **Full mutation testing** | Weekly full-repo `cargo mutants` run (not diff-scoped) over unit-testable modules. | Mutation score report (`artifacts/mutants/report.md` + `outcomes.json`) | ~20–45 min weekly |
| **Full disposable-server + MAS OAuth suite (existing)** | Existing `packaging/ci/test.sh full` (all 5 `#[ignore]` tests, restart test, MAS OAuth). | Test logs + screenshots | ~10–15 min nightly |
| **Skipped: `cargo miri test`** | Skipped — 0 `unsafe` blocks (`unsafe_code = "forbid"`), and binary links native C libraries (GTK4, SQLite) unsupported by Miri. | — | 0 s |

### Phase 4: UI Verification (GTK4 / libadwaita)

1. **Architecture note (no refactoring without approval):**
   Non-trivial logic currently lives alongside GTK widget code in `src/sidebar.rs` (1,422 lines: room grouping/ordering/Element import), `src/timeline_view.rs` (1,036 lines: date headers, image decoding, cross-message selection), `src/search.rs` (995 lines: fuzzy matching, Tantivy queries, excerpt highlighting), and `src/main.rs` (1,500+ lines: app state & wiring). Rather than refactoring UI files now, we **propose** (for future approval) extracting pure state machines into a UI-free core module/crate so mutation testing, fuzzing, and Kani run without compiling GTK4.
2. **Deterministic UI runner (`scripts/verify-ui.sh`):**
   - Uses pinned CPU renderer (`GSK_RENDERER=cairo`), fixed virtual monitor (`1600x1000`), fixed color schemes (`prefer-light` / `prefer-dark`), isolated D-Bus, private keyring, and disposable Synapse (`tests/local_synapse.py`) under headless Mutter (with Xvfb + Openbox fallback).
   - Runs the primary GTK4 user flows (`gui_tests::native_send_and_history`) and writes screenshots (`chat-light.png`, `chat-dark.png`, `chat-narrow.png`, `search-overlay.png`), widget/layout assertions, and logs to `artifacts/ui/`.
   - Compares captured screenshots against committed baselines in `tests/ui-baselines/` using a Python/Pillow pixel-diff script (reporting changed-pixel %, generating red-highlighted diff images in `artifacts/ui/diffs/` on mismatch). Baselines only update via explicit `scripts/verify-ui.sh --update-baselines`.
3. **Feature map (`docs/feature-map.md`):**
   Documents every screen, main user flow, keyboard shortcut (`Ctrl+K`, `Ctrl+W`, `Ctrl+PageUp/Down`, `Ctrl++/−/=`, etc.), and every `widget_name` test selector in `src/`.

### Phase 5: Single Command, CI Protection, CODEOWNERS & AGENTS.md

- **Single command:** Add `Justfile` (`just verify` for Tier 1, `just verify-full` for Tier 2) and matching `make verify` / `make verify-full` targets in `Makefile` so verification works with or without `just`.
- **`.github/CODEOWNERS`:** Require maintainer review on `tests/`, `**/snapshots/`, `proptest-regressions/`, `tests/ui-baselines/`, `Cargo.toml`, `deny.toml`, `.cargo/`, `scripts/ratchets/`, `.github/workflows/`, `AGENTS.md`.
- **`AGENTS.md`:** Merge the existing YARM repository map and performance cadence with the mandatory verification rules and PR evidence template (commands run, diff mutation results, snapshot diffs, UI screenshots, plain-English invariants).

---

## 4. Baselines Frozen as Ratchets

All baselines live as plain single-integer/JSON files in `scripts/ratchets/baselines/`. Lowering a baseline is encouraged; raising one fails CI and requires explicit `CODEOWNERS` approval.

| Ratchet | Baseline | Rule |
| --- | ---: | --- |
| `scripts/ratchets/baselines/unsafe_blocks.txt` | **0** | Must stay 0 (also compiler-forbidden via `unsafe_code = "forbid"`). |
| `scripts/ratchets/baselines/unwrap_expect_panic.txt` | **85** | Non-test `.unwrap()` / `.expect()` / `panic!` across `src/` (83) and `build.rs` (2). Excludes `#[cfg(test)]`, `tests/`, `benches/`, `examples/`. |
| `scripts/ratchets/baselines/ignored_tests.txt` | **5** | Existing disposable-server / GUI `#[ignore]` tests. |
| `scripts/ratchets/baselines/allow_attributes.txt` | **3** | Existing `#[allow(...)]` attributes across `src/` (1 non-test, 2 test; all require `reason = "..."`). |
| `scripts/ratchets/baselines/clippy_strict_nontest.txt` | **289** | Non-test diagnostics under `pedantic` + `unwrap_used` + `expect_used` + `panic` (improved from initial 290; plus zero-tolerance diff check on any newly edited line). |

---

## 5. Approved Decisions & Pinned Verification Dependencies

Approved maintainer decisions:
1. **Rust toolchain (`rust-toolchain.toml`):** Pinned to `1.100.0` with `clippy` and `rustfmt` (matching `packaging/ci/Dockerfile`).
2. **Strict Clippy lints:** `unsafe_code = "forbid"` and zero-violation lints (`todo`, `unimplemented`, `dbg_macro`, `undocumented_unsafe_blocks`, `allow_attributes_without_reason`) enforced directly in `Cargo.toml`; `pedantic`, `unwrap_used`, `expect_used`, and `panic` enforced via the 289-count ratchet + diff-scoped zero-tolerance check.
3. **Minimal `src/lib.rs`:** Internal `#[doc(hidden)]` verification entry point (`src/lib.rs` + `src/verify.rs` + `src/formatting.rs`) — not a public library export (`publish = false`).
4. **`.github/CODEOWNERS`:** `@sbuschjaeger` owns all test fixtures, snapshots, proptest regressions, UI baselines, lint/deny/mutants config, ratchets, CI workflows, and `AGENTS.md`.
5. **Branching & naming:** `release/0.1.1` folded into `main`; crate & binary renamed from `matrix-native-dev` to `yarm` across `Cargo.toml`, `Makefile`, installers, packaging specs, desktop/D-Bus/metainfo files, and test runners, while preserving `org.example.MatrixNativeDev` and `~/.local/share/matrix-native-dev` / `~/.config/matrix-native-dev` for upgrade compatibility.

### Verification Dependencies (Local & Docker CI)

Install all pinned Linux x86_64 binaries (SHA-256 verified via `packaging/ci/tools.sh`):

```sh
packaging/ci/tools.sh ~/.local/bin lint
packaging/ci/tools.sh ~/.local/bin verify
```

| Tool / Package | Pinned Version | Where Used |
| --- | --- | --- |
| Rust toolchain (`rust-toolchain.toml`) | `1.100.0` (`clippy`, `rustfmt`) | All builds, lints, tests |
| `cargo-nextest` | `0.9.154` | Tier 1 & CI unit/snapshot/property runner + JUnit XML |
| `cargo-deny` | `0.22.3` | Tier 1 & CI security advisories, licenses, bans, sources |
| `cargo-mutants` | `27.1.0` | Tier 1 (`--in-diff`) & weekly full mutation score |
| `cargo-insta` | `1.49.0` | Snapshot test authoring/review (`INSTA_UPDATE=no` in CI) |
| `just` | `1.59.0` | Single-command `just verify` / `just verify-full` |
| `shellcheck` / `actionlint` / `appstreamcli` | `0.12.0` / `1.7.12` / distro | Shell, GitHub workflow, and AppStream checks |
| `mutter` (or `xvfb-run` + `openbox`), `dbus-run-session`, `python3-pil` (or `uv 0.9.18`) | distro / `0.9.18` | `scripts/verify-ui.sh` and disposable Synapse GUI suite |
| `kani-verifier`, `cargo-fuzz` (+ Rust nightly) | CI Tier 2 | Nightly formal proofs (`cargo kani --locked --lib`) and fuzzing |
| Dev-dependencies (`Cargo.toml`) | `insta 1.49.0`, `proptest 1.12.0` | Snapshot and property tests (locked in `Cargo.lock`) |

> **Real issues caught immediately while bringing gates online:**
> - `cargo-deny` caught **3 real security vulnerabilities** in `serde_json 1.0.154` (`RUSTSEC-2026-0649`, stack-overflow, non-UTF-8 error) plus yanked `serde 1.0.229`; patched via `cargo update` to `serde 1.0.230` / `serde_json 1.0.157`.
> - `proptest` immediately found a **remote crash (DoS)** when a Matrix message or search excerpt contained an interior NUL byte (`"\0"`), which panicked inside `glib::markup_escape_text`. Fixed with pure-Rust `yarm::verify::escape_markup`, and the shrunk regression seed is permanently committed in `proptest-regressions/property_tests.txt`.

---

## 6. Gate Evidence (Phase 6 Verification Proofs)

Every gate below was proven live by temporarily injecting a real violation, confirming the exact gate failed with actionable output, and reverting the violation afterwards.

| Deliberate Violation | Gate Expected to Fail | Command Run | Observed Result | Reverted? |
| --- | --- | --- | --- | --- |
| Added `Some(0usize).unwrap()` in `src/verify.rs:speaker_index` | `unwrap_expect_panic` ratchet + strict diff Clippy | `python3 scripts/ratchets/check_ratchets.py unwrap_expect_panic` & `python3 scripts/ratchets/check-clippy-strict.py --base main` | **FAILED as expected:** `unwrap_expect_panic` exited `1` (`current=86, baseline=85 (+1)`, pinpointing `src/verify.rs:24`); strict Clippy exited `1` (`291 vs 289`, `diff hits: 2`, pinpointing `src/verify.rs:24:18 [clippy::unwrap_used]`). | Yes |
| Off-by-one bug (`pages_fetched <= MAX_INITIAL_HISTORY_PAGES`) in `src/verify.rs:needs_recent_history`, plus diff-scoped `cargo mutants --in-diff` on those 2 lines | `cargo nextest` (unit + property tests) & `cargo mutants --in-diff` | `INSTA_UPDATE=no cargo nextest run --locked --all-features --profile ci` & `cargo mutants --in-diff /tmp/yarm_test.diff --in-place` | **FAILED as expected:** `nextest` exited `100`, failing both `backend::tests::recent_history_loads_quiet_rooms_with_old_latest_message` and `property_tests::prop_needs_recent_history_monotonic` (recorded in `junit.xml`). `cargo mutants --in-diff` scoped strictly to the 13 mutants in the 2-line diff (12 caught, including `<` → `<=`; 1 missed `>` → `>=` at `ts == cutoff_ms`, exiting `2` and prompting an added boundary assertion in `src/backend/tests.rs`). | Yes |
| Added `#[ignore = "temporary proof"]` to `editor::tests::token_boundaries` | `ignored_tests` ratchet | `python3 scripts/ratchets/check_ratchets.py ignored_tests` | **FAILED as expected:** exited `1` (`current=6, baseline=5 (+1)`, pinpointing `src/editor.rs:144: #[ignore = "temporary proof"]`). | Yes |
| Altered line 12 of `src/snapshots/yarm__snapshot_tests__snapshot_search_tantivy_queries.snap` (`"+\"hi\""` → `"+\"changed_snapshot_probe\""`) | `INSTA_UPDATE=no` snapshot test | `INSTA_UPDATE=no cargo nextest run --locked --all-features snapshot_tests --no-capture` | **FAILED as expected:** exited `100` with a unified `-old snapshot / +new results` diff on `snapshot_search_tantivy_queries` (6 passed, 1 failed). | Yes |
| Moved **Add account** button left (`gtk::Align::Center` → `gtk::Align::Start` at `src/main.rs:337`) | `scripts/verify-ui.sh` GTK4 screenshot baseline gate | `scripts/verify-ui.sh` | **FAILED as expected:** exited `1`; `welcome-light.png` (`2.1029%`, 12,920 px, max RGB delta 197), `welcome-dark.png` (`2.1029%`, max RGB delta 221), and `welcome-narrow.png` (`3.8822%`) all failed while untouched `preferences-accounts.png` passed (`0.0000%`). Generated side-by-side red-highlighted diff PNGs in `artifacts/ui/diffs/`. | Yes |

---

## 7. Plain-English Summary (What Is Enforced, Where Evidence Shows Up, What Remains Unverified)

- **What is enforced on every PR (`just verify` + `ui-verify`):**
  - Exact Rust toolchain (`1.100.0`) and locked dependency graph (`Cargo.lock`, `--locked`).
  - Zero `unsafe` code (`unsafe_code = "forbid"`), zero `todo!`/`unimplemented!`/`dbg!`, and no `#[allow(...)]` without an explicit `reason = "..."`.
  - Code formatting (`cargo fmt --check`), default Clippy (`-D warnings`), and strict-Clippy + static ratchets preventing *any* increase in production `unwrap`/`expect`/`panic` (`<= 85`), `#[ignore]` tests (`<= 5`), `#[allow]` attributes (`<= 3`), `unsafe` blocks (`0`), or pedantic warnings (`<= 289`, with zero new warnings allowed on any modified line).
  - Security advisory, license, crate ban, and registry source audits (`cargo-deny`).
  - Fast isolated unit, snapshot (`insta` with `INSTA_UPDATE=no`), and property (`proptest` with committed regressions) tests via `cargo nextest`.
  - Diff-scoped mutation testing (`cargo mutants --in-diff`) ensuring tests actually catch bugs introduced on changed lines.
  - Deterministic headless GTK4 screenshot baseline comparison (`scripts/verify-ui.sh` under `GSK_RENDERER=cairo`) plus disposable-Synapse end-to-end GUI testing.
  - Shell script (`shellcheck`), GitHub Actions (`actionlint`), AppStream metadata (`appstreamcli`), and installer (`tests/install.sh`) checks.
  - `.github/CODEOWNERS` protects all tests, snapshots, UI baselines, ratchets, lint/deny/mutants configs, workflows, and `AGENTS.md`.
- **Where reviewable evidence appears:**
  - `tier1-evidence` CI artifact: `tier1.log`, JUnit test report (`junit.xml`), and diff mutation results (`mutants-diff/`).
  - `ui-evidence` CI artifact (and local `artifacts/ui/`): Markdown pixel-diff table (`report.md`), captured PNG screenshots, and side-by-side red-highlighted diff PNGs (`diffs/*.png`), plus live Synapse screenshots (`chat.png`, `narrow.png`).
  - `tier2-evidence`, `kani-fuzz-evidence`, and `weekly-mutation-score` CI artifacts: nightly high-case property tests, Kani formal proof logs, fuzzing logs, MAS OAuth / restart logs, and weekly full mutation score report (`mutants-score.md`).
- **What remains unverified (honest gaps):**
  - `cargo-kani` and `cargo-fuzz` are wired into `Justfile` (`just verify-full`) and Tier 2 CI (`.github/workflows/ci.yml`), but were not executed locally here because `kani-verifier` and Rust `nightly` + `cargo-fuzz` are not installed on this machine.
  - Live Matrix homeserver federation beyond the disposable Synapse/MAS fixtures, real GNOME desktop portals/Wayland compositors across different distros/GPUs, and runtime UI widget glue in `src/main.rs` / `src/sidebar.rs` / `src/timeline_view.rs` that has not yet been extracted into pure state machines (left unrefactored pending explicit approval).
  - Existing 85 legacy `unwrap`/`expect` calls and 289 legacy pedantic warnings are frozen via ratchets rather than rewritten; they will shrink incrementally as touched code is updated.
