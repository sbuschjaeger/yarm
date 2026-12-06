#!/usr/bin/env bash
# Run in a qualified build image from a checked-out revision.
set -euo pipefail
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml","rb"))["package"]["version"])')
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ -z ${RELEASE_TAG:-} || $RELEASE_TAG == "v$version" ]]
out=$(realpath -m "${2:?artifact directory}")
mkdir -p "$out"
./install.sh --check
case $1 in
    debian13)
        [[ $(dpkg-parsechangelog -S Version) == "$version" ]]
        dpkg-buildpackage -us -uc -b
        pkg="../yarm_${version}_amd64.deb"
        lintian --fail-on error "$pkg"
        dpkg-deb --info "$pkg"
        cp "$pkg" "$out/yarm_${version}_debian13_amd64.deb"
        ;;
    fedora44)
        top=$(mktemp -d)
        trap 'rm -rf "$top"' EXIT
        mkdir -p "$top/SOURCES"
        git archive --prefix="yarm-$version/" -o "$top/SOURCES/yarm-$version.tar.gz" HEAD
        rpmbuild -bb --define "_topdir $top" --define "upstream_version $version" packaging/yarm.spec
        pkg=$(find "$top/RPMS" -name 'yarm-[0-9]*.x86_64.rpm')
        rpm -qip "$pkg"
        rpmlint "$pkg"
        cp "$pkg" "$out/"
        mkdir -p target/release
        (cd "$top" && rpm2cpio "$pkg" | cpio -id --quiet ./usr/bin/matrix-native-dev)
        cp "$top/usr/bin/matrix-native-dev" target/release/matrix-native-dev
        ;;
    *) exit 2 ;;
esac

migration=$(dirname "$out")/migration
mkdir -p "$migration"
stage=$(mktemp -d)
make install-files PREFIX=/home/tester/.local DESTDIR="$stage"
tar cf "$migration/source-install.tar" -C "$stage/home/tester" .local
rm -rf "$stage"
