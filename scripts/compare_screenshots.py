#!/usr/bin/env python3
"""Compare captured GTK4 UI screenshots against committed baselines.

Produces:
  - Per-image pixel diff metrics (dimensions, changed pixel %, max RGB delta)
  - Side-by-side + red-highlighted visual diff PNGs in artifacts/ui/diffs/
  - A Markdown summary report in artifacts/ui/report.md

Exits non-zero if any expected baseline is missing, dimensions differ, or the
changed-pixel percentage exceeds --max-diff-percent.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import sys

from PIL import Image, ImageChops, ImageDraw


def sha256_file(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def compare_pair(
    baseline_path: pathlib.Path,
    actual_path: pathlib.Path,
    diff_path: pathlib.Path,
    channel_tolerance: int,
    max_diff_percent: float,
) -> dict:
    base = Image.open(baseline_path).convert("RGBA")
    actual = Image.open(actual_path).convert("RGBA")

    if base.size != actual.size:
        return {
            "name": baseline_path.name,
            "status": "FAIL",
            "reason": f"size mismatch: baseline={base.size}, actual={actual.size}",
            "diff_percent": 100.0,
            "max_delta": 255,
        }

    w, h = base.size
    diff = ImageChops.difference(base, actual)
    diff_data = list(
        diff.get_flattened_data() if hasattr(diff, "get_flattened_data") else diff.getdata()
    )
    total_pixels = w * h
    changed = 0
    max_delta = 0

    highlight = actual.copy()
    hi_px = highlight.load()
    for idx, (dr, dg, db, da) in enumerate(diff_data):
        d = max(dr, dg, db, da)
        if d > max_delta:
            max_delta = d
        if d > channel_tolerance:
            changed += 1
            x = idx % w
            y = idx // w
            hi_px[x, y] = (255, 40, 40, 255)

    diff_percent = (changed / total_pixels) * 100.0 if total_pixels else 0.0
    passed = diff_percent <= max_diff_percent

    if not passed:
        diff_path.parent.mkdir(parents=True, exist_ok=True)
        # Side-by-side composite: baseline | actual | highlighted diff
        composite = Image.new("RGBA", (w * 3, h + 28), (24, 24, 24, 255))
        composite.paste(base, (0, 28))
        composite.paste(actual, (w, 28))
        composite.paste(highlight, (w * 2, 28))
        draw = ImageDraw.Draw(composite)
        draw.text((8, 6), f"Baseline ({w}x{h})", fill=(230, 230, 230, 255))
        draw.text((w + 8, 6), "Actual", fill=(230, 230, 230, 255))
        draw.text(
            (w * 2 + 8, 6),
            f"Diff ({diff_percent:.3f}% px > {max_diff_percent:.3f}%)",
            fill=(255, 110, 110, 255),
        )
        composite.save(diff_path)

    return {
        "name": baseline_path.name,
        "status": "PASS" if passed else "FAIL",
        "reason": "" if passed else f"{changed} pixels changed ({diff_percent:.4f}% > {max_diff_percent:.4f}%)",
        "size": f"{w}x{h}",
        "changed_pixels": changed,
        "total_pixels": total_pixels,
        "diff_percent": diff_percent,
        "max_delta": max_delta,
        "diff_image": str(diff_path) if not passed else None,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Compare UI screenshots against baselines.")
    parser.add_argument("--baselines", required=True, type=pathlib.Path)
    parser.add_argument("--actual", required=True, type=pathlib.Path)
    parser.add_argument("--diffs", required=True, type=pathlib.Path)
    parser.add_argument("--report", required=True, type=pathlib.Path)
    parser.add_argument("--update", action="store_true", help="Update baselines from actual screenshots.")
    parser.add_argument("--channel-tolerance", type=int, default=2)
    parser.add_argument("--max-diff-percent", type=float, default=0.05)
    args = parser.parse_args()

    actual_pngs = sorted(args.actual.glob("*.png"))
    if not actual_pngs:
        print(f"ERROR: No screenshots found in {args.actual}", file=sys.stderr)
        return 1

    if args.update:
        args.baselines.mkdir(parents=True, exist_ok=True)
        manifest = {}
        for png in actual_pngs:
            dest = args.baselines / png.name
            dest.write_bytes(png.read_bytes())
            img = Image.open(dest)
            manifest[png.name] = {
                "width": img.width,
                "height": img.height,
                "sha256": sha256_file(dest),
            }
        (args.baselines / "manifest.json").write_text(
            json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
        print(f"Updated {len(actual_pngs)} UI screenshot baseline(s) in {args.baselines}")
        return 0

    baseline_pngs = sorted(args.baselines.glob("*.png"))
    if not baseline_pngs:
        print(
            f"ERROR: No baseline PNGs in {args.baselines}. Run scripts/verify-ui.sh --update-baselines to create them.",
            file=sys.stderr,
        )
        return 1

    results = []
    failed = False
    for base in baseline_pngs:
        actual = args.actual / base.name
        if not actual.is_file():
            failed = True
            results.append({
                "name": base.name,
                "status": "FAIL",
                "reason": "missing captured screenshot",
                "size": "—",
                "diff_percent": 100.0,
                "max_delta": 255,
            })
            continue
        res = compare_pair(
            base,
            actual,
            args.diffs / f"{base.stem}-diff.png",
            args.channel_tolerance,
            args.max_diff_percent,
        )
        if res["status"] != "PASS":
            failed = True
        results.append(res)

    lines = [
        "# UI Screenshot Verification Report",
        "",
        "| Screenshot | Size | Changed Pixels (%) | Max RGB Delta | Status | Notes |",
        "| --- | --- | ---: | ---: | --- | --- |",
    ]
    for r in results:
        lines.append(
            f"| `{r['name']}` | {r.get('size', '—')} | {r['diff_percent']:.4f}% | {r['max_delta']} | **{r['status']}** | {r['reason']} |"
        )
    report_text = "\n".join(lines) + "\n"
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(report_text, encoding="utf-8")
    print(report_text)

    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
