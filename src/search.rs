use super::State;
use crate::backend::room_name;
use futures_util::{StreamExt, stream};
use gtk::{gdk, glib, prelude::*};
use matrix_sdk::{Room, ruma::OwnedEventId};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use tokio::runtime::Runtime;

pub type Open = Rc<dyn Fn(Room, Option<crate::backend::Focus>)>;
type Hit = (Room, Option<OwnedEventId>);

/// Upper bound character for Tantivy range-based prefix queries on `SimpleTokenizer` text fields.
/// U+2FA1D is alphanumeric, lowercase, and sorts after BMP scripts (Latin, Greek, Cyrillic, CJK).
const PREFIX_UPPER: char = '\u{2fa1d}';
/// Tantivy's default `RemoveLongFilter` drops tokens of 40 bytes or more.
const TANTIVY_TOKEN_BYTE_LIMIT: usize = 40;

fn compact_excerpt(body: &str) -> String {
    body.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(150)
        .collect()
}

pub(crate) fn tantivy_query(raw: &str) -> Option<String> {
    let lowered = raw.to_lowercase();
    let clauses: Vec<String> = lowered
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty() && token.len() < TANTIVY_TOKEN_BYTE_LIMIT)
        .map(|token| {
            if token.chars().count() >= 3
                && token.len() + PREFIX_UPPER.len_utf8() < TANTIVY_TOKEN_BYTE_LIMIT
            {
                format!("+body:[{token} TO {token}{PREFIX_UPPER}]")
            } else {
                format!("+\"{token}\"")
            }
        })
        .collect();
    (!clauses.is_empty()).then(|| clauses.join(" "))
}

fn matches_all_terms(text: &str, query: &str) -> bool {
    let lower = text.to_lowercase();
    let query_lower = query.to_lowercase();
    let mut terms = query_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .peekable();
    if terms.peek().is_some() {
        terms.all(|term| lower.contains(term))
    } else {
        query_lower
            .split_whitespace()
            .all(|term| lower.contains(term))
    }
}

fn find_ci_span(text: &str, needle: &str) -> Option<(usize, usize)> {
    let needle_chars: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_chars.is_empty() {
        return None;
    }
    let text_chars: Vec<(usize, char)> = text.char_indices().collect();
    for start_idx in 0..text_chars.len() {
        let mut ti = start_idx;
        let mut ni = 0;
        while ti < text_chars.len() && ni < needle_chars.len() {
            let mut matched = true;
            for lc in text_chars[ti].1.to_lowercase() {
                if ni >= needle_chars.len() || needle_chars[ni] != lc {
                    matched = false;
                    break;
                }
                ni += 1;
            }
            if !matched {
                break;
            }
            ti += 1;
        }
        if ni == needle_chars.len() {
            let start = text_chars[start_idx].0;
            let end = text_chars.get(ti).map_or(text.len(), |(pos, _)| *pos);
            return Some((start, end));
        }
    }
    None
}

fn highlight_excerpt(excerpt: &str, needle: &str) -> String {
    let trimmed = needle.trim();
    let span = find_ci_span(excerpt, trimmed).or_else(|| {
        trimmed
            .split_whitespace()
            .find_map(|term| find_ci_span(excerpt, term))
    });
    if let Some((start, end)) = span {
        format!(
            "{}<b>{}</b>{}",
            glib::markup_escape_text(&excerpt[..start]),
            glib::markup_escape_text(&excerpt[start..end]),
            glib::markup_escape_text(&excerpt[end..])
        )
    } else {
        glib::markup_escape_text(excerpt).to_string()
    }
}

type MessageHit = (
    Room,
    Option<matrix_sdk::ruma::MilliSecondsSinceUnixEpoch>,
    OwnedEventId,
    String,
    String,
);

fn format_hit(hit: &MessageHit, needle: &str) -> String {
    let (room, ts, _, sender, excerpt) = hit;
    let date = ts
        .and_then(|v| glib::DateTime::from_unix_local((u64::from(v.get()) / 1000) as i64).ok())
        .and_then(|d| d.format("%F %R").ok())
        .unwrap_or_default();
    let title = format!(
        "{} · {} · {}\n{} · ",
        room_name(room),
        room.client().user_id().unwrap(),
        date,
        sender
    );
    let mut markup = glib::markup_escape_text(&title).to_string();
    markup.push_str(&highlight_excerpt(excerpt, needle));
    markup
}

async fn server_search(
    client: matrix_sdk::Client,
    query: String,
    max_hits: usize,
) -> Vec<MessageHit> {
    use matrix_sdk::ruma::{
        MilliSecondsSinceUnixEpoch, OwnedRoomId,
        api::client::search::search_events::v3::{
            Categories, Criteria, EventContext, OrderBy, Request, SearchKeys,
        },
    };
    let mut criteria = Criteria::new(query);
    criteria.keys = Some(vec![SearchKeys::ContentBody]);
    criteria.order_by = Some(OrderBy::Recent);
    criteria.filter.limit = Some((max_hits as u32).into());
    criteria.event_context = EventContext::new();
    criteria.event_context.before_limit = 0u32.into();
    criteria.event_context.after_limit = 0u32.into();
    let mut categories = Categories::new();
    categories.room_events = Some(criteria);
    let req = Request::new(categories);
    let config = matrix_sdk::config::RequestConfig::new()
        .disable_retry()
        .timeout(Duration::from_secs(4));
    let Ok(resp) = client.send(req).with_request_config(config).await else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for item in resp.search_categories.room_events.results {
        let Some(raw) = item.result else { continue };
        let Ok(Some(room_id)) = raw.get_field::<OwnedRoomId>("room_id") else {
            continue;
        };
        let Some(room) = client.get_room(&room_id) else {
            continue;
        };
        let Ok(Some(content)) = raw.get_field::<serde_json::Value>("content") else {
            continue;
        };
        let relation = content.get("m.relates_to");
        let (id, body) = if relation
            .and_then(|r| r.get("rel_type"))
            .and_then(|s| s.as_str())
            == Some("m.replace")
        {
            let Some(id) = relation
                .and_then(|r| r.get("event_id"))
                .and_then(|s| s.as_str())
                .and_then(|s| s.try_into().ok())
            else {
                continue;
            };
            let Some(body) = content
                .get("m.new_content")
                .and_then(|c| c.get("body"))
                .and_then(|s| s.as_str())
            else {
                continue;
            };
            (id, body)
        } else {
            let Ok(Some(id)) = raw.get_field::<OwnedEventId>("event_id") else {
                continue;
            };
            let Some(body) = content
                .get("body")
                .and_then(|v| v.as_str())
                .or_else(|| content.get("filename").and_then(|v| v.as_str()))
            else {
                continue;
            };
            (id, body)
        };
        let ts = raw
            .get_field::<MilliSecondsSinceUnixEpoch>("origin_server_ts")
            .ok()
            .flatten();
        let sender = raw
            .get_field::<String>("sender")
            .ok()
            .flatten()
            .unwrap_or_default();
        hits.push((room, ts, id, sender, compact_excerpt(body)));
    }
    hits
}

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
        let body = content
            .get("body")
            .and_then(|v| v.as_str())
            .or_else(|| content.get("filename").and_then(|v| v.as_str()))?;
        (event.event_id()?.to_owned(), body)
    };
    Some((id, compact_excerpt(body)))
}

fn matches(text: &str, query: &str) -> bool {
    let lower = text.to_lowercase();
    let mut chars = lower.chars();
    query
        .to_lowercase()
        .chars()
        .all(|needle| chars.any(|c| c == needle))
}

fn room_match_rank(
    name: &str,
    alias: Option<&str>,
    group: &str,
    room_id: &str,
    query: &str,
) -> Option<u8> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let name_lower = name.to_lowercase();
    if name_lower == q {
        return Some(0);
    }
    if name_lower.starts_with(&q) {
        return Some(1);
    }
    if name_lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(&q))
    {
        return Some(2);
    }
    if name_lower.contains(&q) {
        return Some(3);
    }
    let alias_lower = alias.map(str::to_lowercase);
    let group_lower = group.to_lowercase();
    if alias_lower
        .as_deref()
        .is_some_and(|a| a.contains(&q) || a.strip_prefix('#').is_some_and(|s| s.starts_with(&q)))
        || group_lower.contains(&q)
    {
        return Some(4);
    }
    if room_id.to_lowercase().contains(&q) {
        return Some(5);
    }
    if matches(&name_lower, &q) {
        return Some(6);
    }
    if alias_lower.as_deref().is_some_and(|a| matches(a, &q)) || matches(&group_lower, &q) {
        return Some(7);
    }
    None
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
            let trimmed = query.trim().to_owned();
            let accounts = state.borrow();
            let current_scope = scope.get();
            if current_scope != 2 {
                let mut candidates = Vec::new();
                for (account, rooms) in &accounts.rooms {
                    for room in rooms {
                        let name = room_name(room);
                        let group = accounts
                            .groups
                            .get(&(account.clone(), room.room_id().to_string()))
                            .map(String::as_str)
                            .unwrap_or("");
                        if let Some(rank) = room_match_rank(
                            &name,
                            room.canonical_alias().as_deref().map(|a| a.as_str()),
                            group,
                            room.room_id().as_str(),
                            &trimmed,
                        ) {
                            let recent = accounts
                                .recent
                                .iter()
                                .position(|(a, r)| a == account && r == room.room_id().as_str());
                            candidates.push((
                                rank,
                                recent,
                                room.is_favourite(),
                                name,
                                account,
                                room,
                            ));
                        }
                    }
                }
                candidates.sort_by_key(|(rank, recent, favorite, name, _, room)| {
                    (
                        *rank,
                        recent.unwrap_or(usize::MAX),
                        !favorite,
                        std::cmp::Reverse(room.recency_stamp()),
                        name.to_lowercase(),
                    )
                });
                let room_limit = if current_scope == 0 && !trimmed.is_empty() {
                    8
                } else {
                    40
                };
                for (_, _, _, name, account, room) in candidates.into_iter().take(room_limit) {
                    results.append(&format!(
                        "<b>{}</b>\n<small>{}</small>",
                        glib::markup_escape_text(&name),
                        glib::markup_escape_text(account)
                    ));
                    hits.borrow_mut().push((room.clone(), None));
                }
            }
            if trimmed.is_empty() || current_scope == 1 {
                status.set_text(if current_scope == 2 {
                    "Type to search messages"
                } else if hits.borrow().is_empty() {
                    "No matching rooms"
                } else {
                    ""
                });
                return;
            }
            let clients: Vec<_> = accounts
                .rooms
                .iter()
                .filter_map(|(account, rooms)| {
                    rooms
                        .first()
                        .map(|room| (room.client(), !accounts.offline.contains(account)))
                })
                .collect();
            let loaded_hits: Vec<_> = accounts
                .selected
                .as_ref()
                .map(|(_, room)| {
                    accounts
                        .events
                        .iter()
                        .filter_map(|item| item.as_event())
                        .filter_map(|event| {
                            let id = event.event_id()?.to_owned();
                            let body = event.content().as_message()?.body();
                            if !matches_all_terms(body, &trimmed) {
                                return None;
                            }
                            Some((
                                room.clone(),
                                Some(event.timestamp()),
                                id,
                                event.sender().to_string(),
                                compact_excerpt(body),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            status.set_text("Searching messages…");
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
                    let needle = trimmed.clone();
                    let index_query = tantivy_query(&trimmed);
                    let online_clients: Vec<_> = clients
                        .iter()
                        .filter(|(_, online)| *online)
                        .map(|(c, _)| c.clone())
                        .collect();
                    let local_clients: Vec<_> = clients.into_iter().map(|(c, _)| c).collect();
                    let task = runtime.spawn(async move {
                        let mut found = Vec::new();
                        let mut seen = HashSet::new();
                        let mut errors = Vec::new();
                        for hit in loaded_hits {
                            let key = (
                                hit.0
                                    .client()
                                    .user_id()
                                    .map(|u| u.to_string())
                                    .unwrap_or_default(),
                                hit.0.room_id().to_owned(),
                                hit.2.clone(),
                            );
                            if seen.insert(key) {
                                found.push(hit);
                            }
                        }
                        if let Some(index_query) = index_query {
                            for client in local_clients {
                                let account =
                                    client.user_id().map(|u| u.to_string()).unwrap_or_default();
                                let mut pages =
                                    Box::pin(client.search_messages(index_query.clone()).build());
                                let mut count = 0;
                                while count < max_hits + 1 {
                                    match pages.next().await {
                                        Some(Ok(page)) => {
                                            let loads = page.into_iter().filter_map(
                                                |(room_id, _ts, event_id)| {
                                                    let room = client.get_room(&room_id)?;
                                                    Some(async move {
                                                        room.load_or_fetch_event(&event_id, None)
                                                            .await
                                                            .ok()
                                                            .map(|event| (room, event))
                                                    })
                                                },
                                            );
                                            let loaded: Vec<_> =
                                                stream::iter(loads).buffered(10).collect().await;
                                            for (room, event) in loaded.into_iter().flatten() {
                                                let Some((id, excerpt)) = result_message(&event)
                                                else {
                                                    continue;
                                                };
                                                let key = (
                                                    account.clone(),
                                                    room.room_id().to_owned(),
                                                    id.clone(),
                                                );
                                                if !seen.insert(key) {
                                                    continue;
                                                }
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
                                                count += 1;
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
                        }
                        found.sort_by_key(|(_, ts, ..)| std::cmp::Reverse(*ts));
                        (found, seen, errors)
                    });
                    *request.borrow_mut() = Some(task.abort_handle());
                    let result = task.await;
                    if generation.get() != seq {
                        return;
                    }
                    let (mut message_count, mut seen, errors) = match result {
                        Ok((found, seen, errors)) => {
                            let message_count = found.len();
                            more.set_visible(message_count > max_hits && max_hits < 240);
                            for hit in found.into_iter().take(max_hits) {
                                results.append(&format_hit(&hit, &needle));
                                hits.borrow_mut().push((hit.0, Some(hit.2)));
                            }
                            (message_count, seen, errors)
                        }
                        Err(e) => {
                            status.set_text(&e.to_string());
                            return;
                        }
                    };
                    if !online_clients.is_empty() && message_count < max_hits {
                        let remaining = max_hits - message_count;
                        let server_query = trimmed.clone();
                        let server_task = runtime.spawn(async move {
                            let mut remote = Vec::new();
                            for client in online_clients {
                                remote.extend(
                                    server_search(client, server_query.clone(), remaining).await,
                                );
                            }
                            remote.sort_by_key(|(_, ts, ..)| std::cmp::Reverse(*ts));
                            remote
                        });
                        *request.borrow_mut() = Some(server_task.abort_handle());
                        if let Ok(remote) = server_task.await {
                            if generation.get() != seq {
                                return;
                            }
                            for hit in remote {
                                if message_count >= max_hits {
                                    break;
                                }
                                let key = (
                                    hit.0
                                        .client()
                                        .user_id()
                                        .map(|u| u.to_string())
                                        .unwrap_or_default(),
                                    hit.0.room_id().to_owned(),
                                    hit.2.clone(),
                                );
                                if seen.insert(key) {
                                    results.append(&format_hit(&hit, &needle));
                                    hits.borrow_mut().push((hit.0, Some(hit.2)));
                                    message_count += 1;
                                }
                            }
                        }
                    }
                    if generation.get() != seq {
                        return;
                    }
                    status.set_text(if !errors.is_empty() && message_count == 0 {
                        &errors[0]
                    } else if hits.borrow().is_empty() {
                        "No matching messages"
                    } else if message_count == 0 {
                        "Matching rooms only — no message hits"
                    } else {
                        "Local and unencrypted server history"
                    });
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
        dismiss,
        #[strong]
        hits,
        move |_, row| {
            let selected = hits.borrow().get(row as usize).cloned();
            if let Some((room, event)) = selected {
                dismiss();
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
            if matches!(key, gdk::Key::k | gdk::Key::K)
                && mods.contains(gdk::ModifierType::CONTROL_MASK)
            {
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

    #[test]
    fn room_search_prefers_direct_name_matches_over_fuzzy_and_room_ids() {
        let exact = room_match_rank("Ewald", None, "People", "!abc:example.org", "Ewald");
        let prefix = room_match_rank("Ewald Meyer", None, "People", "!def:example.org", "ewald");
        let word = room_match_rank("Dr. Ewald", None, "People", "!ghi:example.org", "ewald");
        let fuzzy = room_match_rank(
            "New workshop all-hands discussion",
            None,
            "Rooms",
            "!jkl:example.org",
            "ewald",
        );
        let opaque_id = room_match_rank(
            "Unrelated Room",
            None,
            "Rooms",
            "!xEzWqAjL1d:ls12-com.cs.tu-dortmund.de",
            "ewald",
        );
        assert_eq!(exact, Some(0));
        assert_eq!(prefix, Some(1));
        assert_eq!(word, Some(2));
        assert_eq!(fuzzy, Some(6));
        assert_eq!(opaque_id, None);
        assert!(exact < prefix && prefix < word && word < fuzzy);
    }

    #[test]
    fn tantivy_query_handles_prefixes_conjunction_punctuation_and_unicode() {
        assert_eq!(
            tantivy_query("feasib").as_deref(),
            Some("+body:[feasib TO feasib\u{2fa1d}]")
        );
        assert_eq!(
            tantivy_query("Matthias Feurer").as_deref(),
            Some("+body:[matthias TO matthias\u{2fa1d}] +body:[feurer TO feurer\u{2fa1d}]")
        );
        assert_eq!(tantivy_query("in AI").as_deref(), Some("+\"in\" +\"ai\""));
        assert_eq!(
            tantivy_query("@matthias:example.org").as_deref(),
            Some(
                "+body:[matthias TO matthias\u{2fa1d}] +body:[example TO example\u{2fa1d}] +body:[org TO org\u{2fa1d}]"
            )
        );
        assert_eq!(
            tantivy_query("AND (14:30) [draft").as_deref(),
            Some("+body:[and TO and\u{2fa1d}] +\"14\" +\"30\" +body:[draft TO draft\u{2fa1d}]")
        );
        assert_eq!(
            tantivy_query("Prüf").as_deref(),
            Some("+body:[prüf TO prüf\u{2fa1d}]")
        );
        assert_eq!(tantivy_query(":::()[]").as_deref(), None);
        let long = "a".repeat(38);
        assert_eq!(
            tantivy_query(&long).as_deref(),
            Some(format!("+\"{long}\"").as_str())
        );
        let too_long = "a".repeat(45);
        assert_eq!(tantivy_query(&too_long).as_deref(), None);
    }

    #[test]
    fn highlight_and_term_matching_work_with_unicode_and_multiword() {
        assert!(matches_all_terms(
            "Meeting with Matthias Feurer about Prüfung",
            "feurer prüf"
        ));
        assert!(!matches_all_terms("Meeting with Matthias", "feurer"));
        assert_eq!(
            highlight_excerpt("This is a feasibility review", "feasib"),
            "This is a <b>feasib</b>ility review"
        );
        assert_eq!(
            highlight_excerpt("PRÜFUNG tomorrow", "prüf"),
            "<b>PRÜF</b>UNG tomorrow"
        );
        assert_eq!(
            highlight_excerpt("Feurer met Matthias <today>", "matthias feurer"),
            "Feurer met <b>Matthias</b> &lt;today&gt;"
        );
    }
}
