#!/usr/bin/env bash
set -euo pipefail
dir="$(cd "$(dirname "$0")" && pwd)"
python3 "$dir/test_ratchets.py"
python3 "$dir/check_ratchets.py"
python3 "$dir/check-clippy-strict.py" "$@"
