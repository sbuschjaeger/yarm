use crate::{State, backend::Focus, search::Open};
use gtk::{glib, prelude::*};
use matrix_sdk::{
    room::edit::EditedContent, ruma::events::room::message::RoomMessageEventContentWithoutRelation,
};
use matrix_sdk_ui::timeline::EventTimelineItem;
use std::{cell::RefCell, rc::Rc, sync::Arc};
use tokio::runtime::Runtime;

pub(super) async fn retry(
    room: &matrix_sdk::Room,
    event: &EventTimelineItem,
) -> Result<(), crate::backend::Failure> {
    if let Some(handle) = event.local_echo_send_handle() {
        handle.unwedge().await?;
        room.send_queue().set_enabled(true);
    }
    Ok(())
}

pub fn sender_name(event: &EventTimelineItem) -> &str {
    if let matrix_sdk_ui::timeline::TimelineDetails::Ready(profile) = event.sender_profile()
        && !profile.display_name_ambiguous
        && let Some(name) = profile.display_name.as_deref()
    {
        return name;
    }
    event.sender().as_str()
}
pub fn render(event: &EventTimelineItem, continuation: bool) -> String {
    let seconds = u64::from(event.timestamp().get()) / 1000;
    let time = glib::DateTime::from_unix_local(seconds as i64)
        .and_then(|v| v.format("%H:%M"))
        .map(|v| v.to_string())
        .unwrap_or_default();
    use matrix_sdk_ui::timeline::{MembershipChange, TimelineItemContent};
    let activity = match event.content() {
        TimelineItemContent::OtherState(state) => Some(
            match state.content().event_type().to_string().as_str() {
                "m.room.create" => "created the room",
                "m.room.name" => "set the room name",
                "m.room.join_rules" => "updated the joining rules",
                "m.room.power_levels" => "updated room permissions",
                "m.room.history_visibility" => "updated history visibility",
                "m.room.guest_access" => "updated guest access",
                "m.room.encryption" => "enabled encryption",
                "m.room.avatar" => "changed the room icon",
                "m.room.topic" => "changed the topic",
                _ => "updated the room settings",
            }
            .to_owned(),
        ),
        TimelineItemContent::ProfileChange(_) => Some("updated their profile".into()),
        TimelineItemContent::MembershipChange(change) => Some(match change.change() {
            Some(MembershipChange::Joined | MembershipChange::InvitationAccepted) => {
                "joined the room".into()
            }
            Some(MembershipChange::Left) => "left the room".into(),
            Some(MembershipChange::Invited) => format!("invited {}", change.user_id()),
            _ => format!("updated membership for {}", change.user_id()),
        }),
        _ => None,
    };
    if let Some(activity) = activity {
        return format!(
            "<small>{} {}   {}</small>",
            glib::markup_escape_text(sender_name(event)),
            glib::markup_escape_text(&activity),
            time
        );
    }
    let body = event
        .content()
        .as_message()
        .map(|m| m.body())
        .unwrap_or_else(|| {
            if event.content().is_redacted() {
                "[Redacted]"
            } else {
                "[Room event]"
            }
        });
    let reactions = event
        .reactions()
        .iter()
        .map(|(key, senders)| format!(" {key} {}", senders.len()))
        .collect::<String>();
    use matrix_sdk::ruma::events::room::message::MessageType;
    let formatted = event
        .content()
        .as_message()
        .and_then(|m| match m.msgtype() {
            MessageType::Text(t) => t.formatted.as_ref(),
            MessageType::Notice(t) => t.formatted.as_ref(),
            MessageType::Emote(t) => t.formatted.as_ref(),
            _ => None,
        });
    let body = formatted
        .filter(|f| f.body.len() < 65536)
        .map(|f| crate::formatting::markup(&f.body))
        .unwrap_or_else(|| glib::markup_escape_text(body).to_string());
    let edited = if event.content().as_message().is_some_and(|m| m.is_edited()) {
        " · edited"
    } else {
        ""
    };
    use matrix_sdk_ui::timeline::EventSendState;
    let delivery = match event.send_state() {
        Some(EventSendState::NotSentYet { .. }) => " · queued",
        Some(EventSendState::SendingFailed { .. }) => " · send failed",
        Some(EventSendState::Sent { .. }) => " · sent",
        _ => "",
    };
    if continuation {
        return format!(
            "{body}{} <small>{edited}{delivery}</small>",
            glib::markup_escape_text(&reactions)
        );
    }
    format!(
        "<b>{}</b>   <small>{}{}{}</small>\n{}{}",
        glib::markup_escape_text(sender_name(event)),
        time,
        edited,
        delivery,
        body,
        glib::markup_escape_text(&reactions)
    )
}

#[allow(
    deprecated,
    reason = "GTK Dialog supports the editable message action field"
)]
pub(super) fn install(
    list: &gtk::ListView,
    window: &gtk::ApplicationWindow,
    state: Rc<RefCell<State>>,
    open: Open,
    runtime: Arc<Runtime>,
    status: &gtk::Label,
) {
    list.connect_activate(glib::clone!(
        #[weak]
        window,
        #[strong]
        status,
        move |_, index| {
            let s = state.borrow();
            let Some(event) = s
                .events
                .get(index as usize)
                .and_then(|i| i.as_event())
                .cloned()
            else {
                return;
            };
            let Some((_, room)) = s.selected.clone() else {
                return;
            };
            let Some(timeline) = s.timeline.clone() else {
                return;
            };
            let dialog = gtk::Dialog::builder()
                .transient_for(&window)
                .modal(true)
                .title("Message actions")
                .build();
            let text = gtk::Entry::builder()
                .placeholder_text("Reply, replacement text, or reaction")
                .build();
            dialog.content_area().append(
                &gtk::Label::builder()
                    .use_markup(true)
                    .label(render(&event, false))
                    .wrap(true)
                    .max_width_chars(60)
                    .build(),
            );
            dialog.content_area().append(&text);
            dialog.add_button("Cancel", gtk::ResponseType::Cancel);
            for (label, id) in [("Reply", 1), ("React", 2), ("Thread", 3)] {
                dialog.add_button(label, gtk::ResponseType::Other(id));
            }
            let attachment = event
                .content()
                .as_message()
                .and_then(|m| match m.msgtype() {
                    matrix_sdk::ruma::events::room::message::MessageType::Image(i) => {
                        Some((i.source.clone(), true))
                    }
                    matrix_sdk::ruma::events::room::message::MessageType::File(f) => {
                        Some((f.source.clone(), false))
                    }
                    _ => None,
                });
            if let Some((_, image)) = &attachment {
                if *image {
                    dialog.add_button("Open image", gtk::ResponseType::Other(8));
                }
                dialog.add_button("Save file…", gtk::ResponseType::Other(9));
            }
            if event.local_echo_send_handle().is_some() {
                dialog.add_button("Retry", gtk::ResponseType::Other(6));
                dialog.add_button("Cancel send", gtk::ResponseType::Other(7));
            }
            if event.is_editable() {
                dialog.add_button("Edit", gtk::ResponseType::Other(4));
            }
            if event.is_own() {
                dialog.add_button("Redact", gtk::ResponseType::Other(5));
            }
            glib::spawn_future_local(glib::clone!(
                #[strong]
                open,
                #[strong]
                runtime,
                #[strong]
                status,
                async move {
                    let response = dialog.run_future().await;
                    dialog.close();
                    let gtk::ResponseType::Other(action) = response else {
                        return;
                    };
                    let id = event.identifier();
                    let remote = event.event_id().map(ToOwned::to_owned);
                    let input = text.text().to_string();
                    if action == 3 {
                        if let Some(id) = event.content().thread_root().or(remote) {
                            open(room, Some(Focus::Thread(id)));
                        }
                        return;
                    }
                    if let Some((src, _)) = attachment {
                        if action == 8 {
                            if let Err(e) = crate::timeline_view::view_image(
                                room,
                                src,
                                runtime,
                                window.upcast_ref(),
                            )
                            .await
                            {
                                status.set_text(&e.to_string());
                            }
                            return;
                        }
                        if action == 9 {
                            if let Ok(file) =
                                gtk::FileDialog::new().save_future(Some(&window)).await
                                && let Some(path) = file.path()
                            {
                                let task = runtime.spawn(async move {
                                    use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
                                    let bytes = crate::media::download(
                                        &room.client(),
                                        &MediaRequestParameters {
                                            source: src,
                                            format: MediaFormat::File,
                                        },
                                    )
                                    .await?;
                                    tokio::fs::write(path, bytes).await?;
                                    Ok::<_, crate::backend::Failure>(())
                                });
                                match task.await {
                                    Ok(Ok(())) => {}
                                    Ok(Err(e)) => status.set_text(&e.to_string()),
                                    Err(e) => status.set_text(&e.to_string()),
                                }
                            }
                            return;
                        }
                    }
                    if matches!(action, 1 | 2 | 4) && input.trim().is_empty() {
                        status.set_text("Enter text for this action");
                        return;
                    }
                    let result = runtime
                        .spawn(async move {
                            match action {
                                1 => {
                                    let remote =
                                        remote.ok_or("Wait until the message has been sent")?;
                                    timeline
                                        .send_reply(
                                            RoomMessageEventContentWithoutRelation::text_plain(
                                                input,
                                            ),
                                            remote,
                                        )
                                        .await?;
                                }
                                2 => {
                                    timeline.toggle_reaction(&id, &input).await?;
                                }
                                4 => {
                                    timeline
                                        .edit(
                                            &id,
                                            EditedContent::RoomMessage(
                                                RoomMessageEventContentWithoutRelation::text_plain(
                                                    input,
                                                ),
                                            ),
                                        )
                                        .await?;
                                }
                                6 => retry(&room, &event).await?,
                                7 => {
                                    if let Some(h) = event.local_echo_send_handle() {
                                        h.abort().await?;
                                    }
                                }
                                5 => timeline.redact(&id, None).await?,
                                _ => {}
                            }
                            Ok::<_, crate::backend::Failure>(())
                        })
                        .await;
                    match result {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => status.set_text(&e.to_string()),
                        Err(e) => status.set_text(&e.to_string()),
                    }
                }
            ));
        }
    ));
}
