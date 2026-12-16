use gtk::{gdk, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn token(text: &str) -> Option<&str> {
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

pub fn configure(
    view: &sourceview5::View,
    buffer: &sourceview5::Buffer,
    send: &gtk::Button,
    container: &gtk::Box,
    conversation: &gtk::Box,
) {
    let options = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let enter = gtk::CheckButton::with_label("Enter sends");
    enter.set_active(true);
    options.append(&enter);
    let languages = libspelling::Provider::default().list_languages();
    let checker = libspelling::Checker::default();
    let codes: Vec<_> = (0..languages.n_items())
        .filter_map(|i| {
            languages
                .item(i)?
                .downcast::<libspelling::Language>()
                .ok()?
                .code()
        })
        .collect();
    if !codes.is_empty() {
        let names: Vec<_> = codes.iter().map(|s| s.as_str()).collect();
        let select = gtk::DropDown::from_strings(&names);
        if let Some(i) = codes
            .iter()
            .position(|c| Some(c) == checker.language().as_ref())
        {
            select.set_selected(i as u32);
        }
        select.connect_selected_notify(move |s| {
            if let Some(code) = codes.get(s.selected() as usize) {
                checker.set_language(code);
            }
        });
        options.append(&select);
    }
    let suggestions = gtk::DropDown::from_strings(&[]);
    suggestions.set_widget_name("emoji-suggestions");
    suggestions.set_visible(false);
    conversation.append(&suggestions);
    container.append(&options);
    let choices = Rc::new(RefCell::new(Vec::<String>::new()));
    buffer.connect_cursor_position_notify(glib::clone!(
        #[strong]
        choices,
        #[strong]
        suggestions,
        move |buf| {
            let end = buf.iter_at_offset(buf.cursor_position());
            let mut start = end;
            start.backward_chars(80);
            let text = buf.text(&start, &end, false);
            let mut choices = choices.borrow_mut();
            choices.clear();
            let mut labels = Vec::new();
            if let Some(prefix) = token(&text) {
                for e in emojis::iter() {
                    if let Some(code) = e.shortcodes().find(|code| code.starts_with(prefix)) {
                        choices.push(e.as_str().to_owned());
                        labels.push(format!("{} :{}:", e.as_str(), code));
                        if labels.len() == 8 {
                            break;
                        }
                    }
                }
            }
            suggestions.set_model(Some(&gtk::StringList::new(
                &labels.iter().map(String::as_str).collect::<Vec<_>>(),
            )));
            suggestions.set_selected(0);
            suggestions.set_visible(!choices.is_empty());
        }
    ));
    let composing = Rc::new(Cell::new(false));
    view.connect_preedit_changed(glib::clone!(
        #[strong]
        composing,
        move |_, text| composing.set(!text.is_empty())
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[strong]
        buffer,
        #[strong]
        send,
        move |_, key, _, mods| {
            if composing.get() || !mods.is_empty() {
                return glib::Propagation::Proceed;
            }
            if suggestions.is_visible() {
                let index = suggestions.selected();
                match key {
                    gdk::Key::Down => suggestions.set_selected(
                        (index + 1).min((choices.borrow().len() as u32).saturating_sub(1)),
                    ),
                    gdk::Key::Up => suggestions.set_selected(index.saturating_sub(1)),
                    gdk::Key::Escape => suggestions.set_visible(false),
                    gdk::Key::Return | gdk::Key::Tab => {
                        let emoji = choices.borrow().get(index as usize).cloned();
                        let mut end = buffer.iter_at_offset(buffer.cursor_position());
                        let mut start = end;
                        start.backward_chars(80);
                        let text = buffer.text(&start, &end, false);
                        if let (Some(prefix), Some(emoji)) = (token(&text), emoji) {
                            start = end;
                            start.backward_chars(prefix.len() as i32 + 1);
                            buffer.begin_user_action();
                            buffer.delete(&mut start, &mut end);
                            buffer.insert(&mut start, &emoji);
                            buffer.end_user_action();
                        }
                    }
                    _ => return glib::Propagation::Proceed,
                }
                return glib::Propagation::Stop;
            }
            if key == gdk::Key::Return && enter.is_active() {
                if send.is_sensitive() {
                    send.emit_clicked();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    view.add_controller(keys);
}

#[cfg(test)]
mod tests {
    use super::token;
    #[test]
    fn token_boundaries() {
        assert_eq!(token("🙂 :roc"), Some("roc"));
        assert_eq!(token("https://x/:roc"), None);
        assert_eq!(token(":roc "), None);
    }
}
