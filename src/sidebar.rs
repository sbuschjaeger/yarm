use crate::{State, backend::room_name, search::Open};
use gtk::{glib, prelude::*};
use matrix_sdk::Room;
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};
use tokio::runtime::Runtime;

#[derive(Clone, Serialize, Deserialize, Default)]
struct Group {
    name: String,
    collapsed: bool,
}
#[derive(Clone, Serialize, Deserialize, Default)]
struct Layout {
    groups: Vec<Group>,
    // Account ID -> ordered room IDs per group.
    placements: BTreeMap<String, BTreeMap<String, (String, i64)>>,
    sort: u32,
}
impl Layout {
    fn placement(&self, room: &Room) -> (String, i64) {
        self.placements
            .get(room.client().user_id().unwrap().as_str())
            .and_then(|m| m.get(room.room_id().as_str()))
            .cloned()
            .unwrap_or_else(|| (String::new(), i64::MAX))
    }
    fn place(&mut self, room: &Room, group: String, order: i64) {
        self.placements
            .entry(room.client().user_id().unwrap().to_string())
            .or_default()
            .insert(room.room_id().to_string(), (group, order));
    }
}
#[derive(Clone)]
enum Row {
    Header(String),
    Room(Room),
}
pub(super) struct Sidebar {
    pub refresh: Rc<dyn Fn()>,
    pub forget: Rc<dyn Fn(&str)>,
}
pub(super) fn install(
    pane: &gtk::Paned,
    state: Rc<RefCell<State>>,
    open: Open,
    runtime: Arc<Runtime>,
    status: &gtk::Label,
) -> Sidebar {
    let side = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let filter = gtk::SearchEntry::builder()
        .placeholder_text("Filter rooms")
        .build();
    side.append(&filter);
    let unread = gtk::CheckButton::with_label("Unread only");
    side.append(&unread);
    let sort = gtk::DropDown::from_strings(&[
        "Manual order",
        "Recent activity",
        "Alphabetical",
        "Unread first",
    ]);
    side.append(&sort);
    let model = gtk::StringList::new(&[]);
    let selection = gtk::SingleSelection::new(Some(model.clone()));
    selection.set_autoselect(false);
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
        item.set_child(Some(
            &gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        ));
    });
    factory.connect_bind(|_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
        item.child().and_downcast::<gtk::Label>().unwrap().set_text(
            &item
                .item()
                .and_downcast::<gtk::StringObject>()
                .unwrap()
                .string(),
        );
    });
    let list = gtk::ListView::new(Some(selection.clone()), Some(factory.clone()));
    list.set_widget_name("room-list");
    list.set_single_click_activate(true);
    side.append(
        &gtk::ScrolledWindow::builder()
            .child(&list)
            .min_content_width(220)
            .vexpand(true)
            .build(),
    );
    pane.set_start_child(Some(&side));
    let layout = Rc::new(RefCell::new(Layout::default()));
    let rows = Rc::new(RefCell::new(Vec::new()));
    let refresh: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        state,
        #[strong]
        filter,
        #[strong]
        unread,
        #[strong]
        layout,
        #[strong]
        rows,
        #[strong]
        selection,
        move || {
            let mut state = state.borrow_mut();
            let layout = layout.borrow();
            state.groups = layout
                .placements
                .iter()
                .flat_map(|(a, m)| {
                    m.iter()
                        .map(move |(r, (g, _))| ((a.clone(), r.clone()), g.clone()))
                })
                .collect();

            let query = filter.text().to_lowercase();
            let mut labels = Vec::new();
            let mut mapped = Vec::new();
            for (group, collapsed) in layout
                .groups
                .iter()
                .map(|g| (g.name.as_str(), g.collapsed))
                .chain(std::iter::once(("", false)))
            {
                labels.push(if group.is_empty() {
                    "Ungrouped".into()
                } else {
                    format!("{} {group}", if collapsed { "▸" } else { "▾" })
                });
                mapped.push(Row::Header(group.into()));
                if collapsed {
                    continue;
                }
                let mut rooms: Vec<_> = state
                    .rooms
                    .values()
                    .flatten()
                    .filter(|room| {
                        layout.placement(room).0 == group
                            && (!unread.is_active()
                                || room.is_marked_unread()
                                || room.num_unread_messages() > 0)
                            && (query.is_empty()
                                || room_name(room).to_lowercase().contains(&query)
                                || room.room_id().as_str().contains(&query))
                    })
                    .collect();
                rooms.sort_by(|a, b| {
                    match layout.sort {
                        1 => b.recency_stamp().cmp(&a.recency_stamp()),
                        2 => room_name(a)
                            .to_lowercase()
                            .cmp(&room_name(b).to_lowercase()),
                        3 => b.num_unread_messages().cmp(&a.num_unread_messages()),
                        _ => layout.placement(a).1.cmp(&layout.placement(b).1),
                    }
                    .then_with(|| a.room_id().cmp(b.room_id()))
                });
                for room in rooms {
                    let count = room.num_unread_messages();
                    let mentions = room.num_unread_mentions();
                    let badge = if mentions > 0 {
                        format!(" · {count} unread · {mentions} mentions")
                    } else if count > 0 {
                        format!(" · {count} unread")
                    } else {
                        String::new()
                    };
                    labels.push(format!(
                        "{}{}{}\n{}",
                        room_name(room),
                        badge,match room.cached_user_defined_notification_mode(){Some(matrix_sdk::notification_settings::RoomNotificationMode::Mute)=>" · muted",Some(matrix_sdk::notification_settings::RoomNotificationMode::MentionsAndKeywordsOnly)=>" · mentions only",_=>""},
                        room.client().user_id().unwrap()
                    ));
                    mapped.push(Row::Room(room.clone()));
                }
            }
            let selected = rows
                .borrow()
                .get(selection.selected() as usize)
                .and_then(|previous| {
                    mapped.iter().position(|current| match (previous, current) {
                        (Row::Header(a), Row::Header(b)) => a == b,
                        (Row::Room(a), Row::Room(b)) => {
                            a.room_id() == b.room_id()
                                && a.client().user_id() == b.client().user_id()
                        }
                        _ => false,
                    })
                });
            *rows.borrow_mut() = mapped;
            model.splice(
                0,
                model.n_items(),
                &labels.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            if let Some(index) = selected {
                selection.set_selected(index as u32);
            }
        }
    ));
    let (writes, mut receiver) = tokio::sync::watch::channel(None::<Layout>);
    let (loaded, ready) = tokio::sync::oneshot::channel();
    let worker = runtime.spawn(async move {
        let db=tokio::task::spawn_blocking(move ||->Result<rusqlite::Connection,crate::backend::Failure>{
            let dir=glib::user_data_dir().join("matrix-native-dev");std::fs::create_dir_all(&dir)?;
            let db=rusqlite::Connection::open(dir.join("preferences.sqlite3"))?;
            db.execute("CREATE TABLE IF NOT EXISTS preferences (key TEXT PRIMARY KEY,value TEXT NOT NULL)",[])?;
            use rusqlite::OptionalExtension;
            let value:Option<String>=db.query_row("SELECT value FROM preferences WHERE key='sidebar'",[],|row|row.get(0)).optional()?;
            let value:Layout=value.map(|v|serde_json::from_str(&v)).transpose()?.unwrap_or_default();let _=loaded.send(value);Ok(db)
        }).await??;
        let mut db=db;
        while receiver.changed().await.is_ok(){
            let value=receiver.borrow_and_update().clone();
            if let Some(value)=value{
                db=tokio::task::spawn_blocking(move ||->Result<_,crate::backend::Failure>{db.execute("INSERT OR REPLACE INTO preferences VALUES ('sidebar',?1)",[serde_json::to_string(&value)?])?;Ok(db)}).await??;
            }
        }
        Ok::<(),crate::backend::Failure>(())
    });
    glib::spawn_future_local(glib::clone!(
        #[strong]
        status,
        async move {
            match worker.await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => status.set_text(&e.to_string()),
                Err(e) => status.set_text(&e.to_string()),
            }
        }
    ));
    let save = Rc::new(glib::clone!(
        #[strong]
        layout,
        #[strong]
        refresh,
        move || {
            writes.send_replace(Some(layout.borrow().clone()));
            refresh();
        }
    ));
    side.set_sensitive(false);
    glib::spawn_future_local(glib::clone!(
        #[strong]
        side,
        #[strong]
        sort,
        #[strong]
        layout,
        #[strong]
        refresh,
        async move {
            if let Ok(value) = ready.await {
                let mode = value.sort;
                *layout.borrow_mut() = value;
                sort.set_selected(mode);
                refresh();
            }
            side.set_sensitive(true);
        }
    ));
    sort.connect_selected_notify(glib::clone!(
        #[strong]
        layout,
        #[strong]
        save,
        move |w| {
            layout.borrow_mut().sort = w.selected();
            save();
        }
    ));
    filter.connect_search_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    unread.connect_toggled(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    list.connect_activate(glib::clone!(
        #[strong]
        rows,
        #[strong]
        layout,
        #[strong]
        save,
        move |_, i| {
            let room = match rows.borrow().get(i as usize) {
                Some(Row::Room(room)) => Some(room.clone()),
                Some(Row::Header(name)) => {
                    if let Some(group) = layout
                        .borrow_mut()
                        .groups
                        .iter_mut()
                        .find(|g| g.name == *name)
                    {
                        group.collapsed = !group.collapsed;
                    }
                    None
                }
                None => None,
            };
            if let Some(room) = room {
                open(room, None);
            } else {
                save();
            }
        }
    ));
    let name = gtk::Entry::builder().placeholder_text("Group name").build();
    name.set_widget_name("group-name");
    side.append(&name);
    let add = gtk::Button::with_label("Create group");
    add.set_widget_name("group-create");
    side.append(&add);
    add.connect_clicked(glib::clone!(
        #[strong]
        layout,
        #[strong]
        name,
        #[strong]
        save,
        move |_| {
            let value = name.text().trim().to_owned();
            if !value.is_empty() && !layout.borrow().groups.iter().any(|g| g.name == value) {
                layout.borrow_mut().groups.push(Group {
                    name: value,
                    collapsed: false,
                });
                save();
            }
        }
    ));
    let assign = gtk::Button::with_label("Move selected room to group");
    assign.set_widget_name("group-assign");
    side.append(&assign);
    assign.connect_clicked(glib::clone!(
        #[strong]
        rows,
        #[strong]
        layout,
        #[strong]
        selection,
        #[strong]
        name,
        #[strong]
        save,
        #[strong]
        status,
        move |_| {
            let value = name.text().trim().to_owned();
            if !value.is_empty() && !layout.borrow().groups.iter().any(|g| g.name == value) {
                status.set_text("Create the group first");
                return;
            }
            let room = match rows.borrow().get(selection.selected() as usize) {
                Some(Row::Room(r)) => r.clone(),
                _ => return,
            };
            layout.borrow_mut().place(&room, value, i64::MAX);
            save();
        }
    ));
    let rename = gtk::Button::with_label("Rename selected group");
    rename.set_widget_name("group-rename");
    side.append(&rename);
    rename.connect_clicked(glib::clone!(
        #[strong]
        rows,
        #[strong]
        selection,
        #[strong]
        name,
        #[strong]
        layout,
        #[strong]
        save,
        move |_| {
            let Some(Row::Header(old)) = rows.borrow().get(selection.selected() as usize).cloned()
            else {
                return;
            };
            let new = name.text().trim().to_owned();
            let mut data = layout.borrow_mut();
            if old.is_empty() || new.is_empty() || data.groups.iter().any(|g| g.name == new) {
                return;
            }
            if let Some(group) = data.groups.iter_mut().find(|g| g.name == old) {
                group.name.clone_from(&new);
            }
            for rooms in data.placements.values_mut() {
                for (group, _) in rooms.values_mut() {
                    if *group == old {
                        group.clone_from(&new);
                    }
                }
            }
            drop(data);
            save();
        }
    ));
    let dragging = Rc::new(RefCell::new(None::<Row>));
    factory.connect_setup(glib::clone!(
        #[strong]
        rows,
        #[strong]
        layout,
        #[strong]
        save,
        #[strong]
        status,
        move |_, object| {
            let item = object.downcast_ref::<gtk::ListItem>().unwrap();
            let widget = item.child().unwrap();
            let source = gtk::DragSource::new();
            source.set_actions(gtk::gdk::DragAction::MOVE);
            source.connect_prepare(glib::clone!(
                #[weak]
                item,
                #[strong]
                rows,
                #[strong]
                dragging,
                #[upgrade_or]
                None,
                move |_, _, _| {
                    *dragging.borrow_mut() = rows.borrow().get(item.position() as usize).cloned();
                    Some(gtk::gdk::ContentProvider::for_value(
                        &"matrix-native-sidebar".to_value(),
                    ))
                }
            ));
            source.connect_drag_end(glib::clone!(
                #[strong]
                dragging,
                move |_, _, _| {
                    dragging.borrow_mut().take();
                }
            ));
            widget.add_controller(source);
            let dest = gtk::DropTarget::new(String::static_type(), gtk::gdk::DragAction::MOVE);
            dest.connect_drop(glib::clone!(
                #[strong]
                state,
                #[weak]
                item,
                #[strong]
                rows,
                #[strong]
                layout,
                #[strong]
                save,
                #[strong]
                status,
                #[strong]
                dragging,
                #[upgrade_or]
                false,
                move |_, _, _, _| {
                    let Some(src) = dragging.borrow_mut().take() else {
                        return false;
                    };
                    let Some(target) = rows.borrow().get(item.position() as usize).cloned() else {
                        return false;
                    };
                    let mut data = layout.borrow_mut();
                    match (src, target) {
                        (Row::Header(a), Row::Header(b)) if a != b => {
                            let Some(from) = data.groups.iter().position(|g| g.name == a) else {
                                return false;
                            };
                            let g = data.groups.remove(from);
                            let index = data
                                .groups
                                .iter()
                                .position(|g| g.name == b)
                                .unwrap_or(data.groups.len());
                            data.groups.insert(index, g);
                        }
                        (Row::Room(room), Row::Header(group)) => data.place(&room, group, i64::MAX),
                        (Row::Room(room), Row::Room(target)) => {
                            let group = data.placement(&target).0;
                            if data.sort != 0 {
                                if data.placement(&room).0 == group {
                                    status.set_text("Select Manual order to reorder rooms");
                                    return false;
                                }
                                data.place(&room, group, i64::MAX);
                            } else {
                                let account = room.client().user_id().unwrap().to_owned();
                                let mut positions: Vec<_> = state
                                    .borrow()
                                    .rooms
                                    .values()
                                    .flatten()
                                    .filter(|r| {
                                        data.placement(r).0 == group
                                            && !(r.room_id() == room.room_id()
                                                && r.client().user_id() == Some(&account))
                                    })
                                    .cloned()
                                    .collect();
                                positions
                                    .sort_by_key(|r| (data.placement(r).1, r.room_id().to_owned()));
                                let index = positions
                                    .iter()
                                    .position(|r| {
                                        r.room_id() == target.room_id()
                                            && r.client().user_id() == target.client().user_id()
                                    })
                                    .unwrap_or(positions.len());
                                positions.insert(index, room);
                                for (i, r) in positions.iter().enumerate() {
                                    data.place(r, group.clone(), i as i64);
                                }
                            }
                        }
                        _ => return false,
                    }
                    drop(data);
                    save();
                    true
                }
            ));
            widget.add_controller(dest);
        }
    ));
    Sidebar {
        refresh,
        forget: Rc::new(move |account| {
            if layout.borrow_mut().placements.remove(account).is_some() {
                save();
            }
        }),
    }
}
