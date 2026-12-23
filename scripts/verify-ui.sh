#!/usr/bin/env bash
# Deterministic GTK4 UI verification runner for YARM.
#
# Builds the test binary, launches a pinned headless display (Wayland Mutter or
# Xvfb+Openbox) with deterministic CPU rendering (GSK_RENDERER=cairo), runs the
# UI layout snapshot flow (and optionally the full disposable-Synapse flow),
# saves screenshots/logs/diffs to artifacts/ui/, and compares against
# tests/ui-baselines/.
#
# Usage:
#   scripts/verify-ui.sh                     # deterministic offline GTK4 layout & screenshot gate
#   scripts/verify-ui.sh --update-baselines  # intentionally refresh tests/ui-baselines/
#   scripts/verify-ui.sh --full              # also run full disposable-Synapse E2E GUI flow
set -euo pipefail

cd "$(dirname "$0")/.."

update_baselines=false
run_full=false
while (($#)); do
    case $1 in
        --update-baselines) update_baselines=true ;;
        --full) run_full=true ;;
        -h|--help)
            echo "Usage: scripts/verify-ui.sh [--update-baselines] [--full]"
            exit 0
            ;;
        *)
            echo "Unknown argument: $1" >&2
            exit 2
            ;;
    esac
    shift
done

rm -rf artifacts/ui
mkdir -p artifacts/ui/screenshots artifacts/ui/diffs

# Pin deterministic rendering environment.
export GSK_RENDERER=cairo
export ADW_DEBUG_COLOR_SCHEME=prefer-light
export GTK_A11Y=none
export LC_ALL=C.UTF-8
export TZ=UTC

# Build the test binary once with --locked.
test_bin=$(cargo test --locked --no-run --bin yarm --message-format=json |
    python3 -c 'import sys,json; print([a["executable"] for a in map(json.loads,sys.stdin) if a.get("executable") and a["profile"]["test"]][0])')

export YARM_UI_ARTIFACTS_DIR="$PWD/artifacts/ui/screenshots"

run_in_headless_display() {
    local xdg_tmp
    xdg_tmp=$(mktemp -d)
    trap 'rm -rf "$xdg_tmp"' RETURN
    export XDG_RUNTIME_DIR="$xdg_tmp"
    export XDG_CONFIG_HOME="$xdg_tmp/config"
    export XDG_DATA_HOME="$xdg_tmp/data"
    export XDG_CACHE_HOME="$xdg_tmp/cache"
    mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"

    if command -v xvfb-run >/dev/null 2>&1 && command -v openbox >/dev/null 2>&1; then
        GDK_BACKEND=x11 xvfb-run -a -s '-screen 0 1600x1000x24' \
            dbus-run-session -- bash -c 'openbox >/tmp/yarm-ui-openbox.log 2>&1 & sleep 0.2; exec "$@"' -- "$@"
    elif command -v mutter >/dev/null 2>&1; then
        dbus-run-session -- mutter --wayland --headless --no-x11 --virtual-monitor 1600x1000 -- \
            env GDK_BACKEND=wayland "$@"
    else
        echo "ERROR: Neither xvfb-run+openbox nor mutter is installed for headless GTK4 rendering." >&2
        exit 1
    fi
}

echo "Running deterministic GTK4 UI layout & screenshot test..."
run_in_headless_display "$test_bin" --ignored --test-threads=1 gui_tests::native_send_and_history --nocapture \
    2>&1 | tee artifacts/ui/run.log

compare_args=(
    --baselines tests/ui-baselines
    --actual artifacts/ui/screenshots
    --diffs artifacts/ui/diffs
    --report artifacts/ui/report.md
)
if $update_baselines; then
    compare_args+=(--update)
fi

if python3 -c "import PIL" 2>/dev/null; then
    python3 scripts/compare_screenshots.py "${compare_args[@]}"
else
    uv run --isolated --with pillow --python 3.13 python scripts/compare_screenshots.py "${compare_args[@]}"
fi

if $run_full; then
    echo "Running full disposable-Synapse end-to-end GUI flow..."
    unset YARM_UI_ARTIFACTS_DIR
    export MATRIX_TEST_SCREENSHOT="$PWD/artifacts/ui/screenshots/e2e-chat-light.png"
    export MATRIX_TEST_DARK_SCREENSHOT="$PWD/artifacts/ui/screenshots/e2e-chat-dark.png"
    export MATRIX_TEST_NARROW_SCREENSHOT="$PWD/artifacts/ui/screenshots/e2e-chat-narrow.png"
    export MATRIX_TEST_OVERLAY_SCREENSHOT="$PWD/artifacts/ui/screenshots/e2e-search-overlay.png"
    MATRIX_TEST_HEADLESS=1 tests/run-local.sh gui_tests::native_send_and_history --nocapture \
        2>&1 | tee -a artifacts/ui/run.log
fi
