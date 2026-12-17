use crate::{actions, backend::Failure};
use gtk::{gdk, gio, glib, prelude::*};
use matrix_sdk::{
    Room,
    media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings},
    ruma::events::room::{MediaSource, message::MessageType},
};
use matrix_sdk_ui::timeline::TimelineItem;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    io::Cursor,
    rc::Rc,
    sync::Arc,
};
use tokio::{runtime::Runtime, sync::Semaphore};

mod selection;

struct Row {
    day: Option<String>,
    continuation: bool,
    continues: bool,
    item: Arc<TimelineItem>,
    timeline: std::sync::Weak<matrix_sdk_ui::timeline::Timeline>,
    room: Room,
    rendered: RefCell<Option<((bool, bool), String)>>,
}
impl Row {
    fn render(&self, label: &gtk::Label) {
        let style = adw::StyleManager::default();
        let theme = (style.is_dark(), style.is_high_contrast());
        let mut cache = self.rendered.borrow_mut();
        let markup = match cache.as_ref() {
            Some((cached_theme, text)) if *cached_theme == theme => text.as_str(),
            _ => {
                let text = actions::render_body(self.item.as_event().unwrap(), self.continuation);
                &cache.insert((theme, text)).1
            }
        };
        label.set_markup(markup);
    }
}

#[derive(Clone)]
struct RowWidgets {
    outer: gtk::Box,
    divider: gtk::Box,
    day: gtk::Label,
    line: gtk::Box,
    avatar: adw::Avatar,
    bubble: gtk::Box,
    card: gtk::Box,
    file_icon: gtk::Image,
    meta: gtk::Box,
    sender: gtk::Label,
    time: gtk::Label,
    reply_quote: gtk::Button,
    reply_label: gtk::Label,
    label: gtk::Label,
    save: gtk::Button,
    receipts: gtk::MenuButton,
    picture: gtk::Picture,
    reactions: gtk::FlowBox,
    chips: Rc<RefCell<Vec<Chip>>>,
    replies: gtk::Button,
    tools: gtk::Box,
}
/// A reaction button kept with its row and reconfigured on bind. The click handler
/// reads the bound event at click time, so recycled rows never rebuild widgets.
struct Chip {
    button: gtk::Button,
    emoji: Rc<RefCell<String>>,
}
impl Chip {
    fn new(item: &gtk::ListItem, runtime: &Arc<Runtime>) -> Self {
        let button = gtk::Button::new();
        button.add_css_class("reaction-chip");
        let emoji = Rc::new(RefCell::new(String::new()));
        button.connect_clicked(glib::clone!(
            #[weak]
            item,
            #[strong]
            emoji,
            #[strong]
            runtime,
            move |button| {
                let Some(object) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
                    return;
                };
                let row = object.borrow::<Row>();
                let (Some(timeline), Some(event)) = (row.timeline.upgrade(), row.item.as_event())
                else {
                    return;
                };
                let id = event.identifier();
                let emoji = emoji.borrow().clone();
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
            }
        ));
        Self { button, emoji }
    }
    fn show(&self, shown: bool) {
        // Hidden chips stay pooled; drop the name so lookups only find live reactions.
        self.button
            .set_widget_name(if shown { "reaction-chip" } else { "" });
        if let Some(parent) = self.button.parent() {
            parent.set_visible(shown);
        }
    }
}
static SPEAKER_CLASSES: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
    (0..crate::appearance::SPEAKERS.len())
        .map(|index| format!("speaker-{index}"))
        .collect()
});
/// Messages from one sender further apart than this start a new group.
const GROUP_GAP_MS: u64 = 10 * 60 * 1000;
/// Languages that write the day of the month as an ordinal ("11. Dezember").
fn ordinal_day(language: &str) -> bool {
    matches!(
        language.split(['_', '.', '@']).next(),
        Some("de" | "da" | "nb" | "nn" | "no" | "fi" | "cs" | "sk" | "sl" | "hr" | "sr" | "bs")
    )
}
fn day_format() -> &'static str {
    static FORMAT: std::sync::LazyLock<&'static str> = std::sync::LazyLock::new(|| {
        if glib::language_names_with_category("LC_TIME")
            .first()
            .is_some_and(|language| ordinal_day(language))
        {
            "%A, %-e. %B %Y"
        } else {
            "%A, %-e %B %Y"
        }
    });
    *FORMAT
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
                    // Everyone but the sender has read it: later rows cannot add readers.
                    let possible = current.room.joined_members_count().saturating_sub(1);
                    let mut readers = std::collections::BTreeSet::new();
                    for index in item.position()..model.n_items() {
                        if possible > 0 && readers.len() as u64 >= possible {
                            break;
                        }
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
    let rows = Rc::new(RefCell::new(HashMap::<gtk::ListItem, RowWidgets>::new()));
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(glib::clone!(
        #[weak]
        model,
        #[strong]
        runtime,
        #[strong]
        rows,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let bubble = gtk::Box::new(gtk::Orientation::Vertical, 2);
            bubble.set_hexpand(true);
            let label = gtk::Label::builder()
                .hexpand(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .wrap(true)
                .xalign(0.)
                .selectable(true)
                .css_classes(["message-body"])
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
            let meta = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            meta.add_css_class("message-meta");
            let sender = gtk::Label::builder()
                .xalign(0.)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["sender-name"])
                .build();
            let time = gtk::Label::builder()
                .xalign(0.)
                .valign(gtk::Align::Center)
                .css_classes(["message-time"])
                .build();
            meta.append(&sender);
            meta.append(&time);

            let reply_label = gtk::Label::builder()
                .xalign(0.)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .single_line_mode(true)
                .build();
            let reply_quote = gtk::Button::builder()
                .child(&reply_label)
                .halign(gtk::Align::Start)
                .css_classes(["flat", "reply-quote"])
                .visible(false)
                .build();
            reply_quote.set_widget_name("reply-quote");

            let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
            content.set_hexpand(true);
            content.append(&meta);
            content.append(&reply_quote);
            content.append(&label);

            let card = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            card.set_hexpand(true);
            let file_icon = gtk::Image::new();
            file_icon.set_pixel_size(28);
            file_icon.set_valign(gtk::Align::Center);
            file_icon.add_css_class("accent");
            card.append(&file_icon);
            card.append(&content);

            let save = gtk::Button::builder()
                .icon_name("folder-download-symbolic")
                .tooltip_text("Download attachment")
                .halign(gtk::Align::End)
                .valign(gtk::Align::Start)
                .css_classes(["flat"])
                .build();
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
            let receipts = receipt_button(item, &model);
            card.append(&save);
            let heading = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            heading.append(&card);
            heading.append(&receipts);
            bubble.append(&heading);

            let picture = gtk::Picture::builder()
                .content_fit(gtk::ContentFit::Contain)
                .build();
            let enlarge = gtk::Button::builder()
                .child(&picture)
                .halign(gtk::Align::Start)
                .tooltip_text("Open full-size image")
                .css_classes(["flat", "image-preview"])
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
            bubble.append(&enlarge);

            let reactions = gtk::FlowBox::builder()
                .halign(gtk::Align::Start)
                .selection_mode(gtk::SelectionMode::None)
                .homogeneous(false)
                .max_children_per_line(16)
                .column_spacing(4)
                .row_spacing(4)
                .css_classes(["reactions-bar"])
                .build();
            bubble.append(&reactions);

            let replies = gtk::Button::builder()
                .halign(gtk::Align::Start)
                .css_classes(["flat", "accent", "thread-link"])
                .build();
            bubble.append(&replies);

            let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            line.set_margin_start(18);
            line.set_margin_end(18);
            line.add_css_class("message-line");
            let avatar = adw::Avatar::new(36, None, true);
            avatar.set_valign(gtk::Align::Start);
            line.append(&avatar);
            line.append(&bubble);

            let tools = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            tools.set_valign(gtk::Align::Start);
            tools.add_css_class("message-tools");
            let more = gtk::Button::builder()
                .icon_name("view-more-symbolic")
                .tooltip_text("Message actions · Reply, react or edit")
                .css_classes(["flat", "message-more"])
                .build();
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

            let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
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
            rows.borrow_mut().insert(
                item.clone(),
                RowWidgets {
                    outer,
                    divider,
                    day,
                    line,
                    avatar,
                    bubble,
                    card,
                    file_icon,
                    meta,
                    sender,
                    time,
                    reply_quote,
                    reply_label,
                    label,
                    save,
                    receipts,
                    picture,
                    reactions,
                    chips: Rc::default(),
                    replies,
                    tools,
                },
            );
        }
    ));
    let downloads = Arc::new(Semaphore::new(3));
    let previews = Rc::new(RefCell::new(VecDeque::<(String, gdk::MemoryTexture)>::new()));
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
    let bind_rows = rows.clone();
    factory.connect_bind(move |_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
        let object = item.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
        let row = object.borrow::<Row>();
        let event = row.item.as_event().unwrap();
        let w = bind_rows.borrow()[item].clone();
        w.outer
            .set_widget_name(event.event_id().map_or("local-message", |id| id.as_str()));
        w.divider.set_visible(row.day.is_some());
        w.day.set_text(row.day.as_deref().unwrap_or(""));
        let message = matches!(
            event.content(),
            matrix_sdk_ui::timeline::TimelineItemContent::MsgLike(_)
        );
        w.avatar.set_visible(message && !row.continuation);
        w.line
            .set_margin_start(if row.continuation { 66 } else { 18 });
        if message && !row.continuation {
            w.line.add_css_class("new-sender");
        } else {
            w.line.remove_css_class("new-sender");
        }
        for (class, active) in [
            ("joined-above", row.continuation),
            ("joined-below", row.continues),
        ] {
            if active {
                w.line.add_css_class(class);
            } else {
                w.line.remove_css_class(class);
            }
        }
        if message {
            w.line.remove_css_class("dim-label");
        } else {
            w.line.add_css_class("dim-label");
        }
        let sender_display = actions::sender_name(event);
        w.avatar.set_text(Some(sender_display));
        w.avatar.set_tooltip_text(Some(event.sender().as_str()));
        let uri = match event.sender_profile() {
            matrix_sdk_ui::timeline::TimelineDetails::Ready(profile) => profile.avatar_url.clone(),
            _ => None,
        };
        let weak_item = item.downgrade();
        let expected = object.downgrade();
        avatars.bind(&w.avatar, row.room.client(), uri, move || {
            weak_item.upgrade().is_some_and(|i| {
                i.item().and_downcast::<glib::BoxedAnyObject>() == expected.upgrade()
            })
        });
        let attach = actions::attachment(event);
        w.tools.set_visible(message && show_threads);
        for (class, enabled) in [
            ("message-bubble", message),
            ("outgoing", message && event.is_own()),
        ] {
            if enabled {
                w.bubble.add_css_class(class);
            } else {
                w.bubble.remove_css_class(class);
            }
        }
        let speaker = crate::appearance::speaker_index(event.sender().as_str());
        for (index, class) in SPEAKER_CLASSES.iter().enumerate() {
            if message && !event.is_own() && index == speaker {
                w.bubble.add_css_class(class);
            } else {
                w.bubble.remove_css_class(class);
            }
        }
        let show_meta = message && !row.continuation;
        w.meta.set_visible(show_meta);
        // Merged rows hide the header, so keep their send time one hover away.
        let time = (message && row.continuation).then(|| actions::event_time(event));
        w.bubble.set_tooltip_text(time.as_deref());
        if show_meta {
            w.sender.set_text(sender_display);
            w.sender.set_tooltip_text(Some(event.sender().as_str()));
            let suffix = actions::event_meta_suffix(event);
            w.time
                .set_text(&format!("{}{suffix}", actions::event_time(event)));
        }
        if let Some(reply) = event.content().in_reply_to()
            && let Some(markup) = actions::reply_markup(event)
        {
            w.reply_label.set_markup(&markup);
            if show_threads && let Some(root) = event.content().thread_root() {
                w.reply_quote
                    .set_action_target_value(Some(&root.as_str().to_variant()));
                w.reply_quote.set_action_name(Some("win.open-thread"));
                w.reply_quote.set_tooltip_text(Some("Open thread"));
            } else {
                w.reply_quote
                    .set_action_target_value(Some(&reply.event_id.as_str().to_variant()));
                w.reply_quote.set_action_name(Some("win.jump-to-reply"));
                w.reply_quote
                    .set_tooltip_text(Some("Jump to original message"));
            }
            w.reply_quote.set_visible(true);
        } else {
            w.reply_quote.set_visible(false);
            w.reply_quote.set_action_name(None);
            w.reply_quote.set_action_target_value(None);
        }
        w.file_icon.set_visible(attach.is_some());
        if attach.is_some() {
            w.card.add_css_class("attachment-card");
            let name = event.content().as_message().map(|m| m.body()).unwrap_or("");
            let (content_type, _) = gio::content_type_guess(Some(std::path::Path::new(name)), None);
            w.file_icon
                .set_from_gicon(&gio::content_type_get_symbolic_icon(&content_type));
            w.file_icon
                .set_tooltip_text(Some(&gio::content_type_get_description(&content_type)));
        } else {
            w.card.remove_css_class("attachment-card");
        }
        w.save.set_visible(attach.is_some());
        row.render(&w.label);
        bound.bind(item, &w.label);
        let reactions = event.reactions();
        w.reactions.set_visible(!reactions.is_empty());
        let own = row.room.client().user_id().map(ToOwned::to_owned);
        let live = row.timeline.strong_count() > 0;
        let mut chips = w.chips.borrow_mut();
        for (index, (emoji, senders)) in reactions.iter().enumerate() {
            if chips.len() == index {
                let chip = Chip::new(item, &runtime);
                w.reactions.insert(&chip.button, -1);
                chips.push(chip);
            }
            let chip = &chips[index];
            chip.button.set_label(&format!("{emoji} {}", senders.len()));
            if own.as_ref().is_some_and(|id| senders.contains_key(id)) {
                chip.button.add_css_class("accent");
            } else {
                chip.button.remove_css_class("accent");
            }
            let names = senders
                .keys()
                .map(|id| id.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            chip.button.set_tooltip_text(Some(&names));
            chip.button.set_sensitive(live);
            chip.emoji.replace(emoji.clone());
            chip.show(true);
        }
        for chip in chips.iter().skip(reactions.len()) {
            chip.show(false);
        }
        drop(chips);
        w.receipts.popdown();
        w.receipts
            .set_visible(message && event.event_id().is_some());
        w.replies.set_visible(false);
        w.replies.set_action_name(None);
        w.replies.set_action_target_value(None);
        let thread = event
            .content()
            .thread_summary()
            .filter(|summary| summary.num_replies > 0)
            .and_then(|summary| {
                let n = summary.num_replies;
                Some((
                    event.event_id()?.to_owned(),
                    format!(
                        "Open thread · {n} {}",
                        if n == 1 { "reply" } else { "replies" }
                    ),
                ))
            })
            .or_else(|| {
                event
                    .content()
                    .thread_root()
                    .map(|root| (root, "Open thread".to_owned()))
            });
        if show_threads && let Some((id, title)) = thread {
            w.replies.set_label(&title);
            w.replies
                .set_action_target_value(Some(&id.as_str().to_variant()));
            w.replies.set_action_name(Some("win.open-thread"));
            w.replies.set_visible(true);
        }
        let picture = w.picture.clone();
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
    factory.connect_teardown(move |_, obj| {
        rows.borrow_mut()
            .remove(obj.downcast_ref::<gtk::ListItem>().unwrap());
    });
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
    let end = next.len() - tail;
    // Each added row compares with both neighbours: format every date once.
    let first = start.saturating_sub(1);
    let dates: Vec<_> = next[first..(end + 1).min(next.len())]
        .iter()
        .map(|item| {
            let timestamp = item.as_event()?.timestamp();
            glib::DateTime::from_unix_local((u64::from(timestamp.get()) / 1000) as i64)
                .ok()?
                .format(day_format())
                .ok()
        })
        .collect();
    let date = |index: usize| dates.get(index.checked_sub(first)?)?.as_ref();
    let joined = |left: usize, right: usize| {
        next[left]
            .as_event()
            .zip(next[right].as_event())
            .is_some_and(|(a, b)| {
                a.sender() == b.sender()
                    && a.content().as_message().is_some()
                    && b.content().as_message().is_some()
                    && u64::from(b.timestamp().get()).abs_diff(u64::from(a.timestamp().get()))
                        <= GROUP_GAP_MS
                    && date(left) == date(right)
            })
    };
    let added: Vec<_> = (start..end)
        .map(|index| {
            let previous = index.checked_sub(1);
            glib::BoxedAnyObject::new(Row {
                continuation: previous.is_some_and(|p| joined(p, index)),
                continues: index + 1 < next.len() && joined(index, index + 1),
                day: date(index)
                    .filter(|v| Some(*v) != previous.and_then(date))
                    .map(|v| v.to_string()),
                item: next[index].clone(),
                timeline: timeline.map(Arc::downgrade).unwrap_or_default(),
                room: room.clone(),
                rendered: RefCell::new(None),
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
    #[test]
    fn ordinal_day_languages() {
        assert!(ordinal_day("de_DE.UTF-8"));
        assert!(ordinal_day("de"));
        assert!(!ordinal_day("en_US.UTF-8"));
        assert!(!ordinal_day("C"));
        assert!(!ordinal_day("dev"));
    }
}
