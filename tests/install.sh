#!/usr/bin/env bash
# Exercise the real installer without writing to the user's prefix.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/empty-path"
for tool in bash dirname; do ln -s "$(command -v "$tool")" "$work/empty-path/$tool"; done
if PATH="$work/empty-path" ./install.sh --check >"$work/missing" 2>&1; then exit 1; fi
grep -Fq 'Missing build tool: rustc' "$work/missing"
prefix="$work/YARM test"
./install.sh --check --prefix "$prefix"
[[ ! -e $prefix ]]
for pass in 1 2; do
    ./install.sh --prefix "$prefix"
    app="$prefix/share/applications/org.example.MatrixNativeDev.desktop"
    desktop-file-validate "$app"
    grep -Fxq "Exec=\"$prefix/bin/matrix-native-dev\"" "$app"
    grep -Fxq "Exec=\"$prefix/bin/matrix-native-dev\" --gapplication-service" "$prefix/share/dbus-1/services/org.example.MatrixNativeDev.service"
    if ((pass == 1)); then sha256sum "$prefix/bin/matrix-native-dev" > "$work/installed.sha"; fi
done
mkdir "$work/tools"
cat > "$work/tools/cargo" <<'STUB'
#!/bin/sh
if [ "$1" = --version ]; then echo 'cargo 1.100.0'; else exit 1; fi
STUB
chmod +x "$work/tools/cargo"
if PATH="$work/tools:$PATH" ./install.sh --prefix "$prefix"; then exit 1; fi
sha256sum -c "$work/installed.sha"
if ./install.sh --prefix /proc/yarm-install-test; then exit 1; fi
