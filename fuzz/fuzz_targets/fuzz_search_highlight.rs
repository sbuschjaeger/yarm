#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let mid = s.floor_char_boundary(s.len() / 2);
        let (text, needle) = s.split_at(mid);
        let _ = yarm::verify::tantivy_query(needle);
        let _ = yarm::verify::matches_all_terms(text, needle);
        let _ = yarm::verify::highlight_excerpt(text, needle);
    }
});
