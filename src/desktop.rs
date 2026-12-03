use crate::{State, backend::Focus, search::Open};
use gtk::{gio, glib, prelude::*};
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    sync::Arc,
};
use tokio::runtime::Runtime;

fn preference_file(key: &str) -> std::path::PathBuf {
    glib::user_config_dir().join("matrix-native-dev").join(key)
}

fn remember(key: &str, active: bool) -> std::io::Result<()> {
    let file = preference_file(key);
    if active {
        std::fs::create_dir_all(file.parent().unwrap())?;
        std::fs::write(file, [])
    } else {
        match std::fs::remove_file(file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

pub(super) type Notify = Rc<dyn Fn(String, OwnedRoomId, OwnedEventId, Option<String>)>;
pub(super) fn install(
    window: &gtk::ApplicationWindow,
    host: &gtk::Box,
    state: Rc<RefCell<State>>,
    open: Open,
    runtime: Arc<Runtime>,
    status: &gtk::Label,
    flatpak: bool,
) -> Notify {
    let app = window.application().unwrap();
    let row = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let background = gtk::CheckButton::with_label(if flatpak {
        "Keep syncing after close"
    } else {
        "Minimize to the taskbar and keep syncing on close"
    });
    background.set_widget_name("background-toggle");
    let autostart = gtk::CheckButton::with_label("Start at login");
    autostart.set_widget_name("autostart-toggle");
    let previews = gtk::CheckButton::with_label("Notification previews");
    previews.set_widget_name("notification-previews");
    background.set_active(preference_file("background").exists());
    autostart.set_active(if flatpak {
        preference_file("autostart").exists()
    } else {
        glib::user_config_dir()
            .join("autostart/org.example.MatrixNativeDev.desktop")
            .exists()
    });
    previews.set_active(preference_file("previews").exists());
    for (toggle, key) in [
        (&background, "background"),
        (&previews, "previews"),
        (&autostart, "autostart"),
    ] {
        toggle.connect_toggled(glib::clone!(
            #[strong]
            status,
            move |button| {
                if let Err(error) = remember(key, button.is_active()) {
                    status.set_text(&error.to_string());
                }
            }
        ));
    }
    row.append(&background);
    row.append(&autostart);
    row.append(&previews);
    let quit = gtk::Button::with_label("Quit");
    row.append(&quit);
    host.append(&row);
    let permitted = Rc::new(Cell::new(false));
    let revision = Rc::new(Cell::new(0u64));
    let applying = Rc::new(Cell::new(false));
    let configure = Rc::new(glib::clone!(
        #[strong]
        background,
        #[strong]
        autostart,
        #[strong]
        permitted,
        #[strong]
        status,
        move || {
            if applying.get() {
                return;
            }
            let generation = revision.get() + 1;
            revision.set(generation);
            let bg = background.is_active();
            let auto = autostart.is_active();
            permitted.set(false);
            if !flatpak {
                permitted.set(bg);
                let result = (|| -> std::io::Result<()> {
                    let dir = glib::user_config_dir().join("autostart");
                    let file = dir.join("org.example.MatrixNativeDev.desktop");
                    if auto {
                        std::fs::create_dir_all(&dir)?;
                        std::fs::write(
                            file,
                            include_str!("../data/org.example.MatrixNativeDev.desktop"),
                        )?;
                    } else if file.exists() {
                        std::fs::remove_file(file)?;
                    }
                    Ok(())
                })();
                if let Err(e) = result {
                    status.set_text(&e.to_string());
                }
                return;
            }
            let task = runtime.spawn(async move {
                ashpd::desktop::background::Background::request()
                    .reason("Synchronize Matrix accounts and deliver notifications")
                    .auto_start(auto)
                    .send()
                    .await?
                    .response()
            });
            glib::spawn_future_local(glib::clone!(
                #[strong]
                status,
                #[strong]
                background,
                #[strong]
                permitted,
                #[strong]
                autostart,
                #[strong]
                applying,
                #[strong]
                revision,
                async move {
                    let result = task.await;
                    if generation != revision.get() {
                        return;
                    }
                    let (allow_bg, allow_auto) = match result {
                        Ok(Ok(response)) => (response.run_in_background(), response.auto_start()),
                        _ => (false, false),
                    };
                    permitted.set(bg && allow_bg);
                    applying.set(true);
                    background.set_active(bg && allow_bg);
                    autostart.set_active(auto && allow_auto);
                    applying.set(false);
                    if (bg && !allow_bg) || (auto && !allow_auto) {
                        status.set_text(
                            "The desktop declined the background or start-at-login request",
                        );
                    }
                }
            ));
        }
    ));
    if background.is_active() || autostart.is_active() {
        configure();
    }
    background.connect_toggled(glib::clone!(
        #[strong]
        configure,
        move |_| configure()
    ));
    autostart.connect_toggled(move |_| configure());
    let hold = Rc::new(RefCell::new(None));
    window.connect_close_request(glib::clone!(
        #[strong]
        permitted,
        #[strong]
        state,
        #[strong]
        hold,
        #[strong]
        app,
        move |win| {
            if permitted.get()
                && state
                    .borrow()
                    .accounts
                    .values()
                    .any(|(_, task)| task.is_some())
            {
                if flatpak {
                    *hold.borrow_mut() = Some(app.hold());
                    win.set_visible(false);
                    gtk::prelude::WidgetExt::unrealize(win);
                } else {
                    win.minimize();
                }
                glib::Propagation::Stop
            } else {
                app.quit();
                glib::Propagation::Proceed
            }
        }
    ));
    window.connect_map(move |_| {
        hold.borrow_mut().take();
    });
    let stop = gio::SimpleAction::new("quit", None);
    stop.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| app.quit()
    ));
    app.add_action(&stop);
    quit.set_action_name(Some("app.quit"));
    let action = gio::SimpleAction::new(
        "open-event",
        Some(&<(String, String, String)>::static_variant_type()),
    );
    action.connect_activate(glib::clone!(
        #[weak]
        window,
        #[strong]
        status,
        #[strong]
        state,
        move |_, arg| {
            let Some((a, r, e)) = arg.and_then(|v| v.get::<(String, String, String)>()) else {
                return;
            };
            window.present();
            let room = state
                .borrow()
                .rooms
                .get(&a)
                .and_then(|rooms| rooms.iter().find(|room| room.room_id().as_str() == r))
                .cloned();
            if let Ok(id) = e.try_into() {
                if let Some(room) = room {
                    open(room, Some(Focus::Event(id)));
                } else {
                    state.borrow_mut().pending_route = Some((a, r, id));
                    status.set_text("Waiting for the notification account and room");
                }
            }
        }
    ));
    app.add_action(&action);
    let seen = RefCell::new(VecDeque::new());
    Rc::new(glib::clone!(
        #[weak]
        window,
        move |a: String, r: OwnedRoomId, e: OwnedEventId, body: Option<String>| {
            let id = format!("{a}/{r}/{e}");
            let mut seen = seen.borrow_mut();
            if seen.contains(&id) {
                return;
            }
            if seen.len() >= 512 {
                seen.pop_front();
            }
            seen.push_back(id.clone());
            if window.is_active()
                && window.is_visible()
                && state
                    .borrow()
                    .selected
                    .as_ref()
                    .is_some_and(|(account, room)| account == &a && room.room_id() == r)
            {
                return;
            }
            let note = gio::Notification::new("New Matrix message");
            if previews.is_active() {
                note.set_body(body.as_deref());
            }
            note.set_default_action_and_target_value(
                "app.open-event",
                Some(&(a, r.to_string(), e.to_string()).to_variant()),
            );
            app.send_notification(Some(&id), &note);
        }
    ))
}
