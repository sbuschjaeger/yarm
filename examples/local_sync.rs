//! One-shot conventional sync against a disposable local homeserver.
use matrix_sdk::{Client, config::SyncSettings, ruma::OwnedEventId};
use matrix_sdk_ui::timeline::{RoomExt, TimelineEventFocusThreadMode, TimelineFocus};
use std::{env, error::Error};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let port: u16 = env::var("MATRIX_TEST_PORT")?.parse()?;
    let client = Client::builder()
        .homeserver_url(format!("http://127.0.0.1:{port}"))
        .build()
        .await?;
    client
        .matrix_auth()
        .login_username(
            env::var("MATRIX_TEST_USER")?,
            &env::var("MATRIX_TEST_PASSWORD")?,
        )
        .initial_device_display_name("Local feasibility test")
        .await?;
    let result = inspect(&client).await;
    client.matrix_auth().logout().await?;
    result
}

async fn inspect(client: &Client) -> Result<(), Box<dyn Error>> {
    use futures_util::StreamExt;
    client.sync_once(SyncSettings::default()).await?;
    println!("Joined rooms: {}", client.joined_rooms().len());
    if let Ok(query) = env::var("MATRIX_TEST_QUERY") {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let mut pages = Box::pin(client.search_messages(query.clone()).build());
            let page = pages.next().await.transpose()?.unwrap_or_default();
            if !page.is_empty() {
                println!("First search page: {} matches", page.len());
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("Expected fixture message was not indexed within 10 seconds".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
    }
    if let Ok(room_id) = env::var("MATRIX_TEST_ROOM") {
        let room = client
            .get_room(&matrix_sdk::ruma::RoomId::parse(room_id)?)
            .ok_or("Room unavailable")?;
        let target: OwnedEventId = env::var("MATRIX_TEST_EVENT")?.try_into()?;
        let timeline = room
            .timeline_builder()
            .with_focus(TimelineFocus::Event {
                target: target.clone(),
                num_context_events: 10,
                thread_mode: TimelineEventFocusThreadMode::Automatic {
                    hide_threaded_events: false,
                },
            })
            .build()
            .await?;
        let items = timeline.items().await;
        if !items
            .iter()
            .filter_map(|item| item.as_event())
            .any(|item| item.event_id() == Some(&target))
        {
            return Err("Focused timeline did not contain the requested event".into());
        }
        println!("Found requested event in focused timeline");
    }
    Ok(())
}
