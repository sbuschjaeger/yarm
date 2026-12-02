use gtk::glib;
use ruma_html::{Html, NodeRef};
fn allowed(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https") && u.host().is_some() || u.scheme() == "mailto"
    }) || crate::conversations::is_matrix_link(url)
}
fn anchor(url: &str) -> String {
    format!("<a href=\"{}\">", glib::markup_escape_text(url))
}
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
            out.push_str(&glib::markup_escape_text(&text[last..m.start()]));
            out.push_str(&anchor(url));
            out.push_str(&glib::markup_escape_text(url));
            out.push_str("</a>");
            last = m.start() + url.len();
        }
    }
    out.push_str(&glib::markup_escape_text(&text[last..]));
    out
}
fn append(node: NodeRef, output: &mut String, detect_links: bool) {
    if let Some(text) = node.as_text() {
        if detect_links {
            output.push_str(&plain(&text.borrow()));
        } else {
            output.push_str(&glib::markup_escape_text(&text.borrow()));
        }
        return;
    }
    let Some(element) = node.as_element() else {
        return;
    };
    let tag = element.name.local.as_ref();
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
        "code" | "pre" => "tt",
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
            detect_links && !matches!(tag, "a" | "code" | "pre"),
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
    if matches!(tag, "p" | "div" | "li" | "blockquote" | "pre") {
        output.push('\n');
    }
}
pub fn markup(html: &str) -> String {
    let tree = Html::parse(html);
    tree.sanitize();
    let mut result = String::new();
    for node in tree.children() {
        append(node, &mut result, true);
    }
    result.trim_end().into()
}
#[cfg(test)]
mod tests {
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
    fn no_external_resources() {
        let markup = super::markup(
            "<b>x &amp; y</b><img src='file:///etc/passwd'><a href='javascript:bad'>link</a>",
        );
        assert_eq!(markup, "<b>x &amp; y</b>link");
    }
}
