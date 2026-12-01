use gtk::{glib, prelude::*};
use serde::Deserialize;
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};
use tokio::runtime::Runtime;

#[derive(Deserialize)]
struct Response {
    matches: Vec<Match>,
}
#[derive(Deserialize)]
struct Match {
    offset: usize,
    length: usize,
    message: String,
    replacements: Vec<Replacement>,
}
#[derive(Deserialize)]
struct Replacement {
    value: String,
}

fn char_offset(text: &str, utf16: usize) -> Option<i32> {
    let mut units = 0;
    let mut chars = 0;
    for ch in text.chars() {
        if units == utf16 {
            return Some(chars);
        }
        units += ch.len_utf16();
        if units > utf16 {
            return None;
        }
        chars += 1;
    }
    (units == utf16).then_some(chars)
}

pub fn install(buffer: &sourceview5::Buffer, host: &gtk::Box, runtime: Arc<Runtime>) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let toggle = gtk::CheckButton::with_label("Check grammar with LanguageTool");
    toggle.set_widget_name("grammar-toggle");
    panel.append(&toggle);
    let endpoint = gtk::Entry::builder()
        .text("http://127.0.0.1:8081/v2/check")
        .placeholder_text("LanguageTool endpoint")
        .build();
    endpoint.set_widget_name("grammar-endpoint");
    panel.append(&endpoint);
    let remote = gtk::CheckButton::with_label(
        "Allow sending unsent drafts to this external service outside Matrix encryption",
    );
    panel.append(&remote);
    let results = gtk::Box::new(gtk::Orientation::Vertical, 2);
    results.set_widget_name("grammar-results");
    panel.append(&results);
    let expander = gtk::Expander::builder()
        .label("Grammar")
        .child(&panel)
        .build();
    host.append(&expander);
    let counter = Rc::new(Cell::new(0u64));
    let tag = gtk::TextTag::builder()
        .underline(gtk::pango::Underline::Single)
        .underline_rgba(&gtk::gdk::RGBA::new(0.15, 0.45, 0.9, 1.))
        .build();
    buffer.tag_table().add(&tag);
    let refresh = Rc::new(glib::clone!(
        #[strong]
        buffer,
        #[strong]
        counter,
        #[strong]
        results,
        #[strong]
        tag,
        #[strong]
        toggle,
        #[strong]
        endpoint,
        #[strong]
        remote,
        move || {
            let revision = counter.get() + 1;
            counter.set(revision);
            while let Some(w) = results.first_child() {
                results.remove(&w);
            }
            buffer.remove_tag(&tag, &buffer.start_iter(), &buffer.end_iter());
            if !toggle.is_active() {
                return;
            }
            let Ok(url) = reqwest::Url::parse(&endpoint.text()) else {
                return;
            };
            let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
            if !(local && matches!(url.scheme(), "http" | "https")
                || remote.is_active() && url.scheme() == "https")
            {
                return;
            }
            let text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .to_string();
            if text.trim().is_empty() || text.len() > 32_768 {
                return;
            }
            glib::spawn_future_local(glib::clone!(
                #[strong]
                counter,
                #[strong]
                results,
                #[strong]
                buffer,
                #[strong]
                tag,
                #[strong]
                runtime,
                async move {
                    glib::timeout_future(Duration::from_millis(800)).await;
                    if counter.get() != revision {
                        return;
                    }
                    let request = text.clone();
                    let task = runtime.spawn(async move {
                        let client = reqwest::Client::builder()
                            .no_proxy()
                            .redirect(reqwest::redirect::Policy::none())
                            .timeout(Duration::from_secs(8))
                            .build()?;
                        let mut response = client
                            .post(url)
                            .form(&[("text", request.as_str()), ("language", "auto")])
                            .send()
                            .await?
                            .error_for_status()?;
                        let mut data = Vec::new();
                        while let Some(chunk) = response.chunk().await? {
                            if chunk.len() > 1024 * 1024 - data.len() {
                                return Err("LanguageTool response exceeds 1 MiB".into());
                            }
                            data.extend_from_slice(&chunk);
                        }
                        Ok::<Response, crate::backend::Failure>(serde_json::from_slice(&data)?)
                    });
                    let reply = task.await;
                    if counter.get() != revision {
                        return;
                    }
                    let Ok(Ok(response)) = reply else {
                        results.append(&gtk::Label::new(Some("LanguageTool unavailable")));
                        return;
                    };
                    for m in response.matches.into_iter().take(30) {
                        let Some(end) = m
                            .offset
                            .checked_add(m.length)
                            .and_then(|n| char_offset(&text, n))
                        else {
                            continue;
                        };
                        let Some(start) = char_offset(&text, m.offset) else {
                            continue;
                        };
                        buffer.apply_tag(
                            &tag,
                            &buffer.iter_at_offset(start),
                            &buffer.iter_at_offset(end),
                        );
                        let Some(replacement) = m.replacements.into_iter().next() else {
                            continue;
                        };
                        let button = gtk::Button::with_label(&format!(
                            "{} → {}",
                            m.message, replacement.value
                        ));
                        button.connect_clicked(glib::clone!(
                            #[strong]
                            buffer,
                            #[strong]
                            counter,
                            move |_| {
                                if counter.get() != revision {
                                    return;
                                }
                                let mut a = buffer.iter_at_offset(start);
                                let mut b = buffer.iter_at_offset(end);
                                buffer.begin_user_action();
                                buffer.delete(&mut a, &mut b);
                                buffer.insert(&mut a, &replacement.value);
                                buffer.end_user_action();
                            }
                        ));
                        results.append(&button);
                    }
                }
            ));
        }
    ));
    buffer.connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    toggle.connect_toggled(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    endpoint.connect_changed(glib::clone!(
        #[strong]
        remote,
        #[strong]
        refresh,
        move |_| {
            remote.set_active(false);
            refresh();
        }
    ));
    remote.connect_toggled(move |_| refresh());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_offsets() {
        let s = "a🙂ü";
        assert_eq!(char_offset(s, 2), None);
        assert_eq!(char_offset(s, 3), Some(2));
        assert_eq!(char_offset(s, 4), Some(3));
        assert_eq!(char_offset(s, 5), None);
    }
}
