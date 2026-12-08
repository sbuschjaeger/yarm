use crate::{actions, backend::Failure};
use gtk::{gdk, gio, glib, prelude::*};
use matrix_sdk::{
    Room,
    media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings},
    ruma::events::room::{MediaSource, message::MessageType},
};
use matrix_sdk_ui::timeline::TimelineItem;
use std::{io::Cursor, sync::Arc};
use tokio::{runtime::Runtime, sync::Semaphore};

mod selection;

struct Row {
    day: Option<String>,
    continuation: bool,
    continues: bool,
    item: Arc<TimelineItem>,
    timeline: std::sync::Weak<matrix_sdk_ui::timeline::Timeline>,
    room: Room,
}
impl Row {
    fn render(&self, label: &gtk::Label) {
        label.set_markup(&actions::render(
            self.room.room_id(),
            self.item.as_event().unwrap(),
            self.continuation,
        ));
    }
}
#[cfg(test)]
pub(super) fn has_body(object: &glib::BoxedAnyObject, body: &str) -> bool {
    object
        .borrow::<Row>()
        .item
        .as_event()
        .and_then(|e| e.content().as_message())
        .is_some_and(|m| m.body() == body)
}
#[cfg(test)]
pub(super) fn mentions_user(object: &glib::BoxedAnyObject, id: &str) -> bool {
    object
        .borrow::<Row>()
        .item
        .as_event()
        .and_then(|e| e.content().as_message())
        .and_then(|m| m.mentions())
        .is_some_and(|m| m.user_ids.iter().any(|u| u.as_str() == id))
}
pub(super) fn decode(data: Vec<u8>, edge: u32) -> Result<image::RgbaImage, Failure> {
    if data.len() > 32 * 1024 * 1024 {
        return Err("Image exceeds size limit".into());
    }
    let reader = || image::ImageReader::new(Cursor::new(&data)).with_guessed_format();
    let (w, h) = reader()?.into_dimensions()?;
    if u64::from(w) * u64::from(h) > 16_000_000 {
        return Err("Image exceeds pixel limit".into());
    }
    let mut reader = reader()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(100 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?.thumbnail(edge, edge).to_rgba8())
}
pub(super) fn texture(pixels: image::RgbaImage) -> gdk::MemoryTexture {
    let (w, h) = pixels.dimensions();
    gdk::MemoryTexture::new(
        w as i32,
        h as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_owned(pixels.into_raw()),
        w as usize * 4,
    )
}
fn receipt_button(item: &gtk::ListItem, model: &gio::ListStore) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .icon_name("view-reveal-symbolic")
        .tooltip_text("Read by")
        .valign(gtk::Align::Start)
        .css_classes(["flat", "read-by"])
        .build();
    button.set_widget_name("read-by");
    button.update_property(&[gtk::accessible::Property::Label("Read by")]);
    button.set_create_popup_func(glib::clone!(
        #[weak]
        item,
        #[weak]
        model,
        move |button| {
            let names = gtk::Label::builder().xalign(0.).selectable(true).build();
            names.set_widget_name("receipt-readers");
            let scroll = gtk::ScrolledWindow::builder()
                .child(&names)
                .propagate_natural_height(true)
                .max_content_height(240)
                .propagate_natural_width(true)
                .max_content_width(360)
                .build();
            let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
            let title = gtk::Label::builder()
                .label("Read by")
                .xalign(0.)
                .css_classes(["heading"])
                .build();
            content.append(&title);
            content.append(&scroll);
            let popover = gtk::Popover::builder().child(&content).build();
            popover.connect_show(glib::clone!(
                #[weak]
                item,
                #[weak]
                model,
                move |_| {
                    let Some(obj) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
                        return;
                    };
                    let current = obj.borrow::<Row>();
                    let Some(event) = current.item.as_event() else {
                        return;
                    };
                    let thread = event.content().thread_root();
                    let mut readers = std::collections::BTreeSet::new();
                    for index in item.position()..model.n_items() {
                        let Some(obj) = model.item(index).and_downcast::<glib::BoxedAnyObject>()
                        else {
                            continue;
                        };
                        let row = obj.borrow::<Row>();
                        let Some(later) = row.item.as_event() else {
                            continue;
                        };
                        if later.content().thread_root() != thread {
                            continue;
                        }
                        for (id, receipt) in later.read_receipts() {
                            use matrix_sdk::ruma::events::receipt::ReceiptThread;
                            let applies = match &receipt.thread {
                                ReceiptThread::Unthreaded => true,
                                ReceiptThread::Main => thread.is_none(),
                                ReceiptThread::Thread(root) => {
                                    thread.as_ref() == Some(root) || event.event_id() == Some(root)
                                }
                                _ => false,
                            };
                            if applies && id.as_str() != event.sender().as_str() {
                                readers.insert(id.to_string());
                            }
                        }
                    }
                    names.set_text(
                        if readers.is_empty() {
                            "No read receipts available".to_owned()
                        } else {
                            readers.into_iter().collect::<Vec<_>>().join("\n")
                        }
                        .as_str(),
                    );
                }
            ));
            button.set_popover(Some(&popover));
        }
    ));
    button
}
pub fn new(
    runtime: Arc<Runtime>,
    avatars: crate::avatars::Avatars,
    show_threads: bool,
) -> (gtk::ListView, gio::ListStore) {
    let model = gio::ListStore::new::<glib::BoxedAnyObject>();
    let range = selection::Selection::default();
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(glib::clone!(
        #[weak]
        model,
        #[strong]
        runtime,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let label = gtk::Label::builder()
                .hexpand(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .wrap(true)
                .xalign(0.)
                .selectable(true)
                .build();
            let refresh = glib::clone!(
                #[weak]
                item,
                #[weak]
                label,
                move |_: &adw::StyleManager| {
                    if let Some(obj) = item.item().and_downcast::<glib::BoxedAnyObject>() {
                        obj.borrow::<Row>().render(&label);
                    }
                }
            );
            let style = adw::StyleManager::default();
            let dark = style.connect_dark_notify(refresh.clone());
            let contrast = style.connect_high_contrast_notify(refresh);
            label.add_weak_ref_notify_local(move || {
                style.disconnect(dark);
                style.disconnect(contrast);
            });
            label.connect_activate_link(glib::clone!(
                #[weak]
                item,
                #[upgrade_or]
                glib::Propagation::Stop,
                move |label, url| {
                    if crate::conversations::is_matrix_link(url) {
                        if let Some(obj) = item.item().and_downcast::<glib::BoxedAnyObject>() {
                            let row = obj.borrow::<Row>();
                            if let Some(event) = row.item.as_event()
                                && let Some(reply) = event.content().in_reply_to()
                                && url
                                    == row
                                        .room
                                        .room_id()
                                        .matrix_to_event_uri(reply.event_id.clone())
                                        .to_string()
                            {
                                let (action, target) = if show_threads
                                    && let Some(root) = event.content().thread_root()
                                {
                                    ("win.open-thread", root.as_str().to_variant())
                                } else {
                                    ("win.jump-to-reply", reply.event_id.as_str().to_variant())
                                };
                                drop(row);
                                let _ = label.activate_action(action, Some(&target));
                                return glib::Propagation::Stop;
                            }
                            let owner = row.room.client().user_id().unwrap().to_string();
                            drop(row);
                            let _ = label.activate_action(
                                "win.matrix-link",
                                Some(&(owner, url).to_variant()),
                            );
                        }
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
            ));
            let heading = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let file_icon = gtk::Image::new();
            file_icon.set_pixel_size(28);
            file_icon.add_css_class("accent");
            heading.append(&file_icon);
            heading.append(&label);
            row.append(&heading);
            let reactions = gtk::FlowBox::builder()
                .halign(gtk::Align::End)
                .selection_mode(gtk::SelectionMode::None)
                .column_spacing(3)
                .row_spacing(2)
                .build();
            row.append(&reactions);
            let picture = gtk::Picture::builder()
                .content_fit(gtk::ContentFit::Contain)
                .build();
            let enlarge = gtk::Button::builder()
                .child(&picture)
                .halign(gtk::Align::Start)
                .tooltip_text("Open full-size image")
                .css_classes(["flat"])
                .build();
            enlarge.connect_clicked(glib::clone!(
                #[weak]
                item,
                #[strong]
                runtime,
                move |button| {
                    let Some(obj) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
                        return;
                    };
                    let row = obj.borrow::<Row>();
                    let Some((source, true)) = row.item.as_event().and_then(actions::attachment)
                    else {
                        return;
                    };
                    let Some(window) = button.root().and_downcast::<gtk::Window>() else {
                        return;
                    };
                    let toast = button
                        .ancestor(adw::ToastOverlay::static_type())
                        .and_downcast::<adw::ToastOverlay>();
                    let room = row.room.clone();
                    let runtime = runtime.clone();
                    glib::spawn_future_local(async move {
                        if let Err(e) = view_image(room, source, runtime, &window).await
                            && let Some(toast) = toast
                        {
                            toast.add_toast(adw::Toast::new(&e.to_string()));
                        }
                    });
                }
            ));
            picture
                .bind_property("visible", &enlarge, "visible")
                .sync_create()
                .build();
            row.append(&enlarge);
            let replies = gtk::Button::builder().halign(gtk::Align::Start).build();
            replies.add_css_class("flat");
            replies.add_css_class("accent");
            row.append(&replies);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            line.set_margin_start(18);
            line.set_margin_end(18);
            line.set_margin_top(0);
            line.set_margin_bottom(8);
            let avatar = adw::Avatar::new(36, None, true);
            avatar.set_valign(gtk::Align::Start);
            line.append(&avatar);
            row.set_hexpand(true);
            row.set_spacing(6);
            line.append(&row);
            let tools = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            tools.set_valign(gtk::Align::Start);
            let save = gtk::Button::builder()
                .icon_name("folder-download-symbolic")
                .tooltip_text("Download attachment")
                .build();
            save.add_css_class("flat");
            save.connect_clicked(glib::clone!(
                #[weak]
                item,
                #[strong]
                runtime,
                move |button| {
                    let Some(object) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
                        return;
                    };
                    let row = object.borrow::<Row>();
                    let Some(event) = row.item.as_event() else {
                        return;
                    };
                    let Some((src, _)) = actions::attachment(event) else {
                        return;
                    };
                    let name = event
                        .content()
                        .as_message()
                        .map(|m| m.body())
                        .unwrap_or("attachment")
                        .to_owned();
                    let Some(window) = button.root().and_downcast::<gtk::Window>() else {
                        return;
                    };
                    let toast = button
                        .ancestor(adw::ToastOverlay::static_type())
                        .and_downcast::<adw::ToastOverlay>();
                    let room = row.room.clone();
                    glib::spawn_future_local(glib::clone!(
                        #[strong]
                        runtime,
                        async move {
                            if let Err(e) =
                                actions::save_file(room, src, name, &window, runtime).await
                                && let Some(toast) = toast
                            {
                                toast.add_toast(adw::Toast::new(&e.to_string()));
                            }
                        }
                    ));
                }
            ));
            save.set_halign(gtk::Align::End);
            save.set_valign(gtk::Align::Start);
            heading.append(&save);
            heading.append(&receipt_button(item, &model));
            let more = gtk::Button::builder()
                .icon_name("view-more-symbolic")
                .tooltip_text("Message actions · Reply, react or edit")
                .build();
            more.add_css_class("flat");
            more.connect_clicked(glib::clone!(
                #[weak]
                item,
                move |button| {
                    if let Some(list) = button
                        .ancestor(gtk::ListView::static_type())
                        .and_downcast::<gtk::ListView>()
                    {
                        list.emit_by_name::<()>("activate", &[&item.position()]);
                    }
                }
            ));
            more.set_visible(show_threads);
            tools.append(&more);
            line.append(&tools);
            let outer = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let day = gtk::Label::new(None);
            day.add_css_class("caption-heading");
            day.add_css_class("dim-label");
            day.set_margin_top(10);
            day.set_margin_bottom(6);
            let divider = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            divider.add_css_class("day-divider");
            for before in [true, false] {
                let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
                rule.set_hexpand(true);
                rule.set_valign(gtk::Align::Center);
                divider.append(&rule);
                if before {
                    divider.append(&day);
                }
            }
            outer.append(&divider);
            outer.append(&line);
            item.set_child(Some(&outer));
        }
    ));
    let downloads = Arc::new(Semaphore::new(3));
    let previews = std::rc::Rc::new(std::cell::RefCell::new(std::collections::VecDeque::<(
        String,
        gdk::MemoryTexture,
    )>::new()));
    model.connect_items_changed(glib::clone!(
        #[strong]
        previews,
        move |m, _, _, _| {
            if m.n_items() == 0 {
                previews.borrow_mut().clear();
            }
        }
    ));

    let bound = range.clone();
    factory.connect_bind(move |_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
        let object = item.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
        let row = object.borrow::<Row>();
        let event = row.item.as_event().unwrap();
        let outer = item.child().unwrap();
        outer.set_widget_name(event.event_id().map_or("local-message", |id| id.as_str()));
        let divider = outer.first_child().unwrap();
        divider.set_visible(row.day.is_some());
        let day = divider
            .first_child()
            .unwrap()
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .unwrap();
        day.set_text(row.day.as_deref().unwrap_or(""));
        let line = outer.last_child().unwrap();
        let avatar = line.first_child().and_downcast::<adw::Avatar>().unwrap();
        let message = matches!(
            event.content(),
            matrix_sdk_ui::timeline::TimelineItemContent::MsgLike(_)
        );
        avatar.set_visible(message && !row.continuation);
        line.set_margin_start(if row.continuation { 66 } else { 18 });
        line.add_css_class("message-line");
        if message && !row.continuation {
            line.add_css_class("new-sender");
        } else {
            line.remove_css_class("new-sender");
        }
        for (class, active) in [
            ("joined-above", row.continuation),
            ("joined-below", row.continues),
        ] {
            if active {
                line.add_css_class(class);
            } else {
                line.remove_css_class(class);
            }
        }
        line.set_margin_bottom(0);
        if message {
            line.remove_css_class("dim-label");
        } else {
            line.add_css_class("dim-label");
        }
        avatar.set_text(Some(actions::sender_name(event)));
        avatar.set_tooltip_text(Some(event.sender().as_str()));
        let uri = match event.sender_profile() {
            matrix_sdk_ui::timeline::TimelineDetails::Ready(profile) => profile.avatar_url.clone(),
            _ => None,
        };
        let weak_item = item.downgrade();
        let expected = object.downgrade();
        avatars.bind(&avatar, row.room.client(), uri, move || {
            weak_item.upgrade().is_some_and(|i| {
                i.item().and_downcast::<glib::BoxedAnyObject>() == expected.upgrade()
            })
        });
        let tools = line.last_child().unwrap();
        let attach = actions::attachment(event);
        tools.set_visible(message && show_threads);
        let widget = tools.prev_sibling().unwrap();
        for (class, enabled) in [
            ("message-bubble", message),
            ("outgoing", message && event.is_own()),
        ] {
            if enabled {
                widget.add_css_class(class);
            } else {
                widget.remove_css_class(class);
            }
        }
        let speaker = event
            .sender()
            .as_bytes()
            .iter()
            .fold(0usize, |n, &b| n.wrapping_mul(31).wrapping_add(b as usize))
            % crate::appearance::SPEAKERS.len();
        for index in 0..crate::appearance::SPEAKERS.len() {
            let class = format!("speaker-{index}");
            if message && !event.is_own() && index == speaker {
                widget.add_css_class(&class);
            } else {
                widget.remove_css_class(&class);
            }
        }
        let heading = widget.first_child().unwrap();
        let icon = heading.first_child().and_downcast::<gtk::Image>().unwrap();
        icon.set_visible(attach.is_some());
        if attach.is_some() {
            heading.add_css_class("attachment-card");
            let name = event.content().as_message().map(|m| m.body()).unwrap_or("");
            let (content_type, _) = gio::content_type_guess(Some(std::path::Path::new(name)), None);
            icon.set_from_gicon(&gio::content_type_get_symbolic_icon(&content_type));
            icon.set_tooltip_text(Some(&gio::content_type_get_description(&content_type)));
        } else {
            heading.remove_css_class("attachment-card");
        }
        let label = icon.next_sibling().and_downcast::<gtk::Label>().unwrap();
        label.next_sibling().unwrap().set_visible(attach.is_some());
        row.render(&label);
        bound.bind(item, &label);
        let reactions = heading
            .next_sibling()
            .and_downcast::<gtk::FlowBox>()
            .unwrap();
        while let Some(child) = reactions.first_child() {
            reactions.remove(&child);
        }
        reactions.set_visible(!event.reactions().is_empty());
        for (emoji, senders) in event.reactions().iter() {
            let button = gtk::Button::with_label(&format!("{emoji} {}", senders.len()));
            button.add_css_class("reaction-chip");
            button.set_widget_name("reaction-chip");
            if row
                .room
                .client()
                .user_id()
                .is_some_and(|id| senders.contains_key(id))
            {
                button.add_css_class("accent");
            }
            let names = senders
                .keys()
                .map(|id| id.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            button.set_tooltip_text(Some(&names));
            let timeline = row.timeline.clone();
            button.set_sensitive(timeline.strong_count() > 0);
            let emoji = emoji.clone();
            let id = event.identifier();
            let runtime = runtime.clone();
            button.connect_clicked(move |button| {
                let Some(timeline) = timeline.upgrade() else {
                    return;
                };
                let id = id.clone();
                let emoji = emoji.clone();
                let job = runtime.spawn(async move { timeline.toggle_reaction(&id, &emoji).await });
                let toast = button
                    .ancestor(adw::ToastOverlay::static_type())
                    .and_downcast::<adw::ToastOverlay>();
                glib::spawn_future_local(async move {
                    if let Ok(Err(error)) = job.await
                        && let Some(toast) = toast
                    {
                        toast.add_toast(adw::Toast::new(&error.to_string()));
                    }
                });
            });
            reactions.insert(&button, -1);
        }
        let receipts = heading
            .last_child()
            .and_downcast::<gtk::MenuButton>()
            .unwrap();
        receipts.popdown();
        receipts.set_visible(message && event.event_id().is_some());
        let replies = widget.last_child().and_downcast::<gtk::Button>().unwrap();
        replies.set_visible(false);
        let thread = event
            .content()
            .thread_root()
            .map(|root| (root, "Open thread".to_owned()))
            .or_else(|| {
                let n = event.content().thread_summary()?.num_replies;
                (n > 0).then_some((
                    event.event_id()?.to_owned(),
                    format!(
                        "Open thread · {n} {}",
                        if n == 1 { "reply" } else { "replies" }
                    ),
                ))
            });
        if show_threads && let Some((id, title)) = thread {
            replies.set_label(&title);
            replies.set_action_target_value(Some(&id.as_str().to_variant()));
            replies.set_action_name(Some("win.open-thread"));
            replies.set_visible(true);
        } else if let Some(reply) = event.content().in_reply_to() {
            replies.set_label("Go to original message");
            replies.set_action_target_value(Some(&reply.event_id.as_str().to_variant()));
            replies.set_action_name(Some("win.jump-to-reply"));
            replies.set_visible(true);
        }
        let picture = replies
            .prev_sibling()
            .and_then(|b| b.first_child())
            .and_downcast::<gtk::Picture>()
            .unwrap();
        picture.set_paintable(gdk::Paintable::NONE);
        picture.set_visible(false);
        let Some((original, true)) = attach else {
            return;
        };
        picture.set_tooltip_text(event.content().as_message().map(|m| m.body()));
        let thumb = event
            .content()
            .as_message()
            .and_then(|m| match m.msgtype() {
                MessageType::Image(img) => {
                    img.info.as_ref().and_then(|i| i.thumbnail_source.clone())
                }
                _ => None,
            });
        let cache_key = serde_json::to_string(&(&original, &thumb)).ok();
        if let Some(texture) = cache_key.as_ref().and_then(|key| {
            previews
                .borrow()
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, t)| t.clone())
        }) {
            picture.set_size_request(texture.width(), texture.height());
            picture.set_paintable(Some(&texture));
            picture.set_visible(true);
            return;
        }
        let previews = previews.clone();
        let client = row.room.client();
        let task_runtime = runtime.clone();
        let downloads = downloads.clone();
        glib::spawn_future_local(glib::clone!(
            #[weak]
            item,
            #[weak]
            picture,
            #[strong]
            object,
            async move {
                let Ok(permit) = downloads.acquire_owned().await else {
                    return;
                };
                if item.item().as_ref() != Some(object.upcast_ref()) {
                    return;
                }
                let task = task_runtime.spawn(async move {
                    let request = MediaRequestParameters {
                        format: if thumb.is_some() {
                            MediaFormat::File
                        } else {
                            MediaFormat::Thumbnail(MediaThumbnailSettings::new(
                                256u32.into(),
                                256u32.into(),
                            ))
                        },
                        source: thumb.unwrap_or_else(|| original.clone()),
                    };
                    let preview = crate::media::download(&client, &request).await;
                    let bytes = match preview {
                        Ok(bytes) => bytes,
                        Err(_) => {
                            crate::media::download(
                                &client,
                                &MediaRequestParameters {
                                    source: original,
                                    format: MediaFormat::File,
                                },
                            )
                            .await?
                        }
                    };
                    tokio::task::spawn_blocking(move || decode(bytes, 256)).await?
                });
                let result = task.await;
                drop(permit);
                if item.item().as_ref() != Some(object.upcast_ref()) {
                    return;
                }
                if let Ok(Ok(pixels)) = result {
                    picture.set_size_request(pixels.width() as i32, pixels.height() as i32);
                    let texture = texture(pixels);
                    if let Some(key) = cache_key {
                        let mut previews = previews.borrow_mut();
                        previews.push_front((key, texture.clone()));
                        previews.truncate(16);
                    }
                    picture.set_paintable(Some(&texture));
                    picture.set_visible(true);
                }
            }
        ));
    });
    let unbound = range.clone();
    factory
        .connect_unbind(move |_, obj| unbound.unbind(obj.downcast_ref::<gtk::ListItem>().unwrap()));
    let list = gtk::ListView::new(
        Some({
            let selection = gtk::SingleSelection::new(Some(model.clone()));
            selection.set_autoselect(false);
            selection.set_can_unselect(true);
            selection
        }),
        Some(factory),
    );
    range.install(&list, &model);
    (list, model)
}

pub fn update(
    model: &gio::ListStore,
    old: &[Arc<TimelineItem>],
    next: &[Arc<TimelineItem>],
    room: &Room,
    timeline: Option<&Arc<matrix_sdk_ui::timeline::Timeline>>,
) {
    let start = old
        .iter()
        .zip(next)
        .take_while(|(a, b)| Arc::ptr_eq(a, b))
        .count();
    if start == old.len() && start == next.len() {
        return;
    }
    let tail = old[start..]
        .iter()
        .rev()
        .zip(next[start..].iter().rev())
        .take_while(|(a, b)| Arc::ptr_eq(a, b))
        .count()
        .saturating_sub(1);
    let start = start.saturating_sub(1);
    let date = |item: &TimelineItem| {
        let timestamp = item.as_event()?.timestamp();
        glib::DateTime::from_unix_local((u64::from(timestamp.get()) / 1000) as i64)
            .ok()?
            .format("%A, %e %B %Y")
            .ok()
    };
    let joined = |left: &TimelineItem, right: &TimelineItem| {
        left.as_event().zip(right.as_event()).is_some_and(|(a, b)| {
            a.sender() == b.sender()
                && a.content().as_message().is_some()
                && b.content().as_message().is_some()
                && date(left) == date(right)
        })
    };
    let added: Vec<_> = next[start..next.len() - tail]
        .iter()
        .enumerate()
        .map(|(offset, item)| {
            let today = date(item);
            let previous = (start + offset).checked_sub(1).and_then(|i| date(&next[i]));
            glib::BoxedAnyObject::new(Row {
                continuation: (start + offset)
                    .checked_sub(1)
                    .is_some_and(|i| joined(&next[i], item)),
                continues: next
                    .get(start + offset + 1)
                    .is_some_and(|later| joined(item, later)),
                day: today
                    .filter(|v| Some(v) != previous.as_ref())
                    .map(|v| v.to_string()),
                item: item.clone(),
                timeline: timeline.map(Arc::downgrade).unwrap_or_default(),
                room: room.clone(),
            })
        })
        .collect();
    if old.len() - start - tail > 0 || !added.is_empty() {
        model.splice(start as u32, (old.len() - start - tail) as u32, &added);
    }
}
pub async fn view_image(
    room: Room,
    source: MediaSource,
    runtime: Arc<Runtime>,
    window: &gtk::Window,
) -> Result<(), Failure> {
    let pixels = runtime
        .spawn(async move {
            let data = crate::media::download(
                &room.client(),
                &MediaRequestParameters {
                    source,
                    format: MediaFormat::File,
                },
            )
            .await?;
            tokio::task::spawn_blocking(move || decode(data, 4096)).await?
        })
        .await??;
    let picture = gtk::Picture::for_paintable(&texture(pixels));
    let win = gtk::Window::builder()
        .title("Image")
        .transient_for(window)
        .default_width(800)
        .default_height(600)
        .child(&picture)
        .build();
    win.present();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrupt_image() {
        assert!(decode(vec![1, 2, 3], 256).is_err());
    }
}
