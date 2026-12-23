use futures_channel::mpsc::Sender;
use futures_util::{FutureExt, SinkExt, StreamExt};
use matrix_sdk::{Client, Room, config::SyncSettings, ruma::OwnedEventId};
use matrix_sdk_ui::timeline::{RoomExt, Timeline};
use std::{error::Error, sync::Arc, time::Duration};

pub type Failure = Box<dyn Error + Send + Sync>;
pub enum Update {
    Connectivity(String, bool),
    ReadBoundary(u64, Option<OwnedEventId>, u64),
    Account {
        account: crate::session::Account,
        restored: bool,
    },
    Verification(matrix_sdk::encryption::verification::VerificationRequest),
    Removed(String),
    Paused(String, bool),
    Notification(
        String,
        matrix_sdk::ruma::OwnedRoomId,
        OwnedEventId,
        Option<String>,
    ),
    Activity(String, Vec<(matrix_sdk::ruma::OwnedRoomId, u64)>),
    Rooms(String, Vec<Room>),
    Sliding(
        String,
        Arc<matrix_sdk_ui::room_list_service::RoomListService>,
    ),
    Timeline(
        u64,
        Arc<Timeline>,
        Vec<Arc<matrix_sdk_ui::timeline::TimelineItem>>,
    ),
    TimelineStart(u64, bool),
    TimelineError(u64, String),
    Status(String),
    Log(yarm::verify::LogLevel, String),
}

pub async fn attach_notifications(client: Client, output: Sender<Update>) {
    use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent;
    let start = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    client
        .register_notification_handler(move |notification, room, client| {
            let mut output = output.clone();
            async move {
                if !notification.actions.iter().any(|a| a.should_notify()) {
                    return;
                }
                let RawAnySyncOrStrippedTimelineEvent::Sync(raw) = notification.event else {
                    return;
                };
                let Ok(Some(ts)) = raw.get_field::<u64>("origin_server_ts") else {
                    return;
                };
                if u128::from(ts) < start {
                    return;
                }
                let Ok(Some(id)) = raw.get_field::<OwnedEventId>("event_id") else {
                    return;
                };
                let body = raw
                    .get_field::<serde_json::Value>("content")
                    .ok()
                    .flatten()
                    .and_then(|c| c.get("body")?.as_str().map(str::to_owned));
                let _ = output
                    .send(Update::Notification(
                        client.user_id().unwrap().to_string(),
                        room.room_id().to_owned(),
                        id,
                        body,
                    ))
                    .await;
            }
        })
        .await;
}

fn activity_times(
    rooms: &matrix_sdk::sync::RoomUpdates,
) -> Vec<(matrix_sdk::ruma::OwnedRoomId, u64)> {
    rooms
        .joined
        .iter()
        .filter_map(|(id, update)| {
            let latest = update.timeline.events.iter().rev().find(|e| {
                matches!(
                    e.raw()
                        .get_field::<String>("type")
                        .ok()
                        .flatten()
                        .as_deref(),
                    Some("m.room.message" | "m.room.encrypted" | "m.sticker")
                )
            })?;
            Some((id.clone(), u64::from(latest.timestamp()?.get())))
        })
        .collect()
}

pub async fn synchronize(client: Client, mut output: Sender<Update>) {
    client.send_queue().set_enabled(true).await;
    let account = client.user_id().unwrap().to_string();
    let _ = output
        .send(Update::Log(
            yarm::verify::LogLevel::Info,
            format!("{account}: starting synchronization"),
        ))
        .await;
    let mut signatures = std::collections::BTreeMap::new();
    let signature = |r: &Room| {
        (
            r.state(),
            room_name(r),
            r.num_unread_messages(),
            r.num_unread_mentions(),
            r.recency_stamp(),
            r.latest_event_timestamp(),
            r.num_unread_notifications(),
            r.is_marked_unread(),
            r.cached_user_defined_notification_mode(),
            r.avatar_url(),
        )
    };
    if let Some(version) = client
        .available_sliding_sync_versions()
        .await
        .into_iter()
        .next()
    {
        client.set_sliding_sync_version(version);
        match matrix_sdk_ui::sync_service::SyncService::builder(client.clone())
            .build()
            .await
        {
            Ok(service) => {
                let _ = output
                    .send(Update::Log(
                        yarm::verify::LogLevel::Info,
                        format!("{account}: using sliding sync"),
                    ))
                    .await;
                let _ = output
                    .send(Update::Sliding(
                        account.clone(),
                        service.room_list_service(),
                    ))
                    .await;
                let service = Arc::new(service);
                struct Running(Arc<matrix_sdk_ui::sync_service::SyncService>);
                impl Drop for Running {
                    fn drop(&mut self) {
                        let service = self.0.clone();
                        tokio::spawn(async move {
                            service.stop().await;
                        });
                    }
                }
                let _guard = Running(service.clone());
                let mut updates = client.subscribe_to_all_room_updates();
                let mut room_changes = client.room_info_notable_update_receiver();
                let (_, entries) = client.rooms_stream();
                futures_util::pin_mut!(entries);
                let mut health = service.state();
                // A server can answer /versions while rejecting authenticated sync.
                // Back off failed syncs and restore the online indicator only after a sync.
                let mut online = None;
                let mut room_sync = service.room_list_service().state();
                let mut retry = Duration::from_secs(3);
                let mut started = tokio::time::Instant::now();
                service.start().await;
                let mut full = true;
                let mut changed_ids =
                    std::collections::BTreeSet::<matrix_sdk::ruma::OwnedRoomId>::new();
                loop {
                    let changed = if full {
                        let next = client
                            .rooms()
                            .into_iter()
                            .filter(|r| {
                                matches!(
                                    r.state(),
                                    matrix_sdk::RoomState::Joined | matrix_sdk::RoomState::Invited
                                )
                            })
                            .map(|r| (r.room_id().to_owned(), signature(&r)))
                            .collect();
                        let changed = signatures != next;
                        signatures = next;
                        changed
                    } else {
                        let mut changed = false;
                        for id in &changed_ids {
                            if let Some(r) = client.get_room(id)
                                && matches!(
                                    r.state(),
                                    matrix_sdk::RoomState::Joined | matrix_sdk::RoomState::Invited
                                )
                            {
                                let next = signature(&r);
                                if signatures.get(id) != Some(&next) {
                                    signatures.insert(id.clone(), next);
                                    changed = true;
                                }
                            } else {
                                changed |= signatures.remove(id).is_some();
                            }
                        }
                        changed
                    };
                    if changed
                        && output
                            .send(Update::Rooms(account.clone(), client.joined_rooms()))
                            .await
                            .is_err()
                    {
                        return;
                    }
                    full = false;
                    changed_ids.clear();
                    tokio::select! {
                        update=updates.recv()=>match update {
                            Ok(batch)=>{
                                let times=activity_times(&batch);
                                if !times.is_empty() && output.send(Update::Activity(account.clone(),times)).await.is_err(){return;}
                                changed_ids.extend(batch.iter_all_room_ids().cloned());
                            },
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>full=true,
                            Err(tokio::sync::broadcast::error::RecvError::Closed)=>return,
                        },
                        change=room_changes.recv()=>match change {
                            Ok(change)=>{ changed_ids.insert(change.room_id); },
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>full=true,
                            Err(tokio::sync::broadcast::error::RecvError::Closed)=>return,
                        },
                        value=entries.next()=>{if value.is_none(){return;} full=true;},
                        state = room_sync.next() => {
                            use matrix_sdk_ui::room_list_service::State;
                            let Some(state) = state else { return };
                            if matches!(state, State::SettingUp | State::Running)
                                && matches!(health.get(), matrix_sdk_ui::sync_service::State::Running)
                                && online.replace(true) != Some(true) {
                                let _ = output.send(Update::Connectivity(account.clone(), true)).await;
                            }
                            continue;
                        }
                        state = health.next() => {
                            use matrix_sdk_ui::sync_service::State;
                            match state {
                                Some(State::Error(error)) => {
                                    if started.elapsed() >= Duration::from_secs(60) {
                                        retry = Duration::from_secs(3);
                                    }
                                    let detail = yarm::verify::format_error_chain(&error);
                                    let _ = output
                                        .send(Update::Log(
                                            yarm::verify::LogLevel::Error,
                                            format!(
                                                "{account}: sync error ({detail}); retrying in {}s",
                                                retry.as_secs()
                                            ),
                                        ))
                                        .await;
                                    if online.replace(false) != Some(false) {
                                        let _ = output.send(Update::Connectivity(account.clone(), false)).await;
                                        let _ = output.send(Update::Status(format!("{account}: {detail}"))).await;
                                    }
                                    tokio::time::sleep(retry).await;
                                    retry = (retry * 2).min(Duration::from_secs(60));
                                    started = tokio::time::Instant::now();
                                    service.start().await;
                                }
                                None => return,
                                _ => {}
                            }
                            continue;
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    loop {
                        match room_changes.try_recv() {
                            Ok(change) => {
                                changed_ids.insert(change.room_id);
                            }
                            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {
                                full = true
                            }
                            Err(_) => break,
                        }
                    }
                }
            }
            Err(e) => {
                let _ = output
                    .send(Update::Status(format!(
                        "{account}: sliding sync unavailable ({e}); using conventional sync"
                    )))
                    .await;
            }
        }
    }
    let _ = output
        .send(Update::Log(
            yarm::verify::LogLevel::Info,
            format!("{account}: using conventional sync"),
        ))
        .await;
    let batches = client.sync_stream(SyncSettings::default()).await;
    futures_util::pin_mut!(batches);
    let mut initialized = false;
    let mut online = None;
    while let Some(batch) = batches.next().await {
        match batch {
            Ok(batch) => {
                if online.replace(true) != Some(true) {
                    let _ = output
                        .send(Update::Connectivity(account.clone(), true))
                        .await;
                }
                let full = !initialized || !batch.account_data.is_empty();
                let activity = activity_times(&batch.rooms);
                let mut changed = !initialized;
                if !activity.is_empty()
                    && output
                        .send(Update::Activity(account.clone(), activity))
                        .await
                        .is_err()
                {
                    return;
                }

                let mut compare = |r: Room| {
                    let value = signature(&r);
                    if signatures.get(r.room_id()) != Some(&value) {
                        changed = true;
                        signatures.insert(r.room_id().to_owned(), value);
                    }
                };
                if full {
                    for r in client
                        .joined_rooms()
                        .into_iter()
                        .chain(client.invited_rooms())
                    {
                        compare(r);
                    }
                }
                for id in batch.rooms.iter_all_room_ids() {
                    if let Some(r) = client.get_room(id) {
                        compare(r);
                    }
                }
                initialized = true;
                if changed {
                    let rooms = client.joined_rooms();
                    if output
                        .send(Update::Rooms(account.clone(), rooms))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
            Err(error) => {
                let detail = yarm::verify::format_error_chain(&error);
                let _ = output
                    .send(Update::Log(
                        yarm::verify::LogLevel::Error,
                        format!("{account}: sync error ({detail}); retrying in 5s"),
                    ))
                    .await;
                if online.replace(false) != Some(false) {
                    let _ = output
                        .send(Update::Connectivity(account.clone(), false))
                        .await;
                }
                if output
                    .send(Update::Status(format!("{account}: {detail}")))
                    .await
                    .is_err()
                {
                    return;
                }
                initialized = false;
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

pub fn room_name(room: &Room) -> String {
    room.cached_display_name()
        .map(|name| name.to_string())
        .or_else(|| room.name())
        .unwrap_or_else(|| room.room_id().to_string())
}

#[derive(Clone)]
pub enum Focus {
    Event(OwnedEventId),
    Thread(OwnedEventId),
}

pub async fn watch(room: Room, generation: u64, target: Option<Focus>, mut output: Sender<Update>) {
    use matrix_sdk_ui::timeline::{TimelineEventFocusThreadMode, TimelineFocus};
    let thread = matches!(target, Some(Focus::Thread(_)));
    let read_boundary = (!thread).then(|| {
        let room = room.clone();
        let mut output = output.clone();
        tokio::spawn(async move {
            use matrix_sdk::ruma::events::receipt::{ReceiptThread, ReceiptType};
            let count = room.num_unread_messages();
            let mut newest = None;
            if count > 0 || room.is_marked_unread() {
                for kind in [ReceiptType::ReadPrivate, ReceiptType::Read] {
                    for scope in [ReceiptThread::Main, ReceiptThread::Unthreaded] {
                        if let Ok(Some((id, r))) = room
                            .load_user_receipt(
                                kind.clone(),
                                &scope,
                                room.client().user_id().unwrap(),
                            )
                            .await
                            && newest.as_ref().is_none_or(|(ts, _)| r.ts > *ts)
                        {
                            newest = Some((r.ts, id));
                        }
                    }
                }
            }
            let _ = output
                .send(Update::ReadBoundary(
                    generation,
                    newest.map(|(_, id)| id),
                    count,
                ))
                .await;
        })
    });
    struct AbortTask(Option<tokio::task::JoinHandle<()>>);
    impl Drop for AbortTask {
        fn drop(&mut self) {
            if let Some(handle) = self.0.take() {
                handle.abort();
            }
        }
    }
    let _read_boundary_guard = AbortTask(read_boundary);
    let live = target.is_none();
    let builder = room.timeline_builder();
    let builder = match target {
        Some(Focus::Thread(thread_id)) => builder.with_focus(TimelineFocus::Thread { thread_id }),
        Some(Focus::Event(target)) => builder.with_focus(TimelineFocus::Event {
            target,
            num_context_events: 12,
            thread_mode: TimelineEventFocusThreadMode::Automatic {
                hide_threaded_events: false,
            },
        }),
        None => builder,
    };
    let timeline = match builder.build().await {
        Ok(t) => Arc::new(t),
        Err(e) => {
            let _ = output
                .send(Update::TimelineError(generation, e.to_string()))
                .await;
            return;
        }
    };
    let history = if live {
        History::Recent
    } else if thread {
        History::Page
    } else {
        History::None
    };
    watch_timeline(timeline, generation, history, output).await;
}

pub enum History {
    None,
    Page,
    Recent,
}

pub(crate) use yarm::verify::needs_recent_history;
#[cfg(test)]
use yarm::verify::{MAX_INITIAL_HISTORY_PAGES, MIN_INITIAL_MESSAGES};
const INITIAL_BACKFILL_BATCH: u16 = 30;
const MANUAL_OLDER_TARGET_EVENTS: usize = 15;
const MANUAL_OLDER_MAX_PAGES: usize = 5;

pub async fn paginate_older(timeline: &Timeline) -> Result<bool, matrix_sdk_ui::timeline::Error> {
    let (mut items, stream) = timeline.subscribe().await;
    futures_util::pin_mut!(stream);
    let before = items.iter().filter(|i| i.as_event().is_some()).count();
    for _ in 0..MANUAL_OLDER_MAX_PAGES {
        if timeline.paginate_backwards(50).await? {
            return Ok(true);
        }
        if let Ok(Some(changes)) =
            tokio::time::timeout(Duration::from_millis(200), stream.next()).await
        {
            for change in changes {
                change.apply(&mut items);
            }
            while let Some(Some(more)) = stream.next().now_or_never() {
                for change in more {
                    change.apply(&mut items);
                }
            }
        }
        let now = items.iter().filter(|i| i.as_event().is_some()).count();
        if now.saturating_sub(before) >= MANUAL_OLDER_TARGET_EVENTS {
            return Ok(false);
        }
    }
    Ok(false)
}

pub async fn watch_timeline(
    timeline: Arc<Timeline>,
    generation: u64,
    history: History,
    mut output: Sender<Update>,
) {
    let (mut items, stream) = timeline.subscribe().await;
    futures_util::pin_mut!(stream);
    // Publish initial cached events to the UI before spawning background history work.
    let initial_lines: Vec<_> = items
        .iter()
        .filter(|item| item.as_event().is_some())
        .cloned()
        .collect();
    if output
        .send(Update::Timeline(
            generation,
            timeline.clone(),
            initial_lines,
        ))
        .await
        .is_err()
    {
        return;
    }
    let mut fetched = std::collections::HashSet::new();
    let mut fetches = tokio::task::JoinSet::new();
    if !matches!(history, History::None) {
        let t = timeline.clone();
        let mut out = output.clone();
        fetches.spawn(async move {
            let cutoff = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .saturating_sub(Duration::from_secs(3 * 86400))
                .as_millis() as u64;
            let (mut hist_items, hist_stream) = t.subscribe().await;
            futures_util::pin_mut!(hist_stream);
            let mut pages = 0usize;
            loop {
                if matches!(history, History::Recent) {
                    let mut visible_messages = 0usize;
                    let mut oldest_ts_ms = None::<u64>;
                    for e in hist_items.iter().filter_map(|i| i.as_event()) {
                        if e.content().as_message().is_some() || e.content().is_unable_to_decrypt()
                        {
                            visible_messages += 1;
                            let ts = u64::from(e.timestamp().get());
                            oldest_ts_ms = Some(oldest_ts_ms.map_or(ts, |old| old.min(ts)));
                        }
                    }
                    if !needs_recent_history(visible_messages, oldest_ts_ms, cutoff, pages) {
                        break;
                    }
                }
                match t.paginate_backwards(INITIAL_BACKFILL_BATCH).await {
                    Ok(false) if matches!(history, History::Recent) => {
                        pages += 1;
                        if let Ok(Some(changes)) =
                            tokio::time::timeout(Duration::from_millis(200), hist_stream.next())
                                .await
                        {
                            for change in changes {
                                change.apply(&mut hist_items);
                            }
                            while let Some(Some(more)) = hist_stream.next().now_or_never() {
                                for change in more {
                                    change.apply(&mut hist_items);
                                }
                            }
                        }
                    }
                    Ok(reached_start) => {
                        if reached_start {
                            let _ = out.send(Update::TimelineStart(generation, true)).await;
                        }
                        break;
                    }
                    Err(e) => {
                        let _ = out
                            .send(Update::TimelineError(generation, e.to_string()))
                            .await;
                        break;
                    }
                }
            }
        });
    }
    let mut dirty = false;
    loop {
        for event in items.iter().rev().filter_map(|i| i.as_event()) {
            if fetches.len() >= 3 {
                break;
            }
            if let Some(id) = event.event_id()
                && event.content().in_reply_to().is_some_and(|r| {
                    matches!(
                        r.event,
                        matrix_sdk_ui::timeline::TimelineDetails::Unavailable
                    )
                })
                && fetched.insert(id.to_owned())
            {
                let timeline = timeline.clone();
                let id = id.to_owned();
                fetches.spawn(async move {
                    let _ = timeline.fetch_details_for_event(&id).await;
                });
            }
        }
        if dirty {
            let lines = items
                .iter()
                .filter(|item| item.as_event().is_some())
                .cloned()
                .collect();
            if output
                .send(Update::Timeline(generation, timeline.clone(), lines))
                .await
                .is_err()
            {
                break;
            }
            dirty = false;
        }
        let next = tokio::select! {
            changes=stream.next()=>changes,
            _=fetches.join_next(), if !fetches.is_empty()=>continue,
        };
        let Some(changes) = next else {
            break;
        };
        if !changes.is_empty() {
            for change in changes {
                change.apply(&mut items);
            }
            dirty = true;
        }
    }
}

#[cfg(test)]
mod tests;
