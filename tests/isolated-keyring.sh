#!/bin/sh
# Run via dbus-run-session under tests/local_synapse.py's temporary XDG root.
set -eu
: "${MATRIX_TEST_PORT:?disposable Synapse fixture required}"
case "$XDG_DATA_HOME" in /tmp/*) ;; *) exit 2 ;; esac
mkdir -p "$XDG_DATA_HOME"
case "${WAYLAND_DISPLAY:-}" in
    ""|/*) ;;
    *) export WAYLAND_DISPLAY="$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ;;
esac
export XDG_RUNTIME_DIR="$XDG_DATA_HOME/runtime"
install -d -m 700 "$XDG_RUNTIME_DIR"
control="$XDG_RUNTIME_DIR/keyring"
install -d -m 700 "$control"
printf 'disposable-test' | gnome-keyring-daemon --unlock --components=secrets --control-directory="$control" >/dev/null
export GNOTIFICATION_BACKEND=gtk
if [ -n "${MATRIX_TEST_A11Y:-}" ]; then
    export AT_SPI_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"
    export GTK_A11Y=atspi
    /usr/lib/at-spi2-registryd &
    gdbus wait --session --timeout=10 org.a11y.atspi.Registry
fi
if [ -n "${MATRIX_TEST_PORTAL_DENIAL:-}" ]; then
    /usr/bin/python3 tests/deny-background.py &
    portal_pid=$!
    trap 'kill "$portal_pid" 2>/dev/null || true' EXIT
    gdbus wait --session --timeout=10 org.freedesktop.portal.Desktop
    "$@"
elif [ -n "${MATRIX_TEST_RESTART:-}" ]; then
    "$@"
    MATRIX_TEST_REOPEN=1 "$1" --ignored --test-threads=1 gui_tests::native_send_and_history --nocapture
else
    exec "$@"
fi
