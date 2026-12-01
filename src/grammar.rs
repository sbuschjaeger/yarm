mod premium;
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

enum Service {
    Custom(reqwest::Url),
    Premium(premium::Credentials),
}
impl Service {
    fn request(&self, client: &reqwest::Client, text: &str) -> reqwest::RequestBuilder {
        let mut form = vec![("text", text), ("language", "auto")];
        let url = match self {
            Self::Custom(url) => url.as_str(),
            Self::Premium(credentials) => {
                form.extend([
                    ("username", credentials.email.as_str()),
                    ("apiKey", credentials.key.as_str()),
                ]);
                premium::ENDPOINT
            }
        };
        client.post(url).form(&form)
    }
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
    let premium = premium::Premium::install(&panel, &endpoint);
    let premium_toggle = premium.toggle;
    let email = premium.email;
    let key = premium.key;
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
        #[strong]
        premium_toggle,
        #[strong]
        email,
        #[strong]
        key,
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
            let service = if premium_toggle.is_active() {
                if !remote.is_active() {
                    return;
                }
                let email = email.text().trim().to_owned();
                let key = key.text().to_string();
                if email.is_empty() || key.trim().is_empty() {
                    return;
                }
                Service::Premium(premium::Credentials { email, key })
            } else {
                let Ok(url) = reqwest::Url::parse(&endpoint.text()) else {
                    return;
                };
                let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
                if !(local && matches!(url.scheme(), "http" | "https")
                    || remote.is_active() && url.scheme() == "https")
                {
                    return;
                }
                Service::Custom(url)
            };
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
                        let mut response = service
                            .request(&client, &request)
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
                    let response = match reply {
                        Ok(Ok(response)) => response,
                        error => {
                            let code = error.ok().and_then(Result::err).and_then(|e| {
                                e.downcast_ref::<reqwest::Error>()
                                    .and_then(|http| http.status())
                            });
                            let message = match code.map(|s| s.as_u16()) {
                                Some(401 | 403) => {
                                    "LanguageTool denied access. Check your credentials and API plan."
                                }
                                Some(429) => "LanguageTool request limit reached. Try again later.",
                                _ => "LanguageTool unavailable",
                            };
                            results
                                .append(&gtk::Label::builder().label(message).wrap(true).build());
                            return;
                        }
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
    premium_toggle.connect_toggled(glib::clone!(
        #[strong]
        remote,
        #[strong]
        refresh,
        move |_| {
            remote.set_active(false);
            refresh();
        }
    ));
    email.connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    key.connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    remote.connect_toggled(move |_| refresh());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn premium_credentials_only_go_to_premium() {
        let client = reqwest::Client::new();
        let secret = premium::Credentials {
            email: "reader+test@example.test".into(),
            key: "sample&key".into(),
        };
        let request = Service::Premium(secret)
            .request(&client, "A draft")
            .build()
            .unwrap();
        assert_eq!(request.url().as_str(), premium::ENDPOINT);
        assert_eq!(request.method(), reqwest::Method::POST);
        let body = std::str::from_utf8(request.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(
            body,
            "text=A+draft&language=auto&username=reader%2Btest%40example.test&apiKey=sample%26key"
        );
        let custom = Service::Custom("http://localhost:8081/v2/check".parse().unwrap())
            .request(&client, "local")
            .build()
            .unwrap();
        assert_eq!(
            custom.body().unwrap().as_bytes().unwrap(),
            b"text=local&language=auto"
        );
    }
    #[test]
    fn unicode_offsets() {
        let s = "a🙂ü";
        assert_eq!(char_offset(s, 2), None);
        assert_eq!(char_offset(s, 3), Some(2));
        assert_eq!(char_offset(s, 4), Some(3));
        assert_eq!(char_offset(s, 5), None);
    }
}
