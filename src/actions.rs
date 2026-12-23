use crate::{State, backend::Focus, search::Open};
use adw::prelude::{MessageDialogExt, MessageDialogExtManual};
use gtk::{glib, prelude::*};
use matrix_sdk::room::edit::EditedContent;
use matrix_sdk_ui::timeline::{EventTimelineItem, Timeline, TimelineEventItemId, TimelineUniqueId};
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

pub fn attachment(
    event: &EventTimelineItem,
) -> Option<(matrix_sdk::ruma::events::room::MediaSource, bool)> {
    use matrix_sdk::ruma::events::room::message::MessageType;
    match event.content().as_message()?.msgtype() {
        MessageType::Image(i) => Some((i.source.clone(), true)),
        MessageType::File(f) => Some((
            f.source.clone(),
            f.info
                .as_ref()
                .and_then(|i| i.mimetype.as_deref())
                .is_some_and(|s| s.starts_with("image/")),
        )),
        MessageType::Audio(a) => Some((a.source.clone(), false)),
        MessageType::Video(v) => Some((v.source.clone(), false)),
        _ => None,
    }
}
pub async fn save_file(
    room: matrix_sdk::Room,
    src: matrix_sdk::ruma::events::room::MediaSource,
    name: String,
    window: &gtk::Window,
    runtime: Arc<Runtime>,
) -> Result<(), crate::backend::Failure> {
    let filename = std::path::Path::new(&name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("attachment");
    let dialog = gtk::FileDialog::builder().initial_name(filename).build();
    let file = match dialog.save_future(Some(window)).await {
        Ok(file) => file,
        Err(e) if e.matches(gtk::DialogError::Dismissed) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let bytes = runtime
        .spawn(async move {
            use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
            crate::media::download(
                &room.client(),
                &MediaRequestParameters {
                    source: src,
                    format: MediaFormat::File,
                },
            )
            .await
        })
        .await??;
    file.replace_contents_future(bytes, None, false, gtk::gio::FileCreateFlags::NONE)
        .await
        .map_err(|(_, e)| e)?;
    Ok(())
}
pub fn profile_name<'a>(
    sender: &'a matrix_sdk::ruma::UserId,
    profile: &'a matrix_sdk_ui::timeline::TimelineDetails<matrix_sdk_ui::timeline::Profile>,
) -> &'a str {
    if let matrix_sdk_ui::timeline::TimelineDetails::Ready(profile) = profile
        && !profile.display_name_ambiguous
        && let Some(name) = profile.display_name.as_deref()
    {
        return name;
    }
    sender.as_str()
}
pub fn sender_name(event: &EventTimelineItem) -> &str {
    profile_name(event.sender(), event.sender_profile())
}
pub fn event_time(event: &EventTimelineItem) -> String {
    let seconds = u64::from(event.timestamp().get()) / 1000;
    glib::DateTime::from_unix_local(seconds as i64)
        .and_then(|v| v.format("%H:%M"))
        .map(|v| v.to_string())
        .unwrap_or_default()
}
pub fn event_meta_suffix(event: &EventTimelineItem) -> String {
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
    format!("{edited}{delivery}")
}
pub fn reply_markup(event: &EventTimelineItem) -> Option<String> {
    let reply = event.content().in_reply_to()?;
    let markup = match &reply.event {
        matrix_sdk_ui::timeline::TimelineDetails::Ready(parent) => {
            let author =
                glib::markup_escape_text(profile_name(&parent.sender, &parent.sender_profile));
            let excerpt = parent
                .content
                .as_message()
                .map(|m| m.body().chars().take(121).collect::<String>())
                .unwrap_or_default();
            let short: String = excerpt.chars().take(120).collect();
            let short = short.split_whitespace().collect::<Vec<_>>().join(" ");
            if short.is_empty() {
                format!("↳ <b>{author}</b>")
            } else {
                let ellipsis = if excerpt.chars().count() > 120 {
                    "…"
                } else {
                    ""
                };
                format!(
                    "↳ <b>{author}</b> · {}{ellipsis}",
                    glib::markup_escape_text(&short)
                )
            }
        }
        _ => "↳ Reply".to_owned(),
    };
    Some(markup)
}
pub fn render_body(event: &EventTimelineItem, continuation: bool) -> String {
    let time = event_time(event);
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
            "<small>{} {} · {}</small>",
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
            if event.content().is_unable_to_decrypt() {
                "Encrypted message · Waiting for a room key. Restore your recovery key in Preferences → Accounts."
            } else if event.content().is_redacted() {
                "[Deleted]"
            } else {
                "[Room event]"
            }
        });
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
        .unwrap_or_else(|| crate::formatting::plain(body.trim_end()));
    if continuation {
        let suffix = event_meta_suffix(event);
        if !suffix.is_empty() {
            return format!("{body}<span alpha=\"60%\"><small>{suffix}</small></span>");
        }
    }
    body
}

pub fn render_blocks(
    event: &EventTimelineItem,
    continuation: bool,
) -> Vec<crate::formatting::Block> {
    use matrix_sdk::ruma::events::room::message::MessageType;
    let formatted = event
        .content()
        .as_message()
        .and_then(|m| match m.msgtype() {
            MessageType::Text(t) => t.formatted.as_ref(),
            MessageType::Notice(t) => t.formatted.as_ref(),
            MessageType::Emote(t) => t.formatted.as_ref(),
            _ => None,
        })
        .filter(|f| f.body.len() < 65536);
    let Some(f) = formatted else {
        return vec![crate::formatting::Block::Text(render_body(
            event,
            continuation,
        ))];
    };
    let mut blocks = crate::formatting::blocks(&f.body);
    if !blocks
        .iter()
        .any(|b| matches!(b, crate::formatting::Block::Code(_)))
    {
        return vec![crate::formatting::Block::Text(render_body(
            event,
            continuation,
        ))];
    }
    if continuation {
        let suffix = event_meta_suffix(event);
        if !suffix.is_empty() {
            let meta = format!("<span alpha=\"60%\"><small>{suffix}</small></span>");
            if let Some(crate::formatting::Block::Text(last)) = blocks.last_mut() {
                last.push_str(&meta);
            } else {
                blocks.push(crate::formatting::Block::Text(meta));
            }
        }
    }
    blocks
}

#[derive(Clone)]
struct MessageTarget {
    id: TimelineEventItemId,
    row: TimelineUniqueId,
}
impl MessageTarget {
    async fn resolve(&self, timeline: &Timeline) -> TimelineEventItemId {
        if matches!(self.id, TimelineEventItemId::TransactionId(_))
            && let Some(event) = timeline
                .items()
                .await
                .iter()
                .find(|i| i.unique_id() == &self.row)
                .and_then(|i| i.as_event())
        {
            return event.identifier();
        }
        self.id.clone()
    }
}
#[derive(Clone)]
enum Mode {
    Reply(matrix_sdk::ruma::OwnedEventId),
    Edit(MessageTarget),
}
#[derive(Clone)]
pub(super) struct Inline {
    pub bar: gtk::Box,
    title: gtk::Label,
    editor: sourceview5::View,
    mode: Rc<RefCell<Option<(Mode, String)>>>,
}
impl Inline {
    pub fn new(editor: &sourceview5::View) -> Self {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        bar.add_css_class("inline-context");
        bar.set_visible(false);
        let title = gtk::Label::builder()
            .hexpand(true)
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        bar.append(&title);
        let cancel = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Cancel reply or edit")
            .build();
        cancel.add_css_class("flat");
        bar.append(&cancel);
        let this = Self {
            bar,
            title,
            editor: editor.clone(),
            mode: Default::default(),
        };
        cancel.connect_clicked(glib::clone!(
            #[strong]
            this,
            move |_| {
                this.cancel();
                this.editor.grab_focus();
            }
        ));
        this
    }
    fn begin(&self, mode: Mode, event: &EventTimelineItem) {
        self.cancel();
        let buffer = self.editor.buffer();
        let original = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .to_string();
        let body = event
            .content()
            .as_message()
            .map(|m| m.body())
            .unwrap_or("Message");
        let editing = matches!(mode, Mode::Edit(_));
        *self.mode.borrow_mut() = Some((mode, original));
        if editing {
            buffer.set_text(body);
            buffer.place_cursor(&buffer.end_iter());
        }
        self.title.set_text(&format!(
            "{} · {}",
            if editing {
                "Editing message".to_owned()
            } else {
                format!("Replying to {}", sender_name(event))
            },
            body.lines().next().unwrap_or("")
        ));
        self.bar.set_visible(true);
        self.editor.grab_focus();
    }
    pub fn editing(&self) -> bool {
        matches!(self.mode.borrow().as_ref(), Some((Mode::Edit(_), _)))
    }
    pub fn cancel(&self) {
        let old = self.mode.borrow_mut().take();
        if let Some((Mode::Edit(_), draft)) = old {
            self.editor.buffer().set_text(&draft);
        }
        self.bar.set_visible(false);
    }
    pub fn sent(&self) {
        let edit = self.editing();
        self.cancel();
        if !edit {
            self.editor.buffer().set_text("");
        }
    }
    pub fn send(
        &self,
        timeline: Arc<matrix_sdk_ui::timeline::Timeline>,
        text: String,
        runtime: &Runtime,
    ) -> tokio::task::JoinHandle<Result<(), crate::backend::Failure>> {
        let mode = self.mode.borrow().as_ref().map(|(m, _)| m.clone());
        runtime.spawn(async move {
            let message = crate::attention::message(&text);
            match mode {
                Some(Mode::Reply(id)) => {
                    timeline.send_reply(message.into(), id).await?;
                }
                Some(Mode::Edit(target)) => {
                    let id = target.resolve(&timeline).await;
                    let result = timeline
                        .edit(&id, EditedContent::RoomMessage(message.clone().into()))
                        .await;
                    if matches!(
                        result,
                        Err(matrix_sdk_ui::timeline::Error::EventNotInTimeline(_))
                    ) && let updated = target.resolve(&timeline).await
                        && updated != id
                    {
                        timeline
                            .edit(&updated, EditedContent::RoomMessage(message.into()))
                            .await?;
                    } else {
                        result?;
                    }
                }
                None => {
                    timeline.send(message.into()).await?;
                }
            }
            Ok(())
        })
    }
}

pub(super) fn install(
    list: &gtk::ListView,
    window: &gtk::ApplicationWindow,
    state: Rc<RefCell<State>>,
    open: Open,
    runtime: Arc<Runtime>,
    status: &gtk::Label,
    inline: Inline,
) {
    let pop = gtk::Popover::new();
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
    pop.set_child(Some(&menu));
    pop.set_parent(list);

    let reaction = Rc::new(RefCell::new(
        None::<(Arc<matrix_sdk_ui::timeline::Timeline>, MessageTarget)>,
    ));
    let picker = crate::emoji::palette(glib::clone!(
        #[strong]
        runtime,
        #[strong]
        reaction,
        #[strong]
        status,
        move |emoji| {
            let Some((t, id)) = reaction.borrow_mut().take() else {
                return;
            };
            let emoji = emoji.to_string();
            let job = runtime
                .spawn(async move { t.toggle_reaction(&id.resolve(&t).await, &emoji).await });
            glib::spawn_future_local(glib::clone!(
                #[strong]
                status,
                async move {
                    if let Ok(Err(e)) = job.await {
                        status.set_text(&e.to_string());
                    }
                }
            ));
        }
    ));
    picker.set_parent(list);
    picker.set_widget_name("reaction-picker");
    picker.connect_closed(glib::clone!(
        #[strong]
        reaction,
        move |_| {
            reaction.borrow_mut().take();
        }
    ));
    pop.connect_closed(glib::clone!(
        #[weak]
        menu,
        move |_| {
            while let Some(child) = menu.first_child() {
                menu.remove(&child);
            }
        }
    ));
    list.connect_destroy(glib::clone!(
        #[strong]
        pop,
        #[strong]
        picker,
        move |_| {
            if pop.parent().is_some() {
                pop.unparent();
            }
            if picker.parent().is_some() {
                picker.unparent();
            }
        }
    ));
    list.connect_unrealize(glib::clone!(
        #[strong]
        pop,
        #[strong]
        picker,
        move |_| {
            pop.popdown();
            picker.popdown();
        }
    ));
    let window = window.downgrade();
    let status = status.clone();
    list.connect_activate(move |list, index| {
        let Some(window) = window.upgrade() else {
            return;
        };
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
        let generation = s.generation;
        let row_id = s.events[index as usize].unique_id().clone();
        drop(s);
        while let Some(c) = menu.first_child() {
            menu.remove(&c);
        }
        let mut row = list.first_child();
        while let Some(w) = row {
            if event.event_id().is_some_and(|id| {
                w.first_child()
                    .is_some_and(|c| c.widget_name() == id.as_str())
            }) && let Some(bounds) = w.compute_bounds(list)
            {
                let rect = gtk::gdk::Rectangle::new(
                    (bounds.x() + bounds.width() - 28.) as i32,
                    bounds.center().y().clamp(0., list.height().max(0) as f32) as i32,
                    1,
                    1,
                );
                pop.set_pointing_to(Some(&rect));
                picker.set_pointing_to(Some(&rect));
                break;
            }
            row = w.next_sibling();
        }
        let attachment = attachment(&event);
        for (op, label, icon, visible) in [
            (
                "reply",
                "Reply",
                "mail-reply-sender-symbolic",
                event.event_id().is_some(),
            ),
            (
                "edit",
                "Edit",
                "document-edit-symbolic",
                event.is_editable(),
            ),
            ("react", "React…", "face-smile-symbolic", true),
            (
                "thread",
                "Open thread",
                "view-list-symbolic",
                event.event_id().is_some(),
            ),
            (
                "image",
                "Open image",
                "image-x-generic-symbolic",
                attachment.as_ref().is_some_and(|(_, i)| *i),
            ),
            (
                "download",
                "Download…",
                "folder-download-symbolic",
                attachment.is_some(),
            ),
            (
                "retry",
                "Retry",
                "view-refresh-symbolic",
                event.local_echo_send_handle().is_some(),
            ),
            (
                "cancel",
                "Cancel send",
                "process-stop-symbolic",
                event.local_echo_send_handle().is_some(),
            ),
            ("delete", "Delete", "user-trash-symbolic", event.is_own()),
        ] {
            if !visible {
                continue;
            }
            let b = gtk::Button::new();
            b.set_widget_name(&format!("message-{op}"));
            b.add_css_class("flat");
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&gtk::Image::from_icon_name(icon));
            line.append(&gtk::Label::new(Some(label)));
            b.set_child(Some(&line));
            menu.append(&b);
            let pop = pop.downgrade();
            let state = state.clone();
            let timeline = timeline.clone();
            let inline = inline.clone();
            let room = room.clone();
            let event = event.clone();
            let row_id = row_id.clone();
            let open = open.clone();
            let picker = picker.clone();
            let reaction = reaction.clone();
            let runtime = runtime.clone();
            let status = status.clone();
            let window = window.downgrade();
            b.connect_clicked(move |_| {
                let Some(pop) = pop.upgrade() else { return };
                let Some(window) = window.upgrade() else {
                    return;
                };
                pop.popdown();
                if state.borrow().generation != generation {
                    return;
                }
                let id = event.identifier();
                let remote = event.event_id().map(ToOwned::to_owned);
                match op {
                    "reply" => {
                        if let Some(id) = remote {
                            inline.begin(Mode::Reply(id), &event);
                        }
                    }
                    "edit" => inline.begin(
                        Mode::Edit(MessageTarget {
                            id,
                            row: row_id.clone(),
                        }),
                        &event,
                    ),
                    "react" => {
                        *reaction.borrow_mut() = Some((
                            timeline.clone(),
                            MessageTarget {
                                id,
                                row: row_id.clone(),
                            },
                        ));
                        picker.popup();
                    }
                    "thread" => {
                        if let Some(root) = event.content().thread_root().or(remote) {
                            open(room.clone(), Some(Focus::Thread(root)));
                        }
                    }
                    _ => {
                        let room = room.clone();
                        let timeline = timeline.clone();
                        let event = event.clone();
                        let runtime = runtime.clone();
                        let status = status.clone();
                        glib::spawn_future_local(async move {
                            let result: Result<(), crate::backend::Failure> = async {
                                if let Some((src, _)) = crate::actions::attachment(&event) {
                                    if op == "image" {
                                        let name = event.content().as_message().map_or_else(
                                            || "Image".to_owned(),
                                            |m| m.body().to_owned(),
                                        );
                                        crate::timeline_view::view_image(
                                            &room,
                                            src,
                                            &name,
                                            &runtime,
                                            window.upcast_ref(),
                                        );
                                        return Ok(());
                                    }
                                    if op == "download" {
                                        return save_file(
                                            room,
                                            src,
                                            event.content().as_message().unwrap().body().to_owned(),
                                            window.upcast_ref(),
                                            runtime,
                                        )
                                        .await;
                                    }
                                }
                                if op == "delete" {
                                    let confirm = adw::MessageDialog::new(
                                        Some(&window),
                                        Some("Delete this message?"),
                                        Some("This removes the message for everyone in the room."),
                                    );
                                    confirm.add_responses(&[
                                        ("cancel", "Cancel"),
                                        ("delete", "Delete"),
                                    ]);
                                    confirm.set_response_appearance(
                                        "delete",
                                        adw::ResponseAppearance::Destructive,
                                    );
                                    confirm.set_close_response("cancel");
                                    if confirm.choose_future().await != "delete" {
                                        return Ok(());
                                    }
                                }
                                runtime
                                    .spawn(async move {
                                        match op {
                                            "delete" => timeline.redact(&id, None).await?,
                                            "retry" => retry(&room, &event).await?,
                                            "cancel" => {
                                                if let Some(h) = event.local_echo_send_handle() {
                                                    h.abort().await?;
                                                }
                                            }
                                            _ => {}
                                        }
                                        Ok::<_, crate::backend::Failure>(())
                                    })
                                    .await??;
                                Ok(())
                            }
                            .await;
                            if let Err(e) = result {
                                status.set_text(&e.to_string());
                            }
                        });
                    }
                }
            });
        }
        pop.popup();
    });
}
