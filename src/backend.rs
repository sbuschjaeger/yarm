use futures_channel::mpsc::Sender;
use futures_util::{SinkExt, StreamExt};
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
    TimelineError(u64, String),
    Status(String),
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

pub async fn synchronize(client: Client, mut output: Sender<Update>) {
    client.send_queue().set_enabled(true).await;
    let account = client.user_id().unwrap().to_string();
    if let Some(version) = client
        .available_sliding_sync_versions()
        .await
        .into_iter()
        .next()
    {
        client.set_sliding_sync_version(version);
        match matrix_sdk_ui::sync_service::SyncService::builder(client.clone())
            .with_offline_mode()
            .build()
            .await
        {
            Ok(service) => {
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
                let mut room_changes = client.room_info_notable_update_receiver();
                let (_, entries) = client.rooms_stream();
                futures_util::pin_mut!(entries);
                let mut health = service.state();
                service.start().await;
                loop {
                    if output
                        .send(Update::Rooms(account.clone(), client.joined_rooms()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                    tokio::select! {
                        change=room_changes.recv()=>{if matches!(change,Err(tokio::sync::broadcast::error::RecvError::Closed)){return;}},
                        value=entries.next()=>{if value.is_none(){return;}},
                        state=health.next()=>{match state{
                            Some(matrix_sdk_ui::sync_service::State::Offline)=>{let _=output.send(Update::Connectivity(account.clone(),false)).await;},
                            Some(matrix_sdk_ui::sync_service::State::Running)=>{let _=output.send(Update::Connectivity(account.clone(),true)).await;},
                            Some(matrix_sdk_ui::sync_service::State::Error(e))=>{let _=output.send(Update::Connectivity(account.clone(),false)).await;let _=output.send(Update::Status(format!("{account}: {e}"))).await;tokio::time::sleep(Duration::from_secs(3)).await;service.start().await;},
                            None=>return,_=>{}
                        }}
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    while room_changes.try_recv().is_ok() {}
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
    let mut settings = SyncSettings::default();
    let mut signatures = std::collections::BTreeMap::new();
    let mut initialized = false;
    let mut online = None;
    loop {
        match client.sync_once(settings.clone()).await {
            Ok(batch) => {
                if online.replace(true) != Some(true) {
                    let _ = output
                        .send(Update::Connectivity(account.clone(), true))
                        .await;
                }
                settings = settings.token(batch.next_batch);
                let full = !initialized || !batch.account_data.is_empty();
                let mut changed = !initialized;
                let signature = |r: &Room| {
                    (
                        r.state(),
                        room_name(r),
                        r.num_unread_messages(),
                        r.num_unread_mentions(),
                        r.recency_stamp(),
                        r.is_marked_unread(),
                        r.cached_user_defined_notification_mode(),
                    )
                };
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
                if online.replace(false) != Some(false) {
                    let _ = output
                        .send(Update::Connectivity(account.clone(), false))
                        .await;
                }
                if output
                    .send(Update::Status(format!("{account}: {error}")))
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
    if !thread {
        use matrix_sdk::ruma::events::receipt::{ReceiptThread, ReceiptType};
        let count = room.num_unread_messages();
        let mut newest = None;
        if count > 0 || room.is_marked_unread() {
            for kind in [ReceiptType::ReadPrivate, ReceiptType::Read] {
                for scope in [ReceiptThread::Main, ReceiptThread::Unthreaded] {
                    if let Ok(Some((id, r))) = room
                        .load_user_receipt(kind.clone(), &scope, room.client().user_id().unwrap())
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
    }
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
    let needs_history = live
        && !timeline.items().await.iter().any(|i| {
            i.as_event().is_some_and(|e| {
                e.content().as_message().is_some() || e.content().is_unable_to_decrypt()
            })
        });
    watch_timeline(timeline, generation, thread || needs_history, output).await;
}

pub async fn watch_timeline(
    timeline: Arc<Timeline>,
    generation: u64,
    fetch_history: bool,
    mut output: Sender<Update>,
) {
    let (mut items, stream) = timeline.subscribe().await;
    futures_util::pin_mut!(stream);
    let mut fetched = std::collections::HashSet::new();
    let mut fetches = tokio::task::JoinSet::new();
    if fetch_history {
        let t = timeline.clone();
        let mut out = output.clone();
        fetches.spawn(async move {
            if let Err(e) = t.paginate_backwards(40).await {
                let _ = out
                    .send(Update::TimelineError(generation, e.to_string()))
                    .await;
            }
        });
    }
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
        let next = tokio::select! {
            changes=stream.next()=>changes,
            _=fetches.join_next(), if !fetches.is_empty()=>continue,
        };
        let Some(changes) = next else {
            break;
        };
        for change in changes {
            change.apply(&mut items);
        }
    }
}

#[cfg(test)]
mod tests;
