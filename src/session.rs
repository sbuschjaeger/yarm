use crate::backend::{Failure, Update};
use futures_channel::mpsc::Sender;
use futures_util::SinkExt;
use matrix_sdk::{Client, authentication::matrix::MatrixSession};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
struct Credential {
    #[serde(default)]
    resolved: bool,
    server: String,
    key: String,
    session: SavedSession,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum SavedSession {
    OAuth(Box<matrix_sdk::authentication::oauth::OAuthSession>),
    Matrix(MatrixSession),
}
impl SavedSession {
    fn capture(client: &Client) -> Result<Self, Failure> {
        match client.session() {
            Some(matrix_sdk::AuthSession::Matrix(s)) => Ok(Self::Matrix(s)),
            Some(matrix_sdk::AuthSession::OAuth(s)) => Ok(Self::OAuth(s)),
            _ => Err("Missing session".into()),
        }
    }
    fn auth(self) -> matrix_sdk::AuthSession {
        match self {
            Self::Matrix(s) => matrix_sdk::AuthSession::Matrix(s),
            Self::OAuth(s) => matrix_sdk::AuthSession::OAuth(s),
        }
    }
}

async fn oauth_login(client: &Client) -> Result<(), Failure> {
    use matrix_sdk::{
        authentication::oauth::{
            ClientRegistrationData,
            registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType},
        },
        ruma::serde::Raw,
        utils::{UrlOrQuery, local_server::LocalServerBuilder},
    };
    let homepage=std::env::var("MATRIX_NATIVE_CLIENT_URI").map_err(|_|"Set MATRIX_NATIVE_CLIENT_URI to this deployment’s public client homepage for OAuth registration")?;
    let (redirect, callback) = LocalServerBuilder::new().spawn().await?;
    let mut registered = redirect.clone();
    registered.set_port(None).map_err(|_| "Invalid callback")?;
    let mut metadata = ClientMetadata::new(
        ApplicationType::Native,
        vec![OAuthGrantType::AuthorizationCode {
            redirect_uris: vec![registered],
        }],
        Localized::new(homepage.parse()?, None),
    );
    metadata.client_name = Some(Localized::new(crate::APP_NAME.to_owned(), None));
    let oauth = client.oauth();
    let auth = oauth
        .login(
            redirect,
            None,
            Some(ClientRegistrationData::new(Raw::new(&metadata)?)),
            None,
        )
        .build()
        .await?;
    let launch = gtk::gio::AppInfo::launch_default_for_uri(
        auth.url.as_str(),
        gtk::gio::AppLaunchContext::NONE,
    );
    if let Err(e) = launch {
        oauth.abort_login(&auth.state).await;
        return Err(e.into());
    }
    let query = tokio::time::timeout(std::time::Duration::from_secs(300), async {
        callback.await
    })
    .await;
    match query {
        Ok(Some(q)) => oauth.finish_login(UrlOrQuery::Query(q.0)).await?,
        _ => {
            oauth.abort_login(&auth.state).await;
            return Err("Login callback expired".into());
        }
    }
    Ok(())
}

fn directory() -> PathBuf {
    gtk::glib::user_data_dir().join("matrix-native-dev/accounts")
}

fn secret_store(id: Uuid, credential: &Credential) -> Result<(), Failure> {
    let mut child = Command::new("secret-tool")
        .args([
            "store",
            "--label=YARM Matrix session",
            "application",
            "org.example.MatrixNativeDev",
            "account",
            &id.to_string(),
        ])
        .stdin(Stdio::piped())
        .spawn()?;
    let data = serde_json::to_vec(credential)?;
    child
        .stdin
        .take()
        .ok_or("Secret Service input unavailable")?
        .write_all(&data)?;
    if !child.wait()?.success() {
        return Err("Secret Service could not save the session".into());
    }
    Ok(())
}

fn client_builder() -> matrix_sdk::ClientBuilder {
    Client::builder()
        .with_encryption_settings(matrix_sdk::encryption::EncryptionSettings {
            backup_download_strategy: matrix_sdk::encryption::BackupDownloadStrategy::OneShot,
            ..Default::default()
        })
        .with_threading_support(matrix_sdk::ThreadingSupport::Enabled {
            with_subscriptions: false,
        })
        .with_enable_automatic_back_pagination(true)
        .request_config(matrix_sdk::config::RequestConfig::short_retry())
        .handle_refresh_tokens()
}

fn configure_event_cache(client: &Client) {
    if let Some(cache) = client.event_cache() {
        cache.config_mut().max_concurrent_back_paginations =
            std::num::NonZeroUsize::new(2).unwrap();
    }
}

async fn open(server: &str, path: &Path, key: &str, resolved: bool) -> Result<Client, Failure> {
    let builder = client_builder();
    let builder = if resolved {
        builder.homeserver_url(server)
    } else {
        builder.server_name_or_homeserver_url(server)
    };
    let client = builder
        .search_index_store(
            matrix_sdk::search_index::SearchIndexStoreKind::EncryptedDirectory(
                path.join("search"),
                key.to_owned(),
            ),
        )
        .sqlite_store(path, Some(key))
        .build()
        .await?;
    configure_event_cache(&client);
    Ok(client)
}

#[derive(Clone)]
pub struct Account {
    pub client: Client,
    pub id: Option<Uuid>,
}
impl Account {
    pub fn name(&self) -> String {
        self.client.user_id().unwrap().to_string()
    }
    pub fn flag(&self, name: &str) -> bool {
        self.id
            .is_some_and(|id| directory().join(id.to_string()).join(name).exists())
    }
    pub fn set_flag(&self, name: &str, enabled: bool) -> Result<(), Failure> {
        if let Some(id) = self.id {
            let file = directory().join(id.to_string()).join(name);
            if enabled {
                fs::write(file, [])?;
            } else {
                match fs::remove_file(file) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }
    pub async fn remove(&self) -> Result<(), Failure> {
        self.client.logout().await?;
        self.forget().await
    }
    pub async fn forget(&self) -> Result<(), Failure> {
        if let Some(id) = self.id {
            tokio::task::spawn_blocking(move || -> Result<(), Failure> {
                let ok = Command::new("secret-tool")
                    .args([
                        "clear",
                        "application",
                        "org.example.MatrixNativeDev",
                        "account",
                        &id.to_string(),
                    ])
                    .status()?;
                if !ok.success() {
                    return Err("Could not remove credentials from Secret Service".into());
                }
                fs::remove_dir_all(directory().join(id.to_string()))?;
                Ok(())
            })
            .await??;
        }
        Ok(())
    }
}

pub async fn login(
    server: String,
    user: String,
    password: String,
    persist: bool,
    browser: bool,
    cancel: Option<tokio::sync::oneshot::Receiver<()>>,
) -> Result<Account, Failure> {
    let id = Uuid::new_v4();
    let path = directory().join(id.to_string());
    let key = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    if persist {
        fs::create_dir_all(&path)?;
    }
    let result = async {
        let client = if persist {
            open(&server, &path, &key, false).await?
        } else {
            let client = client_builder()
                .server_name_or_homeserver_url(&server)
                .build()
                .await?;
            configure_event_cache(&client);
            client
        };
        let authenticate = async {
            if browser && client.oauth().server_metadata().await.is_ok() {
                oauth_login(&client).await?;
            } else if browser {
                client
                    .matrix_auth()
                    .login_sso(|url| async move {
                        let status = tokio::task::spawn_blocking(move || {
                            std::process::Command::new("xdg-open").arg(url).status()
                        })
                        .await
                        .map_err(std::io::Error::other)??;
                        if !status.success() {
                            return Err(std::io::Error::other("Browser launch failed").into());
                        }
                        Ok(())
                    })
                    .request_refresh_token()
                    .initial_device_display_name(crate::APP_NAME)
                    .await?;
            } else {
                client
                    .matrix_auth()
                    .login_username(user, &password)
                    .request_refresh_token()
                    .initial_device_display_name(crate::APP_NAME)
                    .await?;
            }
            Ok::<(), Failure>(())
        };
        if let Some(cancel) = cancel {
            tokio::select! {
                result = authenticate => result?,
                _ = cancel => return Err("Sign-in cancelled".into()),
            }
        } else {
            authenticate.await?;
        }
        if !persist {
            return Ok(Account { client, id: None });
        }
        let session = SavedSession::capture(&client)?;
        let server = client.homeserver().to_string();
        let saved = tokio::task::spawn_blocking(move || {
            secret_store(
                id,
                &Credential {
                    resolved: true,
                    server,
                    key,
                    session,
                },
            )
        })
        .await?;
        if let Err(e) = saved {
            let _ = client.logout().await;
            return Err(e);
        }
        callbacks(&client, id)?;
        Ok(Account {
            client,
            id: Some(id),
        })
    }
    .await;
    if persist && result.is_err() {
        let _ = fs::remove_dir_all(path);
    }
    result
}

fn load(id: Uuid) -> Result<Credential, Failure> {
    let result = Command::new("secret-tool")
        .args([
            "lookup",
            "application",
            "org.example.MatrixNativeDev",
            "account",
            &id.to_string(),
        ])
        .output()?;
    if !result.status.success() {
        return Err("Unlock the keyring to restore the saved session".into());
    }
    Ok(serde_json::from_slice(&result.stdout)?)
}
fn callbacks(client: &Client, id: Uuid) -> Result<(), Failure> {
    client.set_session_callbacks(
        Box::new(move |_| {
            Ok(match load(id)?.session {
                SavedSession::OAuth(s) => s.user.tokens,
                SavedSession::Matrix(s) => s.tokens,
            })
        }),
        Box::new(move |client| {
            let mut credential = load(id)?;
            credential.session = SavedSession::capture(&client)?;
            secret_store(id, &credential)
        }),
    )?;
    Ok(())
}
async fn restore(id: Uuid) -> Result<Client, Failure> {
    let credential = tokio::task::spawn_blocking(move || load(id)).await??;
    let client = open(
        &credential.server,
        &directory().join(id.to_string()),
        &credential.key,
        credential.resolved,
    )
    .await?;
    client.restore_session(credential.session.auth()).await?;
    callbacks(&client, id)?;
    Ok(client)
}

pub async fn resume(mut updates: Sender<Update>) {
    let entries = match fs::read_dir(directory()) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            let _ = updates.send(Update::Status(e.to_string())).await;
            return;
        }
    };
    for entry in entries.flatten() {
        let Ok(id) = Uuid::parse_str(&entry.file_name().to_string_lossy()) else {
            continue;
        };
        if entry.path().join("archived").exists() {
            continue;
        }
        let mut updates = updates.clone();
        tokio::spawn(async move {
            match restore(id).await {
                Ok(client) => {
                    let _ = updates
                        .send(Update::Account {
                            account: Account {
                                client,
                                id: Some(id),
                            },
                            restored: true,
                        })
                        .await;
                }
                Err(e) => {
                    let _ = updates.send(Update::Status(e.to_string())).await;
                }
            }
        });
    }
}

pub(super) fn workspace_secret(id: Uuid) -> Result<(PathBuf, String), Failure> {
    Ok((directory().join(id.to_string()), load(id)?.key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::{
        config::SyncSettings,
        ruma::{RoomId, events::room::message::RoomMessageEventContent},
    };
    use matrix_sdk_ui::timeline::RoomExt;
    use std::{env, time::Duration};
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "requires disposable Synapse CAS fixture and loopback browser"]
    async fn browser_sso() -> Result<(), Failure> {
        let server = format!("http://127.0.0.1:{}", env::var("MATRIX_TEST_PORT")?);
        let before = fs::read_dir(directory()).map_or(0, |entries| entries.count());
        let (sender, receiver) = tokio::sync::oneshot::channel();
        sender.send(()).unwrap();
        let cancelled = login(
            server.clone(),
            String::new(),
            String::new(),
            true,
            true,
            Some(receiver),
        )
        .await;
        assert!(matches!(cancelled, Err(e) if e.to_string() == "Sign-in cancelled"));
        assert_eq!(fs::read_dir(directory())?.count(), before);
        let account = tokio::time::timeout(
            Duration::from_secs(35),
            login(server, String::new(), String::new(), false, true, None),
        )
        .await??;
        assert_eq!(account.name(), "@ssofixture:localhost");
        account.client.matrix_auth().refresh_access_token().await?;
        account.remove().await
    }
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "run with tests/local_synapse.py and a disposable Secret Service"]
    async fn encrypted_restart_and_recovery() -> Result<(), Failure> {
        let port = env::var("MATRIX_TEST_PORT")?.parse::<u16>()?;
        let server = format!("http://127.0.0.1:{port}");
        let user = env::var("MATRIX_TEST_USER")?;
        let pass = env::var("MATRIX_TEST_PASSWORD")?;
        let room_id = RoomId::parse(env::var("MATRIX_TEST_ROOM")?)?;
        let first = login(
            server.clone(),
            user.clone(),
            pass.clone(),
            true,
            false,
            None,
        )
        .await?;
        first.client.sync_once(SyncSettings::default()).await?;
        let id = first.id.unwrap();
        let device = first.client.device_id().unwrap().to_owned();
        first.set_flag("notifications-muted", true)?;
        first.set_flag("paused", true)?;
        first.set_flag("archived", true)?;
        let (updates, mut resumed) = futures_channel::mpsc::channel(8);
        resume(updates).await;
        while let Some(update) = futures_util::StreamExt::next(&mut resumed).await {
            assert!(!matches!(update, Update::Account { account, .. } if account.id == Some(id)));
        }
        first.set_flag("archived", false)?;
        drop(first);
        let mut saved = load(id)?;
        let SavedSession::Matrix(before) = &saved.session else {
            panic!("Expected password session")
        };
        assert!(before.tokens.refresh_token.is_some());
        let client = restore(id).await?;
        client.matrix_auth().refresh_access_token().await?;
        let rotated = load(id)?;
        let SavedSession::Matrix(after) = &rotated.session else {
            panic!("Expected password session")
        };
        assert!(after.tokens.access_token != before.tokens.access_token);
        drop(client);
        saved = rotated;
        let original = std::mem::replace(&mut saved.server, "http://127.0.0.1:1".to_owned());
        secret_store(id, &saved)?;
        let offline = tokio::time::timeout(Duration::from_secs(45), restore(id)).await??;
        assert!(offline.get_room(&room_id).is_some());
        let offline = Account {
            client: offline,
            id: Some(id),
        };
        assert!(offline.flag("paused") && offline.flag("notifications-muted"));
        offline.set_flag("paused", false)?;
        drop(offline);
        saved.server = original;
        secret_store(id, &saved)?;
        let first = restore(id).await?;
        assert_eq!(first.device_id(), Some(device.as_ref()));
        first.send_queue().set_enabled(true).await;
        let room = first.get_room(&room_id).ok_or("Missing restored room")?;
        let sync1 = tokio::spawn({
            let client = first.clone();
            async move { client.sync(SyncSettings::default()).await }
        });
        room.enable_encryption().await?;
        first
            .encryption()
            .bootstrap_cross_signing_if_needed(None)
            .await?;
        let recovery = first.encryption().recovery().enable().await?;
        let historical = room
            .send(RoomMessageEventContent::text_plain(
                "Before recovery sign-in",
            ))
            .await?
            .response
            .event_id;
        tokio::time::timeout(Duration::from_secs(60), async {
            first.encryption().backups().wait_for_steady_state().await
        })
        .await??;
        let fresh = login(
            server.clone(),
            user.clone(),
            pass.clone(),
            false,
            false,
            None,
        )
        .await?;
        fresh.client.sync_once(SyncSettings::default()).await?;
        let old_room = fresh
            .client
            .get_room(&room_id)
            .ok_or("Missing historical room")?;
        let old_timeline = old_room.timeline().await?;
        old_timeline.paginate_backwards(40).await?;
        fresh
            .client
            .encryption()
            .recovery()
            .recover(&recovery)
            .await?;
        tokio::time::timeout(Duration::from_secs(45), async {
            loop {
                if old_timeline
                    .items()
                    .await
                    .iter()
                    .filter_map(|i| i.as_event())
                    .any(|e| {
                        e.event_id() == Some(&historical)
                            && e.content()
                                .as_message()
                                .is_some_and(|m| m.body() == "Before recovery sign-in")
                    })
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .map_err(|_| "New device did not decrypt backed-up history")?;
        fresh.remove().await?;
        let second = login(server, user, pass, false, false, None).await?;
        second.client.sync_once(SyncSettings::default()).await?;
        let sync2 = tokio::spawn({
            let client = second.client.clone();
            async move { client.sync(SyncSettings::default()).await }
        });
        tokio::time::timeout(Duration::from_secs(45), async {
            let other = loop {
                let one = first
                    .encryption()
                    .get_device(first.user_id().unwrap(), second.client.device_id().unwrap())
                    .await?;
                let two = second
                    .client
                    .encryption()
                    .get_device(first.user_id().unwrap(), first.device_id().unwrap())
                    .await?;
                if one.is_some()
                    && let Some(other) = two
                {
                    break other;
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            };
            let outgoing = other.request_verification().await?;
            eprintln!("SAS request sent");
            let incoming = loop {
                if let Some(request) = first
                    .encryption()
                    .get_verification_request(first.user_id().unwrap(), outgoing.flow_id())
                    .await
                {
                    break request;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            };
            eprintln!("SAS request received");
            let (left, right) = tokio::try_join!(
                crate::verification::negotiate(outgoing),
                crate::verification::negotiate(incoming)
            )?;
            eprintln!("SAS negotiation ready");
            tokio::try_join!(left.accept(), right.accept())?;
            let numbers = async |sas: &matrix_sdk::encryption::verification::SasVerification| {
                loop {
                    if let Some(d) = sas.decimals() {
                        return d;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            };
            let (a, b) = tokio::join!(numbers(&left), numbers(&right));
            assert_eq!(a, b);
            eprintln!("SAS comparison matched");
            tokio::try_join!(left.confirm(), right.confirm())?;
            while !left.is_done() || !right.is_done() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Ok::<_, Failure>(())
        })
        .await
        .map_err(|_| "SAS device comparison timed out")??;
        second
            .client
            .encryption()
            .recovery()
            .recover(&recovery)
            .await?;
        let peer = second
            .client
            .get_room(&room_id)
            .ok_or("Missing room on second device")?;
        let timeline = peer.timeline().await?;
        let marker = format!("encrypted roundtrip {}", Uuid::new_v4());
        let event = room
            .send(RoomMessageEventContent::text_plain(&marker))
            .await?
            .response
            .event_id;
        tokio::time::timeout(Duration::from_secs(45), async {
            loop {
                if timeline
                    .items()
                    .await
                    .iter()
                    .filter_map(|i| i.as_event())
                    .any(|e| {
                        e.event_id() == Some(&event)
                            && e.content().as_message().is_some_and(|m| m.body() == marker)
                    })
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        })
        .await?;
        // Check the wire event as well as decrypted content on the independent client.
        assert!(
            timeline
                .items()
                .await
                .iter()
                .filter_map(|i| i.as_event())
                .any(|e| e.event_id() == Some(&event) && e.encryption_info().is_some())
        );
        let payload = b"Disposable encrypted media fixture";
        room.send_attachment(
            "interop.bin",
            &mime::APPLICATION_OCTET_STREAM,
            payload.to_vec(),
            Default::default(),
        )
        .await?;
        let source = tokio::time::timeout(Duration::from_secs(30), async {
            use matrix_sdk::ruma::events::room::message::MessageType;
            loop {
                for item in timeline.items().await.iter() {
                    if let Some(MessageType::File(file)) = item
                        .as_event()
                        .and_then(|event| event.content().as_message())
                        .map(|msg| msg.msgtype())
                        && file.body == "interop.bin"
                    {
                        return file.source.clone();
                    }
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        })
        .await?;
        assert!(matches!(
            source,
            matrix_sdk::ruma::events::room::MediaSource::Encrypted(_)
        ));
        let request = matrix_sdk::media::MediaRequestParameters {
            source,
            format: matrix_sdk::media::MediaFormat::File,
        };
        assert_eq!(
            crate::media::download(&second.client, &request).await?,
            payload
        );
        let large = second
            .client
            .media()
            .upload(
                &mime::APPLICATION_OCTET_STREAM,
                vec![0; 32 * 1024 * 1024 + 1],
                None,
            )
            .await?;
        let large_request = matrix_sdk::media::MediaRequestParameters {
            source: matrix_sdk::ruma::events::room::MediaSource::Plain(large.content_uri),
            format: matrix_sdk::media::MediaFormat::File,
        };
        let rejected = crate::media::download(&second.client, &large_request)
            .await
            .unwrap_err();
        assert_eq!(rejected.to_string(), "Download exceeds 32 MiB");
        async fn indexed(
            client: &Client,
            word: &str,
            id: &matrix_sdk::ruma::EventId,
            expected: bool,
        ) -> Result<(), Failure> {
            use futures_util::StreamExt;
            tokio::time::timeout(Duration::from_secs(15), async {
                loop {
                    let mut pages =
                        Box::pin(client.search_messages(word.to_owned()).build_events());
                    let mut found = false;
                    while let Some(page) = pages.next().await {
                        if page?
                            .iter()
                            .filter_map(|(_, event)| crate::search::result_message(event))
                            .any(|(hit, _)| hit == id)
                        {
                            found = true;
                            break;
                        }
                    }
                    if found == expected {
                        return Ok::<_, Failure>(());
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            })
            .await
            .map_err(|_| format!("search term {word}: expected match={expected}"))??;
            Ok(())
        }
        indexed(&first, "roundtrip", &event, true).await?;
        indexed(
            &first,
            &crate::search::tantivy_query("encryp: roundtr").unwrap(),
            &event,
            true,
        )
        .await?;
        indexed(
            &first,
            &crate::search::tantivy_query("roundtr missingword").unwrap(),
            &event,
            false,
        )
        .await?;
        let local = room.timeline().await?;
        use matrix_sdk::{
            room::edit::EditedContent,
            ruma::events::room::message::RoomMessageEventContentWithoutRelation,
        };
        let item = local
            .items()
            .await
            .iter()
            .filter_map(|i| i.as_event())
            .find(|e| e.event_id() == Some(&event))
            .ok_or("Original missing for edit")?
            .identifier();
        local
            .edit(
                &item,
                EditedContent::RoomMessage(RoomMessageEventContentWithoutRelation::text_plain(
                    "replacementfixture",
                )),
            )
            .await?;
        indexed(&first, "replacementfixture", &event, true).await?;
        indexed(&first, "roundtrip", &event, false).await?;
        room.redact(&event, None, None).await?;
        indexed(&first, "replacementfixture", &event, false).await?;
        fn scan(path: &Path, marker: &[u8]) -> Result<(), Failure> {
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    scan(&entry.path(), marker)?;
                } else {
                    let bytes = fs::read(entry.path())?;
                    assert!(
                        !bytes.windows(marker.len()).any(|v| v == marker),
                        "plaintext search marker"
                    );
                }
            }
            Ok(())
        }
        scan(&directory().join(id.to_string()), marker.as_bytes())?;
        sync1.abort();
        sync2.abort();
        second.remove().await?;
        Account {
            client: first,
            id: Some(id),
        }
        .remove()
        .await?;
        assert!(!directory().join(id.to_string()).exists());
        Ok(())
    }
}
