#!/usr/bin/env bash
# Executed as an unprivileged user in the Debian CI image.
set -euo pipefail
export PATH="$HOME/bin:$PATH"
mkdir -p "$HOME/bin"
packaging/ci/tools.sh "$HOME/bin"
packaging/ci/tools.sh "$HOME/bin" uv
make test
shellcheck install.sh packaging/*.sh packaging/ci/*.sh tests/*.sh
actionlint
cargo-deny --locked check advisories licenses
appstreamcli validate --no-net data/*.metainfo.xml
tests/install.sh
export XDG_RUNTIME_DIR
XDG_RUNTIME_DIR=$(mktemp -d)
trap 'rm -rf "$XDG_RUNTIME_DIR"' EXIT
# Xvfb plus a window manager supports focus/minimize on runners without a GPU.
mkdir -p "$HOME/evidence"
export MATRIX_TEST_SCREENSHOT="$HOME/evidence/chat.png"
export MATRIX_TEST_NARROW_SCREENSHOT="$HOME/evidence/narrow.png"
args=(gui_tests::native_send_and_history)
if [[ ${1:-pr} == full ]]; then args=(); fi
xvfb-run -a -s '-screen 0 1600x1000x24' bash -c 'openbox >/tmp/yarm-openbox.log 2>&1 & exec tests/run-local.sh "$@"' -- "${args[@]}" --nocapture
if [[ ${1:-pr} == full ]]; then
    xvfb-run -a bash -c 'openbox >/tmp/yarm-openbox.log 2>&1 & MATRIX_TEST_RESTART=1 exec tests/run-local.sh gui_tests::native_send_and_history --nocapture'
    curl -fsSL --retry 3 https://github.com/element-hq/matrix-authentication-service/releases/download/v1.30.0/mas-cli-x86_64-linux.tar.gz -o "$XDG_RUNTIME_DIR/mas.tar.gz"
    echo "8ed0ef94ce4fcfc494fd2401472699688f0678361bcf061847e4297239645905  $XDG_RUNTIME_DIR/mas.tar.gz" | sha256sum -c -
    tar xf "$XDG_RUNTIME_DIR/mas.tar.gz" -C "$XDG_RUNTIME_DIR"
    export MATRIX_TEST_MAS="$XDG_RUNTIME_DIR/mas-cli"
    export MATRIX_TEST_PG_BIN=/usr/lib/postgresql/17/bin
    binary=$(cargo test --locked --no-run --bin matrix-native-dev --message-format=json | python3 -c 'import json,sys; print(next(m["executable"] for m in map(json.loads,sys.stdin) if m.get("executable") and m["profile"]["test"]))')
    uv run --isolated --with matrix-synapse --python 3.13 python tests/local_mas.py "$binary"
fi
