#!/bin/sh
# Run via dbus-run-session under tests/local_synapse.py's temporary XDG root.
set -eu
: "${MATRIX_TEST_PORT:?disposable Synapse fixture required}"
case "$XDG_DATA_HOME" in /tmp/*) ;; *) exit 2 ;; esac
mkdir -p "$XDG_DATA_HOME"
export XDG_RUNTIME_DIR="$XDG_DATA_HOME/runtime"
mkdir -m 700 -p "$XDG_RUNTIME_DIR"
control="$XDG_RUNTIME_DIR/keyring"
mkdir -m 700 -p "$control"
printf 'disposable-test' | gnome-keyring-daemon --unlock --components=secrets --control-directory="$control" >/dev/null
export GNOTIFICATION_BACKEND=gtk
exec "$@"
