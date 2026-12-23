use crate::verify::escape_markup;
use ruma_html::{Html, NodeRef};
fn allowed(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https") && u.host().is_some() || u.scheme() == "mailto"
    }) || crate::verify::is_matrix_link(url)
}
fn anchor(url: &str) -> String {
    format!("<a href=\"{}\">", escape_markup(url))
}
fn mention_text(text: &str) -> String {
    static TOKENS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[@#][\p{L}\p{N}_=+./-]+(?::[\w.-]+(?::[0-9]+)?)?").unwrap()
    });
    let mut out = String::new();
    let mut last = 0;
    for m in TOKENS.find_iter(text) {
        if text[..m.start()]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            continue;
        }
        let token = m.as_str().trim_end_matches(['.', '/']);
        out.push_str(&escape_markup(&text[last..m.start()]));
        out.push_str("<b><u>");
        out.push_str(&escape_markup(token));
        out.push_str("</u></b>");
        last = m.start() + token.len();
    }
    out.push_str(&escape_markup(&text[last..]));
    out
}
#[must_use]
pub fn plain(text: &str) -> String {
    static LINKS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\b(?:https?://|matrix:)[^\s<>"']+"#).unwrap()
    });
    let mut out = String::new();
    let mut last = 0;
    for m in LINKS.find_iter(text) {
        let mut url = m.as_str().trim_end_matches(['.', ',', ';', ':', '!', '?']);
        let unmatched = url
            .matches(')')
            .count()
            .saturating_sub(url.matches('(').count());
        let trailing = url.len() - url.trim_end_matches(')').len();
        url = &url[..url.len() - unmatched.min(trailing)];
        if allowed(url) {
            out.push_str(&mention_text(&text[last..m.start()]));
            out.push_str(&anchor(url));
            out.push_str(&escape_markup(url));
            out.push_str("</a>");
            last = m.start() + url.len();
        }
    }
    out.push_str(&mention_text(&text[last..]));
    out
}
fn table(node: NodeRef, out: &mut String, theme: CodeTheme) {
    fn plain_text(n: NodeRef, s: &mut String) {
        if let Some(text) = n.as_text() {
            s.push_str(&text.borrow());
        }
        for c in n.children() {
            plain_text(c, s);
        }
    }
    let mut rows = Vec::new();
    for section in node.children() {
        let Some(el) = section.as_element() else {
            continue;
        };
        if !matches!(el.name.local.as_ref(), "thead" | "tbody" | "tfoot") {
            continue;
        }
        for row in section.children() {
            let mut cells = Vec::new();
            for cell in row.children() {
                let Some(el) = cell.as_element() else {
                    continue;
                };
                if !matches!(el.name.local.as_ref(), "td" | "th") {
                    continue;
                }
                let mut text = String::new();
                plain_text(cell.clone(), &mut text);
                let mut markup = String::new();
                for c in cell.children() {
                    append(c, &mut markup, true, false, theme);
                }
                cells.push((text.chars().count(), markup, el.name.local.as_ref() == "th"));
            }
            if !cells.is_empty() {
                rows.push(cells);
            }
        }
    }
    let mut widths = Vec::new();
    for row in &rows {
        for (i, (n, _, _)) in row.iter().enumerate() {
            if widths.len() == i {
                widths.push(0);
            }
            widths[i] = widths[i].max((*n).min(48));
        }
    }
    out.push_str("<tt>");
    for row in rows {
        let len = row.len();
        for (i, (width, markup, heading)) in row.into_iter().enumerate() {
            if heading {
                out.push_str("<b>");
            }
            out.push_str(&markup);
            if heading {
                out.push_str("</b>");
            }
            if i + 1 < len {
                out.push_str(&" ".repeat(widths[i].saturating_sub(width)));
                out.push_str(" │ ");
            }
        }
        out.push('\n');
    }
    out.push_str("</tt>");
    out.push('\n');
}
fn active_code_theme() -> CodeTheme {
    if !gtk::is_initialized_main_thread() {
        return CodeTheme::Plain;
    }
    let style = adw::StyleManager::default();
    if style.is_high_contrast() {
        CodeTheme::Plain
    } else if style.is_dark() {
        CodeTheme::Dark
    } else {
        CodeTheme::Light
    }
}

// Highlight only explicit fenced languages. Unknown languages and oversized blocks
// retain the same escaped monospace rendering as inline code.
fn highlighted_block(node: &NodeRef, theme: CodeTheme) -> Option<String> {
    use gtk::prelude::*;
    use sourceview5::prelude::BufferExt;
    let code = node.children().find(|c| {
        c.as_element()
            .is_some_and(|e| e.name.local.as_ref() == "code")
    })?;
    let attrs = code.as_element()?.attrs.borrow();
    let language = attrs
        .iter()
        .find(|a| a.name.local.as_ref() == "class")?
        .value
        .split_whitespace()
        .find_map(|s| s.strip_prefix("language-"))?
        .to_ascii_lowercase();
    let mut source = String::new();
    for child in code.children() {
        source.push_str(&child.as_text()?.borrow());
    }
    if source.is_empty() || source.len() > 8192 || !gtk::is_initialized_main_thread() {
        return None;
    }
    let id = match language.as_str() {
        "javascript" => "js",
        "ts" => "typescript",
        "py" | "python" => "python3",
        "bash" | "shell" => "sh",
        "c++" => "cpp",
        "rs" => "rust",
        other => other,
    };
    let lang = sourceview5::LanguageManager::default().language(id)?;
    let buf = sourceview5::Buffer::with_language(&lang);
    let dark = theme == CodeTheme::Dark;
    let scheme = if dark { "Adwaita-dark" } else { "Adwaita" };
    buf.set_style_scheme(
        sourceview5::StyleSchemeManager::default()
            .scheme(scheme)
            .as_ref(),
    );
    buf.set_text(&source);
    let (mut cursor, end) = buf.bounds();
    buf.ensure_highlight(&cursor, &end);
    let mut out = String::from("<tt>");
    while cursor != end {
        let color = cursor
            .tags()
            .iter()
            .filter(|t| t.is_foreground_set())
            .max_by_key(|t| t.priority())
            .and_then(|t| t.foreground_rgba());
        let mut next = cursor;
        next.forward_to_tag_toggle(None::<&gtk::TextTag>);
        let text = escape_markup(&cursor.text(&next));
        if let Some(c) = color
            && theme != CodeTheme::Plain
        {
            let [r, g, b] = readable_code_color(c, dark);
            out.push_str(&format!(
                "<span foreground=\"#{r:02x}{g:02x}{b:02x}\">{text}</span>"
            ));
        } else {
            out.push_str(&text);
        }
        cursor = next;
    }
    out.push_str("</tt>\n");
    Some(out)
}
// Account for the strongest bubble tint and attachment background allowed by the layout.
fn readable_code_color(color: gtk::gdk::RGBA, dark: bool) -> [u8; 3] {
    fn linear(channel: f32) -> f32 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }
    let bg = linear(if dark { 0.32 } else { 0.76 });
    let target = if dark { 1.0 } else { 0.0 };
    let mut rgb = [color.red(), color.green(), color.blue()];
    for _ in 0..48 {
        let [r, g, b] = rgb.map(linear);
        let fg = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05) >= 4.55 {
            break;
        }
        rgb = rgb.map(|c| c + (target - c) * 0.12);
    }
    rgb.map(|c| (c * 255.).round() as u8)
}
fn ensure_newline(output: &mut String) {
    if !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }
}
fn append(node: NodeRef, output: &mut String, detect_links: bool, in_pre: bool, theme: CodeTheme) {
    if let Some(text) = node.as_text() {
        let borrowed = text.borrow();
        let raw: &str = &borrowed;
        let owned;
        let slice = if in_pre {
            raw
        } else {
            let clean = if raw.contains('\r') {
                owned = raw.replace('\r', "");
                owned.as_str()
            } else {
                raw
            };
            if output.is_empty() || output.ends_with('\n') || output.ends_with("▏ ") {
                if clean.chars().all(char::is_whitespace) {
                    return;
                }
                clean.strip_prefix('\n').unwrap_or(clean)
            } else {
                clean
            }
        };
        if detect_links {
            output.push_str(&plain(slice));
        } else {
            output.push_str(&escape_markup(slice));
        }
        return;
    }
    let Some(element) = node.as_element() else {
        return;
    };
    let tag = element.name.local.as_ref();
    if tag == "pre" {
        if let Some(code) = highlighted_block(&node, theme) {
            output.push_str(&code);
            return;
        }
        output.push_str("<tt>");
        for child in node.children() {
            append(child, output, false, true, theme);
        }
        output.push_str("</tt>");
        ensure_newline(output);
        return;
    }
    if tag == "table" {
        table(node, output, theme);
        return;
    }
    if matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
        let size = match tag {
            "h1" => "xx-large",
            "h2" => "x-large",
            "h3" => "large",
            _ => "medium",
        };
        output.push_str(&format!("<span size=\"{size}\" weight=\"bold\">"));
        for c in node.children() {
            append(c, output, detect_links, in_pre, theme);
        }
        output.push_str("</span>");
        ensure_newline(output);
        return;
    }
    if tag == "blockquote" {
        output.push_str("▏ ");
    }
    if tag == "hr" {
        output.push_str("────────\n");
        return;
    }
    if tag == "ol" || tag == "ul" {
        let mut i = 0;
        for child in node.children() {
            if child
                .as_element()
                .is_some_and(|e| e.name.local.as_ref() == "li")
            {
                i += 1;
                if tag == "ol" {
                    output.push_str(&format!("{i}. "));
                } else {
                    output.push_str("• ");
                }
                for c in child.children() {
                    append(c, output, detect_links, in_pre, theme);
                }
                ensure_newline(output);
            }
        }
        return;
    }
    if tag == "mx-reply" {
        return;
    }
    let href = element
        .attrs
        .borrow()
        .iter()
        .find(|a| tag == "a" && a.name.local.as_ref() == "href" && allowed(&a.value))
        .map(|a| a.value.to_string());
    if let Some(url) = &href {
        output.push_str(&anchor(url));
    }
    let markup = match tag {
        "b" | "strong" => "b",
        "i" | "em" => "i",
        "s" | "del" => "s",
        "u" => "u",
        "code" if in_pre => "",
        "code" => "tt",
        "br" => {
            output.push('\n');
            return;
        }
        _ => "",
    };
    if !markup.is_empty() {
        output.push('<');
        output.push_str(markup);
        output.push('>');
    }
    if tag == "li" {
        output.push_str("• ");
    }
    for child in node.children() {
        append(
            child,
            output,
            detect_links && !matches!(tag, "a" | "code"),
            in_pre,
            theme,
        );
    }
    if !markup.is_empty() {
        output.push_str("</");
        output.push_str(markup);
        output.push('>');
    }
    if href.is_some() {
        output.push_str("</a>");
    }
    if matches!(tag, "p" | "div" | "li" | "blockquote") {
        ensure_newline(output);
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeTheme {
    Plain,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Text(String),
    Code(String),
}

fn has_pre_descendant(node: &NodeRef) -> bool {
    for child in node.children() {
        if child
            .as_element()
            .is_some_and(|e| e.name.local.as_ref() == "pre")
            || has_pre_descendant(&child)
        {
            return true;
        }
    }
    false
}

fn collect_blocks(node: NodeRef, text: &mut String, out: &mut Vec<Block>, theme: CodeTheme) {
    if let Some(el) = node.as_element() {
        let tag = el.name.local.as_ref();
        if tag == "pre" {
            let trimmed = text.trim_end();
            if !trimmed.is_empty() {
                out.push(Block::Text(trimmed.to_owned()));
            }
            text.clear();
            let mut code = String::new();
            append(node, &mut code, false, false, theme);
            let code_trimmed = code.trim_end();
            if !code_trimmed.is_empty() {
                out.push(Block::Code(code_trimmed.to_owned()));
            }
            return;
        }
        if matches!(tag, "div" | "html" | "body") && has_pre_descendant(&node) {
            for child in node.children() {
                collect_blocks(child, text, out, theme);
            }
            return;
        }
    }
    append(node, text, true, false, theme);
}

#[must_use]
pub fn blocks_with_theme(html: &str, theme: CodeTheme) -> Vec<Block> {
    let tree = Html::parse(html);
    tree.sanitize();
    let mut text = String::new();
    let mut out = Vec::new();
    for node in tree.children() {
        collect_blocks(node, &mut text, &mut out, theme);
    }
    let trimmed = text.trim_end();
    if !trimmed.is_empty() {
        out.push(Block::Text(trimmed.to_owned()));
    }
    out
}

#[must_use]
pub fn blocks(html: &str) -> Vec<Block> {
    blocks_with_theme(html, active_code_theme())
}

#[must_use]
pub fn markup_with_theme(html: &str, theme: CodeTheme) -> String {
    let tree = Html::parse(html);
    tree.sanitize();
    let mut result = String::new();
    for node in tree.children() {
        append(node, &mut result, true, false, theme);
    }
    result.trim_end().into()
}

#[must_use]
pub fn markup(html: &str) -> String {
    markup_with_theme(html, active_code_theme())
}
#[cfg(test)]
mod tests {
    #[test]
    fn highlights_chat_mentions_in_text_only() {
        assert_eq!(
            super::plain("@room @alice:example.org #news. a@b.com"),
            "<b><u>@room</u></b> <b><u>@alice:example.org</u></b> <b><u>#news</u></b>. a@b.com"
        );
        assert_eq!(super::markup("<code>@room</code>"), "<tt>@room</tt>");
    }

    #[test]
    fn link_destinations_and_punctuation() {
        assert_eq!(
            super::markup("<a href='https://example.org/a?x=1&amp;y=2'>meeting notes</a>"),
            "<a href=\"https://example.org/a?x=1&amp;y=2\">meeting notes</a>"
        );
        assert_eq!(
            super::plain("See (https://example.org/a(b))."),
            "See (<a href=\"https://example.org/a(b)\">https://example.org/a(b)</a>)."
        );
        assert_eq!(
            super::markup("<code>https://example.org</code>"),
            "<tt>https://example.org</tt>"
        );
    }
    #[test]
    fn markdown_heading_and_table() {
        use matrix_sdk::ruma::events::room::message::MessageType;
        let msg = crate::verify::markdown_message(
            "# Plan\n\n| Task | Owner |\n| --- | --- |\n| Tests | Ada |",
        );
        let MessageType::Text(t) = msg.msgtype else {
            panic!("expected text");
        };
        let rendered = super::markup(&t.formatted.unwrap().body);
        assert!(rendered.contains("weight=\"bold\">Plan</span>"));
        assert!(
            rendered.contains("<b>Task</b>")
                && rendered.contains(" │ ")
                && rendered.contains("Tests")
                && rendered.contains("Ada")
        );
    }
    #[test]
    fn no_external_resources() {
        let markup = super::markup(
            "<b>x &amp; y</b><img src='file:///etc/passwd'><a href='javascript:bad'>link</a>",
        );
        assert_eq!(markup, "<b>x &amp; y</b>link");
    }

    #[test]
    fn avoids_spurious_double_newlines_in_html() {
        assert_eq!(
            super::markup("<p>First</p>\n<p>Second</p>\n"),
            "First\nSecond"
        );
        assert_eq!(super::markup("<p>First<br />\nSecond</p>"), "First\nSecond");
        assert_eq!(
            super::markup("<p>First<br /><br />Second</p>"),
            "First\n\nSecond"
        );
        assert_eq!(
            super::markup("<ul>\n<li><p>One</p></li>\n<li><p>Two</p></li>\n</ul>"),
            "• One\n• Two"
        );
        assert_eq!(
            super::markup("<blockquote>\n<p>Quoted</p>\n</blockquote>\n<p>Reply</p>"),
            "▏ Quoted\nReply"
        );
        assert_eq!(super::markup("<mx-reply><p>Old</p></mx-reply>\nNew"), "New");
        assert_eq!(
            super::markup("<pre><code>a\n\nb</code></pre>"),
            "<tt>a\n\nb</tt>"
        );
    }

    #[test]
    fn splits_fenced_code_blocks_into_distinct_block_segments() {
        let html = "<p>Before</p><pre><code>ssh a30-dev\nHost clustergw</code></pre><p>After <code>inline</code></p>";
        let parts = super::blocks_with_theme(html, super::CodeTheme::Dark);
        assert_eq!(
            parts,
            vec![
                super::Block::Text("Before".to_owned()),
                super::Block::Code("<tt>ssh a30-dev\nHost clustergw</tt>".to_owned()),
                super::Block::Text("After <tt>inline</tt>".to_owned()),
            ]
        );
        for part in &parts {
            let text = match part {
                super::Block::Text(t) | super::Block::Code(t) => t,
            };
            assert!(
                gtk::pango::parse_markup(text, '\0').is_ok(),
                "block markup must be valid Pango markup: {text}"
            );
        }
        // Plain messages without <pre> stay a single Text block.
        assert_eq!(
            super::blocks_with_theme("<p>Hello <b>world</b></p>", super::CodeTheme::Light),
            vec![super::Block::Text("Hello <b>world</b>".to_owned())]
        );
    }
}
