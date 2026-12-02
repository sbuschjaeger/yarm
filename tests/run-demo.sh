#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
# The private test bus has no desktop settings portal. Carry over the user's scheme.
if [[ -z "${ADW_DEBUG_COLOR_SCHEME:-}" ]] && command -v gsettings >/dev/null; then
    case "$(gsettings get org.gnome.desktop.interface color-scheme)" in
        "'prefer-dark'") export ADW_DEBUG_COLOR_SCHEME=prefer-dark ;;
        "'prefer-light'") export ADW_DEBUG_COLOR_SCHEME=prefer-light ;;
    esac
fi
cargo build --locked
exec uv run --isolated --with matrix-synapse --with pillow --python 3.13 python tests/local_synapse.py \
    --demo "$(command -v dbus-run-session)" -- tests/isolated-keyring.sh "$PWD/target/debug/matrix-native-dev"
