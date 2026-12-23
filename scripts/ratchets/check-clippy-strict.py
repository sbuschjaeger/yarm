#!/usr/bin/env python3
"""Strict Clippy ratchet + diff-scoped zero-tolerance gate.

Runs `cargo clippy --locked --bins --examples --all-features --message-format=json`
with pedantic + unwrap_used + expect_used + panic warnings enabled, and enforces:
  1. Total unique non-test diagnostics <= scripts/ratchets/baselines/clippy_strict_nontest.txt
  2. Zero strict diagnostics on any line added or modified in the current git diff
     (against --base, or unstaged/staged working tree changes when on the base branch).
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import subprocess
import sys
from collections import Counter

ROOT = pathlib.Path(__file__).resolve().parents[2]
BASELINE_FILE = pathlib.Path(__file__).resolve().parent / "baselines" / "clippy_strict_nontest.txt"

STRICT_FLAGS = [
    "-W", "unsafe-code",
    "-W", "clippy::pedantic",
    "-W", "clippy::unwrap-used",
    "-W", "clippy::expect-used",
    "-W", "clippy::panic",
    "-W", "clippy::todo",
    "-W", "clippy::unimplemented",
    "-W", "clippy::dbg-macro",
    "-W", "clippy::allow-attributes-without-reason",
    "-W", "clippy::undocumented-unsafe-blocks",
]

# Keep diagnostics scoped to non-test files only.
TEST_FILES = {
    "src/gui_tests.rs",
    "src/gui_tests/attachments.rs",
    "src/backend/tests.rs",
    "src/snapshot_tests.rs",
    "src/property_tests.rs",
}


def changed_lines_from_git(base: str | None) -> dict[str, set[int]]:
    """Return map of repo-relative path -> set of 1-based added/modified line numbers."""
    diffs: list[str] = []
    if base:
        proc = subprocess.run(
            ["git", "diff", "--unified=0", f"{base}...HEAD"],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode == 0 and proc.stdout:
            diffs.append(proc.stdout)
    # Also include any uncommitted working-tree changes so local verification catches them immediately.
    for extra in (["git", "diff", "--unified=0"], ["git", "diff", "--cached", "--unified=0"]):
        proc = subprocess.run(extra, cwd=ROOT, capture_output=True, text=True, check=False)
        if proc.returncode == 0 and proc.stdout:
            diffs.append(proc.stdout)

    changed: dict[str, set[int]] = {}
    cur_file: str | None = None
    hunk_re = re.compile(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@")
    for diff in diffs:
        for line in diff.splitlines():
            if line.startswith("+++ b/"):
                cur_file = line[6:]
            elif line.startswith("+++ /dev/null"):
                cur_file = None
            elif cur_file and line.startswith("@@ "):
                m = hunk_re.match(line)
                if m:
                    start = int(m.group(1))
                    count = int(m.group(2)) if m.group(2) is not None else 1
                    if count > 0:
                        changed.setdefault(cur_file, set()).update(range(start, start + count))

    # Also treat untracked Rust files under src/ as newly added lines.
    untracked = subprocess.run(
        ["git", "ls-files", "--others", "--exclude-standard", "--", "src/*.rs", "src/**/*.rs"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if untracked.returncode == 0:
        for rel in untracked.stdout.splitlines():
            p = ROOT / rel
            if p.is_file():
                line_count = len(p.read_text(encoding="utf-8").splitlines())
                changed.setdefault(rel, set()).update(range(1, line_count + 1))
    return changed


def detect_base_ref() -> str | None:
    for ref in ("origin/main", "main"):
        proc = subprocess.run(
            ["git", "rev-parse", "--verify", "--quiet", ref],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode == 0:
            return ref
    return None


def main() -> int:
    parser = argparse.ArgumentParser(description="Check strict Clippy ratchet and diff.")
    parser.add_argument("--base", default=None, help="Git base ref for diff-scoped strict check.")
    args = parser.parse_args()

    cmd = [
        "cargo",
        "clippy",
        "--locked",
        "--lib",
        "--bins",
        "--examples",
        "--all-features",
        "--message-format=json",
        "--",
        *STRICT_FLAGS,
    ]
    proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        print(proc.stderr, file=sys.stderr)
        print("Strict Clippy failed to compile.", file=sys.stderr)
        return proc.returncode

    seen: set[tuple[str, str, int, int, str]] = set()
    diagnostics: list[tuple[str, str, int, int, str]] = []
    by_code: Counter[str] = Counter()

    for line in proc.stdout.splitlines():
        if not line.strip():
            continue
        try:
            obj = json.loads(line)
        except json.JSONDecodeError:
            continue
        if obj.get("reason") != "compiler-message":
            continue
        msg = obj["message"]
        if msg.get("level") not in ("warning", "error"):
            continue
        code = (msg.get("code") or {}).get("code")
        if not code:
            continue
        spans = msg.get("spans") or []
        primary = next((s for s in spans if s.get("is_primary")), spans[0] if spans else {})
        fname = primary.get("file_name", "")
        if not fname or fname in TEST_FILES:
            continue
        line_start = int(primary.get("line_start") or 0)
        col_start = int(primary.get("column_start") or 0)
        text = msg.get("message", "")
        key = (code, fname, line_start, col_start, text)
        if key in seen:
            continue
        seen.add(key)
        diagnostics.append(key)
        by_code[code] += 1

    baseline = int(BASELINE_FILE.read_text(encoding="utf-8").strip())
    current = len(diagnostics)
    base_ref = args.base if args.base is not None else detect_base_ref()
    changed = changed_lines_from_git(base_ref)

    diff_hits = [
        d for d in diagnostics if d[1] in changed and d[2] in changed[d[1]]
    ]

    status = "PASS" if (current <= baseline and not diff_hits) else "FAIL"
    print(f"| `clippy_strict_nontest` | {current} | {baseline} | {status} (diff hits: {len(diff_hits)}) |")

    failed = False
    if current > baseline:
        failed = True
        print(
            f"\nFAIL: Strict Clippy non-test warnings rose from {baseline} to {current} (+{current - baseline}).",
            file=sys.stderr,
        )
        for code, cnt in by_code.most_common(15):
            print(f"  {cnt:4d}  {code}", file=sys.stderr)
    elif current < baseline:
        print(
            f"  -> Notice: `clippy_strict_nontest` improved ({current} < {baseline}); consider lowering {BASELINE_FILE.relative_to(ROOT)}",
            file=sys.stderr,
        )

    if diff_hits:
        failed = True
        print("\nFAIL: Strict Clippy violations on added/modified lines:", file=sys.stderr)
        for code, fname, line_start, col_start, text in sorted(diff_hits):
            print(f"  {fname}:{line_start}:{col_start} [{code}] {text}", file=sys.stderr)

    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
