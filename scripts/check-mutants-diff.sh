#!/usr/bin/env bash
# Run diff-scoped cargo-mutants against the base branch (or uncommitted diff locally).
# Fails on any surviving mutant in changed code.
set -euo pipefail

base=${1:-}
if [[ -z "$base" ]]; then
    if git rev-parse --verify --quiet origin/main >/dev/null 2>&1; then
        base=origin/main
    elif git rev-parse --verify --quiet main >/dev/null 2>&1; then
        base=main
    else
        base=HEAD
    fi
fi

diff_file=$(mktemp)
trap 'rm -f "$diff_file"' EXIT

# Combine committed branch diff against base with any local uncommitted edits.
if [[ "$base" != "HEAD" ]] && [[ "$(git rev-parse HEAD)" != "$(git rev-parse "$base")" ]]; then
    git diff "$base...HEAD" > "$diff_file"
fi
git diff HEAD >> "$diff_file"

if [[ ! -s "$diff_file" ]]; then
    echo "No Rust diff against $base; skipping diff-scoped mutation test."
    exit 0
fi

# Check whether any non-test Rust file under src/ is touched by the diff.
if ! grep -Eq '^\+\+\+ b/src/.*\.rs$' "$diff_file"; then
    echo "No src/*.rs changes in diff against $base; skipping diff-scoped mutation test."
    exit 0
fi

mkdir -p artifacts/mutants
cargo mutants \
    --in-diff "$diff_file" \
    --in-place \
    --output artifacts/mutants \
    --timeout 120 \
    --no-shuffle \
    --colors never
