use crate::{backend::room_name, search::Open};
use gtk::{glib, prelude::*};
use matrix_sdk::Room;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

type TabEntries = Rc<RefCell<Vec<(Room, gtk::Box)>>>;
type WeakOpen = Weak<dyn Fn(Room, Option<crate::backend::Focus>)>;

#[derive(Clone)]
pub(super) struct Chats {
    pub bar: gtk::Box,
    tabs: gtk::Box,
    entries: TabEntries,
    open: Rc<RefCell<Option<WeakOpen>>>,
    empty: Rc<dyn Fn()>,
}

impl Chats {
    pub fn new(empty: impl Fn() + 'static) -> Self {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        bar.add_css_class("chat-tabs");
        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        tabs.set_widget_name("chat-tabs");
        let scroll = gtk::ScrolledWindow::builder()
            .child(&tabs)
            .hexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .build();
        bar.append(&scroll);
        let plus = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("Open a chat")
            .action_name("win.search")
            .build();
        plus.add_css_class("flat");
        bar.append(&plus);
        Self {
            bar,
            tabs,
            entries: Default::default(),
            open: Default::default(),
            empty: Rc::new(empty),
        }
    }
    pub fn connect(&self, open: &Open) {
        *self.open.borrow_mut() = Some(Rc::downgrade(open));
    }
    fn activate(&self, room: Room) {
        if let Some(open) = self.open.borrow().as_ref().and_then(Weak::upgrade) {
            open(room, None);
        }
    }
    pub fn select(&self, room: &Room) {
        let mut entries = self.entries.borrow_mut();
        let mut existing = None;
        for (r, tab) in entries.iter() {
            tab.remove_css_class("active-chat");
            if r.room_id() == room.room_id() && r.client().user_id() == room.client().user_id() {
                existing = Some(tab.clone());
            }
        }
        let tab = existing.unwrap_or_else(|| {
            let tab = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            tab.add_css_class("chat-tab");
            let owner = room.client().user_id().unwrap().to_string();
            let title = format!("{} · {owner}", room_name(room));
            let text = gtk::Label::builder()
                .label(&title)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(23)
                .build();
            let pick = gtk::Button::builder()
                .child(&text)
                .tooltip_text(format!("{} · {owner}", room_name(room)))
                .build();
            pick.add_css_class("flat");
            tab.append(&pick);
            pick.connect_clicked(glib::clone!(
                #[strong(rename_to=chats)]
                self,
                #[strong]
                room,
                move |_| chats.activate(room.clone())
            ));
            let close = gtk::Button::builder()
                .icon_name("window-close-symbolic")
                .tooltip_text(format!("Close {}", room_name(room)))
                .build();
            close.add_css_class("flat");
            tab.append(&close);
            close.connect_clicked(glib::clone!(
                #[strong(rename_to=chats)]
                self,
                #[weak]
                tab,
                move |_| chats.close(&tab)
            ));
            self.tabs.append(&tab);
            entries.push((room.clone(), tab.clone()));
            tab
        });
        tab.add_css_class("active-chat");
    }
    fn close(&self, tab: &gtk::Box) {
        let active = tab.has_css_class("active-chat");
        let mut entries = self.entries.borrow_mut();
        let Some(i) = entries.iter().position(|(_, t)| t == tab) else {
            return;
        };
        entries.remove(i);
        self.tabs.remove(tab);
        let next = entries
            .get(i.min(entries.len().saturating_sub(1)))
            .map(|(r, _)| r.clone());
        drop(entries);
        if active {
            if let Some(room) = next {
                self.activate(room);
            } else {
                (self.empty)();
            }
        }
    }
    pub fn remove_account(&self, name: &str) {
        let mut tabs = self
            .entries
            .borrow()
            .iter()
            .filter(|(r, _)| r.client().user_id().is_some_and(|id| id.as_str() == name))
            .map(|(_, t)| t.clone())
            .collect::<Vec<_>>();
        tabs.sort_by_key(|t| t.has_css_class("active-chat"));
        for tab in tabs {
            self.close(&tab);
        }
    }
}
