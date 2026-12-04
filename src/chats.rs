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
    workspace: crate::resume::Workspace,
    entries: TabEntries,
    open: Rc<RefCell<Option<WeakOpen>>>,
    empty: Rc<dyn Fn()>,
}

impl Chats {
    pub fn new(workspace: crate::resume::Workspace, empty: impl Fn() + 'static) -> Self {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        bar.add_css_class("chat-tabs");
        let tabs = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(4)
            .accessible_role(gtk::AccessibleRole::TabList)
            .build();
        tabs.update_property(&[gtk::accessible::Property::Label("Open chats")]);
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
            workspace,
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
        self.add(room, true);
        let id = room.room_id().to_string();
        self.workspace
            .change(room.client().user_id().unwrap().as_str(), |s| {
                if self.bar.get_visible() && !s.tabs.contains(&id) {
                    s.tabs.push(id.clone());
                }
                s.active = Some(id);
                s.selected_at = glib::real_time();
            });
    }
    pub fn add(&self, room: &Room, active: bool) {
        if active && !self.bar.get_visible() {
            return;
        }
        let mut entries = self.entries.borrow_mut();
        let mut existing = None;
        for (r, tab) in entries.iter() {
            if active {
                tab.remove_css_class("active-chat");
                if let Some(pick) = tab.first_child() {
                    pick.update_state(&[gtk::accessible::State::Selected(Some(false))]);
                }
            }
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
                .label(room_name(room))
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(23)
                .build();
            let contents = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            contents.append(&adw::Avatar::new(20, Some(&room_name(room)), true));
            contents.append(&text);
            let identity = gtk::Label::builder()
                .label(room.client().user_id().unwrap().localpart())
                .max_width_chars(10)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            identity.add_css_class("caption");
            identity.add_css_class("dim-label");
            contents.append(&identity);
            let pick = gtk::Button::builder()
                .accessible_role(gtk::AccessibleRole::Tab)
                .child(&contents)
                .tooltip_text(format!("{} · {owner}", room_name(room)))
                .build();
            pick.update_property(&[gtk::accessible::Property::Label(&title)]);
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
            let middle = gtk::GestureClick::new();
            middle.set_button(2);
            middle.set_propagation_phase(gtk::PropagationPhase::Capture);
            middle.connect_released(glib::clone!(
                #[strong(rename_to=chats)]
                self,
                #[weak]
                tab,
                move |gesture, _, _, _| {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    chats.close(&tab);
                }
            ));
            tab.add_controller(middle);
            self.tabs.append(&tab);
            entries.push((room.clone(), tab.clone()));
            tab
        });
        if !active {
            return;
        }
        tab.add_css_class("active-chat");
        if let Some(pick) = tab.first_child() {
            pick.update_state(&[gtk::accessible::State::Selected(Some(true))]);
        }
    }
    pub fn install_shortcuts(&self, window: &gtk::ApplicationWindow) {
        let app = window.application().unwrap();
        for (name, shortcut, step) in [
            ("previous-chat", "<Control>Page_Up", -1isize),
            ("next-chat", "<Control>Page_Down", 1),
            ("close-chat", "<Control>w", 0),
        ] {
            let action = gtk::gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(
                #[strong(rename_to=chats)]
                self,
                move |_, _| {
                    let entries = chats.entries.borrow();
                    let Some(index) = entries
                        .iter()
                        .position(|(_, t)| t.has_css_class("active-chat"))
                    else {
                        return;
                    };
                    let next = (index as isize + step).rem_euclid(entries.len() as isize) as usize;
                    let (room, tab) = entries[next].clone();
                    drop(entries);
                    if step == 0 {
                        chats.close(&tab);
                    } else {
                        chats.activate(room);
                    }
                }
            ));
            self.bar
                .bind_property("visible", &action, "enabled")
                .sync_create()
                .build();
            window.add_action(&action);
            app.set_accels_for_action(&format!("win.{name}"), &[shortcut]);
        }
    }
    fn close(&self, tab: &gtk::Box) {
        let active = tab.has_css_class("active-chat");
        let mut entries = self.entries.borrow_mut();
        let Some(i) = entries.iter().position(|(_, t)| t == tab) else {
            return;
        };
        let (room, _) = entries.remove(i);
        self.workspace
            .change(room.client().user_id().unwrap().as_str(), |s| {
                s.tabs.retain(|id| id != room.room_id().as_str());
                if s.active.as_deref() == Some(room.room_id().as_str()) {
                    s.active = None;
                }
            });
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
    pub fn remove_room(&self, room: &Room) {
        let tab = self
            .entries
            .borrow()
            .iter()
            .find(|(r, _)| {
                r.room_id() == room.room_id() && r.client().user_id() == room.client().user_id()
            })
            .map(|(_, t)| t.clone());
        if let Some(tab) = tab {
            self.close(&tab);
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
