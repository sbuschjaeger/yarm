use gtk::{glib, prelude::*};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    io::Write,
    process::{Command, Stdio},
    rc::Rc,
};

pub const ENDPOINT: &str = "https://api.languagetoolplus.com/v2/check";
const ATTRIBUTES: [&str; 4] = [
    "application",
    "org.example.MatrixNativeDev",
    "service",
    "languagetool-premium",
];

#[derive(Clone, Serialize, Deserialize)]
pub struct Credentials {
    pub email: String,
    pub key: String,
}

fn store(credentials: &Credentials) -> Result<(), crate::backend::Failure> {
    let mut child = Command::new("secret-tool")
        .args(["store", "--label=Matrix · LanguageTool Premium"])
        .args(ATTRIBUTES)
        .stdin(Stdio::piped())
        .spawn()?;
    let result = child
        .stdin
        .take()
        .ok_or("Keyring input unavailable")?
        .write_all(&serde_json::to_vec(credentials)?);
    let status = child.wait()?;
    result?;
    if !status.success() {
        return Err("Could not save credentials in the keyring".into());
    }
    Ok(())
}

pub struct Premium {
    pub toggle: gtk::CheckButton,
    pub email: gtk::Entry,
    pub key: gtk::PasswordEntry,
}

impl Premium {
    pub fn install(host: &gtk::Box, endpoint: &gtk::Entry) -> Self {
        let toggle = gtk::CheckButton::with_label("Use LanguageTool Premium");
        toggle.set_widget_name("grammar-premium");
        host.append(&toggle);
        let fields = gtk::Box::new(gtk::Orientation::Vertical, 6);
        fields.set_visible(false);
        let email = gtk::Entry::builder()
            .placeholder_text("LanguageTool email")
            .input_purpose(gtk::InputPurpose::Email)
            .build();
        email.set_widget_name("premium-email");
        let key = gtk::PasswordEntry::builder()
            .placeholder_text("LanguageTool API key")
            .show_peek_icon(true)
            .build();
        key.set_widget_name("premium-key");
        fields.append(&email);
        fields.append(&key);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let save = gtk::Button::with_label("Save to keyring");
        save.set_widget_name("premium-save");
        let forget = gtk::Button::with_label("Forget credentials");
        forget.set_widget_name("premium-forget");
        buttons.append(&save);
        buttons.append(&forget);
        fields.append(&buttons);
        let status = gtk::Label::builder().xalign(0.).wrap(true).build();
        status.set_widget_name("premium-status");
        status.add_css_class("caption");
        fields.append(&status);
        host.append(&fields);
        let loaded = Rc::new(Cell::new(false));
        toggle.connect_toggled(glib::clone!(
            #[strong]
            fields,
            #[strong]
            email,
            #[strong]
            key,
            #[strong]
            endpoint,
            #[strong]
            status,
            move |w| {
                let active = w.is_active();
                fields.set_visible(active);
                endpoint.set_visible(!active);
                if !active || loaded.replace(true) {
                    return;
                }
                fields.set_sensitive(false);
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    fields,
                    #[strong]
                    email,
                    #[strong]
                    key,
                    #[strong]
                    status,
                    async move {
                        let found = gtk::gio::spawn_blocking(|| {
                            Command::new("secret-tool")
                                .arg("lookup")
                                .args(ATTRIBUTES)
                                .output()
                        })
                        .await;
                        match found {
                            Ok(Ok(out)) if out.status.success() => {
                                match serde_json::from_slice::<Credentials>(&out.stdout) {
                                    Ok(secret) => {
                                        email.set_text(&secret.email);
                                        key.set_text(&secret.key);
                                    }
                                    Err(_) => {
                                        status.set_text("Saved credentials could not be read")
                                    }
                                }
                            }
                            Ok(Ok(_)) => {}
                            _ => status.set_text(
                                "Keyring unavailable. You can enter credentials for this session.",
                            ),
                        }
                        fields.set_sensitive(true);
                    }
                ));
            }
        ));
        for (button, saving) in [(save, true), (forget, false)] {
            button.connect_clicked(glib::clone!(
                #[strong]
                fields,
                #[strong]
                email,
                #[strong]
                key,
                #[strong]
                status,
                move |_| {
                    let credentials = Credentials {
                        email: email.text().trim().to_owned(),
                        key: key.text().to_string(),
                    };
                    if saving && (credentials.email.is_empty() || credentials.key.trim().is_empty())
                    {
                        status.set_text("Enter your LanguageTool email and API key");
                        return;
                    }
                    fields.set_sensitive(false);
                    glib::spawn_future_local(glib::clone!(
                        #[strong]
                        fields,
                        #[strong]
                        email,
                        #[strong]
                        key,
                        #[strong]
                        status,
                        async move {
                            let result = gtk::gio::spawn_blocking(
                                move || -> Result<(), crate::backend::Failure> {
                                    if saving {
                                        return store(&credentials);
                                    }
                                    let result = Command::new("secret-tool")
                                        .arg("clear")
                                        .args(ATTRIBUTES)
                                        .output()?;
                                    if !result.status.success() && !result.stderr.is_empty() {
                                        return Err("Keyring unavailable".into());
                                    }
                                    Ok(())
                                },
                            )
                            .await;
                            match result {
                                Ok(Ok(())) if saving => status.set_text("Credentials saved"),
                                Ok(Ok(())) => {
                                    email.set_text("");
                                    key.set_text("");
                                    status.set_text("Credentials cleared");
                                }
                                _ => status.set_text("Could not update the keyring"),
                            }
                            fields.set_sensitive(true);
                        }
                    ));
                }
            ));
        }
        Self { toggle, email, key }
    }
}
