#!/usr/bin/env bash
# Install only inside disposable build or test images.
set -euo pipefail
case $1 in
    debian-build|debian-test)
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -qq
        packages=(build-essential cmake perl pkgconf libsqlite3-dev libglib2.0-dev libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libspelling-1-dev git ca-certificates curl python3 debhelper lintian)
        if [[ $1 == debian-test ]]; then
            packages+=(desktop-file-utils appstream clang mutter dbus-daemon gnome-keyring libsecret-tools python3-gi python3-pil gir1.2-gtk-4.0 postgresql xdg-utils openssl hunspell-en-us libgl1-mesa-dri xvfb xauth openbox)
        fi
        apt-get install -y --no-install-recommends "${packages[@]}"
        ;;
    fedora-build)
        dnf install -y gcc-c++ make cmake perl sqlite-devel pkgconf-pkg-config glib2-devel gtk4-devel libadwaita-devel gtksourceview5-devel libspelling-devel rpm-build rpmlint git-core python3 cargo-rpm-macros
        ;;
    *) exit 2 ;;
esac
