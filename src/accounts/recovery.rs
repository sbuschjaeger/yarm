use crate::backend::Failure;
use adw::prelude::*;
use gtk::glib;
use std::{cell::Cell, rc::Rc, sync::Arc};
use tokio::runtime::Runtime;

pub(crate) fn recovery_prompt(
    parent: &impl IsA<gtk::Window>,
    client: matrix_sdk::Client,
    runtime: Arc<Runtime>,
) {
    let win = gtk::Window::builder()
        .title("Message history")
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(430)
        .build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    let account = gtk::Label::builder()
        .label(client.user_id().unwrap().as_str())
        .xalign(0.)
        .css_classes(["dim-label"])
        .build();
    body.append(&account);
    let title = gtk::Label::builder()
        .label("Unlock encrypted history")
        .xalign(0.)
        .wrap(true)
        .css_classes(["title-2"])
        .build();
    body.append(&title);
    let info = gtk::Label::builder().label("Enter the Matrix recovery key or passphrase you saved when you set up message backup. You can also do this later in Preferences → Accounts.").wrap(true).xalign(0.).max_width_chars(52).build();
    body.append(&info);
    let key = gtk::PasswordEntry::builder()
        .placeholder_text("Recovery key or passphrase")
        .show_peek_icon(true)
        .build();
    key.set_widget_name("history-recovery-key");
    let field = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    key.set_hexpand(true);
    field.append(&key);
    let copy = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text("Copy recovery key")
        .visible(false)
        .build();
    field.append(&copy);
    body.append(&field);
    let feedback = gtk::Label::builder().wrap(true).xalign(0.).build();
    body.append(&feedback);
    copy.connect_clicked(glib::clone!(
        #[weak]
        key,
        #[weak]
        feedback,
        move |_| {
            key.clipboard().set_text(&key.text());
            feedback.set_text("Recovery key copied.");
        }
    ));
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let later = gtk::Button::with_label("Later");
    later.set_widget_name("recovery-later");
    let restore = gtk::Button::with_label("Unlock history");
    restore.set_widget_name("unlock-history");
    restore.add_css_class("suggested-action");
    let create = gtk::Button::with_label("Set up recovery");
    create.set_widget_name("setup-recovery");
    create.add_css_class("suggested-action");
    create.set_visible(false);
    buttons.append(&later);
    buttons.append(&create);
    buttons.append(&restore);
    body.append(&buttons);
    win.set_child(Some(&body));
    later.connect_clicked(glib::clone!(
        #[weak]
        win,
        move |_| win.close()
    ));
    key.connect_activate(glib::clone!(
        #[weak]
        restore,
        move |_| if restore.is_visible() && restore.is_sensitive() {
            restore.emit_clicked()
        }
    ));
    let check_client = client.clone();
    let check = runtime.spawn(async move {
        let enc = check_client.encryption();
        if enc.secret_storage().is_enabled().await? {
            return Ok::<_, Failure>((true, false));
        }
        Ok((false, enc.backups().fetch_exists_on_server().await?))
    });
    let started = Rc::new(Cell::new(false));
    glib::spawn_future_local(glib::clone!(
        #[weak]
        win,
        #[strong]
        started,
        #[strong]
        key,
        #[strong]
        info,
        #[strong]
        create,
        #[strong]
        restore,
        #[strong]
        title,
        #[strong]
        feedback,
        async move {
            let result = check.await;
            if started.get() || !win.is_visible() {
                return;
            }
            match result {
                Ok(Ok((true, _))) => {}
                Ok(Ok((false, backup))) => {
                    if backup {
                        title.set_text("Verify with another device");
                        info.set_text("This account has a server backup but no recovery key in Matrix secret storage. Open Preferences → Accounts → Verify this device to request keys from another signed-in device.");
                    } else {
                        title.set_text("Protect your message history");
                        info.set_text("Set up recovery to back up available room keys. You will be given a recovery key to save.");
                    }
                    key.set_visible(false);
                    restore.set_visible(false);
                    create.set_visible(!backup);
                }
                _ => feedback.set_text("Could not check the server’s backup settings. You can still try your existing recovery key."),
            }
        }
    ));
    for (button, setup) in [(&restore, false), (&create, true)] {
        button.connect_clicked(glib::clone!(
            #[strong] client,
            #[strong] runtime,
            #[strong] started,
            #[weak] key,
            #[weak] buttons,
            #[weak] feedback,
            #[weak] win,
            #[weak] later,
            #[weak] title,
            #[weak] info,
            #[weak] create,
            #[weak] restore,
            #[weak] copy,
            move |_| {
                let secret = key.text().to_string();
                if !setup && secret.trim().is_empty() {
                    feedback.set_text("Enter your saved recovery key or passphrase.");
                    key.grab_focus();
                    return;
                }
                started.set(true);
                key.set_text("");
                key.set_sensitive(false);
                buttons.set_sensitive(false);
                win.set_deletable(false);
                feedback.set_text(if setup { "Setting up recovery…" } else { "Unlocking key backup…" });
                let job = runtime.spawn(apply(client.clone(), setup, secret));
                glib::spawn_future_local(async move {
                    let result = job.await.map_err(Failure::from).and_then(|r| r);
                    win.set_deletable(true);
                    buttons.set_sensitive(true);
                    key.set_sensitive(true);
                    match result {
                        Ok(new_key) => {
                            create.set_visible(false);
                            restore.set_visible(false);
                            feedback.set_text("");
                            if let Some(new_key) = new_key {
                                title.set_text("Save your recovery key");
                                info.set_text("Store this key in your password manager or another safe place. You will need it when signing in on a new device.");
                                key.set_visible(true);
                                key.set_editable(false);
                                key.set_text(&new_key);
                                copy.set_visible(true);
                                later.set_label("I’ve saved my key");
                            } else {
                                title.set_text("Recovery key accepted");
                                info.set_text("Backed-up room keys can now download. Encrypted messages will appear as their keys arrive.");
                                key.set_visible(false);
                                later.set_label("Done");
                            }
                        }
                        Err(e) => {
                            let context = if setup { "Could not set up recovery" } else { "Could not unlock history" };
                            feedback.set_text(&format!("{context}: {e}"));
                            key.grab_focus();
                        }
                    }
                });
            }
        ));
    }
    win.present();
}

async fn apply(
    client: matrix_sdk::Client,
    setup: bool,
    key: String,
) -> Result<Option<String>, Failure> {
    let enc = client.encryption();
    if !setup {
        enc.recovery().recover(&key).await?;
        return Ok(None);
    }
    if enc.secret_storage().is_enabled().await? || enc.backups().fetch_exists_on_server().await? {
        return Err(
            "Recovery settings changed. Close this window and open Message history again.".into(),
        );
    }
    Ok(Some(enc.recovery().enable().await?))
}
