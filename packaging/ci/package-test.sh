#!/usr/bin/env bash
# A fresh distro image receives only the candidate, optional predecessor and test helpers.
set -euo pipefail
target=${1:?distribution}
id=org.example.MatrixNativeDev
shopt -s nullglob
case $target in
debian13)
    pkg=(/artifacts/*.deb); old=(/previous/*.deb)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y --no-install-recommends dbus-daemon xvfb xauth desktop-file-utils appstream python3
    install_pkg() { apt-get install -y --no-install-recommends "$1"; }
    remove_pkg() { apt-get remove -y yarm; }
    ;;
fedora44)
    pkg=(/artifacts/*.rpm); old=(/previous/*.rpm)
    dnf install -y dbus-daemon xorg-x11-server-Xvfb xorg-x11-xauth desktop-file-utils libappstream-glib appstream python3 shadow-utils
    install_pkg() { dnf install -y --setopt=install_weak_deps=False "$1"; }
    remove_pkg() { dnf remove -y yarm; }
    ;;
*) exit 2 ;;
esac
[[ ${#pkg[@]} == 1 && ${#old[@]} -le 1 ]]
useradd -m tester
home=/home/tester
export ATSPI_DBUS_IMPLEMENTATION=dbus-daemon GSK_RENDERER=cairo
XDG_RUNTIME_DIR=/run/user/$(id -u tester)
export XDG_RUNTIME_DIR
install -d -m 700 -o tester -g tester "$XDG_RUNTIME_DIR"
launch() {
    runuser -u tester -- env HOME="$home" GDK_BACKEND=x11 xvfb-run -a dbus-run-session -- /ci/desktop-smoke.sh "$@"
}
if ((${#old[@]})); then
    install_pkg "${old[0]}"
    launch
else
    # Stage the user-prefix migration fixture with the same Makefile as the source installer.
    tar xf /migration/source-install.tar -C "$home"
    chown -R tester:tester "$home/.local"
    # The source install needs the same shared libraries as the candidate.
    install_pkg "${pkg[0]}"
    launch "$home/.local/share/applications/$id.desktop"
    test -f "$home/.local/share/applications/$id.desktop"
    mv "$home/.local/share/applications/$id.desktop" "$home/source.desktop.saved"
    mv "$home/.local/share/dbus-1/services/$id.service" "$home/source.service.saved"
fi
db="$home/.local/share/matrix-native-dev/preferences.sqlite3"
runuser -u tester -- python3 - "$db" <<'PY'
import json, sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    db.execute("INSERT OR REPLACE INTO preferences(key,value) VALUES (?,?)",
               ("sidebar", json.dumps(dict(groups=[dict(name="Upgrade fixture", collapsed=True)], placements={}, sort=0))))
PY
install_pkg "${pkg[0]}"
appstreamcli validate --no-net "/usr/share/metainfo/$id.metainfo.xml"
test -s "/usr/share/icons/hicolor/scalable/apps/$id.svg"
if ldd /usr/bin/matrix-native-dev | grep 'not found' >/dev/null; then exit 1; fi
launch
case $target in
    debian13) apt-get install -y --no-install-recommends python3-gi gir1.2-atspi-2.0 at-spi2-core gir1.2-gtk-3.0 gir1.2-ayatanaappindicator3-0.1 ;;
    fedora44) dnf install -y python3-gobject at-spi2-core gtk3 libayatana-appindicator-gtk3 ;;
esac
CHECK_TRAY=1 GTK_A11Y=atspi launch
remove_pkg
test ! -e /usr/bin/matrix-native-dev
for path in "applications/$id.desktop" "dbus-1/services/$id.service" "metainfo/$id.metainfo.xml" "icons/hicolor/scalable/apps/$id.svg" "icons/hicolor/256x256/apps/$id.png" "licenses/$id/LICENSE"; do
    test ! -e "/usr/share/$path"
done
python3 - "$db" <<'PY'
import json, sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    layout = json.loads(db.execute("SELECT value FROM preferences WHERE key='sidebar'").fetchone()[0])
assert layout["groups"][0]["name"] == "Upgrade fixture"
PY
