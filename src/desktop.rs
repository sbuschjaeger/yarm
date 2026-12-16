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

fn connect_tray(
    window: &gtk::ApplicationWindow,
    button: &gtk::Button,
    stream: gio::DataInputStream,
) {
    let app = window.application().unwrap();
    let hold = Rc::new(RefCell::new(None));
    button.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        app,
        #[strong]
        hold,
        move |_| {
            *hold.borrow_mut() = Some(app.hold());
            window.set_visible(false);
        }
    ));
    window.connect_map(glib::clone!(
        #[strong]
        hold,
        move |_| {
            hold.borrow_mut().take();
        }
    ));
    let window = window.downgrade();
    let app = app.downgrade();
    let button = button.downgrade();
    glib::spawn_future_local(async move {
        while let Ok(Some(line)) = stream.read_line_utf8_future(glib::Priority::DEFAULT).await {
            let (Some(window), Some(app), Some(button)) =
                (window.upgrade(), app.upgrade(), button.upgrade())
            else {
                return;
            };
            match line.as_str() {
                "ready" => button.set_visible(true),
                "open" => {
                    window.unminimize();
                    window.present();
                }
                "quit" => {
                    app.quit();
                    return;
                }
                // Screen locks and shell reloads drop StatusNotifierWatcher temporarily;
                // keep a hidden window in the background until the user opens it again.
                _ => button.set_visible(false),
            }
        }
        if let Some(button) = button.upgrade() {
            button.set_visible(false);
        }
    });
}

fn install_tray(window: &gtk::ApplicationWindow) {
    let Some(header) = window.titlebar().and_downcast::<gtk::HeaderBar>() else {
        return;
    };
    let button = gtk::Button::from_icon_name("go-bottom-symbolic");
    button.set_tooltip_text(Some("Minimize to tray"));
    button.set_visible(false);
    header.pack_end(&button);
    let Ok(helper) = gio::Subprocess::newv(
        &[
            "/usr/bin/python3".as_ref(),
            "-c".as_ref(),
            include_str!("../data/tray.py").as_ref(),
        ],
        gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE,
    ) else {
        return;
    };
    let app = window.application().unwrap();
    let stream = gio::DataInputStream::new(&helper.stdout_pipe().unwrap());
    let helper_on_destroy = helper.clone();
    window.connect_destroy(move |_| helper_on_destroy.force_exit());
    app.connect_shutdown(move |_| helper.force_exit());
    connect_tray(window, &button, stream);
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
        "Allow background synchronization"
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
    if flatpak {
        row.append(&background);
    }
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
    if (flatpak && background.is_active()) || autostart.is_active() {
        configure();
    }
    background.connect_toggled(glib::clone!(
        #[strong]
        configure,
        move |_| configure()
    ));
    autostart.connect_toggled(move |_| configure());
    if flatpak {
        let hide = gtk::Button::with_label("Run in background");
        hide.set_sensitive(false);
        background
            .bind_property("active", &hide, "sensitive")
            .sync_create()
            .build();
        let hold = Rc::new(RefCell::new(None));
        hide.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[weak]
            app,
            #[strong]
            hold,
            move |_| {
                if permitted.get() {
                    *hold.borrow_mut() = Some(app.hold());
                    window.set_visible(false);
                    gtk::prelude::WidgetExt::unrealize(&window);
                }
            }
        ));
        window.connect_map(move |_| {
            hold.borrow_mut().take();
        });
        row.append(&hide);
    } else {
        install_tray(window);
    }
    window.connect_close_request(glib::clone!(
        #[weak]
        app,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_| {
            app.quit();
            glib::Propagation::Proceed
        }
    ));
    let stop = gio::SimpleAction::new("quit", None);
    stop.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| app.quit()
    ));
    app.add_action(&stop);
    quit.set_action_name(Some("app.quit"));
    for action_name in ["open-event", "open-room"] {
        let action = gio::SimpleAction::new(
            action_name,
            Some(&<(String, String, String)>::static_variant_type()),
        );
        action.connect_activate(glib::clone!(
            #[strong]
            open,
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
                window.unminimize();
                window.present();
                state.borrow_mut().pending_route = None;
                let room = state
                    .borrow()
                    .rooms
                    .get(&a)
                    .and_then(|rooms| rooms.iter().find(|room| room.room_id().as_str() == r))
                    .cloned();
                if let Ok(id) = e.try_into() {
                    let id = (action_name == "open-event").then_some(id);
                    if let Some(room) = room {
                        open(room, id.map(Focus::Event));
                    } else {
                        state.borrow_mut().pending_route = Some((a, r, id));
                        status.set_text("Waiting for the notification account and room");
                    }
                }
            }
        ));
        app.add_action(&action);
    }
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
                "app.open-room",
                Some(&(a, r.to_string(), e.to_string()).to_variant()),
            );
            app.send_notification(Some(&id), &note);
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[track_caller]
    fn wait_until(mut ready: impl FnMut() -> bool) -> Result<(), crate::backend::Failure> {
        let context = glib::MainContext::default();
        let start = Instant::now();
        while !ready() {
            while context.pending() {
                context.iteration(false);
            }
            if start.elapsed() > Duration::from_secs(15) {
                return Err(format!(
                    "Timed out waiting for tray state at {}",
                    std::panic::Location::caller()
                )
                .into());
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Ok(())
    }

    fn find_tray_button(root: &gtk::Widget) -> Option<gtk::Button> {
        if let Some(button) = root.downcast_ref::<gtk::Button>()
            && button.tooltip_text().as_deref() == Some("Minimize to tray")
        {
            return Some(button.clone());
        }
        let mut child = root.first_child();
        while let Some(widget) = child {
            if let Some(found) = find_tray_button(&widget) {
                return Some(found);
            }
            child = widget.next_sibling();
        }
        None
    }

    #[test]
    #[ignore = "requires a graphical session and private D-Bus"]
    fn tray_disconnect_keeps_hidden_window_hidden() -> Result<(), crate::backend::Failure> {
        gtk::init()?;
        let app = gtk::Application::builder()
            .application_id("org.example.MatrixNativeDev.TrayTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE)?;
        let bus = app.dbus_connection().ok_or("No test session bus")?;
        let interface = gio::DBusNodeInfo::for_xml(
            r#"<node><interface name="org.kde.StatusNotifierWatcher">
                <method name="RegisterStatusNotifierItem">
                    <arg type="s" direction="in" name="service"/>
                </method>
                <property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
                <property name="ProtocolVersion" type="i" access="read"/>
                <signal name="StatusNotifierHostRegistered"/>
            </interface></node>"#,
        )?
        .lookup_interface("org.kde.StatusNotifierWatcher")
        .unwrap();
        let registered: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));
        let seen = registered.clone();
        let registration = bus
            .register_object("/StatusNotifierWatcher", &interface)
            .method_call(move |_, sender, _, _, method, params, reply| {
                if method == "RegisterStatusNotifierItem"
                    && let Some(sender) = sender
                    && let Some((path,)) = params.get::<(String,)>()
                {
                    seen.borrow_mut().push((sender.to_string(), path));
                }
                reply.return_value(None);
            })
            .property(|_, _, _, _, property| match property {
                "IsStatusNotifierHostRegistered" => true.to_variant(),
                "ProtocolVersion" => 0i32.to_variant(),
                _ => false.to_variant(),
            })
            .build()?;

        let own_watcher = || -> Result<gio::OwnerId, crate::backend::Failure> {
            let acquired = Rc::new(Cell::new(false));
            let ready = acquired.clone();
            let owner = gio::bus_own_name_on_connection(
                &bus,
                "org.kde.StatusNotifierWatcher",
                gio::BusNameOwnerFlags::NONE,
                move |_, _| ready.set(true),
                |_, _| {},
            );
            wait_until(|| acquired.get())?;
            Ok(owner)
        };

        let owner = own_watcher()?;
        let window = gtk::ApplicationWindow::new(&app);
        let header = gtk::HeaderBar::new();
        window.set_titlebar(Some(&header));
        install_tray(&window);
        window.present();

        let button = find_tray_button(header.upcast_ref()).ok_or("Missing tray button")?;
        let button_visible = || button.property::<bool>("visible");
        wait_until(|| button_visible() && !registered.borrow().is_empty())?;

        // Minimize to tray and simulate screen lock dropping StatusNotifierWatcher.
        button.emit_clicked();
        wait_until(|| !window.is_visible())?;
        let before = registered.borrow().len();
        gio::bus_unown_name(owner);
        wait_until(|| !button_visible())?;
        let settle = Instant::now();
        wait_until(|| settle.elapsed() >= Duration::from_millis(250))?;
        assert!(
            !window.is_visible(),
            "Window reappeared after tray watcher disconnected"
        );

        // Simulate screen unlock restoring StatusNotifierWatcher.
        let owner = own_watcher()?;
        wait_until(|| button_visible() && registered.borrow().len() > before)?;
        assert!(
            !window.is_visible(),
            "Window reappeared after tray watcher reconnected"
        );

        // Reopen explicitly through the tray menu's "Open YARM" item.
        let (destination, item_path) = registered.borrow().last().cloned().unwrap();
        let (menu_val,): (glib::Variant,) = bus
            .call_sync(
                Some(&destination),
                &item_path,
                "org.freedesktop.DBus.Properties",
                "Get",
                Some(&("org.kde.StatusNotifierItem", "Menu").to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                5000,
                gio::Cancellable::NONE,
            )?
            .get()
            .ok_or("Missing Menu property")?;
        let menu_path = menu_val
            .get::<glib::variant::ObjectPath>()
            .ok_or("Menu property was not an object path")?;
        let layout = bus.call_sync(
            Some(&destination),
            menu_path.as_str(),
            "com.canonical.dbusmenu",
            "GetLayout",
            Some(&(0i32, -1i32, vec!["label"]).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
        )?;
        let root_item = layout.child_value(1);
        let children = root_item.child_value(2);
        let mut open_id = None;
        for index in 0..children.n_children() {
            let entry = children.child_value(index).get::<glib::Variant>().unwrap();
            let id = entry.child_value(0).get::<i32>().unwrap();
            let props = glib::VariantDict::new(Some(&entry.child_value(1)));
            if props.lookup::<String>("label").ok().flatten().as_deref() == Some("Open YARM") {
                open_id = Some(id);
                break;
            }
        }
        let open_id = open_id.ok_or("Open YARM menu item missing after reconnect")?;
        bus.call_sync(
            Some(&destination),
            menu_path.as_str(),
            "com.canonical.dbusmenu",
            "Event",
            Some(&(open_id, "clicked", 0i32.to_variant(), 0u32).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
        )?;
        wait_until(|| window.is_visible())?;

        // Closing the helper stream (EOF) while minimized also leaves the window hidden.
        let eof_window = gtk::ApplicationWindow::new(&app);
        let eof_button = gtk::Button::new();
        eof_button.set_visible(true);
        eof_window.set_child(Some(&eof_button));
        let eof_stream = gio::DataInputStream::new(&gio::MemoryInputStream::from_bytes(
            &glib::Bytes::from_static(b"ready\n"),
        ));
        connect_tray(&eof_window, &eof_button, eof_stream);
        eof_window.present();
        eof_button.emit_clicked();
        wait_until(|| !eof_window.is_visible() && !eof_button.property::<bool>("visible"))?;
        assert!(!eof_window.is_visible());

        eof_window.destroy();
        window.destroy();
        gio::bus_unown_name(owner);
        bus.unregister_object(registration)?;
        Ok(())
    }
}
