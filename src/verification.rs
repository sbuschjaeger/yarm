use crate::backend::{Failure, Update};
use futures_channel::mpsc::Sender;
use futures_util::{SinkExt, StreamExt};
use gtk::glib;
use matrix_sdk::{
    Client,
    encryption::verification::{SasState, VerificationRequest, VerificationRequestState},
    ruma::events::key::verification::request::ToDeviceKeyVerificationRequestEvent,
};
use std::sync::Arc;
use tokio::runtime::Runtime;

pub fn listen(client: &Client, tx: Sender<Update>) {
    client.add_event_handler(
        move |event: ToDeviceKeyVerificationRequestEvent, client: Client| {
            let mut tx = tx.clone();
            async move {
                if client.user_id() != Some(&event.sender) {
                    return;
                }
                if let Some(req) = client
                    .encryption()
                    .get_verification_request(&event.sender, &event.content.transaction_id)
                    .await
                {
                    let _ = tx.send(Update::Verification(req)).await;
                }
            }
        },
    );
}

pub async fn negotiate(
    req: VerificationRequest,
) -> Result<matrix_sdk::encryption::verification::SasVerification, Failure> {
    let mut updates = req.changes();
    if !req.we_started() {
        req.accept().await?;
    }
    let sas = loop {
        match updates.next().await.ok_or("Verification request ended")? {
            VerificationRequestState::Ready { .. } if req.we_started() => {
                if let Some(sas) = req.start_sas().await? {
                    break sas;
                }
            }
            VerificationRequestState::Transitioned { verification, .. } => {
                break verification
                    .sas()
                    .ok_or("Unsupported verification method")?;
            }
            VerificationRequestState::Cancelled(_) => {
                return Err("Verification cancelled".into());
            }
            _ => {}
        }
    };
    Ok(sas)
}

pub fn show(
    window: &gtk::ApplicationWindow,
    req: VerificationRequest,
    runtime: Arc<Runtime>,
    status: &gtk::Label,
) {
    glib::spawn_future_local(glib::clone!(
        #[strong]
        window,
        #[strong]
        status,
        async move {
            if !req.we_started() {
                let prompt = gtk::AlertDialog::builder()
                    .message(format!(
                        "Verify another device for {}?",
                        req.other_user_id()
                    ))
                    .buttons(["Cancel", "Verify"])
                    .cancel_button(0)
                    .default_button(0)
                    .build();
                if prompt.choose_future(Some(&window)).await != Ok(1) {
                    runtime.spawn(async move { req.cancel().await });
                    return;
                }
            }
            let (comparison, receive) = tokio::sync::oneshot::channel();
            let (answer, result) = tokio::sync::oneshot::channel();
            status.set_text("Waiting for the other device…");
            let task = runtime.spawn(async move {
                let sas = negotiate(req).await?;
                let mut states = sas.changes();
                sas.accept().await?;
                let mut compare = Some((comparison, result));
                while let Some(state) = states.next().await {
                    match state {
                        SasState::KeysExchanged {
                            decimals: (a, b, c),
                            ..
                        } => {
                            if let Some((send, answer)) = compare.take() {
                                let _ = send.send(format!(
                                    "{} · {}\n{a}   {b}   {c}",
                                    sas.other_user_id(),
                                    sas.other_device().device_id()
                                ));
                                if answer.await.unwrap_or(false) {
                                    sas.confirm().await?;
                                } else {
                                    sas.mismatch().await?;
                                }
                            }
                        }
                        SasState::Done { .. } => return Ok::<(), Failure>(()),
                        SasState::Cancelled(_) => return Err("Verification cancelled".into()),
                        _ => {}
                    }
                }
                Err("Verification ended".into())
            });
            if let Ok(codes) = receive.await {
                let prompt = gtk::AlertDialog::builder()
                    .message("Do all three numbers match on both devices?")
                    .detail(codes)
                    .buttons(["Mismatch or cancel", "They match"])
                    .cancel_button(0)
                    .default_button(0)
                    .build();
                let _ = answer.send(prompt.choose_future(Some(&window)).await == Ok(1));
            }
            match task.await {
                Ok(Ok(())) => status.set_text("Device verified"),
                Ok(Err(e)) => status.set_text(&e.to_string()),
                Err(e) => status.set_text(&e.to_string()),
            }
        }
    ));
}
