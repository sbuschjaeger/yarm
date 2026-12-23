//! Property-based tests (`proptest`) for YARM's core logic invariants,
//! round-trips, and reference-implementation equivalence.
//!
//! Any failing input shrunk by proptest is persisted under `proptest-regressions/`
//! and must be committed so regressions never reoccur.

use crate::resume::Saved;
use proptest::prelude::*;
use yarm::{formatting, verify};

proptest! {
    /// Plain-English invariant:
    /// `changed_runs` produces strictly sorted, disjoint, non-empty sub-ranges
    /// whose union equals the exact set of changed indices computed by a simple
    /// reference implementation, and consecutive changed indices are always merged.
    #[test]
    fn prop_changed_runs_matches_reference(
        start in 0usize..16,
        len in 0usize..48,
        mask in proptest::collection::vec(any::<bool>(), 64),
    ) {
        let end = start + len;
        let mut actual = Vec::new();
        verify::changed_runs(start..end, |i| mask[i], |r| actual.push(r));

        // Reference implementation: collect changed indices directly and merge contiguous runs.
        let expected_indices: Vec<usize> = (start..end).filter(|&i| !mask[i]).collect();
        let mut actual_indices = Vec::new();
        let mut prev_end: Option<usize> = None;
        for run in &actual {
            prop_assert!(run.start < run.end, "emitted empty range: {run:?}");
            prop_assert!(run.start >= start && run.end <= end, "range out of bounds: {run:?}");
            if let Some(pe) = prev_end {
                // Strictly greater means adjacent changed indices were merged (minimal runs).
                prop_assert!(pe < run.start, "adjacent or overlapping runs: prev_end={pe}, next={run:?}");
            }
            prev_end = Some(run.end);
            actual_indices.extend(run.clone());
        }
        prop_assert_eq!(actual_indices, expected_indices);
    }

    /// Plain-English invariant:
    /// `char_offset` matches UTF-16 code-unit boundaries for every valid UTF-8
    /// string and arbitrary offset, and never panics.
    #[test]
    fn prop_char_offset_roundtrip(text in ".*", utf16 in 0usize..128) {
        let got = verify::char_offset(&text, utf16);
        let mut expected = None;
        let mut units = 0usize;
        for (idx, ch) in text.chars().enumerate() {
            if units == utf16 {
                expected = i32::try_from(idx).ok();
                break;
            }
            units += ch.len_utf16();
        }
        if expected.is_none() && units == utf16 {
            expected = i32::try_from(text.chars().count()).ok();
        }
        prop_assert_eq!(got, expected);
    }

    /// Plain-English invariant:
    /// `find_ci_span` always returns valid UTF-8 character boundaries within
    /// `text`, so slicing `&text[..start]`, `&text[start..end]`, `&text[end..]`
    /// in `highlight_excerpt` can never panic.
    #[test]
    fn prop_find_ci_span_valid_boundaries(text in ".*", needle in ".*") {
        if let Some((start, end)) = verify::find_ci_span(&text, &needle) {
            prop_assert!(start <= end);
            prop_assert!(end <= text.len());
            prop_assert!(text.is_char_boundary(start));
            prop_assert!(text.is_char_boundary(end));
        }
        let highlighted = verify::highlight_excerpt(&text, &needle);
        prop_assert!(!highlighted.contains('\0'));
    }

    /// Plain-English invariant:
    /// `formatting::markup` and `formatting::plain` never panic on arbitrary
    /// untrusted input and never emit `javascript:` or `file:` anchor URLs.
    #[test]
    fn prop_formatting_sanitizes_and_never_panics(input in ".*") {
        let m = formatting::markup(&input);
        prop_assert!(!m.to_ascii_lowercase().contains("href=\"javascript:"));
        prop_assert!(!m.to_ascii_lowercase().contains("href=\"file:"));
        let p = formatting::plain(&input);
        prop_assert!(!p.to_ascii_lowercase().contains("href=\"javascript:"));
        prop_assert!(!p.to_ascii_lowercase().contains("href=\"file:"));
    }

    /// Plain-English invariant:
    /// `speaker_index` is deterministic and strictly bounded by `SPEAKER_COUNT`.
    #[test]
    fn prop_speaker_index_bounded(sender in ".*") {
        let idx = verify::speaker_index(&sender);
        prop_assert!(idx < verify::SPEAKER_COUNT);
        prop_assert_eq!(idx, verify::speaker_index(&sender));
    }

    /// Plain-English invariant:
    /// `needs_recent_history` always stops once `MAX_INITIAL_HISTORY_PAGES` is
    /// reached and is monotonic in `visible_messages` and `pages_fetched`.
    #[test]
    fn prop_needs_recent_history_monotonic(
        visible in 0usize..100,
        oldest in proptest::option::of(any::<u64>()),
        cutoff in any::<u64>(),
        pages in 0usize..20,
    ) {
        let needs = verify::needs_recent_history(visible, oldest, cutoff, pages);
        if pages >= verify::MAX_INITIAL_HISTORY_PAGES {
            prop_assert!(!needs);
        }
        if !needs {
            // Adding more pages or more visible messages must never re-enable back-pagination.
            prop_assert!(!verify::needs_recent_history(visible.saturating_add(1), oldest, cutoff, pages));
            prop_assert!(!verify::needs_recent_history(visible, oldest, cutoff, pages.saturating_add(1)));
        }
    }

    /// Plain-English invariant:
    /// `resume::Saved` round-trips losslessly through JSON serialization.
    #[test]
    fn prop_resume_saved_json_roundtrip(
        tabs in proptest::collection::vec("[a-z0-9!:.-]{1,24}", 0..8),
        selected_at in any::<i64>(),
        draft_text in ".*",
    ) {
        let mut drafts = std::collections::BTreeMap::new();
        if let Some(first) = tabs.first() {
            drafts.insert(first.clone(), draft_text);
        }
        let saved = Saved {
            active: tabs.first().cloned(),
            tabs,
            selected_at,
            drafts,
            ..Saved::default()
        };
        let bytes = serde_json::to_vec(&saved).unwrap();
        let decoded: Saved = serde_json::from_slice(&bytes).unwrap();
        prop_assert_eq!(decoded.tabs, saved.tabs);
        prop_assert_eq!(decoded.active, saved.active);
        prop_assert_eq!(decoded.selected_at, saved.selected_at);
        prop_assert_eq!(decoded.drafts, saved.drafts);
    }

    /// Plain-English invariant:
    /// `decode_image` never panics on arbitrary corrupted bytes and rejects
    /// invalid payloads cleanly with `Err`.
    #[test]
    fn prop_decode_image_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = verify::decode_image(&bytes, 256);
    }
}
