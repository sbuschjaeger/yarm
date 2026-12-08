use crate::{
    avatars::Avatars,
    backend::{self, Focus, Update},
    timeline_view,
};
use futures_util::StreamExt;
use gtk::{glib, prelude::*};
use matrix_sdk::{Room, ruma::OwnedEventId};
use matrix_sdk_ui::timeline::Timeline;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
};
use tokio::{runtime::Runtime, task::JoinHandle};

type ThreadKey = (String, String, OwnedEventId);
struct Prepared {
    key: ThreadKey,
    updates: futures_channel::mpsc::Receiver<Update>,
    task: JoinHandle<()>,
}
#[derive(Default)]
struct ThreadState {
    active: Option<ThreadKey>,
    watch: Option<JoinHandle<()>>,
    timeline: Option<Arc<Timeline>>,
    drafts: BTreeMap<ThreadKey, String>,
    recent: Option<(ThreadKey, Arc<Timeline>)>,
    preparing: Option<Prepared>,
}
#[derive(Clone)]
pub(super) struct ThreadView {
    pub split: adw::OverlaySplitView,
    state: Rc<RefCell<ThreadState>>,
    entry: gtk::Entry,
    send: gtk::Button,
    status: gtk::Label,
    room_label: gtk::Label,
    model: gtk::gio::ListStore,
    runtime: Arc<Runtime>,
    version: Rc<Cell<u64>>,
    workspace: crate::resume::Workspace,
}
impl ThreadView {
    pub fn new(
        content: &gtk::Box,
        runtime: Arc<Runtime>,
        avatars: Avatars,
        workspace: crate::resume::Workspace,
    ) -> Self {
        let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 8);
        sidebar.set_widget_name("thread-pane");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let title = gtk::Label::builder()
            .label("Thread")
            .xalign(0.)
            .hexpand(true)
            .build();
        title.add_css_class("title-3");
        let heading = gtk::Box::new(gtk::Orientation::Vertical, 0);
        heading.set_hexpand(true);
        heading.append(&title);
        let room_label = gtk::Label::builder()
            .xalign(0.)
            .css_classes(["caption", "dim-label"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        heading.append(&room_label);
        top.append(&heading);
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Close thread")
            .build();
        close.set_widget_name("thread-close");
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
        send.set_widget_name("thread-send");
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
            send: send.clone(),
            status,
            room_label,
            model,
            runtime,
            version: Default::default(),
            workspace,
        };
        view.entry.connect_changed(glib::clone!(
            #[strong]
            view,
            move |entry| {
                let Ok(s) = view.state.try_borrow() else {
                    return;
                };
                let Some((owner, id, root)) = &s.active else {
                    return;
                };
                view.workspace.change(owner, |saved| {
                    let drafts = saved.thread_drafts.entry(id.clone()).or_default();
                    if entry.text().is_empty() {
                        drafts.remove(root);
                    } else {
                        drafts.insert(root.clone(), entry.text().to_string());
                    }
                });
            }
        ));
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
                let message = crate::attention::message(&text);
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
                        if view.version.get() != revision {
                            return;
                        }
                        button.set_sensitive(true);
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
            if self
                .split
                .root()
                .and_downcast::<gtk::Window>()
                .is_some_and(|w| w.is_visible())
            {
                self.workspace.change(&key.0, |s| s.thread = None);
            }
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
    pub fn prepare(&self, room: &Room, items: &[Arc<matrix_sdk_ui::timeline::TimelineItem>]) {
        let mut s = self.state.borrow_mut();
        if s.active.is_some() || s.preparing.is_some() {
            return;
        }
        let Some(id) = items
            .iter()
            .rev()
            .filter_map(|i| i.as_event())
            .find(|e| {
                e.content()
                    .thread_summary()
                    .is_some_and(|summary| summary.num_replies > 0)
            })
            .and_then(|e| e.event_id())
            .map(ToOwned::to_owned)
        else {
            return;
        };
        let key = (
            room.client().user_id().unwrap().to_string(),
            room.room_id().to_string(),
            id.clone(),
        );
        if s.recent.as_ref().is_some_and(|(k, _)| k == &key) {
            return;
        }
        let (tx, updates) = futures_channel::mpsc::channel(1);
        let task = self
            .runtime
            .spawn(backend::watch(room.clone(), 0, Some(Focus::Thread(id)), tx));
        s.preparing = Some(Prepared { key, task, updates });
    }
    pub fn close(&self) {
        if let Some(prep) = self.state.borrow_mut().preparing.take() {
            prep.task.abort();
        }
        self.split.set_show_sidebar(false);
    }
    pub fn forget(&self, owner: &str) {
        let mut s = self.state.borrow_mut();
        s.drafts.retain(|(a, _, _), _| a != owner);
        if s.preparing.as_ref().is_some_and(|p| p.key.0 == owner)
            && let Some(p) = s.preparing.take()
        {
            p.task.abort();
        }
        if s.recent.as_ref().is_some_and(|(key, _)| key.0 == owner) {
            s.recent = None;
        }
    }
    pub fn open(
        &self,
        room: Room,
        id: OwnedEventId,
        cached: &[Arc<matrix_sdk_ui::timeline::TimelineItem>],
    ) {
        let key = (
            room.client().user_id().unwrap().to_string(),
            room.room_id().to_string(),
            id.clone(),
        );
        if self.state.borrow().active.as_ref() == Some(&key) {
            self.split.set_show_sidebar(true);
            self.entry.grab_focus();
            return;
        }
        self.reset();
        self.room_label.set_text(&backend::room_name(&room));
        self.send.set_sensitive(false);
        let revision = self.version.get();
        let mut previous: Vec<_> = cached
            .iter()
            .filter(|i| {
                i.as_event().is_some_and(|e| {
                    e.event_id() == Some(id.as_ref())
                        || e.content().thread_root().as_ref() == Some(&id)
                })
            })
            .cloned()
            .collect();
        timeline_view::update(&self.model, &[], &previous, &room, None);
        {
            let mut s = self.state.borrow_mut();
            let saved = self
                .workspace
                .get(&key.0, |v| {
                    v.thread_drafts
                        .get(&key.1)
                        .and_then(|d| d.get(&key.2))
                        .cloned()
                })
                .flatten();
            self.entry.set_text(
                s.drafts
                    .get(&key)
                    .map(String::as_str)
                    .or(saved.as_deref())
                    .unwrap_or(""),
            );
            self.workspace
                .change(&key.0, |v| v.thread = Some((key.1.clone(), key.2.clone())));
            s.active = Some(key.clone());
        }
        self.split.set_show_sidebar(true);
        self.status.set_text("Loading thread…");
        let warm = self
            .state
            .borrow()
            .recent
            .as_ref()
            .filter(|(k, _)| k == &key)
            .map(|(_, t)| t.clone());
        let preparation = self.state.borrow_mut().preparing.take().and_then(|p| {
            if p.key == key {
                Some(p)
            } else {
                p.task.abort();
                None
            }
        });
        let (task, mut rx) = if let Some(p) = preparation {
            (p.task, p.updates)
        } else {
            let (tx, rx) = futures_channel::mpsc::channel(8);
            let task = if let Some(t) = warm {
                self.runtime.spawn(async move {
                    let fetch = t
                        .items()
                        .await
                        .iter()
                        .filter(|i| i.as_event().is_some())
                        .take(2)
                        .count()
                        < 2;
                    backend::watch_timeline(
                        t,
                        revision,
                        if fetch {
                            backend::History::Page
                        } else {
                            backend::History::None
                        },
                        tx,
                    )
                    .await;
                })
            } else {
                self.runtime.spawn(backend::watch(
                    room.clone(),
                    revision,
                    Some(Focus::Thread(id)),
                    tx,
                ))
            };
            (task, rx)
        };
        self.state.borrow_mut().watch = Some(task);
        let view = self.clone();
        glib::spawn_future_local(async move {
            while let Some(update) = rx.next().await {
                if view.version.get() != revision {
                    break;
                }
                match update {
                    Update::Timeline(_, t, items) => {
                        if view.state.borrow().timeline.is_none() {
                            view.send.set_sensitive(true);
                        }
                        view.state.borrow_mut().recent = Some((key.clone(), t.clone()));
                        view.state.borrow_mut().timeline = Some(t.clone());
                        if !items.is_empty() || previous.is_empty() {
                            timeline_view::update(&view.model, &previous, &items, &room, Some(&t));
                            previous = items;
                        }
                        view.status.set_text("");
                    }
                    Update::Status(message) | Update::TimelineError(_, message) => {
                        view.status.set_text(&message)
                    }
                    _ => {}
                }
            }
        });
    }
}
