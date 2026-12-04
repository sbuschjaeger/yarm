use super::*;
use std::collections::BTreeMap;

pub(super) fn install(
    body: &gtk::Box,
    accounts: &gtk::DropDown,
    entry: &gtk::Entry,
    clients: &[Client],
    current: Option<Room>,
    kind: &'static str,
    runtime: Arc<Runtime>,
) {
    let list = gtk::ListBox::new();
    list.add_css_class("directory-results");
    list.set_widget_name("directory-results");
    list.set_selection_mode(gtk::SelectionMode::None);
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .min_content_height(120)
        .max_content_height(220)
        .propagate_natural_height(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    body.append(&scroll);
    let clients = clients.to_vec();
    let revision = Rc::new(std::cell::Cell::new(0u64));
    let pending = Rc::new(RefCell::new(None::<tokio::task::AbortHandle>));
    entry.add_weak_ref_notify_local(glib::clone!(
        #[strong]
        pending,
        move || {
            if let Some(task) = pending.take() {
                task.abort();
            }
        }
    ));
    let refresh = Rc::new(glib::clone!(
        #[weak]
        list,
        #[weak]
        entry,
        #[weak]
        accounts,
        move || {
            if let Some(task) = pending.take() {
                task.abort();
            }
            let version = revision.get() + 1;
            revision.set(version);
            list.remove_all();
            let Some(client) = clients.get(accounts.selected() as usize).cloned() else {
                return;
            };
            let query = entry.text().trim().to_owned();
            let lower = query.to_lowercase();
            let mut local = BTreeMap::new();
            for r in client.joined_rooms() {
                if kind == "join" {
                    local.insert(r.room_id().to_string(), room_name(&r));
                } else if kind == "dm" {
                    for target in r.direct_targets() {
                        if let Ok(id) = matrix_sdk::ruma::OwnedUserId::try_from(target) {
                            local.insert(id.to_string(), room_name(&r));
                        }
                    }
                }
            }
            local.retain(|id, name| {
                id.to_lowercase().contains(&lower) || name.to_lowercase().contains(&lower)
            });
            render(&list, &entry, &local, kind);
            let room = current
                .clone()
                .filter(|r| r.client().user_id() == client.user_id());
            let list = list.downgrade();
            let entry = entry.downgrade();
            let runtime = runtime.clone();
            let revision = revision.clone();
            let pending = pending.clone();
            glib::spawn_future_local(async move {
                glib::timeout_future(std::time::Duration::from_millis(220)).await;
                if revision.get() != version || list.upgrade().is_none() {
                    return;
                }
                let job = runtime.spawn(async move {
                let mut found = BTreeMap::new();
                if kind == "join" {
                    let mut request = matrix_sdk::ruma::api::client::directory::get_public_rooms_filtered::v3::Request::new();
                    request.limit = Some(20u32.into());
                    if !query.is_empty() { request.filter.generic_search_term = Some(query); }
                    if let Ok(reply) = client.public_rooms_filtered(request).await {
                        for r in reply.chunk {
                            let name = r.name.or_else(|| r.canonical_alias.map(|a| a.to_string())).unwrap_or_else(|| r.room_id.to_string());
                            found.insert(r.room_id.to_string(),name);
                        }
                    }
                } else {
                    let mut excluded = std::collections::BTreeSet::new();
                    if kind=="invite" && let Some(room) = &room && let Ok(members) = room.members_no_sync(matrix_sdk::RoomMemberships::JOIN | matrix_sdk::RoomMemberships::INVITE).await {
                        excluded.extend(members.into_iter().map(|m|m.user_id().to_string()));
                    }
                    let lower = query.to_lowercase();
                    let tag = lower.strip_prefix('#');
                    let rooms = if query.is_empty() && kind == "dm" {
                        room.or_else(|| client.joined_rooms().into_iter().next()).into_iter().collect()
                    } else { client.joined_rooms() };
                    for room in rooms {
                        if let Some(tag) = tag && !room.tags().await.ok().flatten().is_some_and(|tags|
                            tags.keys().any(|t|t.display_name().to_lowercase().contains(tag))) {continue}
                        if let Ok(members) = room.members_no_sync(matrix_sdk::RoomMemberships::JOIN).await {
                            for member in members {
                                let id=member.user_id().to_string();
                                if !excluded.contains(&id) && Some(member.user_id())!=client.user_id() && (tag.is_some() || id.to_lowercase().contains(&lower) || member.name().to_lowercase().contains(&lower)) {
                                    found.insert(id,member.name().to_owned());
                                }
                            }
                        }
                        if found.len() >= 48 { break }
                    }
                    if !query.is_empty() && tag.is_none() && let Ok(reply) = client.search_users(&query,20).await {
                        for u in reply.results {
                            if Some(u.user_id.as_ref()) != client.user_id() && !excluded.contains(u.user_id.as_str()) {
                                found.insert(u.user_id.to_string(),u.display_name.unwrap_or_else(|| u.user_id.localpart().to_owned()));
                            }
                        }
                    }
                }
                found
            });
                pending.replace(Some(job.abort_handle()));
                if let Ok(found) = job.await
                    && revision.get() == version
                    && let (Some(list), Some(entry)) = (list.upgrade(), entry.upgrade())
                {
                    local.extend(found);
                    render(&list, &entry, &local, kind);
                }
            });
        }
    ));
    accounts.connect_selected_notify(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    entry.connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    refresh();
}
fn render(list: &gtk::ListBox, entry: &gtk::Entry, choices: &BTreeMap<String, String>, kind: &str) {
    list.remove_all();
    let mut sorted: Vec<_> = choices.iter().collect();
    sorted.sort_by_cached_key(|(_, name)| name.to_lowercase());
    for (id, name) in sorted.into_iter().take(24) {
        let button = gtk::Button::new();
        button.set_widget_name(&format!("directory-result-{id}"));
        button.add_css_class("flat");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&adw::Avatar::new(28, Some(name), true));
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
        for (text, class) in [(name, "heading"), (id, "caption")] {
            titles.append(
                &gtk::Label::builder()
                    .label(text)
                    .xalign(0.)
                    .max_width_chars(40)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .css_classes([class])
                    .build(),
            );
        }
        row.append(&titles);
        button.set_child(Some(&row));
        let id = id.clone();
        button.connect_clicked(glib::clone!(
            #[weak]
            entry,
            move |_| {
                entry.set_text(&id);
                entry.grab_focus();
            }
        ));
        list.append(&button);
    }
    if choices.is_empty() {
        let label = gtk::Label::new(Some(if kind == "join" {
            "Search for a room or enter its address"
        } else {
            "Search for a person or enter their Matrix ID"
        }));
        label.add_css_class("dim-label");
        list.append(&label);
    }
}
