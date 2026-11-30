#!/bin/bash
# Build and run the ignored interoperability tests inside an isolated session.
set -euo pipefail
profile=()
if [[ ${MATRIX_TEST_RELEASE:-0} == 1 ]]; then profile=(--release); fi
test_bin=$(cargo test "${profile[@]}" --locked --no-run --bin matrix-native-dev --message-format=json |
    python3 -c 'import sys,json; print(next(a["executable"] for a in map(json.loads,sys.stdin) if a.get("executable") and a["profile"]["test"]))')
uv run --isolated --with matrix-synapse --python 3.13 python tests/local_synapse.py \
    "$(command -v dbus-run-session)" -- tests/isolated-keyring.sh "$test_bin" \
    --ignored --test-threads=1 "$@"
