#!/usr/bin/env python3
"""Self-tests for the ratchet lexical scanner and test-exclusion logic.

Ensures that:
  - #[cfg(test)] inline modules and out-of-line module files are excluded from
    non-test unwrap/expect/panic counts
  - tests/, benches/, examples/ are excluded from non-test counts
  - comments, nested block comments, raw strings r#"..."#, and char literals
    never cause false positives or false negatives
  - real production unwrap/expect/panic, #[ignore], #[allow], and unsafe are caught
"""

from __future__ import annotations

import pathlib
import tempfile

from check_ratchets import collect_hits


def run_tests() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / "src").mkdir()
        (root / "tests").mkdir()
        (root / "benches").mkdir()
        (root / "examples").mkdir()

        # Production file with tricky strings, comments, raw strings, and inline #[cfg(test)]
        (root / "src" / "main.rs").write_text(
            r'''
#[cfg(test)]
mod extra_tests;

// .unwrap() inside a line comment must not count
/* .expect("nested /* .unwrap() */ comment") panic!("no") */
fn real_prod(x: Option<i32>) -> i32 {
    let s = "hello .unwrap() panic!(\"nope\")";
    let raw = r#"raw "string" with .unwrap() and "#;
    let re = regex::Regex::new(r#"(?i)[^\s<>"']+"#).unwrap(); // 1 real unwrap!
    let ch = '"';
    let _ = (s, raw, re, ch);
    if false {
        panic!("boom"); // 1 real panic!
    }
    x.expect("real expect") // 1 real expect!
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "example ignored test"]
    fn ignored_one() {
        Some(1).unwrap();
        Some(2).expect("ignored in test mod");
        panic!("ignored in test mod");
    }
}

#[allow(dead_code, reason = "test fixture")]
fn allowed_helper() {}
''',
            encoding="utf-8",
        )

        # Out-of-line #[cfg(test)] module file must be excluded from unwrap_expect_panic
        (root / "src" / "extra_tests.rs").write_text(
            '''
#[test]
fn in_out_of_line_test_mod() {
    Some(1).unwrap();
    Some(2).expect("excluded");
    panic!("excluded");
}
''',
            encoding="utf-8",
        )

        # tests/, benches/, examples/ must be excluded from production unwrap_expect_panic
        for folder in ("tests", "benches", "examples"):
            (root / folder / "sample.rs").write_text(
                'fn f() { Some(1).unwrap(); Some(2).expect("x"); panic!("y"); }\n',
                encoding="utf-8",
            )

        unwraps = collect_hits("unwrap_expect_panic", root)
        assert len(unwraps) == 3, f"Expected exactly 3 prod unwrap/expect/panic hits, got {len(unwraps)}: {unwraps}"

        ignores = collect_hits("ignored_tests", root)
        assert len(ignores) == 1, f"Expected 1 #[ignore], got {ignores}"

        allows = collect_hits("allow_attributes", root)
        assert len(allows) == 1, f"Expected 1 #[allow], got {allows}"

        unsafes = collect_hits("unsafe_blocks", root)
        assert len(unsafes) == 0, f"Expected 0 unsafe, got {unsafes}"

        # Add an unsafe block and verify detection
        (root / "src" / "unsafe_sample.rs").write_text(
            'fn bad() { /* unsafe */ let s = "unsafe"; unsafe { } }\n',
            encoding="utf-8",
        )
        unsafes = collect_hits("unsafe_blocks", root)
        assert len(unsafes) == 1, f"Expected 1 unsafe, got {unsafes}"

    print("Ratchet self-tests passed (all exclusion and detection checks verified).")


if __name__ == "__main__":
    run_tests()
