//! Pure, UI-independent functions shared by the `yarm` binary and verification
//! harnesses (snapshot tests, property tests, fuzz targets, and Kani proofs).

use matrix_sdk::ruma::{
    MatrixToUri, MatrixUri,
    events::{
        Mentions,
        room::message::{MessageType, RoomMessageEventContent},
    },
    matrix_uri::MatrixId,
};
use std::io::Cursor;

pub const SPEAKER_COUNT: usize = 8;
pub const MIN_INITIAL_MESSAGES: usize = 10;
pub const MAX_INITIAL_HISTORY_PAGES: usize = 8;

const PREFIX_UPPER: char = '\u{2fa1d}';
/// Tantivy's default `RemoveLongFilter` drops tokens of 40 bytes or more.
const TANTIVY_TOKEN_BYTE_LIMIT: usize = 40;

#[must_use]
pub fn speaker_index(sender: &str) -> usize {
    sender.as_bytes().iter().fold(0usize, |n, &b| {
        n.wrapping_mul(31).wrapping_add(usize::from(b))
    }) % SPEAKER_COUNT
}

#[must_use]
pub fn is_matrix_link(url: &str) -> bool {
    MatrixToUri::parse(url).is_ok() || MatrixUri::parse(url).is_ok()
}

#[must_use]
pub fn emoji_token(text: &str) -> Option<&str> {
    let active = text.split_whitespace().next_back()?;
    if !text.ends_with(active) {
        return None;
    }
    let prefix = active.strip_prefix(':')?;
    (!prefix.is_empty()
        && prefix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_'))
    .then_some(prefix)
}

#[must_use]
pub fn char_offset(text: &str, utf16: usize) -> Option<i32> {
    let mut units: usize = 0;
    let mut chars: i32 = 0;
    for ch in text.chars() {
        if units == utf16 {
            return Some(chars);
        }
        units = units.checked_add(ch.len_utf16())?;
        if units > utf16 {
            return None;
        }
        chars = chars.checked_add(1)?;
    }
    (units == utf16).then_some(chars)
}

pub fn changed_runs(
    range: std::ops::Range<usize>,
    unchanged: impl Fn(usize) -> bool,
    mut replace: impl FnMut(std::ops::Range<usize>),
) {
    let end = range.end;
    let mut start = range.start;
    for i in range {
        if unchanged(i) {
            if start < i {
                replace(start..i);
            }
            start = i + 1;
        }
    }
    if start < end {
        replace(start..end);
    }
}

#[must_use]
pub fn needs_recent_history(
    visible_messages: usize,
    oldest_ts_ms: Option<u64>,
    cutoff_ms: u64,
    pages_fetched: usize,
) -> bool {
    pages_fetched < MAX_INITIAL_HISTORY_PAGES
        && (visible_messages < MIN_INITIAL_MESSAGES || oldest_ts_ms.is_none_or(|ts| ts > cutoff_ms))
}

#[must_use]
pub fn tantivy_query(raw: &str) -> Option<String> {
    let lowered = raw.to_lowercase();
    let clauses: Vec<String> = lowered
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty() && token.len() < TANTIVY_TOKEN_BYTE_LIMIT)
        .map(|token| {
            if token.chars().count() >= 3
                && token.len() + PREFIX_UPPER.len_utf8() < TANTIVY_TOKEN_BYTE_LIMIT
            {
                format!("+body:[{token} TO {token}{PREFIX_UPPER}]")
            } else {
                format!("+\"{token}\"")
            }
        })
        .collect();
    (!clauses.is_empty()).then(|| clauses.join(" "))
}

#[must_use]
pub fn matches_all_terms(text: &str, query: &str) -> bool {
    let lower = text.to_lowercase();
    let query_lower = query.to_lowercase();
    let mut terms = query_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .peekable();
    if terms.peek().is_some() {
        terms.all(|term| lower.contains(term))
    } else {
        query_lower
            .split_whitespace()
            .all(|term| lower.contains(term))
    }
}

#[must_use]
pub fn find_ci_span(text: &str, needle: &str) -> Option<(usize, usize)> {
    let needle_chars: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_chars.is_empty() {
        return None;
    }
    let text_chars: Vec<(usize, char)> = text.char_indices().collect();
    for start_idx in 0..text_chars.len() {
        let mut ti = start_idx;
        let mut ni = 0;
        while ti < text_chars.len() && ni < needle_chars.len() {
            let mut matched = true;
            for lc in text_chars[ti].1.to_lowercase() {
                if ni >= needle_chars.len() || needle_chars[ni] != lc {
                    matched = false;
                    break;
                }
                ni += 1;
            }
            if !matched {
                break;
            }
            ti += 1;
        }
        if ni == needle_chars.len() {
            let start = text_chars[start_idx].0;
            let end = text_chars.get(ti).map_or(text.len(), |(pos, _)| *pos);
            return Some((start, end));
        }
    }
    None
}

/// Escape plain text for Pango/XML markup while stripping interior NUL bytes
/// so GLib/Pango C APIs can never panic on untrusted remote messages.
#[must_use]
pub fn escape_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\0' => {}
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

#[must_use]
pub fn highlight_excerpt(excerpt: &str, needle: &str) -> String {
    let trimmed = needle.trim();
    let span = find_ci_span(excerpt, trimmed).or_else(|| {
        trimmed
            .split_whitespace()
            .find_map(|term| find_ci_span(excerpt, term))
    });
    if let Some((start, end)) = span {
        format!(
            "{}<b>{}</b>{}",
            escape_markup(&excerpt[..start]),
            escape_markup(&excerpt[start..end]),
            escape_markup(&excerpt[end..])
        )
    } else {
        escape_markup(excerpt)
    }
}

#[must_use]
pub fn fuzzy_matches(text: &str, query: &str) -> bool {
    let lower = text.to_lowercase();
    let mut chars = lower.chars();
    query
        .to_lowercase()
        .chars()
        .all(|needle| chars.any(|c| c == needle))
}

#[must_use]
pub fn room_match_rank(
    name: &str,
    alias: Option<&str>,
    group: &str,
    room_id: &str,
    query: &str,
) -> Option<u8> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let name_lower = name.to_lowercase();
    if name_lower == q {
        return Some(0);
    }
    if name_lower.starts_with(&q) {
        return Some(1);
    }
    if name_lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(&q))
    {
        return Some(2);
    }
    if name_lower.contains(&q) {
        return Some(3);
    }
    let alias_lower = alias.map(str::to_lowercase);
    let group_lower = group.to_lowercase();
    if alias_lower
        .as_deref()
        .is_some_and(|a| a.contains(&q) || a.strip_prefix('#').is_some_and(|s| s.starts_with(&q)))
        || group_lower.contains(&q)
    {
        return Some(4);
    }
    if room_id.to_lowercase().contains(&q) {
        return Some(5);
    }
    if fuzzy_matches(&name_lower, &q) {
        return Some(6);
    }
    if alias_lower.as_deref().is_some_and(|a| fuzzy_matches(a, &q))
        || fuzzy_matches(&group_lower, &q)
    {
        return Some(7);
    }
    None
}

/// Decode untrusted image bytes into a bounded RGBA thumbnail.
///
/// # Errors
/// Returns an error if the image exceeds size/pixel limits or fails to decode.
pub fn decode_image(
    data: &[u8],
    edge: u32,
) -> Result<image::RgbaImage, Box<dyn std::error::Error + Send + Sync>> {
    if data.len() > 32 * 1024 * 1024 {
        return Err("Image exceeds size limit".into());
    }
    let reader = || image::ImageReader::new(Cursor::new(data)).with_guessed_format();
    let (w, h) = reader()?.into_dimensions()?;
    if u64::from(w) * u64::from(h) > 16_000_000 {
        return Err("Image exceeds pixel limit".into());
    }
    let mut reader = reader()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(100 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?.thumbnail(edge, edge).to_rgba8())
}

#[must_use]
pub fn markdown_message(text: &str) -> RoomMessageEventContent {
    fn visit(node: &ruma_html::NodeRef, mentions: &mut Mentions) {
        if let Some(el) = node.as_element() {
            if matches!(
                el.name.local.as_ref(),
                "code" | "pre" | "blockquote" | "mx-reply"
            ) {
                return;
            }
            if el.name.local.as_ref() == "a"
                && let Some(uri) = el
                    .attrs
                    .borrow()
                    .iter()
                    .find(|a| a.name.local.as_ref() == "href")
                    .and_then(|a| MatrixToUri::parse(&a.value).ok())
                && let MatrixId::User(id) = uri.id()
            {
                mentions.user_ids.insert(id.clone());
            }
        }
        for child in node.children() {
            visit(&child, mentions);
        }
    }

    let msg = RoomMessageEventContent::text_markdown(text);
    let mut mentions = Mentions::new();
    if let MessageType::Text(t) = &msg.msgtype
        && let Some(f) = &t.formatted
    {
        let tree = ruma_html::Html::parse(&f.body);
        for node in tree.children() {
            visit(&node, &mut mentions);
        }
    }
    msg.add_mentions(mentions)
}

pub const MAX_LOG_ENTRIES: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

impl LogLevel {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogBuffer {
    capacity: usize,
    entries: std::collections::VecDeque<String>,
}

impl LogBuffer {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: std::collections::VecDeque::new(),
        }
    }

    pub fn push(&mut self, timestamp: &str, level: LogLevel, message: &str) {
        if self.capacity == 0 {
            return;
        }
        let clean = message
            .split(['\r', '\n'])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let entry = format!("[{timestamp}] [{}] {clean}", level.label());
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn format_all(&self) -> String {
        let mut out = String::new();
        for (index, entry) in self.entries.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            out.push_str(entry);
        }
        out
    }
}

#[cfg(test)]
mod log_tests {
    use super::{LogBuffer, LogLevel};

    #[test]
    fn log_buffer_formats_entries_and_enforces_capacity() {
        let mut buf = LogBuffer::new(2);
        assert!(buf.is_empty());
        assert_eq!(buf.len(), 0);
        assert_eq!(buf.format_all(), "");

        buf.push("12:00:01", LogLevel::Info, "@alice:example.org: connected");
        buf.push(
            "12:00:02",
            LogLevel::Warn,
            "@alice:example.org: offline\nextra line",
        );
        buf.push(
            "12:00:03",
            LogLevel::Error,
            "@alice:example.org: sync failed",
        );

        assert!(!buf.is_empty());
        assert_eq!(buf.len(), 2);
        assert_eq!(
            buf.format_all(),
            "[12:00:02] [WARN] @alice:example.org: offline extra line\n\
             [12:00:03] [ERROR] @alice:example.org: sync failed"
        );

        buf.clear();
        assert!(buf.is_empty());
        assert_eq!(buf.format_all(), "");
    }

    #[test]
    fn log_buffer_zero_capacity_never_stores() {
        let mut buf = LogBuffer::new(0);
        buf.push("12:00:00", LogLevel::Info, "ignored");
        assert!(buf.is_empty());
        assert_eq!(buf.len(), 0);
    }
}

#[must_use]
pub fn format_error_chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut parts = vec![error.to_string()];
    let mut current = error.source();
    while let Some(source) = current {
        let text = source.to_string();
        if parts.last().is_none_or(|prev| prev != &text) {
            parts.push(text);
        }
        current = source.source();
    }
    parts.join(": ")
}

#[must_use]
pub fn media_cache_filename(key: &str, name: &str, ext_hint: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(key.as_bytes());
    let mut hex = String::with_capacity(32);
    for byte in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    let clean_ext = |raw: &str| {
        let lower = raw.trim().to_ascii_lowercase();
        (!lower.is_empty() && lower.len() <= 10 && lower.bytes().all(|b| b.is_ascii_alphanumeric()))
            .then_some(lower)
    };
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .and_then(clean_ext)
        .or_else(|| ext_hint.and_then(clean_ext))
        .unwrap_or_else(|| "img".to_owned());
    format!("{hex}.{ext}")
}

#[cfg(test)]
mod media_cache_tests {
    use super::media_cache_filename;

    #[test]
    fn media_cache_filename_sanitizes_and_uses_safe_extension() {
        let a = media_cache_filename("mxc://example.org/abc", "../../photo.PNG", Some("jpg"));
        let b = media_cache_filename("mxc://example.org/abc", "other.png", None);
        assert_eq!(a, b);
        assert!(a.ends_with(".png"));
        assert!(!a.contains('/'));
        assert!(!a.contains(".."));

        let fallback = media_cache_filename("mxc://example.org/def", "no-extension", Some("webp"));
        assert!(fallback.ends_with(".webp"));

        let unsafe_ext = media_cache_filename("mxc://example.org/ghi", "bad.p/n", Some("bad ext"));
        assert!(unsafe_ext.ends_with(".img"));
    }

    #[test]
    fn format_error_chain_includes_nested_sources() {
        #[derive(Debug)]
        struct Nested {
            msg: &'static str,
            cause: Option<Box<Nested>>,
        }
        impl std::fmt::Display for Nested {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.msg)
            }
        }
        impl std::error::Error for Nested {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                self.cause
                    .as_deref()
                    .map(|c| c as &(dyn std::error::Error + 'static))
            }
        }
        let err = Nested {
            msg: "error sending request",
            cause: Some(Box::new(Nested {
                msg: "dns error",
                cause: None,
            })),
        };
        assert_eq!(
            super::format_error_chain(&err),
            "error sending request: dns error"
        );
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::{SPEAKER_COUNT, changed_runs, char_offset, needs_recent_history, speaker_index};

    /// Plain-English invariant:
    /// For any range within 0..=8 and any boolean mask marking unchanged rows,
    /// `changed_runs` never panics or overflows, and every emitted sub-range is
    /// non-empty, strictly ordered, disjoint, inside the input range, and covers
    /// an index if and only if that index is marked changed.
    #[kani::proof]
    fn prove_changed_runs_exact_partition() {
        let start: usize = kani::any();
        let end: usize = kani::any();
        kani::assume(start <= end && end <= 8);
        let mask: [bool; 8] = kani::any();

        let mut covered = [false; 8];
        let mut prev_end: Option<usize> = None;

        changed_runs(
            start..end,
            |i| mask[i],
            |run| {
                assert!(run.start < run.end);
                assert!(run.start >= start && run.end <= end);
                if let Some(pe) = prev_end {
                    assert!(pe < run.start);
                }
                prev_end = Some(run.end);
                for idx in run {
                    assert!(!mask[idx]);
                    assert!(!covered[idx]);
                    covered[idx] = true;
                }
            },
        );

        for i in start..end {
            assert_eq!(covered[i], !mask[i]);
        }
    }

    /// Plain-English invariant:
    /// For any valid UTF-8 string of up to 8 bytes (covering ASCII, 2-byte,
    /// 3-byte, and 4-byte surrogate-pair characters) and any `utf16` code-unit
    /// offset, `char_offset` never panics. When it returns `Some(c)`, `c` is
    /// non-negative and the first `c` Unicode scalar values sum to exactly
    /// `utf16` UTF-16 code units.
    #[kani::proof]
    fn prove_char_offset_utf16_equivalence() {
        let bytes: [u8; 8] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 8);
        let Ok(text) = std::str::from_utf8(&bytes[..len]) else {
            return;
        };
        let utf16: usize = kani::any();

        if let Some(c) = char_offset(text, utf16) {
            assert!(c >= 0);
            let sum: usize = text
                .chars()
                .take(usize::try_from(c).unwrap_or(usize::MAX))
                .map(char::len_utf16)
                .sum();
            assert_eq!(sum, utf16);
        }
    }

    /// Plain-English invariant:
    /// For any valid UTF-8 sender string of up to 16 bytes, `speaker_index`
    /// never panics or overflows and always returns an index strictly less than
    /// `SPEAKER_COUNT` (so indexing the speaker palette can never go out of bounds).
    #[kani::proof]
    fn prove_speaker_index_in_bounds() {
        let bytes: [u8; 16] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 16);
        if let Ok(sender) = std::str::from_utf8(&bytes[..len]) {
            assert!(speaker_index(sender) < SPEAKER_COUNT);
        }
    }

    /// Plain-English invariant:
    /// `needs_recent_history` never panics for any counts/timestamps and always
    /// stops once `pages_fetched >= MAX_INITIAL_HISTORY_PAGES`.
    #[kani::proof]
    fn prove_needs_recent_history_bounded() {
        let visible: usize = kani::any();
        let oldest: Option<u64> = kani::any();
        let cutoff: u64 = kani::any();
        let pages: usize = kani::any();
        let needs = needs_recent_history(visible, oldest, cutoff, pages);
        if pages >= super::MAX_INITIAL_HISTORY_PAGES {
            assert!(!needs);
        }
    }
}
