#!/usr/bin/env bash
# Runs inside a private graphical and D-Bus session.
set -euo pipefail
id=org.example.MatrixNativeDev
desktop=${1:-/usr/share/applications/$id.desktop}
desktop-file-validate "$desktop"
gio launch "$desktop"
gdbus wait --session --timeout=30 "$id"
for _ in {1..120}; do
    if gapplication list-actions "$id" | grep -Fx quit >/dev/null; then break; fi
    sleep .25
done
# Registering application actions can finish before the preferences store opens.
python3 - <<'PYTHON'
import sqlite3
import time
from pathlib import Path

db = Path.home() / ".local/share/matrix-native-dev/preferences.sqlite3"
for _ in range(120):
    if db.is_file():
        with sqlite3.connect(f"{db.as_uri()}?mode=ro", uri=True) as conn:
            if conn.execute("SELECT 1 FROM sqlite_master WHERE name='preferences'").fetchone():
                break
    time.sleep(0.25)
else:
    raise SystemExit("YARM did not initialize its preferences store")
PYTHON
if [[ ${CHECK_TRAY:-0} == 1 ]]; then
    marker=$(mktemp -d)
    python3 /ci/indicator.py "$marker/item" &
    host=$!
    trap 'kill "$host" 2>/dev/null || true; rm -rf "$marker"' EXIT
    python3 /ci/tray-test.py "$marker/item"
else
    gapplication action "$id" quit
fi
for _ in {1..120}; do
    if gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
        --method org.freedesktop.DBus.NameHasOwner "$id" | grep false >/dev/null; then exit 0; fi
    sleep .25
done
echo 'YARM kept running after quit' >&2
exit 1
