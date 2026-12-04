#!/bin/bash
# Build and run the ignored interoperability tests inside an isolated session.
set -euo pipefail
if [[ ${MATRIX_TEST_HEADLESS:-0} == 1 ]]; then
    unset MATRIX_TEST_HEADLESS
    exec dbus-run-session -- bash -c '
        export MATRIX_TEST_COMPOSITOR_BUS="$DBUS_SESSION_BUS_ADDRESS"
        exec mutter --wayland --headless --no-x11 --virtual-monitor 1600x1000 -- \
            env GDK_BACKEND=wayland /usr/bin/python3 tests/compositor.py with-seat tests/run-local.sh "$@"
    ' -- "$@"
fi
profile=()
if [[ ${MATRIX_TEST_RELEASE:-0} == 1 ]]; then profile=(--release); fi
test_bin=$(cargo test "${profile[@]}" --locked --no-run --bin matrix-native-dev --message-format=json |
    python3 -c 'import sys,json; print([a["executable"] for a in map(json.loads,sys.stdin) if a.get("executable") and a["profile"]["test"]][0])')
uv run --isolated --with matrix-synapse --python 3.13 python tests/local_synapse.py \
    "$(command -v dbus-run-session)" -- tests/isolated-keyring.sh "$test_bin" \
    --ignored --test-threads=1 "$@"
