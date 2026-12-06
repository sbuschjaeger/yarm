#!/usr/bin/env bash
set -euo pipefail
prefix=${HOME}/.local
check=false
while (($#)); do
    case $1 in
        --check) check=true ;;
        --prefix) [[ $# -ge 2 && -n $2 ]] || { echo "Missing --prefix path" >&2; exit 2; }; prefix=$2; shift ;;
        -h|--help) echo "Usage: ./install.sh [--check] [--prefix /absolute/path]"; exit ;;
        *) echo "Unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done
# Prefixes are embedded in desktop, D-Bus and make syntax.
[[ $prefix =~ ^/[a-zA-Z0-9._/\ -]+$ ]] || { echo "Use an absolute prefix containing letters, digits, spaces, dots, slashes, dashes or underscores" >&2; exit 2; }
cd -- "$(dirname -- "$0")"
[[ -f Cargo.lock && -f Makefile ]] || { echo "Run install.sh from the YARM source checkout or extracted source archive" >&2; exit 1; }
missing=0
for tool in rustc cargo make cc c++ cmake perl pkg-config glib-compile-resources; do
    command -v "$tool" >/dev/null || { echo "Missing build tool: $tool" >&2; missing=1; }
done
for tool in rustc cargo; do
    if command -v "$tool" >/dev/null; then
        read -r _ version _ <<< "$("$tool" --version)"
        if [[ $(printf '%s\n' 1.96.0 "$version" | sort -V | head -1) != 1.96.0 ]]; then
            echo "$tool 1.96.0 or newer required (found $version)" >&2; missing=1
        fi
    fi
done
if command -v pkg-config >/dev/null; then
    for requirement in 'gtk4 >= 4.12' 'libadwaita-1 >= 1.4' 'gtksourceview-5 >= 5' 'libspelling-1 >= 0.1' sqlite3; do
        pkg-config --exists "$requirement" || { echo "Missing development library: $requirement" >&2; missing=1; }
    done
fi
printf 'Install prefix: %s\n' "$prefix"
if command -v secret-tool >/dev/null; then
    echo 'Remembered sessions: secret-tool found; a running Secret Service is required.'
else
    echo 'Remembered sessions: install secret-tool and enable a Secret Service.'
fi
if /usr/bin/python3 -c 'import gi; gi.require_version("Gtk","3.0"); gi.require_version("AyatanaAppIndicator3","0.1")' 2>/dev/null; then
    echo 'Tray: indicator libraries found; the desktop must provide a StatusNotifier host.'
else
    echo 'Tray: install Python GObject and the GTK3 and AyatanaAppIndicator3 typelibs.'
fi
if command -v enchant-lsmod-2 >/dev/null && dictionaries=$(enchant-lsmod-2 -list-dicts 2>/dev/null) && [[ -n $dictionaries ]]; then
    echo 'Spelling: installed dictionaries detected.'
else
    echo 'Spelling: install a dictionary for your language if suggestions are unavailable.'
fi
if ((missing)); then
    echo 'Debian 13: build-essential cmake perl pkgconf libsqlite3-dev libglib2.0-dev libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libspelling-1-dev' >&2
    echo 'Fedora 44: gcc-c++ make cmake perl pkgconf-pkg-config sqlite-devel glib2-devel gtk4-devel libadwaita-devel gtksourceview5-devel libspelling-devel' >&2
    exit 1
fi
$check && exit 0
parent=$prefix
while [[ ! -e $parent ]]; do parent=$(dirname -- "$parent"); done
[[ -d $parent && -w $parent ]] || { echo "Prefix is not writable: $prefix" >&2; exit 1; }
make install PREFIX="$prefix"
printf 'Installed %s/bin/matrix-native-dev\nLauncher: %s/share/applications/org.example.MatrixNativeDev.desktop\n' "$prefix" "$prefix"
