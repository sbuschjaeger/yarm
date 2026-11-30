use crate::{
    State,
    backend::{self, Update},
};
use futures_channel::mpsc::Sender;
use futures_util::SinkExt;
use gtk::{glib, prelude::*};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use tokio::runtime::Runtime;

pub(super) fn install(
    host: &gtk::Box,
    state: Rc<RefCell<State>>,
    runtime: Arc<Runtime>,
    tx: Sender<Update>,
    status: &gtk::Label,
) -> Rc<dyn Fn()> {
    let model = gtk::StringList::new(&[]);
    let selector = gtk::DropDown::new(Some(model.clone()), None::<gtk::Expression>);
    host.append(&selector);
    let selected = Rc::new(glib::clone!(
        #[strong]
        selector,
        #[strong]
        state,
        move || {
            let name = selector
                .selected_item()?
                .downcast::<gtk::StringObject>()
                .ok()?
                .string();
            state
                .borrow()
                .accounts
                .get(name.as_str())
                .map(|(a, _)| a.clone())
        }
    ));
    let toggle = gtk::Button::with_label("Pause / resume sync");
    host.append(&toggle);
    toggle.connect_clicked(glib::clone!(
        #[strong]
        selected,
        #[strong]
        state,
        #[strong]
        tx,
        #[strong]
        runtime,
        move |_| {
            let Some(account) = selected() else { return };
            let name = account.name();
            let pause = state
                .borrow()
                .accounts
                .get(&name)
                .is_some_and(|(_, t)| t.is_some());
            let mut tx = tx.clone();
            runtime.spawn(async move {
                let result = account.set_flag("paused", pause);
                let update = match result {
                    Ok(()) => Update::Paused(name, pause),
                    Err(e) => Update::Status(e.to_string()),
                };
                let _ = tx.send(update).await;
            });
        }
    ));
    let notices = gtk::Button::with_label("Toggle account notifications");
    host.append(&notices);
    notices.connect_clicked(glib::clone!(
        #[strong]
        selected,
        #[strong]
        state,
        #[strong]
        status,
        move |_| {
            let Some(account) = selected() else { return };
            let name = account.name();
            let mute = !state.borrow().silenced.contains(&name);
            if let Err(e) = account.set_flag("notifications-muted", mute) {
                status.set_text(&e.to_string());
                return;
            }
            if mute {
                state.borrow_mut().silenced.insert(name);
                status.set_text("Account notifications muted");
            } else {
                state.borrow_mut().silenced.remove(&name);
                status.set_text("Account notifications enabled");
            }
        }
    ));
    let key = gtk::PasswordEntry::builder()
        .placeholder_text("Recovery key")
        .build();
    host.append(&key);
    for (label, enable) in [("Recover keys", false), ("Enable recovery", true)] {
        let button = gtk::Button::with_label(label);
        host.append(&button);
        button.connect_clicked(glib::clone!(
            #[strong]
            runtime,
            #[strong]
            key,
            #[strong]
            selected,
            #[strong]
            status,
            move |_| {
                let Some(account) = selected() else { return };
                let secret = key.text().to_string();
                key.set_text("");
                if !enable && secret.trim().is_empty() {
                    status.set_text("Enter the recovery key");
                    return;
                }
                let task = runtime.spawn(async move {
                    let recovery = account.client.encryption().recovery();
                    if enable {
                        Ok(Some(recovery.enable().await?))
                    } else {
                        recovery.recover(&secret).await?;
                        Ok(None)
                    }
                });
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    status,
                    #[strong]
                    key,
                    async move {
                        let result: Result<Result<Option<String>, backend::Failure>, _> =
                            task.await;
                        match result {
                            Ok(Ok(Some(secret))) => {
                                key.set_text(&secret);
                                key.set_show_peek_icon(true);
                                status.set_text("Save your recovery key from the recovery field");
                            }
                            Ok(Ok(None)) => status.set_text("Keys recovered"),
                            Ok(Err(e)) => status.set_text(&e.to_string()),
                            Err(e) => status.set_text(&e.to_string()),
                        }
                    }
                ));
            }
        ));
    }
    let verify = gtk::Button::with_label("Devices and verification…");
    host.append(&verify);
    verify.connect_clicked(glib::clone!(
        #[strong]
        selected,
        #[strong]
        tx,
        #[strong]
        runtime,
        #[strong]
        status,
        move |button| {
            let Some(account) = selected() else { return };
            let window = button.root().and_downcast::<gtk::Window>();
            let client = account.client;
            let task = runtime.spawn(async move {
                let user = client.user_id().ok_or("Not signed in")?;
                let devices = client.encryption().get_user_devices(user).await?;
                Ok::<_, backend::Failure>(
                    devices
                        .devices()
                        .filter(|d| Some(d.device_id()) != client.device_id())
                        .collect::<Vec<_>>(),
                )
            });
            glib::spawn_future_local(glib::clone!(
                #[strong]
                tx,
                #[strong]
                runtime,
                #[strong]
                status,
                async move {
                    let devices = match task.await {
                        Ok(Ok(d)) => d,
                        Ok(Err(e)) => {
                            status.set_text(&e.to_string());
                            return;
                        }
                        Err(e) => {
                            status.set_text(&e.to_string());
                            return;
                        }
                    };
                    if devices.is_empty() {
                        status.set_text("No other devices are available");
                        return;
                    }
                    let mut labels = vec!["Cancel".to_owned()];
                    for device in &devices {
                        labels.push(format!(
                            "{} · {} · {}",
                            device.display_name().unwrap_or("Device"),
                            device.device_id(),
                            if device.is_verified() {
                                "verified"
                            } else {
                                "unverified"
                            }
                        ));
                    }
                    let dialog = gtk::AlertDialog::builder()
                        .message("Choose a device to verify")
                        .buttons(labels.iter().map(String::as_str).collect::<Vec<_>>())
                        .cancel_button(0)
                        .default_button(0)
                        .build();
                    if let Ok(choice) = dialog.choose_future(window.as_ref()).await
                        && choice > 0
                        && let Some(device) = devices.into_iter().nth(choice as usize - 1)
                    {
                        let mut tx = tx;
                        runtime.spawn(async move {
                            let update = match device.request_verification().await {
                                Ok(req) => Update::Verification(req),
                                Err(e) => Update::Status(e.to_string()),
                            };
                            let _ = tx.send(update).await;
                        });
                    }
                }
            ));
        }
    ));
    let logout = gtk::Button::with_label("Sign out…");
    host.append(&logout);
    logout.connect_clicked(glib::clone!(
        #[strong]
        selected,
        #[strong]
        runtime,
        #[strong]
        status,
        move |button| {
            let Some(account) = selected() else { return };
            let name = account.name();
            let dialog = gtk::AlertDialog::builder()
                .message(format!("Sign out {name}?"))
                .detail("This removes this device’s credentials and local Matrix store.")
                .buttons(["Cancel", "Sign out", "Remove local data only"])
                .cancel_button(0)
                .default_button(0)
                .build();
            let window = button.root().and_downcast::<gtk::Window>();
            glib::spawn_future_local(glib::clone!(
                #[strong]
                runtime,
                #[strong]
                tx,
                #[strong]
                status,
                async move {
                    let choice = dialog.choose_future(window.as_ref()).await;
                    let local = match choice {
                        Ok(1) => false,
                        Ok(2) => true,
                        _ => return,
                    };
                    let mut tx = tx;
                    let _ = tx.send(Update::Paused(name.clone(), true)).await;
                    match runtime
                        .spawn(async move {
                            if local {
                                account.forget().await
                            } else {
                                account.remove().await
                            }
                        })
                        .await
                    {
                        Ok(Ok(())) => {
                            let _ = tx.send(Update::Removed(name)).await;
                        }
                        Ok(Err(e)) => status.set_text(&e.to_string()),
                        Err(e) => status.set_text(&e.to_string()),
                    }
                }
            ));
        }
    ));
    Rc::new(move || {
        let s = state.borrow();
        let names = s.accounts.keys().map(String::as_str).collect::<Vec<_>>();
        model.splice(0, model.n_items(), &names);
    })
}
