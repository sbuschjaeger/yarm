# Single-command verification recipes for YARM.
# `just verify` matches Tier 1 PR CI; `just verify-full` runs Tier 2 checks.

set shell := ["bash", "-euo", "pipefail", "-c"]

# List available recipes.
default:
    @just --list

# Tier 1 verification (required on every PR; target < 15 minutes).
verify:
    cargo fmt --check
    cargo clippy --locked --all-targets --all-features -- -D warnings
    INSTA_UPDATE=no cargo nextest run --locked --all-features
    cargo-deny --locked check
    scripts/ratchets/check-all.sh
    scripts/check-mutants-diff.sh
    shellcheck install.sh packaging/*.sh packaging/ci/*.sh tests/*.sh scripts/*.sh scripts/ratchets/*.sh
    actionlint
    appstreamcli validate --no-net data/*.metainfo.xml

# Tier 1 verification without network-dependent cargo-deny fetch (uses local advisory cache).
verify-offline:
    cargo fmt --check
    cargo clippy --locked --all-targets --all-features -- -D warnings
    INSTA_UPDATE=no cargo nextest run --locked --all-features
    cargo-deny --locked --offline check
    scripts/ratchets/check-all.sh
    scripts/check-mutants-diff.sh
    shellcheck install.sh packaging/*.sh packaging/ci/*.sh tests/*.sh scripts/*.sh scripts/ratchets/*.sh
    actionlint
    appstreamcli validate --no-net data/*.metainfo.xml

# Deterministic GTK4 UI layout & screenshot baseline verification.
verify-ui:
    scripts/verify-ui.sh

# Tier 2 verification (nightly / high-risk changes).
verify-full:
    just verify
    PROPTEST_CASES=2048 INSTA_UPDATE=no cargo nextest run --locked --all-features property_tests
    scripts/verify-ui.sh --full
    @if command -v cargo-kani >/dev/null 2>&1; then \
        cargo kani --locked --lib; \
    else \
        echo "NOTE: cargo-kani not installed locally; Kani proofs run in Tier 2 CI."; \
    fi
    @if command -v cargo-fuzz >/dev/null 2>&1; then \
        for target in fuzz_formatting_markup fuzz_formatting_plain fuzz_search_highlight fuzz_image_decode; do \
            cargo +nightly fuzz run "$target" -- -max_total_time=30; \
        done; \
    else \
        echo "NOTE: cargo-fuzz not installed locally; fuzz targets run in Tier 2 CI."; \
    fi

# Full (non-diff-scoped) mutation score pass (weekly CI / on demand).
mutants-full:
    mkdir -p artifacts/mutants-full
    cargo mutants --output artifacts/mutants-full --no-shuffle --colors never
