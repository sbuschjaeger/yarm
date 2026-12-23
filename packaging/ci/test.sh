#!/usr/bin/env bash
# Executed as an unprivileged user in the Debian CI image.
# Modes:
#   tier1       Fast PR verification (< 15 minutes): fmt, clippy, nextest, insta, cargo-deny,
#               ratchets, diff-scoped mutants, shellcheck, actionlint, appstreamcli, install test.
#   ui          Deterministic GTK4 UI layout/screenshot baseline check + disposable-Synapse E2E GUI test.
#   tier2       Nightly thorough suite: high-case proptest, full disposable-Synapse + restart + MAS OAuth.
#   mutants     Weekly full (non-diff-scoped) mutation score pass.
#   pr / full   Backwards-compatible aliases (pr -> tier1 + ui; full -> tier1 + tier2).
set -euo pipefail

mode=${1:-pr}
export PATH="$HOME/bin:$PATH"
mkdir -p "$HOME/bin" "$HOME/evidence"

packaging/ci/tools.sh "$HOME/bin" lint
packaging/ci/tools.sh "$HOME/bin" verify

run_tier1() {
    cargo fmt --check
    cargo check --locked --all-targets --all-features
    cargo clippy --locked --all-targets --all-features -- -D warnings
    INSTA_UPDATE=no cargo nextest run --locked --all-features --profile ci
    if [[ -f target/nextest/ci/junit.xml ]]; then
        cp target/nextest/ci/junit.xml "$HOME/evidence/junit.xml"
    fi
    cargo-deny --locked check
    scripts/ratchets/check-all.sh
    scripts/check-mutants-diff.sh
    if [[ -d artifacts/mutants ]]; then
        cp -R artifacts/mutants "$HOME/evidence/mutants-diff"
    fi
    shellcheck install.sh packaging/*.sh packaging/ci/*.sh tests/*.sh scripts/*.sh scripts/ratchets/*.sh
    actionlint
    appstreamcli validate --no-net data/*.metainfo.xml
    tests/install.sh
}

run_ui() {
    packaging/ci/tools.sh "$HOME/bin" uv
    scripts/verify-ui.sh
    cp -R artifacts/ui "$HOME/evidence/ui"

    export XDG_RUNTIME_DIR
    XDG_RUNTIME_DIR=$(mktemp -d)
    trap 'rm -rf "$XDG_RUNTIME_DIR"' RETURN
    export MATRIX_TEST_SCREENSHOT="$HOME/evidence/chat.png"
    export MATRIX_TEST_NARROW_SCREENSHOT="$HOME/evidence/narrow.png"
    xvfb-run -a -s '-screen 0 1600x1000x24' bash -c 'openbox >/tmp/yarm-openbox.log 2>&1 & exec tests/run-local.sh "$@"' -- gui_tests::native_send_and_history --nocapture
}

run_tier2() {
    packaging/ci/tools.sh "$HOME/bin" uv
    PROPTEST_CASES=2048 INSTA_UPDATE=no cargo nextest run --locked --all-features property_tests
    scripts/verify-ui.sh
    cp -R artifacts/ui "$HOME/evidence/ui"

    export XDG_RUNTIME_DIR
    XDG_RUNTIME_DIR=$(mktemp -d)
    trap 'rm -rf "$XDG_RUNTIME_DIR"' RETURN
    export MATRIX_TEST_SCREENSHOT="$HOME/evidence/chat.png"
    export MATRIX_TEST_NARROW_SCREENSHOT="$HOME/evidence/narrow.png"
    xvfb-run -a -s '-screen 0 1600x1000x24' bash -c 'openbox >/tmp/yarm-openbox.log 2>&1 & exec tests/run-local.sh "$@"' -- --nocapture
    xvfb-run -a bash -c 'openbox >/tmp/yarm-openbox.log 2>&1 & MATRIX_TEST_RESTART=1 exec tests/run-local.sh gui_tests::native_send_and_history --nocapture'
    curl -fsSL --retry 3 https://github.com/element-hq/matrix-authentication-service/releases/download/v1.30.0/mas-cli-x86_64-linux.tar.gz -o "$XDG_RUNTIME_DIR/mas.tar.gz"
    echo "8ed0ef94ce4fcfc494fd2401472699688f0678361bcf061847e4297239645905  $XDG_RUNTIME_DIR/mas.tar.gz" | sha256sum -c -
    tar xf "$XDG_RUNTIME_DIR/mas.tar.gz" -C "$XDG_RUNTIME_DIR"
    export MATRIX_TEST_MAS="$XDG_RUNTIME_DIR/mas-cli"
    export MATRIX_TEST_PG_BIN=/usr/lib/postgresql/17/bin
    binary=$(cargo test --locked --no-run --bin yarm --message-format=json | python3 -c 'import json,sys; print(next(m["executable"] for m in map(json.loads,sys.stdin) if m.get("executable") and m["profile"]["test"]))')
    uv run --isolated --with matrix-synapse --python 3.13 python tests/local_mas.py "$binary"
}

run_mutants_full() {
    mkdir -p artifacts/mutants-full
    cargo mutants --output artifacts/mutants-full --no-shuffle --colors never || true
    cp -R artifacts/mutants-full "$HOME/evidence/mutants-full"
    python3 - <<'PY' > "$HOME/evidence/mutants-score.md"
import json, pathlib
p = pathlib.Path("artifacts/mutants-full/outcomes.json")
if not p.exists():
    print("# Weekly Mutation Score\n\nNo outcomes.json generated.")
else:
    data = json.loads(p.read_text())
    caught = data.get("caught", 0)
    missed = data.get("missed", 0)
    timeout = data.get("timeout", 0)
    unviable = data.get("unviable", 0)
    tested = caught + missed + timeout
    score = (caught / tested * 100.0) if tested else 100.0
    print(f"# Weekly Mutation Score\n\n- **Score:** {score:.1f}% ({caught}/{tested} caught)\n- **Missed:** {missed}\n- **Timeout:** {timeout}\n- **Unviable:** {unviable}\n")
PY
    cat "$HOME/evidence/mutants-score.md"
}

case "$mode" in
    tier1) run_tier1 ;;
    ui) run_ui ;;
    tier2) run_tier2 ;;
    mutants) run_mutants_full ;;
    pr) run_tier1; run_ui ;;
    full) run_tier1; run_tier2 ;;
    *) echo "Unknown CI mode: $mode" >&2; exit 2 ;;
esac
