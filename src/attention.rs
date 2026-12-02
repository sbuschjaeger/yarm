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

pub fn completion(
    host: &gtk::Box,
    buffer: &sourceview5::Buffer,
    state: Rc<RefCell<State>>,
    runtime: Arc<Runtime>,
) {
    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    host.append(&choices);
    let seq = Rc::new(Cell::new(0u64));
    type Members = Vec<(String, String)>;
    let cache = Rc::new(RefCell::new(None::<(u64, Members)>));
    buffer.connect_cursor_position_notify(move |buf| {
        let n = seq.get() + 1;
        seq.set(n);
        while let Some(c) = choices.first_child() {
            choices.remove(&c);
        }
        let Some(query) = prefix(buf) else { return };
        let Ok(s) = state.try_borrow() else { return };
        let Some((_, room)) = s.selected.clone() else {
            return;
        };
        let generation = s.generation;
        glib::spawn_future_local(glib::clone!(
            #[strong]
            choices,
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
            async move {
                glib::timeout_future(std::time::Duration::from_millis(120)).await;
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
                let members = cache.borrow();
                for (id, name) in members
                    .as_ref()
                    .unwrap()
                    .1
                    .iter()
                    .filter(|(id, name)| {
                        id.to_lowercase().contains(&query) || name.to_lowercase().contains(&query)
                    })
                    .take(4)
                {
                    let button = gtk::Button::with_label(name);
                    if let Some(label) = button.child().and_downcast::<gtk::Label>() {
                        label.set_max_width_chars(16);
                        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    }
                    button.set_tooltip_text(Some(id));
                    button.set_widget_name("mention-choice");
                    choices.append(&button);
                    button.connect_clicked(glib::clone!(
                        #[strong]
                        buf,
                        #[strong]
                        id,
                        move |_| {
                            let end = buf.iter_at_offset(buf.cursor_position());
                            let mut start = end;
                            while start.backward_char() {
                                if start.char() == '@' {
                                    break;
                                }
                            }
                            let mut end = end;
                            buf.begin_user_action();
                            buf.delete(&mut start, &mut end);
                            if let Ok(user) = matrix_sdk::ruma::UserId::parse(&id) {
                                buf.insert(
                                    &mut start,
                                    &format!("[{id}]({}) ", user.matrix_to_uri()),
                                );
                            }
                            buf.end_user_action();
                        }
                    ));
                }
            }
        ));
    });
}
