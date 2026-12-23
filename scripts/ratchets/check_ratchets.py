#!/usr/bin/env python3
"""Unified ratchet checker for YARM.

Checks a named metric against its committed baseline in
scripts/ratchets/baselines/<metric>.txt. Fails if current > baseline.
Lowering the baseline is allowed; raising it is forbidden.
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

from rust_lexer import (
    find_cfg_test_files,
    iter_all_repo_rust_files,
    iter_production_rust_files,
    scan_file,
)

ROOT = pathlib.Path(__file__).resolve().parents[2]
BASELINES_DIR = pathlib.Path(__file__).resolve().parent / "baselines"

PATTERNS = {
    "unwrap_expect_panic": [
        re.compile(r"\.unwrap\s*\("),
        re.compile(r"\.expect\s*\("),
        re.compile(r"\bpanic!\s*[\(\[\{]"),
    ],
    "ignored_tests": [
        re.compile(r"#\[ignore(?:\s*=|\s*\(|\s*\])"),
    ],
    "allow_attributes": [
        re.compile(r"#!?\[allow\s*\("),
    ],
    "unsafe_blocks": [
        re.compile(r"\bunsafe\b"),
    ],
}


def collect_hits(metric: str, root: pathlib.Path = ROOT) -> list[tuple[str, int, str]]:
    """Return sorted list of (rel_path, lineno, raw_line) occurrences for `metric`."""
    if metric not in PATTERNS:
        raise ValueError(f"Unknown ratchet metric: {metric}")

    cfg_test_files = find_cfg_test_files(root)
    if metric == "unwrap_expect_panic":
        files = iter_production_rust_files(root)
        exclude_tests = True
    elif metric == "allow_attributes":
        files = iter_production_rust_files(root)
        exclude_tests = False
    else:
        files = iter_all_repo_rust_files(root)
        exclude_tests = False

    hits: list[tuple[str, int, str]] = []
    for path in files:
        rel = path.relative_to(root).as_posix()
        for info in scan_file(path, cfg_test_files):
            if exclude_tests and info.is_test:
                continue
            for pat in PATTERNS[metric]:
                for _ in pat.finditer(info.code):
                    hits.append((rel, info.lineno, info.raw.strip()))
    return hits


def check_metric(metric: str, root: pathlib.Path = ROOT, verbose: bool = False) -> tuple[bool, int, int, list[tuple[str, int, str]]]:
    baseline_file = BASELINES_DIR / f"{metric}.txt"
    baseline = int(baseline_file.read_text(encoding="utf-8").strip())
    hits = collect_hits(metric, root)
    current = len(hits)
    ok = current <= baseline
    if verbose or not ok:
        status = "OK" if ok else "FAIL"
        print(f"[{status}] {metric}: current={current}, baseline={baseline}")
        if not ok:
            print(f"  Ratchet exceeded by +{current - baseline}. Occurrences:")
            for rel, lineno, raw in hits:
                print(f"    {rel}:{lineno}: {raw}")
        elif current < baseline:
            print(f"  Tip: count dropped from {baseline} to {current}; you may lower {baseline_file.relative_to(root)}")
    return ok, current, baseline, hits


def main() -> int:
    parser = argparse.ArgumentParser(description="Check static code ratchets.")
    parser.add_argument(
        "metrics",
        nargs="*",
        default=list(PATTERNS.keys()),
        choices=list(PATTERNS.keys()),
        help="Ratchet metrics to check (defaults to all).",
    )
    parser.add_argument("--verbose", "-v", action="store_true")
    args = parser.parse_args()

    all_ok = True
    print("| Ratchet | Current | Baseline | Status |")
    print("| --- | ---: | ---: | --- |")
    details: list[tuple[str, list[tuple[str, int, str]]]] = []
    for metric in args.metrics:
        ok, current, baseline, hits = check_metric(metric, verbose=False)
        status = "PASS" if ok else f"FAIL (+{current - baseline})"
        print(f"| `{metric}` | {current} | {baseline} | {status} |")
        if not ok:
            all_ok = False
            details.append((metric, hits))
        elif current < baseline:
            print(
                f"  -> Notice: `{metric}` improved ({current} < {baseline}); consider lowering scripts/ratchets/baselines/{metric}.txt",
                file=sys.stderr,
            )

    if details:
        print("\nRatchet violations:", file=sys.stderr)
        for metric, hits in details:
            print(f"\n=== {metric} ({len(hits)} total) ===", file=sys.stderr)
            for rel, lineno, raw in hits:
                print(f"  {rel}:{lineno}: {raw}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
