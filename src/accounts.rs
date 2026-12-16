mod recovery;
use crate::{
    State,
    backend::{self, Update},
};
use adw::prelude::*;
use futures_channel::mpsc::Sender;
use futures_util::SinkExt;
use gtk::glib;
pub(super) use recovery::recovery_prompt;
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
    selector.set_widget_name("active-account");
    let heading = gtk::Label::builder()
        .label("Signed-in account")
        .xalign(0.)
        .css_classes(["heading"])
        .build();
    host.append(&heading);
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
    let connectivity = adw::PreferencesGroup::builder()
        .title("Account activity")
        .build();
    let sync = adw::SwitchRow::builder().title("Sync this account").subtitle("Receive new messages and room updates. Turning this off hides this account’s rooms until you turn it back on.").build();
    sync.set_widget_name("account-sync");
    let notices = adw::SwitchRow::builder().title("Desktop notifications").subtitle("Show alerts from this account while it is syncing. Room notification settings still apply.").build();
    notices.set_widget_name("account-notifications");
    connectivity.add(&sync);
    connectivity.add(&notices);
    host.append(&connectivity);
    let security = adw::PreferencesGroup::builder()
        .title("Encryption and recovery")
        .build();
    let restore = adw::ActionRow::builder()
        .title("Message history")
        .subtitle("Restore an existing recovery key or set up recovery for this account.")
        .activatable(true)
        .build();
    restore.set_widget_name("account-recovery");
    restore.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    security.add(&restore);
    host.append(&security);
    let verify = gtk::Button::builder()
        .label("Choose device…")
        .valign(gtk::Align::Center)
        .build();
    let devices = adw::ActionRow::builder()
        .title("Verify this device")
        .subtitle("Compare three numbers with another signed-in device you trust.")
        .build();
    devices.add_suffix(&verify);
    security.add(&devices);
    let updating = Rc::new(std::cell::Cell::new(false));
    let render = Rc::new(glib::clone!(
        #[strong]
        state,
        #[strong]
        selected,
        #[strong]
        updating,
        #[strong]
        sync,
        #[strong]
        notices,
        #[strong]
        connectivity,
        #[strong]
        security,
        move || {
            let account = selected();
            connectivity.set_visible(account.is_some());
            security.set_visible(account.is_some());
            updating.set(true);
            if let Some(a) = account {
                let s = state.borrow();
                sync.set_active(
                    s.accounts
                        .get(&a.name())
                        .is_some_and(|(_, job)| job.is_some()),
                );
                notices.set_active(!s.silenced.contains(&a.name()));
            }
            updating.set(false);
        }
    ));
    selector.connect_selected_notify(glib::clone!(
        #[strong]
        render,
        move |_| render()
    ));
    sync.connect_active_notify(glib::clone!(
        #[strong]
        selected,
        #[strong]
        tx,
        #[strong]
        runtime,
        #[strong]
        status,
        #[strong]
        updating,
        #[strong]
        render,
        move |row| {
            if updating.get() {
                return;
            }
            let Some(account) = selected() else { return };
            let pause = !row.is_active();
            if let Err(e) = account.set_flag("paused", pause) {
                status.set_text(&e.to_string());
                render();
                return;
            }
            let mut tx = tx.clone();
            let name = account.name();
            runtime.spawn(async move {
                let _ = tx.send(Update::Paused(name, pause)).await;
            });
        }
    ));
    notices.connect_active_notify(glib::clone!(
        #[strong]
        selected,
        #[strong]
        updating,
        #[strong]
        state,
        #[strong]
        status,
        #[strong]
        render,
        move |row| {
            if updating.get() {
                return;
            }
            let Some(account) = selected() else { return };
            let mute = !row.is_active();
            if let Err(e) = account.set_flag("notifications-muted", mute) {
                status.set_text(&e.to_string());
                render();
                return;
            }
            if mute {
                state.borrow_mut().silenced.insert(account.name());
            } else {
                state.borrow_mut().silenced.remove(&account.name());
            }
        }
    ));
    restore.connect_activated(glib::clone!(
        #[strong]
        selected,
        #[strong]
        runtime,
        move |row| {
            if let Some(account) = selected()
                && let Some(parent) = row.root().and_downcast::<gtk::Window>()
            {
                recovery_prompt(&parent, account.client, runtime.clone());
            }
        }
    ));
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
                    let dialog = gtk::Window::builder()
                        .title("Verify with another device")
                        .modal(true)
                        .default_width(420)
                        .default_height(320)
                        .build();
                    dialog.set_transient_for(window.as_ref());
                    let list = gtk::ListBox::new();
                    list.add_css_class("boxed-list");
                    list.set_selection_mode(gtk::SelectionMode::None);
                    for device in devices {
                        let row = adw::ActionRow::builder()
                            .title(glib::markup_escape_text(
                                device.display_name().unwrap_or("Device"),
                            ))
                            .subtitle(glib::markup_escape_text(&format!(
                                "{} · {}",
                                device.device_id(),
                                if device.is_verified() {
                                    "Verified"
                                } else {
                                    "Unverified"
                                }
                            )))
                            .activatable(true)
                            .build();
                        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                        row.connect_activated(glib::clone!(
                            #[weak]
                            dialog,
                            #[strong]
                            tx,
                            #[strong]
                            runtime,
                            move |_| {
                                dialog.close();
                                let device = device.clone();
                                let mut tx = tx.clone();
                                runtime.spawn(async move {
                                    let update = match device.request_verification().await {
                                        Ok(req) => Update::Verification(req),
                                        Err(e) => Update::Status(e.to_string()),
                                    };
                                    let _ = tx.send(update).await;
                                });
                            }
                        ));
                        list.append(&row);
                    }
                    dialog.set_child(Some(
                        &gtk::ScrolledWindow::builder()
                            .child(&list)
                            .margin_top(12)
                            .margin_bottom(12)
                            .margin_start(12)
                            .margin_end(12)
                            .build(),
                    ));
                    dialog.present();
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
        state,
        #[strong]
        runtime,
        #[strong]
        status,
        move |button| {
            let Some(account) = selected() else { return };
            let name = account.name();
            let was_paused = state
                .borrow()
                .accounts
                .get(&name)
                .is_none_or(|(_, job)| job.is_none());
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
                        Ok(Err(e)) => {
                            status.set_text(&e.to_string());
                            if !was_paused {
                                let _ = tx.send(Update::Paused(name, false)).await;
                            }
                        }
                        Err(e) => {
                            status.set_text(&e.to_string());
                            if !was_paused {
                                let _ = tx.send(Update::Paused(name, false)).await;
                            }
                        }
                    }
                }
            ));
        }
    ));
    let refresh = Rc::new(move || {
        let previous = selector
            .selected_item()
            .and_downcast::<gtk::StringObject>()
            .map(|s| s.string());
        let names = state.borrow().accounts.keys().cloned().collect::<Vec<_>>();
        let names = names.iter().map(String::as_str).collect::<Vec<_>>();
        model.splice(0, model.n_items(), &names);
        if let Some(i) = names.iter().position(|&n| previous.as_deref() == Some(n)) {
            selector.set_selected(i as u32);
        }
        heading.set_visible(!names.is_empty());
        selector.set_visible(!names.is_empty());
        logout.set_visible(!names.is_empty());
        render();
    });
    refresh();
    refresh
}
