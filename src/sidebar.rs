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
    avatars: crate::avatars::Avatars,
) -> Sidebar {
    let side = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let filter = gtk::SearchEntry::builder()
        .placeholder_text("Find a room")
        .build();
    side.add_css_class("sidebar");
    pane.set_position(285);
    pane.set_resize_start_child(false);
    pane.set_shrink_start_child(false);
    let bar = gtk::HeaderBar::new();
    bar.set_show_title_buttons(false);
    bar.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let account_switch = gtk::MenuButton::builder()
        .label("All accounts")
        .tooltip_text("Switch account or server")
        .build();
    let account_face = adw::Avatar::new(26, None, true);
    let account_title = gtk::Label::builder()
        .label("All accounts")
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(17)
        .build();
    account_title.add_css_class("heading");
    let switch_label = gtk::Box::new(gtk::Orientation::Horizontal, 7);
    switch_label.append(&account_face);
    switch_label.append(&account_title);
    switch_label.append(&gtk::Image::from_icon_name("pan-down-symbolic"));
    account_switch.set_child(Some(&switch_label));
    account_switch.add_css_class("flat");
    account_switch.set_widget_name("account-switcher");
    let scope = Rc::new(RefCell::new(None::<String>));
    bar.pack_start(&account_switch);
    let tools = gtk::Box::new(gtk::Orientation::Vertical, 6);
    tools.set_margin_top(8);
    tools.set_margin_bottom(8);
    tools.set_margin_start(8);
    tools.set_margin_end(8);
    let pop = gtk::Popover::builder().child(&tools).build();
    let menu = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Room list and preferences")
        .popover(&pop)
        .build();
    bar.pack_end(&menu);
    let prefs = gtk::Button::with_label("Preferences…");
    prefs.set_action_name(Some("win.preferences"));
    prefs.connect_clicked(glib::clone!(
        #[weak]
        pop,
        move |_| pop.popdown()
    ));
    tools.append(&prefs);
    side.append(&bar);
    filter.set_margin_start(10);
    filter.set_margin_end(10);
    filter.set_margin_top(6);
    filter.set_margin_bottom(6);
    side.append(&filter);
    let unread = gtk::CheckButton::with_label("Unread only");
    tools.append(&unread);
    let sort = gtk::DropDown::from_strings(&[
        "Manual order",
        "Recent activity",
        "Alphabetical",
        "Unread first",
    ]);
    tools.append(&sort);
    let model = gtk::StringList::new(&[]);
    let selection = gtk::SingleSelection::new(Some(model.clone()));
    selection.set_autoselect(false);
    let factory = gtk::SignalListItemFactory::new();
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
    state.borrow_mut().select_sidebar_room = Some(Rc::new(glib::clone!(
        #[strong]
        rows,
        #[strong]
        selection,
        move |room: &Room| {
            if let Some(i) = rows.borrow().iter().position(|row| matches!(row,Row::Room(r) if r.room_id() == room.room_id() && r.client().user_id()==room.client().user_id())) {
            selection.set_selected(i as u32);
        }
        }
    )));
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
        #[strong]
        scope,
        #[strong]
        account_title,
        #[strong]
        account_face,
        move || {
            let mut state = state.borrow_mut();
            if scope
                .borrow()
                .as_ref()
                .is_some_and(|id| !state.accounts.contains_key(id))
            {
                scope.borrow_mut().take();
                account_title.set_text("All accounts");
                account_face.set_text(None);
            }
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
            let mut copies = BTreeMap::new();
            for room in state.rooms.values().flatten() {
                *copies.entry(room.room_id()).or_insert(0usize) += 1;
            }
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
                        scope.borrow().as_ref().is_none_or(|id| {
                            room.client().user_id().is_some_and(|u| u.as_str() == id)
                        }) && layout.placement(room).0 == group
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
                        "{}{}{}\n{}{}",
                        room_name(room),
                        badge,match room.cached_user_defined_notification_mode(){Some(matrix_sdk::notification_settings::RoomNotificationMode::Mute)=>" · muted",Some(matrix_sdk::notification_settings::RoomNotificationMode::MentionsAndKeywordsOnly)=>" · mentions only",_=>""},
                        room.client().user_id().unwrap(), if copies.get(room.room_id()).copied().unwrap_or(0)>1 && scope.borrow().is_none() {"\nshared"} else {""}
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
            let previous = model.n_items() as usize;
            let common = previous.min(labels.len());
            let same = |i: usize, j: usize| {
                model
                    .string(i as u32)
                    .is_some_and(|v| v.as_str() == labels[j])
            };
            let start = (0..common).take_while(|&i| same(i, i)).count();
            let tail = (0..common - start)
                .take_while(|&i| same(previous - i - 1, labels.len() - i - 1))
                .count();
            if start + tail != previous || start + tail != labels.len() {
                model.splice(
                    start as u32,
                    (previous - start - tail) as u32,
                    &labels[start..labels.len() - tail]
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>(),
                );
            }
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
    account_switch.set_create_popup_func(glib::clone!(
        #[strong]
        account_title,
        #[strong]
        account_face,
        #[strong]
        open,
        #[strong]
        state,
        #[strong]
        scope,
        #[strong]
        refresh,
        move |button| {
            let choices = gtk::Box::new(gtk::Orientation::Vertical, 3);
            let pop = gtk::Popover::builder().child(&choices).build();
            for account in
                std::iter::once(None).chain(state.borrow().accounts.keys().cloned().map(Some))
            {
                let title = account.as_deref().unwrap_or("All accounts");
                let item = gtk::Button::with_label(title);
                item.add_css_class("flat");
                choices.append(&item);
                item.connect_clicked(glib::clone!(
                    #[strong]
                    account_title,
                    #[strong]
                    account_face,
                    #[weak]
                    button,
                    #[strong]
                    open,
                    #[strong]
                    state,
                    #[strong]
                    scope,
                    #[strong]
                    refresh,
                    move |_| {
                        *scope.borrow_mut() = account.clone();
                        account_title.set_text(account.as_deref().unwrap_or("All accounts"));
                        account_face.set_text(account.as_deref());
                        button.popdown();
                        refresh();
                        if let Some(owner) = &account {
                            let next = {
                                let s = state.borrow();
                                if s.selected
                                    .as_ref()
                                    .is_some_and(|(active, _)| active == owner)
                                {
                                    None
                                } else {
                                    s.rooms.get(owner).and_then(|rooms| {
                                        s.recent
                                            .iter()
                                            .filter(|(a, _)| a == owner)
                                            .find_map(|(_, id)| {
                                                rooms.iter().find(|r| r.room_id().as_str() == id)
                                            })
                                            .or_else(|| rooms.first())
                                            .cloned()
                                    })
                                }
                            };
                            if let Some(room) = next {
                                open(room, None);
                            }
                        }
                    }
                ));
            }
            button.set_popover(Some(&pop));
            pop.connect_closed(glib::clone!(
                #[weak]
                button,
                move |_| {
                    glib::idle_add_local_once(move || button.set_popover(gtk::Popover::NONE));
                }
            ));
        }
    ));
    factory.connect_setup(|_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 9);
        line.set_margin_start(10);
        line.set_margin_end(10);
        line.set_margin_top(4);
        line.set_margin_bottom(4);
        let avatar = adw::Avatar::new(30, None, true);
        line.append(&avatar);
        let label = gtk::Label::builder()
            .xalign(0.)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        line.append(&label);
        let badge = gtk::Label::new(None);
        badge.add_css_class("unread-count");
        line.append(&badge);
        let edit = gtk::MenuButton::builder()
            .icon_name("document-edit-symbolic")
            .tooltip_text("Rename group")
            .build();
        edit.add_css_class("flat");
        line.append(&edit);
        item.set_child(Some(&line));
    });
    factory.connect_bind(glib::clone!(
        #[strong]
        layout,
        #[strong]
        save,
        #[strong]
        rows,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let line = item.child().unwrap();
            let avatar = line.first_child().and_downcast::<adw::Avatar>().unwrap();
            let label = avatar.next_sibling().and_downcast::<gtk::Label>().unwrap();
            let badge = label.next_sibling().and_downcast::<gtk::Label>().unwrap();
            badge.set_visible(false);
            let edit = line.last_child().and_downcast::<gtk::MenuButton>().unwrap();
            let caption = item
                .item()
                .and_downcast::<gtk::StringObject>()
                .unwrap()
                .string();
            label.set_text(&caption);
            line.set_tooltip_text(None);
            match rows.borrow().get(item.position() as usize) {
                Some(Row::Room(room)) => {
                    let name = room_name(room);
                    avatar.set_text(Some(&name));
                    let weak = item.downgrade();
                    let expected = item.item().unwrap().downgrade();
                    avatars.bind(&avatar, room.client(), room.avatar_url(), move || {
                        weak.upgrade()
                            .is_some_and(|i| i.item() == expected.upgrade())
                    });
                    avatar.set_visible(true);
                    label.remove_css_class("heading");
                    if caption.ends_with("\nshared") {
                        label.set_markup(&format!(
                            "{}\n<small>{}</small>",
                            glib::markup_escape_text(&name),
                            glib::markup_escape_text(room.client().user_id().unwrap().as_str())
                        ));
                    } else {
                        label.set_text(&name);
                    }
                    let count = room.num_unread_messages();
                    let mentions = room.num_unread_mentions();
                    if count > 0 || mentions > 0 {
                        badge.set_text(&if mentions > 0 {
                            format!("@{mentions}")
                        } else {
                            count.to_string()
                        });
                        badge.set_visible(true);
                    }
                    line.set_tooltip_text(Some(&caption));
                    edit.set_visible(false);
                }
                Some(Row::Header(group)) => {
                    avatar.set_visible(false);
                    edit.set_visible(!group.is_empty());
                    label.add_css_class("heading");
                    let old = group.clone();
                    let input = gtk::Entry::builder()
                        .text(&old)
                        .placeholder_text("Group name")
                        .build();
                    input.set_widget_name("group-inline-name");
                    edit.set_widget_name("group-inline-rename");
                    let pop = gtk::Popover::builder().child(&input).build();
                    edit.set_popover(Some(&pop));
                    input.connect_activate(glib::clone!(
                        #[strong]
                        layout,
                        #[strong]
                        save,
                        #[weak]
                        pop,
                        move |input| {
                            let new = input.text().trim().to_string();
                            let mut l = layout.borrow_mut();
                            if new.is_empty() || l.groups.iter().any(|g| g.name == new) {
                                return;
                            }
                            if let Some(g) = l.groups.iter_mut().find(|g| g.name == old) {
                                g.name.clone_from(&new);
                            }
                            for rooms in l.placements.values_mut() {
                                for (name, _) in rooms.values_mut() {
                                    if *name == old {
                                        name.clone_from(&new);
                                    }
                                }
                            }
                            drop(l);
                            pop.popdown();
                            save();
                        }
                    ));
                }
                None => {}
            }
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
    tools.append(&name);
    let add = gtk::Button::with_label("Create group");
    add.set_widget_name("group-create");
    tools.append(&add);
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
    tools.append(&assign);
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
