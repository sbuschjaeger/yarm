#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let out = yarm::formatting::plain(text);
        assert!(!out.to_ascii_lowercase().contains("href=\"javascript:"));
        assert!(!out.to_ascii_lowercase().contains("href=\"file:"));
    }
});
