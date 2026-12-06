#!/bin/bash
# Build the development bundle against the GNOME runtime. Run from the repository root.
set -euo pipefail
out=${1:-target/matrix-native-dev.flatpak}
mkdir -p "$(dirname "$out")"
out=$(realpath -m "$out")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
source_dir="$work/source"
mkdir -p "$source_dir/.cargo"
cp -R Cargo.toml Cargo.lock build.rs LICENSE icon.svg Makefile src examples data "$source_dir/"
cargo vendor --locked "$source_dir/vendor" > "$source_dir/.cargo/config.toml"
# Cargo emits the host's absolute vendor path; the SDK sees a fixed mount point.
sed -i 's|^directory = .*|directory = "/run/build/source/vendor"|' "$source_dir/.cargo/config.toml"
archive=libspelling-0.4.11.tar.xz
curl -fsSL "https://download.gnome.org/sources/libspelling/0.4/$archive" -o "$source_dir/$archive"
(cd "$source_dir" && echo "52e53ec3fba0f604cfd0931e26af7f7241a0d4f0208dd5574f43b3589f6d28b2  $archive" | sha256sum -c - && tar xf "$archive")
id=org.example.MatrixNativeDev
flatpak build-init --sdk-extension=org.freedesktop.Sdk.Extension.rust-stable "$work/app" "$id" org.gnome.Sdk org.gnome.Platform 50
cache=$(realpath -m target/flatpak-cargo)
mkdir -p "$cache"
mkdir -p "$source_dir/target"
flatpak build --bind-mount="/run/build/source=$source_dir" --bind-mount="/run/build/source/target=$cache" --build-dir=/run/build/source "$work/app" bash -ec '
    export PATH="/usr/lib/sdk/rust-stable/bin:$PATH"
    export CARGO_BUILD_JOBS=3
    export CARGO_HOME=/run/build/source/cargo-home
    meson setup libspelling-build libspelling-0.4.11 --prefix=/app --libdir=lib -Ddocs=false
    meson install -C libspelling-build
    make install PREFIX=/app
'
flatpak build-finish --command=matrix-native-dev --share=network --share=ipc --socket=wayland --socket=fallback-x11 --talk-name=org.freedesktop.secrets "$work/app"
flatpak build-export "$work/repo" "$work/app"
flatpak build-bundle "$work/repo" "$out" "$id"
