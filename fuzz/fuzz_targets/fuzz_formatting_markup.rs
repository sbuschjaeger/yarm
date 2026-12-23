#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(html) = std::str::from_utf8(data) {
        let out = yarm::formatting::markup(html);
        assert!(!out.to_ascii_lowercase().contains("href=\"javascript:"));
        assert!(!out.to_ascii_lowercase().contains("href=\"file:"));
    }
});
