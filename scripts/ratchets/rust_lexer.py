"""Lexical scanner for Rust source files used by YARM ratchet scripts.

Accurately strips comments (including nested /* /* */ */ block comments),
string literals (including raw strings r#"..."#, byte strings, C strings),
and char literals, and identifies code inside #[cfg(test)] items/modules
so non-test ratchets never false-positive on tests or strings.
"""

from __future__ import annotations

import pathlib
import re
from dataclasses import dataclass

EXCLUDED_DIRS = {"tests", "benches", "examples", "fuzz", "target", ".git"}


@dataclass
class LineInfo:
    path: pathlib.Path
    lineno: int
    raw: str
    code: str
    is_test: bool


_RAW_STR_RE = re.compile(r'(?:br|cr|r)(#*)"')
_STR_RE = re.compile(r'(?:b|c)?"')
_CHAR_RE = re.compile(r"'(?:\\(?:[nrt0'\"\\]|x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\})|[^'\\\n])'")


def strip_rust_comments_and_strings(source: str) -> list[str]:
    """Return per-line code text with comments, strings, and char literals blanked."""
    out_chars: list[str] = []
    i = 0
    n = len(source)
    block_comment_depth = 0

    while i < n:
        ch = source[i]

        if block_comment_depth > 0:
            if ch == "/" and i + 1 < n and source[i + 1] == "*":
                block_comment_depth += 1
                out_chars.append("  ")
                i += 2
            elif ch == "*" and i + 1 < n and source[i + 1] == "/":
                block_comment_depth -= 1
                out_chars.append("  ")
                i += 2
            elif ch == "\n":
                out_chars.append("\n")
                i += 1
            else:
                out_chars.append(" ")
                i += 1
            continue

        # Line comment
        if ch == "/" and i + 1 < n and source[i + 1] == "/":
            nl = source.find("\n", i)
            end = n if nl == -1 else nl
            out_chars.append(" " * (end - i))
            i = end
            continue

        # Block comment
        if ch == "/" and i + 1 < n and source[i + 1] == "*":
            block_comment_depth = 1
            out_chars.append("  ")
            i += 2
            continue

        # Raw string literal: r"...", r#"..."#, br#"..."#, cr#"..."#
        if ch in ("r", "b", "c") and (i == 0 or not (source[i - 1].isalnum() or source[i - 1] == "_")):
            raw_match = _RAW_STR_RE.match(source, i)
            if raw_match:
                hashes = raw_match.group(1)
                prefix_len = raw_match.end() - i
                out_chars.append(" " * prefix_len)
                i = raw_match.end()
                closing = '"' + hashes
                end_pos = source.find(closing, i)
                if end_pos == -1:
                    end_pos = n
                else:
                    end_pos += len(closing)
                segment = source[i:end_pos]
                out_chars.append(re.sub(r"[^\n]", " ", segment))
                i = end_pos
                continue

        # Normal / byte / C string literal: "...", b"...", c"..."
        if ch == '"' or (
            ch in ("b", "c")
            and i + 1 < n
            and source[i + 1] == '"'
            and (i == 0 or not (source[i - 1].isalnum() or source[i - 1] == "_"))
        ):
            str_match = _STR_RE.match(source, i)
            if str_match:
                prefix_len = str_match.end() - i
                out_chars.append(" " * prefix_len)
                i = str_match.end()
                while i < n:
                    c = source[i]
                    if c == "\\" and i + 1 < n:
                        out_chars.append(" ")
                        out_chars.append("\n" if source[i + 1] == "\n" else " ")
                        i += 2
                    elif c == '"':
                        out_chars.append(" ")
                        i += 1
                        break
                    elif c == "\n":
                        out_chars.append("\n")
                        i += 1
                    else:
                        out_chars.append(" ")
                        i += 1
                continue

        # Char or byte-char literal: 'a', '\'', '\x7f', '\u{1234}', b'a'
        if ch == "'" or (
            ch == "b"
            and i + 1 < n
            and source[i + 1] == "'"
            and (i == 0 or not (source[i - 1].isalnum() or source[i - 1] == "_"))
        ):
            char_start = i + 1 if ch == "b" else i
            m_char = _CHAR_RE.match(source, char_start)
            if m_char:
                total = m_char.end() - i
                out_chars.append(" " * total)
                i = m_char.end()
                continue

        out_chars.append(ch)
        i += 1

    return "".join(out_chars).splitlines()


def find_cfg_test_files(root: pathlib.Path) -> set[pathlib.Path]:
    """Find files included strictly via `#[cfg(test)] mod <name>;`."""
    test_files: set[pathlib.Path] = set()
    src_dir = root / "src"
    if not src_dir.is_dir():
        return test_files

    pattern = re.compile(r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")
    for p in sorted(src_dir.rglob("*.rs")):
        cleaned = "\n".join(strip_rust_comments_and_strings(p.read_text(encoding="utf-8")))
        for match in pattern.finditer(cleaned):
            mod_name = match.group(1)
            candidates = [
                p.parent / f"{mod_name}.rs",
                p.parent / p.stem / f"{mod_name}.rs",
                p.parent / mod_name / "mod.rs",
            ]
            for cand in candidates:
                if cand.exists():
                    resolved = cand.resolve()
                    test_files.add(resolved)
                    sub_dir = cand.parent / cand.stem if cand.name != "mod.rs" else cand.parent
                    if sub_dir.is_dir():
                        for sub in sub_dir.rglob("*.rs"):
                            test_files.add(sub.resolve())
    return test_files


def scan_file(path: pathlib.Path, cfg_test_files: set[pathlib.Path]) -> list[LineInfo]:
    """Scan a single Rust file into LineInfo entries marked as test vs non-test."""
    raw_text = path.read_text(encoding="utf-8")
    raw_lines = raw_text.splitlines()
    code_lines = strip_rust_comments_and_strings(raw_text)
    if len(code_lines) < len(raw_lines):
        code_lines.extend([""] * (len(raw_lines) - len(code_lines)))

    whole_file_test = path.resolve() in cfg_test_files
    pending_cfg_test = False
    test_brace_depth: int | None = None
    brace_depth = 0
    results: list[LineInfo] = []

    cfg_test_re = re.compile(r"#\[cfg\(\s*test\s*\)\]")

    for lineno, (raw, code) in enumerate(zip(raw_lines, code_lines), start=1):
        is_test = whole_file_test or (test_brace_depth is not None)

        if not whole_file_test and test_brace_depth is None:
            if cfg_test_re.search(code):
                pending_cfg_test = True
                # Check if the annotated item starts on the same line
                after = cfg_test_re.sub("", code, count=1).strip()
                if after and not after.startswith("#["):
                    if "{" in after:
                        test_brace_depth = brace_depth
                        is_test = True
                        pending_cfg_test = False
                    elif ";" in after:
                        is_test = True
                        pending_cfg_test = False
            elif pending_cfg_test:
                stripped = code.strip()
                if stripped and not stripped.startswith("#["):
                    if "{" in stripped:
                        test_brace_depth = brace_depth
                        is_test = True
                        pending_cfg_test = False
                    elif ";" in stripped:
                        is_test = True
                        pending_cfg_test = False

        for ch in code:
            if ch == "{":
                brace_depth += 1
            elif ch == "}":
                brace_depth -= 1
                if test_brace_depth is not None and brace_depth <= test_brace_depth:
                    test_brace_depth = None

        results.append(LineInfo(path=path, lineno=lineno, raw=raw, code=code, is_test=is_test))

    return results


def iter_production_rust_files(root: pathlib.Path) -> list[pathlib.Path]:
    """Return Rust source files in production targets (src/ and build.rs), excluding tests/benches/examples/fuzz."""
    files: list[pathlib.Path] = []
    build_rs = root / "build.rs"
    if build_rs.is_file():
        files.append(build_rs)
    src_dir = root / "src"
    if src_dir.is_dir():
        for p in sorted(src_dir.rglob("*.rs")):
            rel_parts = set(p.relative_to(root).parts)
            if not (rel_parts & EXCLUDED_DIRS):
                files.append(p)
    return files


def iter_all_repo_rust_files(root: pathlib.Path) -> list[pathlib.Path]:
    """Return all Rust files in src/, build.rs, tests/, examples/ (excluding target/ and fuzz/)."""
    files: list[pathlib.Path] = []
    build_rs = root / "build.rs"
    if build_rs.is_file():
        files.append(build_rs)
    for sub in ("src", "tests", "examples"):
        d = root / sub
        if d.is_dir():
            files.extend(sorted(d.rglob("*.rs")))
    return files
