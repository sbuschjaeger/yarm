use crate::{
    avatars::Avatars,
    backend::{self, Focus, Update},
    timeline_view,
};
use futures_util::StreamExt;
use gtk::{glib, prelude::*};
use matrix_sdk::{
    Room,
    ruma::{OwnedEventId, events::room::message::RoomMessageEventContent},
};
use matrix_sdk_ui::timeline::Timeline;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
};
use tokio::{runtime::Runtime, task::JoinHandle};

type ThreadKey = (String, String, OwnedEventId);
#[derive(Default)]
struct ThreadState {
    active: Option<ThreadKey>,
    watch: Option<JoinHandle<()>>,
    timeline: Option<Arc<Timeline>>,
    drafts: BTreeMap<ThreadKey, String>,
}
#[derive(Clone)]
pub(super) struct ThreadView {
    pub split: adw::OverlaySplitView,
    state: Rc<RefCell<ThreadState>>,
    entry: gtk::Entry,
    status: gtk::Label,
    model: gtk::gio::ListStore,
    runtime: Arc<Runtime>,
    version: Rc<Cell<u64>>,
}
impl ThreadView {
    pub fn new(content: &gtk::Box, runtime: Arc<Runtime>, avatars: Avatars) -> Self {
        let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 8);
        sidebar.set_widget_name("thread-pane");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let title = gtk::Label::builder()
            .label("Thread")
            .xalign(0.)
            .hexpand(true)
            .build();
        title.add_css_class("title-3");
        top.append(&title);
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Close thread")
            .build();
        close.add_css_class("flat");
        top.append(&close);
        sidebar.append(&top);
        let (list, model) = timeline_view::new(runtime.clone(), avatars, false);
        list.set_widget_name("thread-messages");
        sidebar.append(
            &gtk::ScrolledWindow::builder()
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&list)
                .build(),
        );
        let status = gtk::Label::builder().wrap(true).xalign(0.).build();
        status.add_css_class("caption");
        sidebar.append(&status);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let entry = gtk::Entry::builder()
            .placeholder_text("Reply in thread…")
            .hexpand(true)
            .build();
        entry.set_widget_name("thread-reply");
        row.append(&entry);
        let send = gtk::Button::builder()
            .icon_name("mail-send-symbolic")
            .tooltip_text("Send thread reply")
            .build();
        send.add_css_class("suggested-action");
        row.append(&send);
        sidebar.append(&row);
        let split = adw::OverlaySplitView::builder()
            .sidebar_position(gtk::PackType::End)
            .min_sidebar_width(240.)
            .max_sidebar_width(360.)
            .sidebar_width_fraction(0.35)
            .pin_sidebar(true)
            .show_sidebar(false)
            .sidebar(&sidebar)
            .content(content)
            .build();
        let view = Self {
            split,
            state: Default::default(),
            entry,
            status,
            model,
            runtime,
            version: Default::default(),
        };
        let split = view.split.clone();
        close.connect_clicked(glib::clone!(
            #[weak]
            split,
            move |_| split.set_show_sidebar(false)
        ));
        view.split.connect_show_sidebar_notify(glib::clone!(
            #[strong]
            view,
            move |s| if !s.shows_sidebar() {
                view.reset();
            }
        ));
        view.entry.connect_activate(glib::clone!(
            #[weak]
            send,
            move |_| send.emit_clicked()
        ));
        send.connect_clicked(glib::clone!(
            #[strong]
            view,
            move |button| {
                let text = view.entry.text().to_string();
                let Some(t) = view.state.borrow().timeline.clone() else {
                    return;
                };
                if text.trim().is_empty() {
                    return;
                }
                button.set_sensitive(false);
                let revision = view.version.get();
                let message = RoomMessageEventContent::text_markdown(&text);
                let task = view
                    .runtime
                    .spawn(async move { t.send(message.into()).await });
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    view,
                    #[weak]
                    button,
                    async move {
                        let result = task.await;
                        button.set_sensitive(true);
                        if view.version.get() != revision {
                            return;
                        }
                        match result {
                            Ok(Ok(_)) if view.entry.text() == text => view.entry.set_text(""),
                            Ok(Ok(_)) => {}
                            Ok(Err(e)) => view.status.set_text(&e.to_string()),
                            Err(e) => view.status.set_text(&e.to_string()),
                        }
                    }
                ));
            }
        ));
        view
    }
    fn reset(&self) {
        self.version.set(self.version.get() + 1);
        let mut s = self.state.borrow_mut();
        if let Some(key) = s.active.take() {
            let text = self.entry.text();
            if text.is_empty() {
                s.drafts.remove(&key);
            } else {
                s.drafts.insert(key, text.to_string());
            }
        }
        if let Some(t) = s.watch.take() {
            t.abort();
        }
        s.timeline = None;
        self.model.remove_all();
        self.entry.set_text("");
    }
    pub fn close(&self) {
        self.split.set_show_sidebar(false);
    }
    pub fn forget(&self, owner: &str) {
        self.state
            .borrow_mut()
            .drafts
            .retain(|(a, _, _), _| a != owner);
    }
    pub fn open(&self, room: Room, id: OwnedEventId) {
        self.reset();
        let revision = self.version.get();
        let key = (
            room.client().user_id().unwrap().to_string(),
            room.room_id().to_string(),
            id.clone(),
        );
        {
            let mut s = self.state.borrow_mut();
            self.entry
                .set_text(s.drafts.get(&key).map_or("", String::as_str));
            s.active = Some(key);
        }
        self.split.set_show_sidebar(true);
        self.status.set_text("Loading thread…");
        let (tx, mut rx) = futures_channel::mpsc::channel(8);
        self.state.borrow_mut().watch = Some(self.runtime.spawn(backend::watch(
            room.clone(),
            revision,
            Some(Focus::Thread(id)),
            tx,
        )));
        let view = self.clone();
        glib::spawn_future_local(async move {
            let mut previous = Vec::new();
            while let Some(update) = rx.next().await {
                if view.version.get() != revision {
                    break;
                }
                match update {
                    Update::Timeline(_, t, items) => {
                        view.state.borrow_mut().timeline = Some(t);
                        timeline_view::update(&view.model, &previous, &items, &room);
                        previous = items;
                        view.status.set_text("");
                    }
                    Update::Status(message) => view.status.set_text(&message),
                    _ => {}
                }
            }
        });
    }
}
