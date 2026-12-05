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
    #[serde(default)]
    unread_only: bool,
    #[serde(default)]
    ungrouped_collapsed: bool,
}
async fn matrix_layout(
    clients: Vec<matrix_sdk::Client>,
) -> Result<Vec<(Room, String, i64)>, crate::backend::Failure> {
    use matrix_sdk::ruma::events::{space::child::SpaceChildEventContent, tag::TagName};
    let mut placements = Vec::new();
    for client in clients {
        let mut rooms = client.joined_rooms();
        rooms.sort_by(|a, b| a.room_id().cmp(b.room_id()));
        let mut spaces = BTreeMap::new();
        for space in rooms.iter().filter(|r| r.is_space()) {
            let mut children = Vec::new();
            for raw in space
                .get_state_events_static::<SpaceChildEventContent>()
                .await?
            {
                let Ok(matrix_sdk::deserialized_responses::SyncOrStrippedState::Sync(
                    matrix_sdk::ruma::events::SyncStateEvent::Original(event),
                )) = raw.deserialize()
                else {
                    continue;
                };
                let content = event.content;
                if !content.via.is_empty() {
                    children.push((
                        content.order.is_none(),
                        content.order.clone(),
                        event.state_key,
                    ));
                }
            }
            children.sort();
            let name = room_name(space);
            for (index, (_, _, id)) in children.into_iter().enumerate() {
                spaces.entry(id).or_insert((name.clone(), index as i64));
            }
        }
        rooms.sort_by_key(|r| std::cmp::Reverse(r.recency_stamp()));
        for (recency, room) in rooms.into_iter().enumerate() {
            let tags = room.tags().await?.unwrap_or_default();
            let tag = tags.iter().find_map(|(tag, info)| {
                let group = match tag {
                    TagName::Favorite => "Favourites",
                    TagName::LowPriority => "Low priority",
                    TagName::User(_) => tag.display_name(),
                    _ => return None,
                };
                Some((
                    group.to_owned(),
                    info.order
                        .filter(|f| f.is_finite())
                        .map_or(i64::MAX, |f| f.clamp(0., 1.).to_bits() as i64),
                ))
            });
            let (group, order) = match tag.or_else(|| spaces.remove(room.room_id())) {
                Some(placement) => placement,
                None if room.is_space() => continue,
                None => {
                    let group = if room.is_direct().await? {
                        "People"
                    } else {
                        "Rooms"
                    };
                    (group.to_owned(), recency as i64)
                }
            };
            placements.push((room, group, order));
        }
    }
    Ok(placements)
}
impl Layout {
    fn compare(&self, a: &Room, b: &Room) -> std::cmp::Ordering {
        match self.sort {
            1 => b.recency_stamp().cmp(&a.recency_stamp()),
            2 => room_name(a)
                .to_lowercase()
                .cmp(&room_name(b).to_lowercase()),
            3 => b.num_unread_messages().cmp(&a.num_unread_messages()),
            _ => self.placement(a).1.cmp(&self.placement(b).1),
        }
        .then_with(|| a.room_id().cmp(b.room_id()))
    }
    fn move_relative(&mut self, state: &State, room: &Room, target: &Room, after: bool) {
        let group = self.placement(target).0;
        let same = |a: &Room, b: &Room| {
            a.room_id() == b.room_id() && a.client().user_id() == b.client().user_id()
        };
        if same(room, target) {
            return;
        }
        let mut order: Vec<_> = state
            .rooms
            .values()
            .flatten()
            .filter(|r| self.placement(r).0 == group && !same(r, room))
            .collect();
        order.sort_by(|a, b| self.compare(a, b));
        if let Some(index) = order.iter().position(|r| same(r, target)) {
            order.insert(index + usize::from(after), room);
            for (i, r) in order.iter().enumerate() {
                self.place(r, group.clone(), i as i64);
            }
        }
    }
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
fn install_resizer(pane: &adw::OverlaySplitView, side: &gtk::Box) {
    let area = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    side.set_hexpand(true);
    area.append(side);
    let handle = gtk::Separator::new(gtk::Orientation::Vertical);
    handle.set_can_target(true);
    handle.set_width_request(8);
    handle.set_widget_name("room-list-divider");
    handle.set_cursor_from_name(Some("col-resize"));
    handle.set_tooltip_text(Some("Drag to resize the room list"));
    area.append(&handle);
    pane.set_sidebar(Some(&area));
    pane.set_sidebar_width_unit(adw::LengthUnit::Px);
    pane.bind_property("collapsed", &handle, "visible")
        .invert_boolean()
        .sync_create()
        .build();
    let path = glib::user_config_dir().join("matrix-native-dev/room-list-width");
    let width = Rc::new(std::cell::Cell::new(
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|v| v.parse::<i32>().ok())
            .filter(|w| (220..=16000).contains(w)),
    ));
    let apply = glib::clone!(
        #[strong]
        width,
        move |pane: &adw::OverlaySplitView| {
            let custom = width.get().filter(|_| !pane.is_collapsed());
            pane.set_max_sidebar_width(f64::from(custom.unwrap_or(288)));
            pane.set_sidebar_width_fraction(if custom.is_some() { 0.55 } else { 0.26 });
        }
    );
    apply(pane);
    pane.connect_collapsed_notify(apply.clone());
    let start = Rc::new(std::cell::Cell::new(None));
    let drag = gtk::GestureDrag::new();
    drag.connect_drag_begin(glib::clone!(
        #[strong]
        start,
        #[weak]
        area,
        move |drag, _, _| {
            drag.set_state(gtk::EventSequenceState::Claimed);
            start.set(
                drag.current_event()
                    .and_then(|e| e.position())
                    .map(|(x, _)| (x, area.width())),
            );
        }
    ));
    drag.connect_drag_update(glib::clone!(
        #[strong]
        width,
        #[weak]
        pane,
        move |drag, _, _| {
            if let Some((x, initial)) = start.get()
                && let Some((current, _)) = drag.current_event().and_then(|e| e.position())
            {
                let delta = if pane.direction() == gtk::TextDirection::Rtl {
                    x - current
                } else {
                    current - x
                };
                width.set(Some(
                    (initial + delta.round() as i32).clamp(220, (pane.width() * 55 / 100).max(220)),
                ));
                apply(&pane);
            }
        }
    ));
    drag.connect_drag_end(move |_, _, _| {
        if let Some(w) = width.get()
            && let Some(parent) = path.parent()
        {
            let _ =
                std::fs::create_dir_all(parent).and_then(|_| std::fs::write(&path, w.to_string()));
        }
    });
    handle.add_controller(drag);
}

pub(super) fn install(
    pane: &adw::OverlaySplitView,
    compact: &adw::SwitchRow,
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
    let bar = gtk::HeaderBar::new();
    bar.set_show_title_buttons(false);
    bar.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let title = gtk::Label::new(Some("Rooms"));
    title.add_css_class("title-3");
    bar.pack_start(&title);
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
    for (label, icon, action) in [
        (
            "Preferences…",
            "preferences-system-symbolic",
            "win.preferences",
        ),
        ("About YARM", "help-about-symbolic", "win.about"),
    ] {
        let contents = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        contents.append(&gtk::Image::from_icon_name(icon));
        contents.append(&gtk::Label::new(Some(label)));
        let button = gtk::Button::builder()
            .child(&contents)
            .action_name(action)
            .build();
        button.add_css_class("flat");
        button.update_property(&[gtk::accessible::Property::Label(label)]);
        button.connect_clicked(glib::clone!(
            #[weak]
            pop,
            move |_| pop.popdown()
        ));
        tools.append(&button);
    }
    let shortcuts = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.pack_end(&shortcuts);
    for (label, action, icon) in [
        ("Direct message…", "dm", "mail-message-new-symbolic"),
        ("Create private room…", "create", "list-add-symbolic"),
        ("Open or join room…", "join", "go-next-symbolic"),
    ] {
        let b = gtk::Button::builder()
            .icon_name(icon)
            .tooltip_text(label)
            .action_name(format!("win.{action}"))
            .build();
        b.add_css_class("flat");
        b.update_property(&[gtk::accessible::Property::Label(label)]);
        shortcuts.append(&b);
    }
    tools.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    side.append(&bar);
    filter.set_margin_start(10);
    filter.set_margin_end(10);
    filter.set_margin_top(6);
    filter.set_margin_bottom(6);
    side.append(&filter);
    let invites = gtk::Box::new(gtk::Orientation::Vertical, 2);
    invites.set_widget_name("pending-invitations");
    invites.set_visible(false);
    let invites_scroll = gtk::ScrolledWindow::builder()
        .child(&invites)
        .max_content_height(180)
        .propagate_natural_height(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    invites_scroll.set_visible(false);
    side.append(&invites_scroll);
    let invitation_keys = RefCell::new(Vec::new());
    let unread = gtk::CheckButton::with_label("Unread only");
    tools.append(&unread);
    let sort = gtk::DropDown::from_strings(&[
        "Manual order",
        "Recent activity",
        "Alphabetical",
        "Unread first",
    ]);
    sort.set_widget_name("room-order");
    unread.set_widget_name("rooms-unread-only");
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
    install_resizer(pane, &side);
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
        move || {
            let mut state = state.borrow_mut();
            let mut invitations: Vec<_> = state
                .accounts
                .iter()
                .flat_map(|(owner, (account, _))| {
                    account
                        .client
                        .invited_rooms()
                        .into_iter()
                        .map(move |r| (owner.clone(), r.room_id().to_string(), room_name(&r)))
                })
                .collect();
            invitations.sort();
            if *invitation_keys.borrow() != invitations {
                while let Some(child) = invites.first_child() {
                    invites.remove(&child);
                }
                invites.set_visible(!invitations.is_empty());
                invites_scroll.set_visible(!invitations.is_empty());
                let title = gtk::Label::builder()
                    .label("Invitations")
                    .xalign(0.)
                    .build();
                title.add_css_class("caption-heading");
                invites.append(&title);
                for (owner, id, name) in &invitations {
                    let button = gtk::Button::new();
                    button.add_css_class("flat");
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    row.append(&gtk::Image::from_icon_name("mail-unread-symbolic"));
                    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
                    for (value, class) in [(name, "heading"), (owner, "dim-label")] {
                        let label = gtk::Label::builder()
                            .label(value)
                            .xalign(0.)
                            .ellipsize(gtk::pango::EllipsizeMode::End)
                            .build();
                        label.add_css_class(class);
                        text.append(&label);
                    }
                    row.append(&text);
                    button.set_child(Some(&row));
                    button.set_action_target_value(Some(&(owner, id).to_variant()));
                    button.set_action_name(Some("win.review-invitation"));
                    invites.append(&button);
                }
                *invitation_keys.borrow_mut() = invitations;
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
            let mut labels = Vec::new();
            let mut mapped = Vec::new();
            let mut grouped = std::collections::BTreeMap::<String, Vec<&Room>>::new();
            for r in state.rooms.values().flatten() {
                if unread.is_active()
                    && !r.is_marked_unread()
                    && r.num_unread_messages() == 0
                    && r.num_unread_mentions() == 0
                {
                    continue;
                }
                if !query.is_empty()
                    && !room_name(r).to_lowercase().contains(&query)
                    && !r.room_id().as_str().contains(&query)
                {
                    continue;
                }
                grouped.entry(layout.placement(r).0).or_default().push(r);
            }
            for (group, collapsed) in layout
                .groups
                .iter()
                .map(|g| (g.name.as_str(), g.collapsed))
                .chain(std::iter::once(("", layout.ungrouped_collapsed)))
            {
                let name = if group.is_empty() { "Ungrouped" } else { group };
                labels.push(format!("{} {name}", if collapsed { "▸" } else { "▾" }));
                mapped.push(Row::Header(group.into()));
                if collapsed {
                    continue;
                }
                let mut rooms = grouped.remove(group).unwrap_or_default();
                if layout.sort == 2 {
                    rooms.sort_by_cached_key(|r| {
                        (room_name(r).to_lowercase(), r.room_id().to_owned())
                    });
                } else {
                    rooms.sort_by(|a, b| layout.compare(a, b));
                }
                for room in rooms {
                    let count = room.num_unread_messages();
                    let mentions = room.num_unread_mentions();
                    let badge = if mentions > 0 {
                        format!(" · {count} unread · {mentions} mentions")
                    } else if room.is_marked_unread() && count == 0 {
                        " · unread".to_owned()
                    } else if count > 0 {
                        format!(" · {count} unread")
                    } else {
                        String::new()
                    };
                    labels.push(format!(
                        "{}{}{}\n{}{}",
                        room_name(room),
                        badge,match room.cached_user_defined_notification_mode(){Some(matrix_sdk::notification_settings::RoomNotificationMode::Mute)=>" · muted",Some(matrix_sdk::notification_settings::RoomNotificationMode::MentionsAndKeywordsOnly)=>" · mentions only",_=>""},
                        room.client().user_id().unwrap(), if state.offline.contains(room.client().user_id().unwrap().as_str()) {"\noffline"} else {""}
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
    let compact = compact.clone();
    factory.connect_setup(move |_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 9);
        line.set_margin_start(10);
        line.set_margin_end(10);
        line.add_css_class("sidebar-line");
        let avatar = adw::Avatar::new(30, None, true);
        compact
            .bind_property("active", &avatar, "size")
            .transform_to(|_, active: bool| Some(if active { 22i32 } else { 30i32 }))
            .sync_create()
            .build();
        line.append(&avatar);
        let label = gtk::Label::builder()
            .xalign(0.)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
        titles.set_valign(gtk::Align::Center);
        titles.append(&label);
        let account = gtk::Label::builder()
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        account.set_widget_name("room-account-label");
        account.add_css_class("caption");
        account.add_css_class("dim-label");
        let account_line = gtk::Box::new(gtk::Orientation::Vertical, 0);
        account_line.append(&account);
        compact
            .bind_property("active", &account, "visible")
            .invert_boolean()
            .sync_create()
            .build();
        titles.append(&account_line);
        line.append(&titles);
        let badge = gtk::Label::new(None);
        badge.add_css_class("unread-count");
        badge.set_valign(gtk::Align::Center);
        line.append(&badge);
        let edit = gtk::MenuButton::builder()
            .icon_name("document-edit-symbolic")
            .tooltip_text("Rename or remove group")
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
            let titles = avatar.next_sibling().unwrap();
            let label = titles.first_child().and_downcast::<gtk::Label>().unwrap();
            let account_line = titles.last_child().unwrap();
            account_line.set_visible(false);
            let badge = titles.next_sibling().and_downcast::<gtk::Label>().unwrap();
            badge.set_visible(false);
            let edit = line.last_child().and_downcast::<gtk::MenuButton>().unwrap();
            let caption = item
                .item()
                .and_downcast::<gtk::StringObject>()
                .unwrap()
                .string();
            line.remove_css_class("has-unread");
            line.set_opacity(1.0);
            label.set_text(&caption);
            line.set_tooltip_text(None);
            match rows.borrow().get(item.position() as usize) {
                Some(Row::Room(room)) => {
                    line.set_widget_name("room-item");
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
                    let offline = caption.ends_with("\noffline");
                    line.set_opacity(if offline { 0.52 } else { 1.0 });
                    let count = room.num_unread_messages();
                    let mentions = room.num_unread_mentions();
                    let unread = count > 0 || mentions > 0 || room.is_marked_unread();
                    let owner = room.client().user_id().unwrap().to_string();
                    label.set_markup(&format!(
                        "<span weight=\"{}\">{}</span>",
                        if unread { "bold" } else { "medium" },
                        glib::markup_escape_text(&name),
                    ));
                    let account = account_line
                        .first_child()
                        .and_downcast::<gtk::Label>()
                        .unwrap();
                    account.set_text(&format!(
                        "{owner}{}",
                        if offline { " · Offline" } else { "" }
                    ));
                    account_line.set_visible(true);
                    if unread {
                        line.add_css_class("has-unread");
                        let amount = if mentions > 0 { mentions } else { count };
                        let value = match amount {
                            0 => "•".to_owned(),
                            1..=99 => amount.to_string(),
                            _ => "99+".to_owned(),
                        };
                        if mentions > 0 {
                            badge.add_css_class("mention");
                            badge.set_text(&format!("@{value}"));
                        } else {
                            badge.remove_css_class("mention");
                            badge.set_text(&value);
                        }
                        badge.set_visible(true);
                    }
                    line.set_tooltip_text(Some(&caption));
                    edit.set_visible(false);
                }
                Some(Row::Header(group)) => {
                    line.set_widget_name(&format!("room-group-{group}"));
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
                    let options = gtk::Box::new(gtk::Orientation::Vertical, 6);
                    options.append(&input);
                    let remove = gtk::Button::with_label("Remove group");
                    remove.set_widget_name("group-remove");
                    remove.set_tooltip_text(Some("Move this group’s rooms to Ungrouped"));
                    remove.add_css_class("destructive-action");
                    options.append(&remove);
                    let pop = gtk::Popover::builder().child(&options).build();
                    remove.connect_clicked(glib::clone!(
                        #[strong]
                        layout,
                        #[strong]
                        save,
                        #[strong]
                        old,
                        #[weak]
                        pop,
                        move |_| {
                            let mut l = layout.borrow_mut();
                            l.groups.retain(|g| g.name != old);
                            for rooms in l.placements.values_mut() {
                                rooms.retain(|_, (group, _)| *group != old);
                            }
                            drop(l);
                            pop.popdown();
                            save();
                        }
                    ));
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
        unread,
        #[strong]
        layout,
        #[strong]
        refresh,
        async move {
            if let Ok(value) = ready.await {
                let mode = value.sort;
                let unread_only = value.unread_only;
                *layout.borrow_mut() = value;
                sort.set_selected(mode);
                unread.set_active(unread_only);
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
        layout,
        #[strong]
        save,
        move |w| {
            layout.borrow_mut().unread_only = w.is_active();
            save();
        }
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
                    let mut layout = layout.borrow_mut();
                    if name.is_empty() {
                        layout.ungrouped_collapsed = !layout.ungrouped_collapsed;
                    } else if let Some(group) = layout.groups.iter_mut().find(|g| g.name == *name) {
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
    let import = gtk::Button::with_label("Import Element groups and order");
    import.set_widget_name("import-room-layout");
    import.set_tooltip_text(Some(
        "Use synced room tags and spaces for rooms you haven’t arranged in YARM",
    ));
    tools.append(&import);
    let import_status = gtk::Label::builder()
        .wrap(true)
        .xalign(0.)
        .max_width_chars(32)
        .visible(false)
        .build();
    import_status.add_css_class("caption");
    tools.append(&import_status);
    import.connect_clicked(glib::clone!(
        #[strong]
        import_status,
        #[strong]
        state,
        #[strong]
        layout,
        #[strong]
        save,
        #[strong]
        sort,
        #[strong]
        runtime,
        move |button| {
            let clients = state
                .borrow()
                .accounts
                .values()
                .map(|(a, _)| a.client.clone())
                .collect();
            import_status.set_text("Reading synced room groups…");
            import_status.set_visible(true);
            let job = runtime.spawn(matrix_layout(clients));
            button.set_sensitive(false);
            glib::spawn_future_local(glib::clone!(
                #[strong]
                import_status,
                #[strong]
                layout,
                #[strong]
                save,
                #[strong]
                sort,
                #[weak]
                button,
                async move {
                    let result = job
                        .await
                        .map_err(crate::backend::Failure::from)
                        .and_then(|r| r);
                    let mut count = 0;
                    let message = match result {
                        Ok(placements) => {
                            let available = placements.len();
                            let mut l = layout.borrow_mut();
                            for (room, name, order) in placements {
                                if l.placements
                                    .get(room.client().user_id().unwrap().as_str())
                                    .is_some_and(|p| p.contains_key(room.room_id().as_str()))
                                {
                                    continue;
                                }
                                if !l.groups.iter().any(|g| g.name == name) {
                                    l.groups.push(Group {
                                        name: name.clone(),
                                        collapsed: false,
                                    });
                                }
                                l.place(&room, name, order);
                                count += 1;
                            }
                            drop(l);
                            if count > 0 {
                                sort.set_selected(0);
                                save();
                            }
                            if available == 0 {
                                "No joined conversations found. Sign in and let room sync finish before importing.".to_owned()
                            } else if count == 0 {
                                format!("All {available} joined conversations already have a YARM placement")
                            } else {
                                format!("Imported {count} of {available} conversations; {} already arranged", available-count)
                            }
                        }
                        Err(e) => e.to_string(),
                    };
                    import_status.set_text(&message);
                    if let Some(toast) = button
                        .ancestor(adw::ToastOverlay::static_type())
                        .and_downcast::<adw::ToastOverlay>()
                    {
                        toast.add_toast(adw::Toast::new(&message));
                    }
                    button.set_sensitive(true);
                }
            ));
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
        sort,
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
            dest.connect_motion(glib::clone!(
                #[weak]
                widget,
                #[upgrade_or]
                gtk::gdk::DragAction::empty(),
                move |_, _, y| {
                    widget.remove_css_class("drop-before");
                    widget.remove_css_class("drop-after");
                    widget.add_css_class(if y < f64::from(widget.height()) / 2. {
                        "drop-before"
                    } else {
                        "drop-after"
                    });
                    gtk::gdk::DragAction::MOVE
                }
            ));
            dest.connect_leave(glib::clone!(
                #[weak]
                widget,
                move |_| {
                    widget.remove_css_class("drop-before");
                    widget.remove_css_class("drop-after");
                }
            ));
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
                sort,
                #[strong]
                dragging,
                #[upgrade_or]
                false,
                move |_, _, _, y| {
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
                            let after =
                                item.child().is_some_and(|w| y > f64::from(w.height()) / 2.);
                            data.move_relative(&state.borrow(), &room, &target, after);
                            drop(data);
                            sort.set_selected(0);
                            save();
                            return true;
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
