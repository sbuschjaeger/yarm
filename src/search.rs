use super::State;
use crate::backend::room_name;
use futures_util::StreamExt;
use gtk::{gdk, glib, prelude::*};
use matrix_sdk::{Room, ruma::OwnedEventId};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use tokio::runtime::Runtime;

pub type Open = Rc<dyn Fn(Room, Option<crate::backend::Focus>)>;
type Hit = (Room, Option<OwnedEventId>);

pub(crate) fn result_message(
    event: &matrix_sdk::deserialized_responses::TimelineEvent,
) -> Option<(OwnedEventId, String)> {
    let content = event
        .raw()
        .get_field::<serde_json::Value>("content")
        .ok()??;
    let relation = content.get("m.relates_to");
    let (id, body) = if relation
        .and_then(|r| r.get("rel_type"))
        .and_then(|s| s.as_str())
        == Some("m.replace")
    {
        let id = relation?.get("event_id")?.as_str()?.try_into().ok()?;
        (id, content.get("m.new_content")?.get("body")?.as_str()?)
    } else {
        (event.event_id()?.to_owned(), content.get("body")?.as_str()?)
    };
    Some((id, body.chars().take(150).collect()))
}

fn matches(text: &str, query: &str) -> bool {
    let lower = text.to_lowercase();
    let mut chars = lower.chars();
    query
        .to_lowercase()
        .chars()
        .all(|needle| chars.any(|c| c == needle))
}

pub(super) fn install(
    window: &gtk::ApplicationWindow,
    composer: &sourceview5::View,
    overlay: &gtk::Overlay,
    state: Rc<RefCell<State>>,
    open: Open,
    runtime: Arc<Runtime>,
) -> Rc<dyn Fn()> {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 6);
    panel.set_halign(gtk::Align::Center);
    panel.set_valign(gtk::Align::Center);
    let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
    backdrop.set_widget_name("search-backdrop");
    backdrop.set_visible(false);
    overlay.add_overlay(&backdrop);
    panel.set_width_request(460);
    panel.set_widget_name("search-palette");
    panel.update_property(&[gtk::accessible::Property::Label(
        "Search rooms and messages",
    )]);
    panel.add_css_class("background");
    let entry = gtk::Entry::builder()
        .placeholder_text("Search rooms and local messages")
        .build();
    entry.set_widget_name("search-query");
    entry.set_icon_from_icon_name(
        gtk::EntryIconPosition::Primary,
        Some("system-search-symbolic"),
    );
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    entry.set_hexpand(true);
    top.append(&entry);
    let close = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text("Close search (Escape)")
        .build();
    close.add_css_class("flat");
    top.append(&close);
    panel.append(&top);
    let scopes = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    scopes.set_widget_name("search-scopes");
    let tabs = ["All", "Rooms", "Messages"].map(gtk::ToggleButton::with_label);
    for tab in &tabs {
        scopes.append(tab);
    }
    for tab in &tabs[1..] {
        tab.set_group(Some(&tabs[0]));
    }
    tabs[0].set_active(true);
    panel.append(&scopes);
    let scope = Rc::new(Cell::new(0usize));
    let results = gtk::StringList::new(&[]);
    let selection = gtk::SingleSelection::new(Some(results.clone()));
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        item.set_child(Some(&gtk::Label::builder().xalign(0.).wrap(true).build()));
    });
    factory.connect_bind(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let label = item.child().and_downcast::<gtk::Label>().unwrap();
        label.set_markup(
            &item
                .item()
                .and_downcast::<gtk::StringObject>()
                .unwrap()
                .string(),
        );
    });
    let rows = gtk::ListView::new(Some(selection.clone()), Some(factory));
    rows.set_widget_name("search-results");
    rows.set_single_click_activate(true);
    rows.update_property(&[gtk::accessible::Property::Label("Search results")]);
    panel.append(
        &gtk::ScrolledWindow::builder()
            .min_content_height(240)
            .child(&rows)
            .build(),
    );
    let status = gtk::Label::builder().xalign(0.).wrap(true).build();
    status.add_css_class("dim-label");
    status.add_css_class("caption");
    panel.append(&status);
    panel.set_visible(false);
    overlay.add_overlay(&panel);
    let hits = Rc::new(RefCell::new(Vec::<Hit>::new()));
    let generation = Rc::new(Cell::new(0u64));
    let request = Rc::new(RefCell::new(None::<tokio::task::AbortHandle>));
    let more = gtk::Button::with_label("More messages");
    more.set_visible(false);
    panel.append(&more);
    let limit = Rc::new(Cell::new(40usize));
    let refresh = Rc::new(glib::clone!(
        #[strong]
        request,
        #[strong]
        limit,
        #[strong]
        more,
        #[strong]
        entry,
        #[strong]
        scope,
        #[strong]
        hits,
        #[strong]
        results,
        #[strong]
        generation,
        #[strong]
        status,
        move || {
            if let Some(task) = request.borrow_mut().take() {
                task.abort();
            }
            more.set_visible(false);
            let max_hits = limit.get();
            let seq = generation.get() + 1;
            generation.set(seq);
            hits.borrow_mut().clear();
            results.splice(0, results.n_items(), &[]);
            let query = entry.text().to_string();
            let accounts = state.borrow();
            if scope.get() != 2 {
                let mut candidates = Vec::new();
                for (account, rooms) in &accounts.rooms {
                    for room in rooms {
                        let name = room_name(room);
                        let group = accounts
                            .groups
                            .get(&(account.clone(), room.room_id().to_string()))
                            .map(String::as_str)
                            .unwrap_or("");
                        if matches(&name, &query)
                            || matches(room.room_id().as_str(), &query)
                            || matches(group, &query)
                            || room
                                .canonical_alias()
                                .is_some_and(|a| matches(a.as_str(), &query))
                        {
                            let recent = accounts
                                .recent
                                .iter()
                                .position(|(a, r)| a == account && r == room.room_id().as_str());
                            candidates.push((recent, room.is_favourite(), name, account, room));
                        }
                    }
                }
                candidates.sort_by_key(|(recent, favorite, name, _, room)| {
                    (
                        recent.unwrap_or(usize::MAX),
                        !favorite,
                        std::cmp::Reverse(room.recency_stamp()),
                        name.to_lowercase(),
                    )
                });
                for (_, _, name, account, room) in candidates.into_iter().take(40) {
                    results.append(&format!(
                        "<b>{}</b>\n<small>{}</small>",
                        glib::markup_escape_text(&name),
                        glib::markup_escape_text(account)
                    ));
                    hits.borrow_mut().push((room.clone(), None));
                }
            }
            status.set_text(if hits.borrow().is_empty() {
                "No matching rooms"
            } else {
                ""
            });
            if query.is_empty() || scope.get() == 1 {
                return;
            }
            let clients: Vec<_> = accounts
                .rooms
                .values()
                .filter_map(|rooms| rooms.first().map(Room::client))
                .collect();
            status.set_text("Searching locally available history…");
            glib::spawn_future_local(glib::clone!(
                #[strong]
                request,
                #[strong]
                more,
                #[strong]
                generation,
                #[strong]
                hits,
                #[strong]
                results,
                #[strong]
                status,
                #[strong]
                runtime,
                async move {
                    glib::timeout_future(Duration::from_millis(200)).await;
                    if generation.get() != seq {
                        return;
                    }
                    let needle = query.clone();
                    let task = runtime.spawn(async move {
                        let mut found = Vec::new();
                        let mut errors = Vec::new();
                        for client in clients {
                            let mut pages =
                                Box::pin(client.search_messages(query.clone()).build_events());
                            let mut count = 0;
                            while count < max_hits + 1 {
                                match pages.next().await {
                                    Some(Ok(page)) => {
                                        count += page.len();
                                        for (room, event) in page {
                                            if let Some(room) = client.get_room(&room) {
                                                let Some((id, excerpt)) = result_message(&event)
                                                else {
                                                    continue;
                                                };
                                                let sender = event
                                                    .sender()
                                                    .map(|s| s.to_string())
                                                    .unwrap_or_default();
                                                found.push((
                                                    room,
                                                    event.timestamp(),
                                                    id,
                                                    sender,
                                                    excerpt,
                                                ));
                                            }
                                        }
                                    }
                                    Some(Err(e)) => {
                                        errors.push(e.to_string());
                                        break;
                                    }
                                    None => break,
                                }
                            }
                        }
                        found.sort_by_key(|(_, ts, ..)| std::cmp::Reverse(*ts));
                        (found, errors)
                    });
                    *request.borrow_mut() = Some(task.abort_handle());
                    let result = task.await;
                    if generation.get() != seq {
                        return;
                    }
                    match result {
                        Ok((found, errors)) => {
                            more.set_visible(found.len() > max_hits && max_hits < 240);
                            for (room, ts, event, sender, excerpt) in
                                found.into_iter().take(max_hits)
                            {
                                let date = ts
                                    .and_then(|v| {
                                        glib::DateTime::from_unix_local(
                                            (u64::from(v.get()) / 1000) as i64,
                                        )
                                        .ok()
                                    })
                                    .and_then(|d| d.format("%F %R").ok())
                                    .unwrap_or_default();
                                let title = format!(
                                    "{} · {} · {}\n{} · ",
                                    room_name(&room),
                                    room.client().user_id().unwrap(),
                                    date,
                                    sender
                                );
                                let mut markup = glib::markup_escape_text(&title).to_string();
                                let folded = excerpt.to_ascii_lowercase();
                                if let Some(at) = folded.find(&needle.to_ascii_lowercase()) {
                                    markup.push_str(&glib::markup_escape_text(&excerpt[..at]));
                                    markup.push_str("<b>");
                                    markup.push_str(&glib::markup_escape_text(
                                        &excerpt[at..at + needle.len()],
                                    ));
                                    markup.push_str("</b>");
                                    markup.push_str(&glib::markup_escape_text(
                                        &excerpt[at + needle.len()..],
                                    ));
                                } else {
                                    markup.push_str(&glib::markup_escape_text(&excerpt));
                                }
                                results.append(&markup);
                                hits.borrow_mut().push((room, Some(event)));
                            }
                            status.set_text(if !errors.is_empty() {
                                &errors[0]
                            } else if hits.borrow().is_empty() {
                                "No results in locally available history"
                            } else {
                                "Locally available history"
                            });
                        }
                        Err(e) => status.set_text(&e.to_string()),
                    }
                }
            ));
        }
    ));
    more.connect_clicked(glib::clone!(
        #[strong]
        limit,
        #[strong]
        refresh,
        move |_| {
            limit.set((limit.get() + 40).min(240));
            refresh();
        }
    ));
    let dismiss = Rc::new(glib::clone!(
        #[strong]
        panel,
        #[strong]
        generation,
        #[strong]
        request,
        #[strong]
        results,
        #[strong]
        hits,
        move || {
            generation.set(generation.get() + 1);
            if let Some(task) = request.borrow_mut().take() {
                task.abort();
            }
            results.splice(0, results.n_items(), &[]);
            hits.borrow_mut().clear();
            panel.set_visible(false);
        }
    ));
    panel.connect_visible_notify(glib::clone!(
        #[strong]
        backdrop,
        #[strong]
        overlay,
        move |p| {
            backdrop.set_visible(p.is_visible());
            if let Some(child) = overlay.child() {
                child.set_sensitive(!p.is_visible());
            }
        }
    ));
    entry.connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| {
            limit.set(40);
            refresh()
        }
    ));
    for (index, tab) in tabs.into_iter().enumerate() {
        tab.connect_toggled(glib::clone!(
            #[strong]
            scope,
            #[strong]
            refresh,
            move |button| {
                if button.is_active() {
                    scope.set(index);
                    refresh();
                }
            }
        ));
    }
    rows.connect_activate(glib::clone!(
        #[strong]
        panel,
        #[strong]
        generation,
        move |_, row| {
            let selected = hits.borrow().get(row as usize).cloned();
            if let Some((room, event)) = selected {
                generation.set(generation.get() + 1);
                panel.set_visible(false);
                open(room, event.map(crate::backend::Focus::Event));
            }
        }
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let prior = Rc::new(RefCell::new(None::<gtk::Widget>));
    let close_palette = Rc::new(glib::clone!(
        #[strong]
        prior,
        #[strong]
        dismiss,
        #[weak]
        composer,
        move || {
            dismiss();
            if composer.is_mapped() {
                composer.grab_focus();
                return;
            }
            if let Some(widget) = prior.borrow_mut().take() {
                widget.grab_focus();
            }
        }
    ));
    close.connect_clicked(glib::clone!(
        #[strong]
        close_palette,
        move |_| close_palette()
    ));
    let outside = gtk::GestureClick::new();
    outside.connect_released(glib::clone!(
        #[strong]
        close_palette,
        move |_, _, _, _| close_palette()
    ));
    backdrop.add_controller(outside);
    let show = gtk::gio::SimpleAction::new("search", None);
    show.connect_activate(glib::clone!(
        #[weak]
        window,
        #[strong]
        prior,
        #[strong]
        panel,
        #[strong]
        entry,
        #[strong]
        refresh,
        move |_, _| {
            if !panel.is_visible() {
                *prior.borrow_mut() = gtk::prelude::GtkWindowExt::focus(&window);
            }
            panel.set_visible(true);
            entry.set_text("");
            refresh();
            entry.grab_focus();
        }
    ));
    window.add_action(&show);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, mods| {
            if key == gdk::Key::k && mods.contains(gdk::ModifierType::CONTROL_MASK) {
                show.activate(None);
                return glib::Propagation::Stop;
            }
            if !panel.is_visible() {
                return glib::Propagation::Proceed;
            }
            let i = selection.selected();
            match key {
                gdk::Key::Escape => {
                    close_palette();
                }
                gdk::Key::Down => {
                    if i.saturating_add(1) < selection.n_items() {
                        rows.scroll_to(i + 1, gtk::ListScrollFlags::SELECT, None);
                    }
                }
                gdk::Key::Up => {
                    if i != gtk::INVALID_LIST_POSITION {
                        rows.scroll_to(i.saturating_sub(1), gtk::ListScrollFlags::SELECT, None);
                    }
                }
                gdk::Key::Return => {
                    if gtk::prelude::GtkWindowExt::focus(&window).is_some_and(|widget| {
                        widget.is::<gtk::Button>() || widget.is::<gtk::ToggleButton>()
                    }) {
                        return glib::Propagation::Proceed;
                    }
                    if i < selection.n_items() {
                        rows.emit_by_name::<()>("activate", &[&i]);
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }
    ));
    window.add_controller(keys);
    dismiss
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fuzzy_order() {
        assert!(matches("Research Team", "rstm"));
        assert!(!matches("Research Team", "z"));
    }
}
