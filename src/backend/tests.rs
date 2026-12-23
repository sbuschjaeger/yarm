use super::*;
use futures_util::StreamExt;
use matrix_sdk::{config::SyncSettings, ruma::RoomId};
use std::{
    env,
    process::{Child, Command, Stdio},
};

#[test]
fn recent_history_loads_quiet_rooms_with_old_latest_message() {
    let cutoff = 1_700_000_000_000u64;
    let older = cutoff - 7 * 86_400_000;
    let newer = cutoff + 60_000;
    // A quiet room with only 1 cached message older than 3 days must still paginate backwards.
    assert!(needs_recent_history(1, Some(older), cutoff, 0));
    assert!(needs_recent_history(5, Some(older), cutoff, 1));
    // Once enough messages are loaded AND 3 days are covered (including exactly at the cutoff), stop.
    assert!(!needs_recent_history(
        MIN_INITIAL_MESSAGES,
        Some(older),
        cutoff,
        1
    ));
    assert!(!needs_recent_history(
        MIN_INITIAL_MESSAGES,
        Some(cutoff),
        cutoff,
        1
    ));
    // An active room with many messages inside the last 3 days continues until 3 days are covered.
    assert!(needs_recent_history(50, Some(newer), cutoff, 1));
    // An empty cache needs history.
    assert!(needs_recent_history(0, None, cutoff, 0));
    // Respect the initial page cap to avoid unbounded startup fetches.
    assert!(!needs_recent_history(
        1,
        Some(newer),
        cutoff,
        MAX_INITIAL_HISTORY_PAGES
    ));
}

struct Secondary(Option<Child>);
impl Secondary {
    async fn start(&mut self, server: &str) -> Result<(), Failure> {
        self.0 = Some(
            Command::new("synapse_homeserver")
                .args(["-c", "homeserver.yaml"])
                .current_dir(env::var("MATRIX_TEST_SECOND_DIR")?)
                .stdout(Stdio::null())
                .spawn()?,
        );
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if reqwest::get(format!("{server}/_matrix/client/versions"))
                    .await
                    .is_ok()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await?;
        Ok(())
    }
    fn stop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl Drop for Secondary {
    fn drop(&mut self) {
        self.stop();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the two disposable Synapse homeservers in tests/local_synapse.py"]
async fn independent_servers() -> Result<(), Failure> {
    let primary = crate::session::login(
        format!("http://127.0.0.1:{}", env::var("MATRIX_TEST_PORT")?),
        env::var("MATRIX_TEST_USER")?,
        env::var("MATRIX_TEST_PASSWORD")?,
        false,
        false,
        None,
    )
    .await?;
    let server = format!("http://127.0.0.1:{}", env::var("MATRIX_TEST_SECOND_PORT")?);
    let mut process = Secondary(None);
    process.start(&server).await?;
    let password = uuid::Uuid::new_v4().to_string();
    reqwest::Client::new().post(format!("{server}/_matrix/client/v3/register")).json(&serde_json::json!({"username":"secondary","password":password,"auth":{"type":"m.login.dummy"}})).send().await?.error_for_status()?;
    let secondary = crate::session::login(
        server.clone(),
        "secondary".into(),
        password,
        false,
        false,
        None,
    )
    .await?;
    let (tx, mut rx) = futures_channel::mpsc::channel(16);
    let sync = tokio::spawn(synchronize(secondary.client.clone(), tx));
    async fn connectivity(
        rx: &mut futures_channel::mpsc::Receiver<Update>,
        online: bool,
    ) -> Result<(), Failure> {
        tokio::time::timeout(Duration::from_secs(75), async {
            while let Some(update) = rx.next().await {
                if matches!(update,Update::Connectivity(ref id, value) if id=="@secondary:secondary.test" && value==online) {return Ok(());}
            }
            Err("Sync stopped during outage test".into())
        }).await?
    }
    connectivity(&mut rx, true).await?;
    use matrix_sdk_ui::timeline::RoomExt;
    let retry_room = secondary.client.create_room(Default::default()).await?;
    let timeline = retry_room.timeline().await?;
    process.stop();
    connectivity(&mut rx, false).await?;
    timeline
        .send(
            matrix_sdk::ruma::events::room::message::RoomMessageEventContent::text_plain(
                "Queued through outage",
            )
            .into(),
        )
        .await?;
    let failed = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Some(event) = timeline
                .items()
                .await
                .iter()
                .filter_map(|i| i.as_event())
                .find(|e| {
                    matches!(
                        e.send_state(),
                        Some(matrix_sdk_ui::timeline::EventSendState::SendingFailed { .. })
                    )
                })
                .cloned()
            {
                break event;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .map_err(|_| "Queued message did not enter failed state")?;
    primary.client.sync_once(SyncSettings::default()).await?;
    let room = primary
        .client
        .get_room(&RoomId::parse(env::var("MATRIX_TEST_ROOM")?)?)
        .ok_or("Primary room unavailable")?;
    room.send(
        matrix_sdk::ruma::events::room::message::RoomMessageEventContent::text_plain(
            "Primary account remains online",
        ),
    )
    .await?;
    process.start(&server).await?;
    connectivity(&mut rx, true).await?;
    crate::actions::retry(&retry_room, &failed).await?;
    tokio::time::timeout(Duration::from_secs(45), async {
        loop {
            if timeline
                .items()
                .await
                .iter()
                .filter_map(|i| i.as_event())
                .any(|e| {
                    e.send_state().is_none()
                        && e.event_id().is_some()
                        && e.content()
                            .as_message()
                            .is_some_and(|m| m.body() == "Queued through outage")
                })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .map_err(|_| "Retried message never arrived in sync")?;
    sync.abort();
    secondary.remove().await?;
    primary.remove().await
}
