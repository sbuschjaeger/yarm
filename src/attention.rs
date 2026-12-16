use crate::{State, backend::Failure};
use gtk::{glib, prelude::*};
use matrix_sdk::{
    RoomMemberships,
    notification_settings::RoomNotificationMode as Mode,
    ruma::{
        MatrixToUri,
        events::{
            Mentions,
            room::message::{MessageType, RoomMessageEventContent},
        },
        matrix_uri::MatrixId,
    },
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
use tokio::runtime::Runtime;

pub fn message(text: &str) -> RoomMessageEventContent {
    let msg = RoomMessageEventContent::text_markdown(text);
    let mut mentions = Mentions::new();
    if let MessageType::Text(t) = &msg.msgtype
        && let Some(f) = &t.formatted
    {
        fn visit(node: ruma_html::NodeRef, mentions: &mut Mentions) {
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
                visit(child, mentions);
            }
        }
        let tree = ruma_html::Html::parse(&f.body);
        for node in tree.children() {
            visit(node, &mut mentions);
        }
    }
    msg.add_mentions(mentions)
}

pub fn rooms(
    host: &gtk::Box,
    state: Rc<RefCell<State>>,
    runtime: Arc<Runtime>,
    status: &gtk::Label,
) {
    let modes =
        gtk::DropDown::from_strings(&["Account default", "All messages", "Mentions only", "Mute"]);
    modes.set_widget_name("room-notifications");
    let title = gtk::Label::builder()
        .label("Notifications")
        .xalign(0.)
        .build();
    host.append(&title);
    host.append(&modes);
    let updating = Rc::new(Cell::new(false));
    modes.connect_map(glib::clone!(
        #[strong]
        state,
        #[strong]
        runtime,
        #[strong]
        updating,
        move |w| {
            let Some((_, room)) = state.borrow().selected.clone() else {
                return;
            };
            let generation = state.borrow().generation;
            w.set_sensitive(false);
            let job = runtime.spawn(async move { room.user_defined_notification_mode().await });
            glib::spawn_future_local(glib::clone!(
                #[strong]
                state,
                #[strong]
                w,
                #[strong]
                updating,
                async move {
                    let mode = job.await.ok().flatten();
                    if state.borrow().generation != generation {
                        return;
                    }
                    updating.set(true);
                    w.set_selected(match mode {
                        Some(Mode::AllMessages) => 1,
                        Some(Mode::MentionsAndKeywordsOnly) => 2,
                        Some(Mode::Mute) => 3,
                        _ => 0,
                    });
                    updating.set(false);
                    w.set_sensitive(true);
                }
            ));
        }
    ));
    modes.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        #[strong]
        runtime,
        #[strong]
        status,
        move |w| {
            if updating.get() {
                return;
            }
            let Some((_, room)) = state.borrow().selected.clone() else {
                return;
            };
            let choice = w.selected();
            w.set_sensitive(false);
            let task = runtime.spawn(async move {
                let settings = room.client().notification_settings().await;
                let mode = [Mode::AllMessages, Mode::MentionsAndKeywordsOnly, Mode::Mute]
                    .get(choice.wrapping_sub(1) as usize)
                    .copied();
                let mut updates = settings.subscribe_to_changes();
                for attempt in 0..3 {
                    let result = match mode {
                        Some(mode) => {
                            settings
                                .set_room_notification_mode(room.room_id(), mode)
                                .await
                        }
                        None => {
                            settings
                                .delete_user_defined_room_rules(room.room_id())
                                .await
                        }
                    };
                    match result {
                        Err(matrix_sdk::NotificationSettingsError::UnableToRemovePushRule)
                            if attempt < 2 =>
                        {
                            // A concurrent sync can briefly restore a rule already deleted on the server.
                            let _ = tokio::time::timeout(
                                std::time::Duration::from_secs(2),
                                updates.recv(),
                            )
                            .await;
                        }
                        other => {
                            other?;
                            break;
                        }
                    }
                }
                if let Some(mode) = mode {
                    room.update_cached_user_defined_notification_mode(mode);
                } else {
                    room.clear_user_defined_notification_mode();
                }
                Ok::<_, Failure>(())
            });
            glib::spawn_future_local(glib::clone!(
                #[strong]
                w,
                #[strong]
                status,
                async move {
                    let result = task.await;
                    w.set_sensitive(true);
                    match result {
                        Ok(Ok(())) => status.set_text("Room notifications updated"),
                        Ok(Err(e)) => status.set_text(&e.to_string()),
                        Err(e) => status.set_text(&e.to_string()),
                    }
                }
            ));
        }
    ));
    let unread = gtk::Button::with_label("Mark unread");
    unread.set_widget_name("mark-room-unread");
    host.append(&unread);
    unread.connect_clicked(glib::clone!(
        #[strong]
        status,
        move |_| {
            let Some((_, r)) = state.borrow().selected.clone() else {
                return;
            };
            state.borrow_mut().hold_unread = true;
            let task = runtime.spawn(async move { r.set_unread_flag(true).await });
            glib::spawn_future_local(glib::clone!(
                #[strong]
                status,
                async move {
                    match task.await {
                        Ok(Ok(())) => status.set_text("Room marked unread"),
                        Ok(Err(e)) => status.set_text(&e.to_string()),
                        Err(e) => status.set_text(&e.to_string()),
                    }
                }
            ));
        }
    ));
}

fn prefix(buf: &sourceview5::Buffer) -> Option<String> {
    let end = buf.iter_at_offset(buf.cursor_position());
    let mut start = end;
    start.backward_chars(256);
    let text = buf.text(&start, &end, false);
    text.split_whitespace()
        .next_back()
        .filter(|s| text.ends_with(s))
        .and_then(|s| s.strip_prefix('@'))
        .filter(|s| !s.contains(['[', ']', '(', ')']))
        .map(str::to_lowercase)
}

fn member_rank(id: &str, name: &str, query: &str) -> Option<u8> {
    if query.is_empty() {
        return Some(0);
    }
    let name_lower = name.to_lowercase();
    let localpart = id
        .strip_prefix('@')
        .and_then(|s| s.split(':').next())
        .unwrap_or(id)
        .to_lowercase();
    if name_lower == query || localpart == query {
        return Some(0);
    }
    if name_lower.starts_with(query) || localpart.starts_with(query) {
        return Some(1);
    }
    if name_lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(query))
    {
        return Some(2);
    }
    if name_lower.contains(query) || id.to_lowercase().contains(query) {
        return Some(3);
    }
    None
}

fn insert_mention(buf: &sourceview5::Buffer, composer: &sourceview5::View, id: &str, name: &str) {
    let mut end = buf.iter_at_offset(buf.cursor_position());
    let mut start = end;
    let mut found = false;
    while start.backward_char() {
        let ch = start.char();
        if ch == '@' {
            found = true;
            break;
        }
        if ch.is_whitespace() {
            break;
        }
    }
    if let Ok(user) = matrix_sdk::ruma::UserId::parse(id) {
        let cleaned = name.replace(['[', ']'], "");
        let label = if cleaned.trim().is_empty() {
            id
        } else {
            cleaned.as_str()
        };
        buf.begin_user_action();
        if found {
            buf.delete(&mut start, &mut end);
        } else {
            start = end;
        }
        buf.insert(&mut start, &format!("[{label}]({}) ", user.matrix_to_uri()));
        buf.end_user_action();
    }
    composer.grab_focus();
}

pub fn completion(
    host: &gtk::Box,
    composer: &sourceview5::View,
    buffer: &sourceview5::Buffer,
    state: Rc<RefCell<State>>,
    runtime: Arc<Runtime>,
) {
    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    choices.add_css_class("mention-bar");
    choices.set_visible(false);
    host.append(&choices);
    let seq = Rc::new(Cell::new(0u64));
    type Members = Vec<(String, String)>;
    type Shown = Vec<(String, String, gtk::Button)>;
    let cache = Rc::new(RefCell::new(None::<(u64, Members)>));
    let shown = Rc::new(RefCell::new(Shown::new()));
    let selected = Rc::new(Cell::new(0usize));

    let highlight = |list: &Shown, index: usize| {
        for (i, (_, _, button)) in list.iter().enumerate() {
            if i == index {
                button.add_css_class("mention-selected");
            } else {
                button.remove_css_class("mention-selected");
            }
        }
    };
    let clear = Rc::new(glib::clone!(
        #[strong]
        choices,
        #[strong]
        shown,
        #[strong]
        selected,
        move || {
            while let Some(c) = choices.first_child() {
                choices.remove(&c);
            }
            shown.borrow_mut().clear();
            selected.set(0);
            choices.set_visible(false);
        }
    ));
    let populate = Rc::new(glib::clone!(
        #[strong]
        choices,
        #[strong]
        shown,
        #[strong]
        selected,
        #[strong]
        clear,
        #[weak]
        composer,
        move |buf: &sourceview5::Buffer, members: &[(String, String)], query: &str| {
            clear();
            let mut matched: Vec<_> = members
                .iter()
                .filter_map(|(id, name)| {
                    member_rank(id, name, query).map(|rank| (rank, name.to_lowercase(), id, name))
                })
                .collect();
            matched.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then(a.2.cmp(b.2)));
            let mut list = shown.borrow_mut();
            for (_, _, id, name) in matched.into_iter().take(6) {
                let button = gtk::Button::with_label(name);
                if let Some(label) = button.child().and_downcast::<gtk::Label>() {
                    label.set_max_width_chars(18);
                    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                }
                button.set_tooltip_text(Some(id));
                button.set_widget_name("mention-choice");
                button.add_css_class("mention-choice");
                button.set_focusable(false);
                choices.append(&button);
                button.connect_clicked(glib::clone!(
                    #[strong]
                    buf,
                    #[weak]
                    composer,
                    #[strong]
                    id,
                    #[strong]
                    name,
                    move |_| insert_mention(&buf, &composer, &id, &name)
                ));
                list.push((id.clone(), name.clone(), button));
            }
            if !list.is_empty() {
                selected.set(0);
                highlight(&list, 0);
                choices.set_visible(true);
            }
        }
    ));

    buffer.connect_cursor_position_notify(glib::clone!(
        #[strong]
        clear,
        #[strong]
        populate,
        move |buf| {
            let n = seq.get() + 1;
            seq.set(n);
            clear();
            let Some(query) = prefix(buf) else { return };
            let Ok(s) = state.try_borrow() else { return };
            let Some((_, room)) = s.selected.clone() else {
                return;
            };
            let generation = s.generation;
            drop(s);
            if let Some((cached_gen, members)) = cache.borrow().as_ref()
                && *cached_gen == generation
            {
                populate(buf, members, &query);
                return;
            }
            glib::spawn_future_local(glib::clone!(
                #[strong]
                buf,
                #[strong]
                seq,
                #[strong]
                cache,
                #[strong]
                runtime,
                #[strong]
                state,
                #[strong]
                populate,
                async move {
                    glib::timeout_future(std::time::Duration::from_millis(60)).await;
                    if seq.get() != n {
                        return;
                    }
                    let needs = cache
                        .borrow()
                        .as_ref()
                        .is_none_or(|(g, _)| *g != generation);
                    if needs {
                        let me = room.client().user_id().unwrap().to_owned();
                        let job = runtime.spawn(async move {
                            let members = room.members(RoomMemberships::JOIN).await?;
                            Ok::<Members, Failure>(
                                members
                                    .into_iter()
                                    .filter(|m| m.user_id() != me)
                                    .map(|m| {
                                        (
                                            m.user_id().to_string(),
                                            m.display_name()
                                                .unwrap_or(m.user_id().as_str())
                                                .to_string(),
                                        )
                                    })
                                    .collect(),
                            )
                        });
                        let Ok(Ok(members)) = job.await else { return };
                        if state.borrow().generation != generation {
                            return;
                        }
                        *cache.borrow_mut() = Some((generation, members));
                    }
                    if seq.get() != n || state.borrow().generation != generation {
                        return;
                    }
                    if let Some((_, members)) = cache.borrow().as_ref() {
                        populate(&buf, members, &query);
                    }
                }
            ));
        }
    ));

    let composing = Rc::new(Cell::new(false));
    composer.connect_preedit_changed(glib::clone!(
        #[strong]
        composing,
        move |_, text| composing.set(!text.is_empty())
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[strong]
        buffer,
        #[weak]
        composer,
        #[strong]
        shown,
        #[strong]
        selected,
        #[strong]
        clear,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, mods| {
            use gtk::gdk;
            if composing.get() {
                return glib::Propagation::Proceed;
            }
            let len = shown.borrow().len();
            if len == 0 {
                return glib::Propagation::Proceed;
            }
            let clean_mods = mods - gdk::ModifierType::LOCK_MASK;
            match key {
                gdk::Key::Tab | gdk::Key::Return if clean_mods.is_empty() => {
                    let choice = shown
                        .borrow()
                        .get(selected.get())
                        .map(|(id, name, _)| (id.clone(), name.clone()));
                    if let Some((id, name)) = choice {
                        insert_mention(&buffer, &composer, &id, &name);
                        clear();
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::ISO_Left_Tab
                    if clean_mods == gdk::ModifierType::SHIFT_MASK || clean_mods.is_empty() =>
                {
                    let next = (selected.get() + len - 1) % len;
                    selected.set(next);
                    highlight(&shown.borrow(), next);
                    glib::Propagation::Stop
                }
                gdk::Key::Left | gdk::Key::Up if clean_mods.is_empty() => {
                    let next = (selected.get() + len - 1) % len;
                    selected.set(next);
                    highlight(&shown.borrow(), next);
                    glib::Propagation::Stop
                }
                gdk::Key::Right | gdk::Key::Down if clean_mods.is_empty() => {
                    let next = (selected.get() + 1) % len;
                    selected.set(next);
                    highlight(&shown.borrow(), next);
                    glib::Propagation::Stop
                }
                gdk::Key::Escape if clean_mods.is_empty() => {
                    clear();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        }
    ));
    composer.add_controller(keys);
}

#[cfg(test)]
mod tests {
    use super::member_rank;

    #[test]
    fn mention_ranking_prefers_prefix_over_substring() {
        assert_eq!(member_rank("@ewald:example.org", "Ewald", "ewald"), Some(0));
        assert_eq!(
            member_rank("@ewald:example.org", "Ewald Meyer", "ew"),
            Some(1)
        );
        assert_eq!(member_rank("@m:example.org", "Dr. Ewald", "ew"), Some(2));
        assert_eq!(member_rank("@x:example.org", "Steward", "ew"), Some(3));
        assert_eq!(member_rank("@bob:example.org", "Bob", "ew"), None);
    }
}
