#!/usr/bin/env bash
# Fetch pinned standalone CI tools into a caller-owned directory.
set -euo pipefail
dest=${1:?destination}
mkdir -p "$dest"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fetch() {
    local url=$1 digest=$2 name=$3
    curl -fsSL --retry 3 "$url" -o "$work/archive"
    echo "$digest  $work/archive" | sha256sum -c -
    local entry
    entry=$(tar tf "$work/archive" | grep -E "(^|/)$name$")
    tar xOf "$work/archive" "$entry" > "$dest/$name"
    chmod +x "$dest/$name"
}
case ${2:-lint} in
lint)
    fetch https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_linux_amd64.tar.gz 8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8 actionlint
    fetch https://github.com/koalaman/shellcheck/releases/download/v0.12.0/shellcheck-v0.12.0.linux.x86_64.tar.xz 28827970d4166f58329182a0593f506ea54b40e34f18414ff43392baff9dc754 shellcheck
    fetch https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-x86_64-unknown-linux-musl.tar.gz f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c cargo-deny
    ;;
verify)
    fetch https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-0.9.154/cargo-nextest-0.9.154-x86_64-unknown-linux-musl.tar.gz 20e8811cceb5e48aadaec635b5f8429933d358ab701891f2eebb31a8e1c080a1 cargo-nextest
    fetch https://github.com/sourcefrog/cargo-mutants/releases/download/v27.1.0/cargo-mutants-x86_64-unknown-linux-gnu.tar.gz dfe6dc37d0342c891d2829b5a695aa57c2d0edecef7e7d0399a30cc6e206411e cargo-mutants
    fetch https://github.com/mitsuhiko/insta/releases/download/1.49.0/cargo-insta-x86_64-unknown-linux-musl.tar.xz cc64ead688107cdf2577101e26b6323795c9850456b9c62846bab30ff6db23d8 cargo-insta
    fetch https://github.com/casey/just/releases/download/1.59.0/just-1.59.0-x86_64-unknown-linux-musl.tar.gz 409044617b6f06517c1035e55ca38c8c856ff8b650e41bc2aa1ef82d5903a23e just
    ;;
uv)
    fetch https://github.com/astral-sh/uv/releases/download/0.9.18/uv-x86_64-unknown-linux-gnu.tar.gz c2def3db178ade63933fa15ffc96e882c196ce53e06173dcee05b36c5f6f68f5 uv
    ;;
*) exit 2 ;;
esac
