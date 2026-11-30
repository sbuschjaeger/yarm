use gtk::glib;
use ruma_html::{Html, NodeRef};
fn append(node: NodeRef, output: &mut String) {
    if let Some(text) = node.as_text() {
        output.push_str(&glib::markup_escape_text(&text.borrow()));
        return;
    }
    let Some(element) = node.as_element() else {
        return;
    };
    let tag = element.name.local.as_ref();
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
        append(child, output);
    }
    if !markup.is_empty() {
        output.push_str("</");
        output.push_str(markup);
        output.push('>');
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
        append(node, &mut result);
    }
    result.trim_end().into()
}
#[cfg(test)]
mod tests {
    #[test]
    fn no_external_resources() {
        let markup = super::markup(
            "<b>x &amp; y</b><img src='file:///etc/passwd'><a href='javascript:bad'>link</a>",
        );
        assert_eq!(markup, "<b>x &amp; y</b>link");
    }
}
