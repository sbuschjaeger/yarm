#!/usr/bin/env bash
set -euo pipefail
dir=${1:?output directory}
pattern=${2:?asset pattern}
mkdir -p "$dir"
# Find the newest stable release containing an asset for this distro.
# shellcheck disable=SC2016 # $tag is a jq variable.
gh api --paginate "repos/$GITHUB_REPOSITORY/releases" --jq '.[] | select(.draft == false and .prerelease == false) | .tag_name as $tag | .assets[] | [$tag,.name] | @tsv' > "$dir/releases.tsv"
while IFS=$'\t' read -r tag name; do
    # shellcheck disable=SC2053 # Match the architecture-specific asset glob.
    if [[ $name == $pattern && $tag != "${RELEASE_TAG:-}" ]]; then
        gh release download "$tag" --repo "$GITHUB_REPOSITORY" --pattern "$name" --dir "$dir"
        break
    fi
done < "$dir/releases.tsv"
