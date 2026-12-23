mod attachments;
use super::*;
use std::{
    env,
    time::{Duration, Instant},
};
fn widget(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if root.widget_name() == name {
        return Some(root.clone());
    }
    if let Some(expander) = root.downcast_ref::<gtk::Expander>()
        && !expander.is_expanded()
        && let Some(child) = expander.child()
        && let Some(found) = widget(&child, name)
    {
        return Some(found);
    }
    if let Some(pop) = root
        .downcast_ref::<gtk::MenuButton>()
        .and_then(|b| b.popover())
        && let Some(child) = pop.child()
        && let Some(found) = widget(&child, name)
    {
        return Some(found);
    }
    let mut child = root.first_child();
    while let Some(w) = child {
        if let Some(hit) = widget(&w, name) {
            return Some(hit);
        }
        child = w.next_sibling();
    }
    None
}
#[track_caller]
fn wait(mut ready: impl FnMut() -> bool) -> Result<(), backend::Failure> {
    let context = glib::MainContext::default();
    let start = Instant::now();
    while !ready() {
        while context.pending() {
            context.iteration(false);
        }
        if start.elapsed() > Duration::from_secs(45) {
            return Err(format!(
                "GUI acceptance timeout at {}",
                std::panic::Location::caller()
            )
            .into());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    Ok(())
}
fn run_ui_layout_snapshot(out_dir: std::ffi::OsString) -> Result<(), backend::Failure> {
    let out = std::path::PathBuf::from(out_dir);
    std::fs::create_dir_all(&out)?;
    adw::init()?;
    let runtime = Arc::new(Runtime::new()?);
    let app = gtk::Application::builder()
        .application_id("org.example.MatrixNativeDev.UiSnapshot")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gtk::gio::Cancellable::NONE)?;
    build(&app, runtime);
    let win = app
        .windows()
        .into_iter()
        .next()
        .ok_or("Main window not created")?;
    win.set_default_size(960, 640);
    win.present();
    let get = |name: &str| {
        widget(win.upcast_ref(), name)
            .or_else(|| {
                gtk::Window::list_toplevels()
                    .iter()
                    .find_map(|w| widget(w, name))
            })
            .unwrap_or_else(|| panic!("Missing GTK control {name}"))
    };
    wait(|| win.width() >= 900 && win.height() >= 600 && get("room-navigation").is_mapped())?;
    let snapshot_window = |target: &gtk::Window, file: &str| -> Result<(), backend::Failure> {
        let settle = Instant::now();
        wait(|| settle.elapsed() >= Duration::from_millis(250))?;
        let paintable = gtk::WidgetPaintable::new(Some(target));
        let mut node = None;
        wait(|| {
            let snap = gtk::Snapshot::new();
            paintable.snapshot(&snap, target.width() as f64, target.height() as f64);
            node = snap.to_node();
            node.is_some()
        })?;
        target
            .renderer()
            .ok_or("Window renderer unavailable")?
            .render_texture(node.unwrap(), None)
            .save_to_png(out.join(file))?;
        Ok(())
    };
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceLight);
    snapshot_window(&win, "welcome-light.png")?;
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    snapshot_window(&win, "welcome-dark.png")?;
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceLight);
    win.set_default_size(520, 640);
    wait(|| win.width() <= 540 && get("room-navigation").is_mapped())?;
    snapshot_window(&win, "welcome-narrow.png")?;

    gtk::prelude::WidgetExt::activate_action(&win, "win.preferences", None)?;
    wait(|| {
        get("sign-in").is_mapped()
            && get("sso-sign-in").is_mapped()
            && get("homeserver").is_mapped()
    })?;
    let prefs = get("sign-in")
        .root()
        .and_downcast::<gtk::Window>()
        .ok_or("Preferences window unavailable")?;
    prefs.set_default_size(640, 620);
    wait(|| prefs.width() >= 600 && prefs.height() >= 580)?;
    snapshot_window(&prefs, "preferences-accounts.png")?;
    prefs.close();

    gtk::prelude::WidgetExt::activate_action(&win, "win.logs", None)?;
    wait(|| {
        get("logs-view").is_mapped()
            && get("logs-copy").is_mapped()
            && get("logs-clear").is_mapped()
    })?;
    let logs = get("logs-view")
        .root()
        .and_downcast::<gtk::Window>()
        .ok_or("Logs window unavailable")?;
    logs.close();

    win.close();
    Ok(())
}

#[test]
#[ignore = "requires tests/local_synapse.py and a graphical session"]
fn native_send_and_history() -> Result<(), backend::Failure> {
    if let Some(dir) = env::var_os("YARM_UI_ARTIFACTS_DIR") {
        return run_ui_layout_snapshot(dir);
    }
    gtk::init()?;
    let code = formatting::markup(
        "<pre><code class='language-rust'>fn main() { /* &lt;x&gt; */ }</code></pre>",
    );
    assert!(
        code.contains("foreground=") && code.contains("&lt;x&gt;"),
        "{code}"
    );
    let runtime = Arc::new(Runtime::new()?);
    let app = gtk::Application::builder()
        .application_id("org.example.MatrixNativeDev.Test")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gtk::gio::Cancellable::NONE)?;
    // Capture the normal GNotification wire format on the fixture's private bus.
    let bus = app.dbus_connection().ok_or("No test session bus")?;
    let interface = gtk::gio::DBusNodeInfo::for_xml(r#"<node><interface name="org.gtk.Notifications">
        <method name="AddNotification"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/></method>
        </interface></node>"#)?.lookup_interface("org.gtk.Notifications").unwrap();
    let notices = Rc::new(RefCell::new(Vec::new()));
    let captured = notices.clone();
    let registration = bus
        .register_object("/org/gtk/Notifications", &interface)
        .method_call(move |_, _, _, _, _, params, reply| {
            captured.borrow_mut().push(params);
            reply.return_value(None);
        })
        .build()?;
    let acquired = Rc::new(std::cell::Cell::new(false));
    let ready = acquired.clone();
    let owner = gtk::gio::bus_own_name_on_connection(
        &bus,
        "org.gtk.Notifications",
        gtk::gio::BusNameOwnerFlags::NONE,
        move |_, _| ready.set(true),
        |_, _| {},
    );
    wait(|| acquired.get())?;
    build(&app, runtime.clone());
    if env::var_os("MATRIX_TEST_DICTIONARY").is_some() {
        let checker = libspelling::Checker::default();
        checker.set_language("en_US");
        assert!(checker.check_word("hello"));
        assert!(!checker.check_word("helllo"));
        assert!(!checker.list_corrections("helllo").is_empty());
    }
    let win = app.windows()[0].clone();
    win.present();
    assert!(
        win.titlebar()
            .and_downcast::<gtk::HeaderBar>()
            .is_some_and(|bar| bar.shows_title_buttons())
    );
    let root = win.upcast_ref();
    let get = |name: &str| {
        widget(root, name)
            .or_else(|| {
                gtk::Window::list_toplevels()
                    .iter()
                    .find_map(|w| widget(w, name))
            })
            .unwrap_or_else(|| panic!("Missing GTK control {name}"))
    };
    if env::var_os("MATRIX_TEST_REOPEN").is_some() {
        let buf = get("composer")
            .downcast::<sourceview5::View>()
            .unwrap()
            .buffer();
        let reply = get("thread-reply").downcast::<gtk::Entry>().unwrap();
        wait(|| {
            buf.text(&buf.start_iter(), &buf.end_iter(), false) == "restart room draft"
                && reply.text() == "restart thread draft"
        })?;
        assert!(!get("history-forward").is_sensitive());
        assert!(
            get("room-details-text")
                .downcast::<gtk::Label>()
                .unwrap()
                .text()
                .contains("@peer:localhost")
        );
        assert!(get("chat-tabs").observe_children().n_items() >= 2);
        assert_eq!(
            get("color-scheme")
                .downcast::<gtk::DropDown>()
                .unwrap()
                .selected(),
            3
        );
        return Ok(());
    }
    get("homeserver")
        .downcast::<gtk::Entry>()
        .unwrap()
        .set_text(&format!(
            "http://127.0.0.1:{}",
            env::var("MATRIX_TEST_PORT")?
        ));
    get("username")
        .downcast::<gtk::Entry>()
        .unwrap()
        .set_text(&env::var("MATRIX_TEST_USER")?);
    get("password")
        .downcast::<gtk::PasswordEntry>()
        .unwrap()
        .set_text(&env::var("MATRIX_TEST_PASSWORD")?);
    let scale = env::var("MATRIX_TEST_SCALE")
        .ok()
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(1);
    get("remember-session")
        .downcast::<gtk::CheckButton>()
        .unwrap()
        .set_active(scale > 1);
    if env::var_os("MATRIX_TEST_HISTORY").is_some() {
        let target = (
            "@probe:localhost",
            env::var("MATRIX_TEST_ROOM")?,
            env::var("MATRIX_TEST_EVENT")?,
        )
            .to_variant();
        gtk::prelude::ActionGroupExt::activate_action(&app, "open-event", Some(&target));
    }
    assert!(get("sso-sign-in").is::<gtk::Button>());
    let sync_start = Instant::now();
    get("sign-in")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    let rooms = get("room-list").downcast::<gtk::ListView>().unwrap();
    let model = rooms.model().unwrap();
    let fixture_name = env::var("MATRIX_TEST_ROOM_NAME").unwrap_or_else(|_| "Fixture room".into());
    let row_for = |account: &str| {
        (0..model.n_items()).find(|&i| {
            model
                .item(i)
                .and_downcast::<gtk::StringObject>()
                .is_some_and(|v| v.string().contains(&fixture_name) && v.string().contains(account))
        })
    };
    wait(|| row_for("@probe:localhost").is_some())?;
    if env::var_os("MATRIX_TEST_RECOVERY_SETUP").is_some() {
        let create = get("setup-recovery").downcast::<gtk::Button>().unwrap();
        wait(|| create.is_mapped())?;
        create.emit_clicked();
        let key = get("history-recovery-key")
            .downcast::<gtk::PasswordEntry>()
            .unwrap();
        wait(|| !key.text().is_empty() && !key.is_editable())?;
        let saved_key = key.text();
        get("recovery-later")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        gtk::prelude::WidgetExt::activate_action(&win, "win.preferences", None)?;
        get("account-recovery")
            .downcast::<adw::ActionRow>()
            .unwrap()
            .activate();
        let key = get("history-recovery-key")
            .downcast::<gtk::PasswordEntry>()
            .unwrap();
        key.set_text(&saved_key);
        get("unlock-history")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        let done = get("recovery-later").downcast::<gtk::Button>().unwrap();
        wait(|| done.label().as_deref() == Some("Done"))?;
        done.emit_clicked();
        return Ok(());
    }
    get("recovery-later")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    let alerts = get("account-notifications")
        .downcast::<adw::SwitchRow>()
        .unwrap();
    assert!(alerts.is_active());
    alerts.set_active(false);
    assert!(!alerts.is_active());
    alerts.set_active(true);
    eprintln!(
        "Initial login to room list {:.1} ms",
        sync_start.elapsed().as_secs_f64() * 1000.
    );
    if env::var_os("MATRIX_TEST_HISTORY").is_some() {
        let older = get("history-backward").downcast::<gtk::Button>().unwrap();
        let newer = get("history-forward").downcast::<gtk::Button>().unwrap();
        let history = get("timeline")
            .downcast::<gtk::ListView>()
            .unwrap()
            .model()
            .unwrap();
        wait(|| older.is_sensitive() && newer.is_sensitive() && history.n_items() > 0)?;
        let before = history.n_items();
        newer.emit_clicked();
        wait(|| history.n_items() > before)?;
        let before_older = history.n_items();
        older.emit_clicked();
        wait(|| history.n_items() > before_older || !older.is_sensitive())?;
    }
    let switch = Instant::now();
    rooms.emit_by_name::<()>("activate", &[&row_for("@probe:localhost").unwrap()]);
    let messages = get("timeline").downcast::<gtk::ListView>().unwrap();
    wait(|| messages.model().unwrap().n_items() > 0)?;
    eprintln!(
        "First room switch {:.1} ms",
        switch.elapsed().as_secs_f64() * 1000.
    );
    if let Ok(other_id) = env::var("MATRIX_TEST_ACTIVITY_ROOM") {
        let has_body = |body: &str| {
            messages
                .model()
                .unwrap()
                .iter::<glib::Object>()
                .filter_map(Result::ok)
                .filter_map(|obj| obj.downcast::<glib::BoxedAnyObject>().ok())
                .any(|o| timeline_view::has_body(&o, body))
        };
        wait(|| has_body("Earlier conversation 0") && has_body("feasibility review"))?;
        let order = get("room-order").downcast::<gtk::DropDown>().unwrap();
        order.set_selected(1);
        let remote = runtime.block_on(session::login(
            format!("http://127.0.0.1:{}", env::var("MATRIX_TEST_PORT")?),
            "peer".into(),
            env::var("MATRIX_TEST_SECOND_PASSWORD")?,
            false,
            false,
            None,
        ))?;
        runtime.block_on(remote.client.sync_once(Default::default()))?;
        for (id, text) in [
            (env::var("MATRIX_TEST_ROOM")?, "Live in the open room"),
            (other_id, "Unread room moves up"),
        ] {
            let room = remote
                .client
                .get_room(&matrix_sdk::ruma::RoomId::parse(id)?)
                .ok_or("Missing activity fixture")?;
            let sent = runtime.block_on(async {
                room.send(
                    matrix_sdk::ruma::events::room::message::RoomMessageEventContent::text_plain(
                        text,
                    ),
                )
                .await
            })?;
            if text == "Live in the open room" {
                wait(|| has_body(text))?;
                use matrix_sdk::ruma::events::{
                    reaction::ReactionEventContent, relation::Annotation,
                };
                runtime.block_on(async {
                    room.send(ReactionEventContent::new(Annotation::new(
                        sent.response.event_id,
                        "👍".into(),
                    )))
                    .await
                })?;
                let reaction =
                    || widget(messages.upcast_ref(), "reaction-chip").and_downcast::<gtk::Button>();
                wait(|| {
                    reaction()
                        .is_some_and(|b| b.tooltip_text().as_deref() == Some("@peer:localhost"))
                })?;
                reaction().unwrap().emit_clicked();
                wait(|| {
                    reaction().is_some_and(|b| {
                        b.label().as_deref() == Some("👍 2")
                            && b.tooltip_text().is_some_and(|names| {
                                names.contains("@probe:localhost")
                                    && names.contains("@peer:localhost")
                            })
                    })
                })?;
            } else {
                wait(|| {
                    model
                        .item(1)
                        .and_downcast::<gtk::StringObject>()
                        .is_some_and(|s| {
                            s.string().starts_with("Activity ordering")
                                && s.string().contains("unread")
                        })
                })?;
            }
        }
        runtime.block_on(remote.remove())?;
        order.set_selected(0);
    }
    if env::var_os("MATRIX_TEST_RESIZE").is_some() {
        win.present();
        win.fullscreen();
        wait(|| win.is_fullscreen() && win.is_active() && win.width() == 1600)?;
        let settle = Instant::now();
        wait(|| settle.elapsed() > Duration::from_millis(800))?;
        let handle = get("room-list-divider");
        let bounds = handle.compute_bounds(&win).unwrap();
        let x = (bounds.x() + bounds.width() / 2.) as i32;
        let y = (bounds.y() + bounds.height() / 2.) as i32;
        assert_eq!(
            win.pick(x as f64, y as f64, gtk::PickFlags::DEFAULT),
            Some(handle.clone())
        );
        let before = handle.parent().unwrap().width();
        let mut pointer = std::process::Command::new("/usr/bin/python3")
            .arg("tests/compositor.py")
            .args([x, y, x + 120, y].map(|n| n.to_string()))
            .spawn()?;
        wait(|| pointer.try_wait().ok().flatten().is_some())?;
        assert!(pointer.wait()?.success());
        assert!(
            handle.parent().unwrap().width() > before + 80,
            "Divider did not resize"
        );
        win.unfullscreen();
        wait(|| !win.is_fullscreen())?;
    }
    let snapshot = |path: std::ffi::OsString| -> Result<(), backend::Failure> {
        let paintable = gtk::WidgetPaintable::new(Some(&win));
        let mut node = None;
        wait(|| {
            let snap = gtk::Snapshot::new();
            paintable.snapshot(&snap, win.width() as f64, win.height() as f64);
            node = snap.to_node();
            node.is_some()
        })?;
        win.renderer()
            .ok_or("Window renderer unavailable")?
            .render_texture(node.unwrap(), None)
            .save_to_png(path)?;
        Ok(())
    };
    if env::var_os("MATRIX_TEST_DRAG_COPY").is_some() {
        win.present();
        wait(|| messages.is_mapped())?;
        get("import-room-layout")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        wait(|| {
            (0..model.n_items()).any(|i| {
                model
                    .item(i)
                    .and_downcast::<gtk::StringObject>()
                    .is_some_and(|s| s.string().ends_with("Research"))
            })
        })?;
        check_timeline_copy(&win, &messages, false)?;
        if let Some(path) = env::var_os("MATRIX_TEST_DARK_SCREENSHOT") {
            get("color-scheme")
                .downcast::<gtk::DropDown>()
                .unwrap()
                .set_selected(2);
            let repaint = Instant::now();
            wait(|| repaint.elapsed() >= Duration::from_millis(350))?;
            snapshot(path)?;
        }
        get("show-bubbles")
            .downcast::<adw::SwitchRow>()
            .unwrap()
            .set_active(false);
        return check_timeline_copy(&win, &messages, true);
    }
    let buffer = get("composer")
        .downcast::<sourceview5::View>()
        .unwrap()
        .buffer();
    let editor = get("composer").downcast::<sourceview5::View>().unwrap();
    if env::var_os("MATRIX_TEST_COMPOSER_ONLY").is_some() {
        return exercise_long_message(&editor, &get);
    }
    buffer.set_text(":wave");
    buffer.place_cursor(&buffer.end_iter());
    let suggestions = get("emoji-suggestions");
    wait(|| suggestions.is_visible())?;
    let controls = editor.observe_controllers();
    let handled = controls
        .iter::<glib::Object>()
        .filter_map(Result::ok)
        .filter_map(|c| c.downcast::<gtk::EventControllerKey>().ok())
        .any(|c| {
            c.emit_by_name::<bool>(
                "key-pressed",
                &[&gtk::gdk::Key::Tab, &0u32, &gtk::gdk::ModifierType::empty()],
            )
        });
    assert!(handled);
    assert!(
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .contains('👋')
    );
    let grammar = get("grammar-toggle")
        .downcast::<gtk::CheckButton>()
        .unwrap();
    get("grammar-endpoint")
        .downcast::<gtk::Entry>()
        .unwrap()
        .set_text("http://127.0.0.1:0/check");
    grammar.set_active(true);
    wait(|| {
        get("grammar-results")
            .first_child()
            .and_downcast::<gtk::Label>()
            .is_some_and(|l| l.text() == "LanguageTool unavailable")
    })?;
    grammar.set_active(false);
    buffer.set_text("");
    let autostart = get("autostart-toggle")
        .downcast::<gtk::CheckButton>()
        .unwrap();
    let launcher = glib::user_config_dir().join("autostart/org.example.MatrixNativeDev.desktop");
    autostart.set_active(true);
    assert!(std::fs::read_to_string(&launcher)?.contains("Exec=yarm"));
    autostart.set_active(false);
    assert!(!launcher.exists());
    if scale == 1 {
        attachments::exercise(&win, &editor, &get("connection-status").downcast().unwrap())?;
    }
    if scale == 1 {
        let font = get("font-family")
            .downcast::<gtk::FontDialogButton>()
            .unwrap();
        let size = get("font-size").downcast::<gtk::SpinButton>().unwrap();
        font.set_font_desc(&gtk::pango::FontDescription::from_string("Serif"));
        size.set_value(15.);
        gtk::prelude::ActionGroupExt::activate_action(&app, "larger-text", None);
        assert_eq!(size.value_as_int(), 16);
        let saved_font = glib::user_config_dir().join("matrix-native-dev/font");
        assert_eq!(std::fs::read_to_string(&saved_font)?, "Serif 16");
        wait(|| {
            editor
                .pango_context()
                .font_description()
                .and_then(|d| d.family())
                .is_some_and(|f| f.as_str() == "Serif")
        })?;
        let initial_pixels = editor.pango_context().font_description().unwrap().size();
        gtk::prelude::ActionGroupExt::activate_action(&app, "smaller-text", None);
        assert_eq!(size.value_as_int(), 15);
        wait(|| {
            editor
                .pango_context()
                .font_description()
                .is_some_and(|d| d.size() < initial_pixels)
        })?;
        let restored = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let settings = gtk::Settings::for_display(&gtk::prelude::WidgetExt::display(&win));
        settings.reset_property("gtk-font-name");
        appearance::install(
            &win.clone().downcast::<gtk::ApplicationWindow>().unwrap(),
            &restored,
        );
        assert_eq!(settings.gtk_font_name().as_deref(), Some("Serif 15"));
        get("system-font")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        assert!(!saved_font.exists());
        let premium = get("grammar-premium")
            .downcast::<gtk::CheckButton>()
            .unwrap();
        premium.set_active(true);
        let key = get("premium-key").downcast::<gtk::PasswordEntry>().unwrap();
        wait(|| key.parent().unwrap().is_sensitive())?;
        get("premium-email")
            .downcast::<gtk::Entry>()
            .unwrap()
            .set_text("fixture@example.test");
        key.set_text("fixture-only");
        get("premium-save")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        let status = get("premium-status").downcast::<gtk::Label>().unwrap();
        wait(|| status.text() == "Credentials saved")?;
        let restored = gtk::Box::new(gtk::Orientation::Vertical, 0);
        grammar::install(&sourceview5::Buffer::new(None), &restored, runtime.clone());
        let again = |name| widget(restored.upcast_ref(), name).unwrap();
        again("grammar-premium")
            .downcast::<gtk::CheckButton>()
            .unwrap()
            .set_active(true);
        wait(|| {
            again("premium-key")
                .downcast::<gtk::PasswordEntry>()
                .unwrap()
                .text()
                == "fixture-only"
        })?;
        assert_eq!(
            again("premium-email")
                .downcast::<gtk::Entry>()
                .unwrap()
                .text(),
            "fixture@example.test"
        );
        get("premium-forget")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        wait(|| status.text() == "Credentials cleared" && key.text().is_empty())?;
        premium.set_active(false);
    }
    let pss = || -> Result<String, backend::Failure> {
        Ok(std::fs::read_to_string("/proc/self/smaps_rollup")?
            .lines()
            .find(|l| l.starts_with("Pss:"))
            .unwrap_or("unknown")
            .to_owned())
    };
    eprintln!("One account foreground {}", pss()?);
    win.present();
    wait(|| win.is_active())?;
    win.minimize();
    wait(|| !win.is_active())?;
    assert!(win.is_visible() && win.is_mapped());
    eprintln!("Minimized {}", pss()?);
    let restore = || -> Result<(), backend::Failure> {
        win.unminimize();
        win.present();
        if env::var_os("MATRIX_TEST_COMPOSITOR_BUS").is_some() && !win.is_active() {
            let status = std::process::Command::new("/usr/bin/python3")
                .args(["tests/compositor.py", "restore"])
                .status()?;
            assert!(status.success());
        }
        wait(|| win.is_active())
    };
    let mut warm = Vec::new();
    for _ in 0..8 {
        let start = Instant::now();
        restore()?;
        warm.push(start.elapsed().as_secs_f64() * 1000.);
        win.minimize();
        wait(|| !win.is_active())?;
        assert!(win.is_visible() && win.is_mapped());
    }
    restore()?;
    eprintln!("Warm window milliseconds {warm:?}");
    if scale == 1 {
        let saved = glib::user_data_dir().join("matrix-native-dev/accounts");
        get("remember-session")
            .downcast::<gtk::CheckButton>()
            .unwrap()
            .set_active(true);
        get("password")
            .downcast::<gtk::PasswordEntry>()
            .unwrap()
            .set_text(&env::var("MATRIX_TEST_PASSWORD")?);
        get("sign-in")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        wait(|| {
            get("connection-status")
                .downcast::<gtk::Label>()
                .unwrap()
                .text()
                == "Account already active"
        })?;
        wait(|| saved.read_dir().is_ok_and(|mut dirs| dirs.next().is_none()))?;
        get("remember-session")
            .downcast::<gtk::CheckButton>()
            .unwrap()
            .set_active(false);
    }
    if env::var_os("MATRIX_TEST_RESTART").is_some() {
        get("remember-session")
            .downcast::<gtk::CheckButton>()
            .unwrap()
            .set_active(true);
    }
    buffer.set_text("Unsent account-specific draft");
    get("username")
        .downcast::<gtk::Entry>()
        .unwrap()
        .set_text("peer");
    get("password")
        .downcast::<gtk::PasswordEntry>()
        .unwrap()
        .set_text(&env::var("MATRIX_TEST_SECOND_PASSWORD")?);
    get("sign-in")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait(|| row_for("@peer:localhost").is_some())?;
    get("recovery-later")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    rooms.emit_by_name::<()>("activate", &[&row_for("@peer:localhost").unwrap()]);
    assert_eq!(buffer.char_count(), 0);
    let tabs = get("chat-tabs");
    let use_tabs = get("use-chat-tabs").downcast::<adw::SwitchRow>().unwrap();
    use_tabs.set_active(false);
    assert!(!tabs.is_visible());
    use_tabs.set_active(true);
    assert!(tabs.is_visible());
    tabs.first_child()
        .unwrap()
        .first_child()
        .and_downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    assert_eq!(
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .as_str(),
        "Unsent account-specific draft"
    );
    if scale > 1 {
        wait(|| model.n_items() >= scale + 2)?;
    }
    let group_name = get("group-name").downcast::<gtk::Entry>().unwrap();
    group_name.set_text("Personal");
    get("group-create")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    let selection = model.clone().downcast::<gtk::MultiSelection>().unwrap();
    selection.select_item(row_for("@probe:localhost").unwrap(), true);
    fn find(w: &gtk::Widget, account: &str, room: &str) -> Option<gtk::Widget> {
        if w.widget_name() == "room-item"
            && w.tooltip_text()
                .is_some_and(|s| s.contains(account) && s.starts_with(room))
        {
            return Some(w.clone());
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            if let Some(row) = find(&c, account, room) {
                return Some(row);
            }
            child = c.next_sibling();
        }
        None
    }
    let drop_room = |account: &str,
                     group: &str,
                     neighbor: Option<(&str, bool)>|
     -> Result<(), backend::Failure> {
        let index = row_for(account).unwrap();
        rooms.scroll_to(index, gtk::ListScrollFlags::NONE, None);
        wait(|| find(rooms.upcast_ref(), account, &fixture_name).is_some())?;
        let source = find(rooms.upcast_ref(), account, &fixture_name)
            .unwrap()
            .observe_controllers()
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .find_map(|o| o.downcast::<gtk::DragSource>().ok())
            .unwrap();
        assert!(
            source
                .emit_by_name::<Option<gtk::gdk::ContentProvider>>("prepare", &[&0., &0.])
                .is_some()
        );
        rooms.scroll_to(0, gtk::ListScrollFlags::NONE, None);
        let name = format!("room-group-{group}");
        let target = || match neighbor {
            Some((other, _)) => find(rooms.upcast_ref(), other, &fixture_name),
            None => widget(rooms.upcast_ref(), &name),
        };
        wait(|| target().is_some_and(|w| w.height() > 0))?;
        let target = target().unwrap();
        let y = if neighbor.is_some_and(|(_, after)| after) {
            f64::from(target.height())
        } else {
            0.
        };
        let dest = target
            .observe_controllers()
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .find_map(|o| o.downcast::<gtk::DropTarget>().ok())
            .unwrap();
        assert!(dest.emit_by_name::<bool>(
            "drop",
            &[
                &glib::BoxedValue("matrix-native-sidebar".to_value()),
                &0.,
                &y
            ]
        ));
        Ok(())
    };
    {
        let bulk_start = Instant::now();
        get("bulk-move")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        let search = get("bulk-search").downcast::<gtk::SearchEntry>().unwrap();
        let choices = get("bulk-list");
        wait(|| choices.is_mapped())?;
        eprintln!(
            "Bulk move picker mapped in {:.1} ms",
            bulk_start.elapsed().as_secs_f64() * 1000.
        );
        fn choice(w: &gtk::Widget, label: &str) -> Option<gtk::CheckButton> {
            if let Some(check) = w.downcast_ref::<gtk::CheckButton>()
                && check.label().as_deref() == Some(label)
            {
                return Some(check.clone());
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                if let Some(check) = choice(&c, label) {
                    return Some(check);
                }
                child = c.next_sibling();
            }
            None
        }
        let apply = get("bulk-apply").downcast::<gtk::Button>().unwrap();
        for owner in ["@probe:localhost", "@peer:localhost"] {
            search.set_text(owner);
            let name = format!("{fixture_name}\n{owner}");
            let other = if owner == "@probe:localhost" {
                "@peer:localhost"
            } else {
                "@probe:localhost"
            };
            wait(|| {
                choice(&choices, &name).is_some()
                    && choice(&choices, &format!("{fixture_name}\n{other}")).is_none()
            })?;
            choice(&choices, &name).unwrap().set_active(true);
        }
        assert_eq!(apply.label().as_deref(), Some("Move (2)"));
        get("bulk-destination")
            .downcast::<gtk::DropDown>()
            .unwrap()
            .set_selected(1);
        apply.emit_clicked();
        let boundary = (0..model.n_items())
            .position(|i| {
                model
                    .item(i)
                    .and_downcast::<gtk::StringObject>()
                    .is_some_and(|s| s.string().ends_with(" Ungrouped"))
            })
            .unwrap() as u32;
        for owner in ["@probe:localhost", "@peer:localhost"] {
            assert!(row_for(owner).unwrap() < boundary);
        }
    }
    if env::var_os("MATRIX_TEST_COMPOSITOR_BUS").is_some() {
        win.present();
        win.fullscreen();
        wait(|| win.is_active() && win.is_fullscreen() && win.width() == 1600)?;
        let click = |owner: &str, modifier: &str| -> Result<(), backend::Failure> {
            let row = find(rooms.upcast_ref(), owner, &fixture_name).unwrap();
            let rect = row.compute_bounds(&win).unwrap();
            let mut child = std::process::Command::new("/usr/bin/python3")
                .args(["tests/compositor.py", "click", modifier])
                .args(
                    [rect.x() + 30., rect.y() + rect.height() / 2.].map(|v| (v as i32).to_string()),
                )
                .spawn()?;
            wait(|| child.try_wait().ok().flatten().is_some())?;
            assert!(child.wait()?.success());
            Ok(())
        };
        click("@probe:localhost", "plain")?;
        click("@peer:localhost", "ctrl")?;
        assert_eq!(selection.selection().size(), 2, "Ctrl-click adds a room");
        click("@peer:localhost", "ctrl")?;
        assert_eq!(selection.selection().size(), 1, "Ctrl-click removes a room");
        click("@probe:localhost", "plain")?;
        click("@peer:localhost", "shift")?;
        assert_eq!(
            selection.selection().size(),
            2,
            "Shift-click selects a range"
        );
        let source = find(rooms.upcast_ref(), "@peer:localhost", &fixture_name).unwrap();
        let coords = [source, get("room-group-")].map(|w| {
            let r = w.compute_bounds(&win).unwrap();
            [(r.x() + 30.) as i32, (r.y() + r.height() / 2.) as i32]
        });
        let mut drag = std::process::Command::new("/usr/bin/python3")
            .arg("tests/compositor.py")
            .args(coords.into_iter().flatten().map(|n| n.to_string()))
            .spawn()?;
        wait(|| drag.try_wait().ok().flatten().is_some())?;
        assert!(drag.wait()?.success());
        win.unfullscreen();
    } else {
        selection.select_item(row_for("@probe:localhost").unwrap(), true);
        selection.select_item(row_for("@peer:localhost").unwrap(), false);
        drop_room("@peer:localhost", "", None)?;
    }
    for owner in ["@probe:localhost", "@peer:localhost"] {
        let index = row_for(owner).unwrap();
        assert!(index > 1 && selection.is_selected(index));
    }
    selection.select_item(row_for("@probe:localhost").unwrap(), true);
    drop_room("@probe:localhost", "Personal", None)?;
    let group = get("room-group-Personal");
    widget(&group, "group-remove")
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    assert!(widget(root, "room-group-Personal").is_none());
    assert!(row_for("@probe:localhost").is_some());
    group_name.set_text("Personal");
    get("group-create")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    drop_room("@probe:localhost", "Personal", None)?;
    assert_eq!(row_for("@probe:localhost"), Some(1));
    selection.select_item(0, true);
    rooms.emit_by_name::<()>("activate", &[&0u32]);
    assert!(row_for("@probe:localhost").is_none());
    assert!(row_for("@peer:localhost").is_some());
    let edit = get("group-inline-rename")
        .downcast::<gtk::MenuButton>()
        .unwrap();
    let field = widget(edit.popover().unwrap().upcast_ref(), "group-inline-name")
        .and_downcast::<gtk::Entry>()
        .unwrap();
    field.set_text("Research");
    field.emit_activate();
    assert!(
        model
            .item(0)
            .and_downcast::<gtk::StringObject>()
            .unwrap()
            .string()
            .contains("Research")
    );
    rooms.emit_by_name::<()>("activate", &[&0u32]);
    assert_eq!(row_for("@probe:localhost"), Some(1));

    let index = (0..model.n_items())
        .find(|&i| {
            model
                .item(i)
                .and_downcast::<gtk::StringObject>()
                .is_some_and(|s| s.string() == "▾ Ungrouped")
        })
        .unwrap();
    let expanded = model.n_items();
    rooms.emit_by_name::<()>("activate", &[&index]);
    assert!(model.n_items() < expanded);
    rooms.emit_by_name::<()>("activate", &[&index]);
    assert_eq!(model.n_items(), expanded);
    selection.select_item(row_for("@peer:localhost").unwrap(), true);
    group_name.set_text("Research");
    drop_room("@peer:localhost", "Research", None)?;
    let before = row_for("@probe:localhost").unwrap();
    drop_room(
        "@probe:localhost",
        "Research",
        Some(("@peer:localhost", before == 1)),
    )?;
    assert_ne!(before, row_for("@probe:localhost").unwrap());
    let room_line = get("room-item");
    let account = widget(&room_line, "room-account-label").unwrap();
    let bubbles = get("show-bubbles").downcast::<adw::SwitchRow>().unwrap();
    let compact = get("compact-mode").downcast::<adw::SwitchRow>().unwrap();
    for dense in [true, false] {
        compact.set_active(dense);
        assert_eq!(account.is_visible(), !dense);
        assert!(room_line.tooltip_text().unwrap().contains("@"));
        for shown in [false, true] {
            bubbles.set_active(shown);
            assert_eq!(win.has_css_class("classic-messages"), !shown);
            assert_eq!(win.has_css_class("compact"), dense);
        }
    }
    let scheme = get("color-scheme").downcast::<gtk::DropDown>().unwrap();
    scheme.set_selected(3);
    assert!(adw::StyleManager::default().is_dark());
    #[allow(
        deprecated,
        reason = "GTK 4.12 exposes named palette colors through StyleContext"
    )]
    let background = win.style_context().lookup_color("window_bg_color");
    assert_eq!(background, Some(gtk::gdk::RGBA::parse("#0c122b").unwrap()));
    gtk::prelude::WidgetExt::activate_action(&win, "win.about", None)?;
    let about = gtk::Window::list_toplevels()
        .into_iter()
        .find_map(|w| w.downcast::<adw::AboutWindow>().ok())
        .unwrap();
    assert_eq!(about.version(), env!("CARGO_PKG_VERSION"));
    assert_eq!(about.application_icon(), "org.example.MatrixNativeDev");
    assert_eq!(about.developer_name(), "Sebastian Buschjäger");
    assert_eq!(about.website(), "https://github.com/sbuschjaeger/yarm");
    about.close();
    scheme.set_selected(2);
    assert!(adw::StyleManager::default().is_dark());
    scheme.set_selected(1);
    assert!(!adw::StyleManager::default().is_dark());
    scheme.set_selected(0);
    let start = Instant::now();
    gtk::prelude::WidgetExt::activate_action(&win, "win.search", None)?;
    let entry = get("search-query").downcast::<gtk::Entry>().unwrap();
    let results = get("search-results").downcast::<gtk::ListView>().unwrap();
    wait(|| entry.is_mapped())?;
    eprintln!(
        "Quick switcher opened {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.
    );
    if let Some(path) = env::var_os("MATRIX_TEST_OVERLAY_SCREENSHOT") {
        let frame = Instant::now();
        wait(|| frame.elapsed() >= Duration::from_millis(300))?;
        snapshot(path)?;
    }
    entry.set_text("superseded");
    entry.set_text("feasib");
    let start = Instant::now();
    wait(|| results.model().unwrap().n_items() > 0)?;
    eprintln!(
        "Prefix message search including debounce {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.
    );
    entry.set_text(if env::var_os("MATRIX_TEST_HISTORY").is_some() {
        "feasibility: review"
    } else {
        "feasibility: ()"
    });
    wait(|| results.model().unwrap().n_items() > 0)?;
    entry.set_text("feasibility");
    let start = Instant::now();
    wait(|| results.model().unwrap().n_items() > 0)?;
    eprintln!(
        "Message search including debounce {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.
    );
    let mut latencies = Vec::new();
    for _ in 0..20 {
        entry.set_text("");
        let start = Instant::now();
        entry.set_text("feasibility");
        wait(|| results.model().unwrap().n_items() > 0)?;
        latencies.push(start.elapsed().as_secs_f64() * 1000.);
    }
    latencies.sort_by(f64::total_cmp);
    eprintln!(
        "Search with 200 ms debounce p50 {:.1} ms p95 {:.1} ms",
        latencies[9], latencies[18]
    );
    results.emit_by_name::<()>("activate", &[&0u32]);
    wait(|| messages.model().unwrap().n_items() > 0)?;
    let target = (
        String::from("@probe:localhost"),
        env::var("MATRIX_TEST_ROOM")?,
        env::var("MATRIX_TEST_EVENT")?,
    )
        .to_variant();
    gtk::prelude::ActionGroupExt::activate_action(&app, "open-event", Some(&target));
    wait(|| messages.model().unwrap().n_items() > 0)?;
    rooms.emit_by_name::<()>("activate", &[&row_for("@probe:localhost").unwrap()]);
    wait(|| messages.model().unwrap().n_items() > 0)?;
    let tabs = get("chat-tabs");
    assert_ne!(tabs.first_child(), tabs.last_child());
    win.set_default_size(1200, 740);
    wait(|| win.width() > 1000)?;
    let thread_start = Instant::now();
    gtk::prelude::WidgetExt::activate_action(
        &win,
        "win.open-thread",
        Some(&env::var("MATRIX_TEST_EVENT")?.to_variant()),
    )?;
    let replies = get("thread-messages").downcast::<gtk::ListView>().unwrap();
    wait(|| {
        replies.is_mapped()
            && replies.model().unwrap().n_items() > 0
            && get("thread-send").is_sensitive()
    })?;
    eprintln!(
        "First thread to content and enabled reply {:.1} ms",
        thread_start.elapsed().as_secs_f64() * 1000.
    );
    if env::var_os("MATRIX_TEST_A11Y").is_some() {
        let mut probe = std::process::Command::new("/usr/bin/python3")
            .arg("tests/accessibility.py")
            .spawn()?;
        wait(|| probe.try_wait().ok().flatten().is_some())?;
        assert!(probe.wait()?.success());
    }
    let reply = get("thread-reply").downcast::<gtk::Entry>().unwrap();
    reply.set_text("A reply from the thread pane");
    reply.emit_activate();
    wait(|| reply.text().is_empty() && replies.model().unwrap().n_items() > 1)?;
    get("thread-close")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    fn thread_button(w: &gtk::Widget) -> Option<gtk::Button> {
        if let Some(b) = w.downcast_ref::<gtk::Button>()
            && b.is_visible()
            && b.has_css_class("thread-link")
            && b.action_name().as_deref() == Some("win.open-thread")
        {
            return Some(b.clone());
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            if let Some(b) = thread_button(&c) {
                return Some(b);
            }
            child = c.next_sibling();
        }
        None
    }
    wait(|| thread_button(messages.upcast_ref()).is_some())?;
    let reopen = Instant::now();
    thread_button(messages.upcast_ref()).unwrap().emit_clicked();
    wait(|| replies.model().unwrap().n_items() > 1 && get("thread-send").is_sensitive())?;
    eprintln!(
        "Thread reopen to cached replies {:.1} ms",
        reopen.elapsed().as_secs_f64() * 1000.
    );
    if let Some(path) = env::var_os("MATRIX_TEST_SCREENSHOT") {
        snapshot(path)?;
    }
    if let Some(path) = env::var_os("MATRIX_TEST_DARK_SCREENSHOT") {
        scheme.set_selected(2);
        let frame = Instant::now();
        wait(|| frame.elapsed() >= Duration::from_millis(350))?;
        snapshot(path)?;
        scheme.set_selected(0);
    }
    let nav = get("room-navigation")
        .downcast::<adw::OverlaySplitView>()
        .unwrap();
    win.set_default_size(520, 640);
    wait(|| nav.is_collapsed() && !nav.shows_sidebar() && get("composer").is_mapped())?;
    if let Some(path) = env::var_os("MATRIX_TEST_NARROW_SCREENSHOT") {
        let start = Instant::now();
        wait(|| start.elapsed() >= Duration::from_millis(350))?;
        snapshot(path)?;
    }
    get("show-rooms")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait(|| nav.shows_sidebar())?;
    rooms.emit_by_name::<()>("activate", &[&row_for("@probe:localhost").unwrap()]);
    wait(|| !nav.shows_sidebar() && messages.model().unwrap().n_items() > 0)?;
    win.set_default_size(960, 640);
    let memory = std::fs::read_to_string("/proc/self/smaps_rollup")?;
    eprintln!(
        "Sidebar rows {}; foreground {}",
        model.n_items(),
        memory
            .lines()
            .find(|l| l.starts_with("Pss:"))
            .unwrap_or("unknown")
    );
    if scale > 1 {
        let frames = Rc::new(RefCell::new(Vec::new()));
        let nav_scroll = rooms
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .unwrap();
        let adjustment = nav_scroll.vadjustment();
        let frames_copy = frames.clone();
        let sampling = glib::MainLoop::new(None, false);
        let stop_sampling = sampling.clone();
        win.add_tick_callback(move |_, clock| {
            let mut samples = frames_copy.borrow_mut();
            samples.push(clock.frame_time());
            adjustment.set_value((samples.len() * 12) as f64);
            if samples.len() == 121 {
                stop_sampling.quit();
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        let timeout = glib::timeout_add_local_once(
            Duration::from_secs(30),
            glib::clone!(
                #[strong]
                sampling,
                move || sampling.quit()
            ),
        );
        sampling.run();
        if frames.borrow().len() != 121 {
            return Err("Scroll frame sampling timed out".into());
        }
        timeout.remove();
        let mut deltas = frames
            .borrow()
            .windows(2)
            .map(|p| p[1] - p[0])
            .collect::<Vec<_>>();
        deltas.sort_unstable();
        eprintln!(
            "Room scrolling frame intervals p50/p95/max (µs) {} {} {}",
            deltas[59], deltas[113], deltas[119]
        );
        fn cpu_ticks() -> Result<u64, backend::Failure> {
            let stat = std::fs::read_to_string("/proc/self/stat")?;
            let fields = stat
                .rsplit_once(')')
                .ok_or("Missing stat fields")?
                .1
                .split_whitespace()
                .collect::<Vec<_>>();
            Ok(fields[11].parse::<u64>()? + fields[12].parse::<u64>()?)
        }
        let clock = std::process::Command::new("getconf")
            .arg("CLK_TCK")
            .output()?;
        let hz: f64 = std::str::from_utf8(&clock.stdout)?.trim().parse()?;
        let start = Instant::now();
        let ticks = cpu_ticks()?;
        let idle = glib::MainLoop::new(None, false);
        glib::timeout_add_local_once(
            Duration::from_secs(30),
            glib::clone!(
                #[strong]
                idle,
                move || idle.quit()
            ),
        );
        idle.run();
        eprintln!(
            "Idle CPU over 30 seconds {:.2}% of one core",
            (cpu_ticks()? - ticks) as f64 / hz / start.elapsed().as_secs_f64() * 100.
        );
        let disk = std::process::Command::new("du")
            .args(["-sk"])
            .arg(glib::user_data_dir().join("matrix-native-dev"))
            .output()?;
        eprintln!(
            "Account data KiB {}",
            String::from_utf8_lossy(&disk.stdout)
                .split_whitespace()
                .next()
                .unwrap_or("unknown")
        );
    }
    buffer.set_text("Native **send** smoke test");
    get("send-message")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait(|| buffer.char_count() == 0)?;
    let server = format!("http://127.0.0.1:{}", env::var("MATRIX_TEST_PORT")?);
    runtime.block_on(async {
        let peer = session::login(
            server,
            env::var("MATRIX_TEST_USER")?,
            env::var("MATRIX_TEST_PASSWORD")?,
            false,
            false,
            None,
        )
        .await?;
        use matrix_sdk_ui::timeline::RoomExt;
        let room_id = matrix_sdk::ruma::RoomId::parse(env::var("MATRIX_TEST_ROOM")?)?;
        tokio::time::timeout(Duration::from_secs(35), async {
            loop {
                peer.client
                    .sync_once(matrix_sdk::config::SyncSettings::default())
                    .await?;
                if let Some(room) = peer.client.get_room(&room_id) {
                    let timeline = room.timeline().await?;
                    timeline.paginate_backwards(12).await?;
                    if timeline
                        .items()
                        .await
                        .iter()
                        .filter_map(|i| i.as_event())
                        .any(|e| {
                            e.content()
                                .as_message()
                                .is_some_and(|m| m.body() == "Native **send** smoke test" && matches!(m.msgtype(), matrix_sdk::ruma::events::room::message::MessageType::Text(t) if t.formatted.as_ref().is_some_and(|f| f.body.contains("<strong>send</strong>"))))
                        })
                    {
                        let thread_id =
                            matrix_sdk::ruma::EventId::parse(env::var("MATRIX_TEST_EVENT")?)?;
                        let thread = room
                            .timeline_builder()
                            .with_focus(matrix_sdk_ui::timeline::TimelineFocus::Thread {
                                thread_id: thread_id.clone(),
                            })
                            .build()
                            .await?;
                        thread.paginate_backwards(20).await?;
                        assert!(
                            thread
                                .items()
                                .await
                                .iter()
                                .filter_map(|i| i.as_event())
                                .any(|event| event.content().thread_root().as_ref()
                                    == Some(&thread_id)
                                    && event.content().as_message().is_some_and(
                                        |m| m.body() == "A reply from the thread pane"
                                    ))
                        );
                        break;
                    }
                }
            }
            Ok::<_, backend::Failure>(())
        })
        .await
        .map_err(|_| "The second device did not see the main chat message")??;
        peer.remove().await
    })?;
    wait(|| {
        notices.borrow().iter().any(|note| {
            note.child_value(1)
                .str()
                .is_some_and(|id| id.starts_with("@peer:localhost/"))
        })
    })?;
    let received = notices.borrow();
    let note = received
        .iter()
        .find(|n| {
            n.child_value(1)
                .str()
                .is_some_and(|id| id.starts_with("@peer:localhost/"))
        })
        .unwrap();
    let fields = glib::VariantDict::new(Some(&note.child_value(2)));
    assert!(!fields.contains("body"));
    assert_eq!(
        fields.lookup::<String>("default-action")?.as_deref(),
        Some("app.open-room")
    );
    let target = fields
        .lookup::<(String, String, String)>("default-action-target")?
        .ok_or("Missing notification target")?;
    assert_eq!(target.0, "@peer:localhost");
    assert_eq!(target.1, env::var("MATRIX_TEST_ROOM")?);
    assert_eq!(
        received
            .iter()
            .filter(|n| n.child_value(1) == note.child_value(1))
            .count(),
        1
    );
    drop(received);
    gtk::prelude::ActionGroupExt::activate_action(&app, "open-room", Some(&target.to_variant()));
    wait(|| {
        get("room-details-text")
            .downcast::<gtk::Label>()
            .unwrap()
            .text()
            .contains("@peer:localhost")
            && !get("history-forward").is_sensitive()
            && messages.model().unwrap().n_items() > 0
    })?;
    wait(|| {
        find(rooms.upcast_ref(), "@peer:localhost", &fixture_name)
            .is_some_and(|w| w.has_css_class("active-room"))
    })?;
    rooms.emit_by_name::<()>("activate", &[&row_for("@probe:localhost").unwrap()]);
    wait(|| messages.model().unwrap().n_items() > 0)?;

    if env::var_os("MATRIX_TEST_HISTORY").is_some() {
        win.present();
        wait(|| win.is_active())?;
        let scroll = messages
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .unwrap()
            .vadjustment();
        scroll.set_value(scroll.upper());
        wait(|| scroll.upper() - scroll.value() - scroll.page_size() < 24.)?;
        let verify_read = runtime.spawn(async move {
            use matrix_sdk::ruma::events::receipt::{ReceiptThread, ReceiptType};
            let peer = session::login(
                format!("http://127.0.0.1:{}", env::var("MATRIX_TEST_PORT")?),
                "peer".into(),
                env::var("MATRIX_TEST_SECOND_PASSWORD")?,
                false,
                false,
                None,
            )
            .await?;
            peer.client.sync_once(Default::default()).await?;
            let room = peer
                .client
                .get_room(&matrix_sdk::ruma::RoomId::parse(env::var(
                    "MATRIX_TEST_ROOM",
                )?)?)
                .ok_or("Missing room on receipt observer")?;
            let id = room
                .send(
                    matrix_sdk::ruma::events::room::message::RoomMessageEventContent::text_plain(
                        "Read receipt check",
                    ),
                )
                .await?
                .response
                .event_id;
            let user = matrix_sdk::ruma::user_id!("@probe:localhost");
            tokio::time::timeout(Duration::from_secs(30), async {
                loop {
                    peer.client
                        .sync_once(
                            matrix_sdk::config::SyncSettings::default()
                                .timeout(Duration::from_secs(1)),
                        )
                        .await?;
                    for thread in [ReceiptThread::Unthreaded, ReceiptThread::Main] {
                        if room
                            .load_user_receipt(ReceiptType::Read, &thread, user)
                            .await?
                            .is_some_and(|(e, _)| e == id)
                        {
                            return Ok::<_, backend::Failure>(());
                        }
                    }
                }
            })
            .await
            .map_err(|_| "Peer never observed public read receipt for the live message")??;
            peer.remove().await?;
            Ok::<_, backend::Failure>(id)
        });
        wait(|| verify_read.is_finished())?;
        let id = runtime.block_on(verify_read)??;
        assert!(!notices.borrow().iter().any(|note| {
            note.child_value(1)
                .str()
                .is_some_and(|s| s.starts_with("@probe:localhost/") && s.ends_with(id.as_str()))
        }));
    }

    if scale == 1 {
        group_name.set_text("Work");
        get("group-create")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        wait(|| widget(root, "room-group-Work").is_some())?;
        let src = get("room-group-Work")
            .observe_controllers()
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .find_map(|c| c.downcast::<gtk::DragSource>().ok())
            .ok_or("Missing group drag source")?;
        let dest = get("room-group-Research")
            .observe_controllers()
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .find_map(|c| c.downcast::<gtk::DropTarget>().ok())
            .ok_or("Missing group drop target")?;
        assert!(
            src.emit_by_name::<Option<gtk::gdk::ContentProvider>>("prepare", &[&0., &0.])
                .is_some()
        );
        assert!(dest.emit_by_name::<bool>(
            "drop",
            &[
                &glib::BoxedValue("matrix-native-sidebar".to_value()),
                &0.,
                &0.
            ]
        ));
        get("room-order")
            .downcast::<gtk::DropDown>()
            .unwrap()
            .set_selected(2);
        get("rooms-unread-only")
            .downcast::<gtk::CheckButton>()
            .unwrap()
            .set_active(true);
        let dir = glib::user_data_dir().join("matrix-native-dev/preferences.sqlite3");
        wait(|| {
            rusqlite::Connection::open(&dir)
                .ok()
                .and_then(|db| {
                    db.query_row(
                        "SELECT value FROM preferences WHERE key='sidebar'",
                        [],
                        |r| r.get::<_, String>(0),
                    )
                    .ok()
                })
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .is_some_and(|v| {
                    v["unread_only"] == true && v["sort"] == 2 && v["groups"][0]["name"] == "Work"
                })
        })?;
        let restored = adw::OverlaySplitView::new();
        let state = Rc::new(RefCell::new(State::default()));
        let open: search::Open = Rc::new(|_, _| {});
        let status = gtk::Label::new(None);
        sidebar::install(
            &restored,
            &adw::SwitchRow::new(),
            state.clone(),
            open.clone(),
            runtime.clone(),
            &status,
            avatars::Avatars::new(runtime.clone()),
        );
        let restored_root = restored.upcast_ref::<gtk::Widget>();
        let restored_order = widget(restored_root, "room-order")
            .unwrap()
            .downcast::<gtk::DropDown>()
            .unwrap();
        wait(|| restored_order.selected() == 2)?;
        assert!(
            widget(restored_root, "rooms-unread-only")
                .unwrap()
                .downcast::<gtk::CheckButton>()
                .unwrap()
                .is_active()
        );
        let items = widget(restored_root, "room-list")
            .unwrap()
            .downcast::<gtk::ListView>()
            .unwrap()
            .model()
            .unwrap();
        assert!(
            items
                .item(0)
                .and_downcast::<gtk::StringObject>()
                .unwrap()
                .string()
                .ends_with("Work")
        );
        for name in ["autostart-toggle", "notification-previews"] {
            get(name)
                .downcast::<gtk::CheckButton>()
                .unwrap()
                .set_active(true);
        }
        let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
        // The preference probe registers application-wide notification actions.
        // Keep those actions scoped to its own window throughout the restart test.
        let probe_app = gtk::Application::builder()
            .application_id("org.example.MatrixNativeDev.PreferenceProbe")
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        probe_app.register(gtk::gio::Cancellable::NONE)?;
        let new_win = gtk::ApplicationWindow::new(&probe_app);
        let _notify = desktop::install(
            &new_win,
            &host,
            state.clone(),
            open.clone(),
            runtime.clone(),
            &status,
            false,
        );
        for name in ["autostart-toggle", "notification-previews"] {
            assert!(
                widget(host.upcast_ref(), name)
                    .unwrap()
                    .downcast::<gtk::CheckButton>()
                    .unwrap()
                    .is_active()
            );
            get(name)
                .downcast::<gtk::CheckButton>()
                .unwrap()
                .set_active(false);
        }
        if env::var_os("MATRIX_TEST_PORTAL_DENIAL").is_some() {
            let portal_host = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let _notify = desktop::install(
                &new_win,
                &portal_host,
                state,
                open,
                runtime.clone(),
                &status,
                true,
            );
            let toggle = widget(portal_host.upcast_ref(), "background-toggle")
                .unwrap()
                .downcast::<gtk::CheckButton>()
                .unwrap();
            toggle.set_active(true);
            wait(|| !toggle.is_active() && status.text().contains("declined"))?;
            assert!(
                glib::user_runtime_dir()
                    .join("background-request-seen")
                    .is_file()
            );
        }
        new_win.destroy();
    }

    if scale == 1 {
        conversation_flows(&win, &editor, &get)?;
    }
    if env::var_os("MATRIX_TEST_RESTART").is_some() {
        let event = env::var("MATRIX_TEST_EVENT")?;
        gtk::prelude::ActionGroupExt::activate_action(
            &app,
            "open-event",
            Some(&("@peer:localhost", env::var("MATRIX_TEST_ROOM")?, &event).to_variant()),
        );
        wait(|| get("history-forward").is_sensitive() && messages.model().unwrap().n_items() > 0)?;
        scheme.set_selected(3);
        buffer.set_text("restart room draft");
        gtk::prelude::WidgetExt::activate_action(
            &win,
            "win.open-thread",
            Some(&event.to_variant()),
        )?;
        let reply = get("thread-reply").downcast::<gtk::Entry>().unwrap();
        reply.set_text("restart thread draft");
        let start = Instant::now();
        wait(|| start.elapsed() > Duration::from_millis(650))?;
        for entry in glib::user_data_dir()
            .join("matrix-native-dev/accounts")
            .read_dir()?
        {
            let bytes = std::fs::read(entry?.path().join("workspace.v1"))?;
            assert!(!bytes.windows(7).any(|w| w == b"restart"));
        }
    }
    gtk::gio::bus_unown_name(owner);
    bus.unregister_object(registration)?;
    win.close();
    Ok(())
}

fn exercise_long_message(
    editor: &sourceview5::View,
    get: &impl Fn(&str) -> gtk::Widget,
) -> Result<(), backend::Failure> {
    let timeline = get("timeline");
    let list = timeline.clone().downcast::<gtk::ListView>().unwrap();
    wait(|| list.model().unwrap().n_items() > 0 && get("send-message").is_sensitive())?;
    get("show-bubbles")
        .downcast::<adw::SwitchRow>()
        .unwrap()
        .set_active(false);
    get("follow-live")
        .downcast::<gtk::CheckButton>()
        .unwrap()
        .set_active(true);
    eprintln!("Checking multiline composer and timeline");
    let scroller = get("composer-scroll")
        .downcast::<gtk::ScrolledWindow>()
        .unwrap();
    let buffer = editor.buffer();
    let long = (0..60)
        .map(|i| format!("Line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    buffer.set_text(&long);
    buffer.place_cursor(&buffer.end_iter());
    editor.grab_focus();
    let adj = scroller.vadjustment();
    wait(|| adj.upper() > adj.page_size() && adj.value() > 0.).map_err(|e| {
        format!(
            "{e} (composer height {}, scroll {}/{}, viewport {})",
            editor.height(),
            adj.value(),
            adj.upper(),
            adj.page_size()
        )
    })?;
    let chat = list
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
        .unwrap()
        .vadjustment();
    let before = list.model().unwrap().n_items();
    get("send-message")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait(|| {
        list.model().unwrap().n_items() > before
            && buffer.char_count() == 0
            && chat.upper() - chat.page_size() - chat.value() < 4.
    })
    .map_err(|e| {
        format!(
            "{e} timeline {} -> {} rows, scroll {} of {} minus viewport {}, draft length {}",
            before,
            list.model().unwrap().n_items(),
            chat.value(),
            chat.upper(),
            chat.page_size(),
            buffer.char_count()
        )
    })?;
    let last = list.model().unwrap().n_items() - 1;
    list.emit_by_name::<()>("activate", &[&last]);
    eprintln!("Checking inline edit");
    get("message-edit")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    assert_eq!(
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .as_str(),
        long
    );
    buffer.set_text("Edited inline");
    get("send-message")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait(|| buffer.char_count() == 0).map_err(|e| {
        format!(
            "{e} editing: {}, {} characters remain",
            get("connection-status")
                .downcast::<gtk::Label>()
                .unwrap()
                .text(),
            buffer.char_count()
        )
    })?;
    let edited_row = || {
        let model = list.model()?;
        (0..model.n_items()).find(|&index| {
            model
                .item(index)
                .and_downcast::<glib::BoxedAnyObject>()
                .is_some_and(|object| timeline_view::has_body(&object, "Edited inline"))
        })
    };
    wait(|| edited_row().is_some())?;
    list.emit_by_name::<()>("activate", &[&edited_row().unwrap()]);
    eprintln!("Checking emoji reaction");
    get("message-react")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    let reactions = get("reaction-picker");
    wait(|| reactions.is_mapped())?;
    widget(&reactions, "emoji-choice-0")
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait(|| widget(&timeline, "reaction-chip").is_some())?;
    let chip = widget(&timeline, "reaction-chip")
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap();
    assert!(chip.label().is_some_and(|label| label.contains("👍")));
    assert!(chip.tooltip_text().is_some_and(|s| s.contains("@")));
    chip.emit_clicked();
    wait(|| widget(&timeline, "reaction-chip").is_none())?;
    Ok(())
}

fn conversation_flows(
    win: &gtk::Window,
    editor: &sourceview5::View,
    get: &impl Fn(&str) -> gtk::Widget,
) -> Result<(), backend::Failure> {
    let details = get("room-details-text").downcast::<gtk::Label>().unwrap();
    let run =
        |kind: &str, account: &str, input: &str, submit: &str| -> Result<(), backend::Failure> {
            gtk::prelude::WidgetExt::activate_action(win, &format!("win.{kind}"), None)?;
            let accounts = get("conversation-account")
                .downcast::<gtk::DropDown>()
                .unwrap();
            let model = accounts.model().unwrap();
            accounts.set_selected(
                (0..model.n_items())
                    .find(|&n| {
                        model
                            .item(n)
                            .and_downcast::<gtk::StringObject>()
                            .is_some_and(|s| s.string() == account)
                    })
                    .ok_or("Missing identity")?,
            );
            let entry = get("conversation-input").downcast::<gtk::Entry>().unwrap();
            if matches!(kind, "dm" | "invite") && input == "@peer:localhost" {
                entry.set_text("peer");
                let results = get("directory-results");
                let key = format!("directory-result-{input}");
                wait(|| widget(&results, &key).is_some())?;
                widget(&results, &key)
                    .unwrap()
                    .downcast::<gtk::Button>()
                    .unwrap()
                    .emit_clicked();
                assert_eq!(entry.text(), input);
            } else {
                if kind == "join" && input == "#fixture:localhost" {
                    entry.set_text(&env::var("MATRIX_TEST_ROOM_NAME")?);
                    let results = get("directory-results");
                    let room = env::var("MATRIX_TEST_ROOM")?;
                    let key = format!("directory-result-{room}");
                    wait(|| widget(&results, &key).is_some())?;
                    widget(&results, &key)
                        .unwrap()
                        .downcast::<gtk::Button>()
                        .unwrap()
                        .emit_clicked();
                    assert_eq!(entry.text(), room);
                }
                entry.set_text(input);
            }
            if kind == "create" && input == "Project handoff" {
                get("create-invite-people")
                    .downcast::<gtk::Expander>()
                    .unwrap()
                    .set_expanded(true);
                let search = get("create-invite-query").downcast::<gtk::Entry>().unwrap();
                search.set_text("localhost");
                let results = get("directory-results");
                wait(|| widget(&results, "directory-result-@peer:localhost").is_some())?;
                widget(&results, "directory-result-@peer:localhost")
                    .unwrap()
                    .downcast::<gtk::Button>()
                    .unwrap()
                    .emit_clicked();
            }
            let button = get(&format!("conversation-{submit}"))
                .downcast::<gtk::Button>()
                .unwrap();
            button.emit_clicked();
            wait(|| !button.is_mapped()).map_err(|e| {
                format!(
                    "{e} while {kind}/{submit} for {account}: {}",
                    get("conversation-status")
                        .downcast::<gtk::Label>()
                        .unwrap()
                        .text()
                )
            })?;
            Ok(())
        };
    let probe = "@probe:localhost";
    let peer = "@peer:localhost";
    let banner = get("pending-invitations");
    eprintln!("Checking DM, notification modes and mentions");
    run("dm", probe, peer, "dm")?;
    wait(|| banner.is_visible())?;
    let invitation = banner
        .last_child()
        .and_downcast::<gtk::Button>()
        .ok_or("Missing invitation row")?;
    invitation.emit_clicked();
    get("conversation-accept")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait(|| details.text().contains(peer) && details.text().contains("End-to-end encrypted"))?;
    let room_id = details.text().lines().nth(1).unwrap().to_string();
    let status = get("connection-status").downcast::<gtk::Label>().unwrap();
    let modes = get("room-notifications")
        .downcast::<gtk::DropDown>()
        .unwrap();
    for choice in [3, 2, 1, 0] {
        modes.set_selected(choice);
        wait(|| modes.is_sensitive() && status.text() == "Room notifications updated")
            .map_err(|e| format!("{e} mode {choice}: {}", status.text()))?;
    }
    get("mark-room-unread")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait(|| status.text() == "Room marked unread")?;
    let buf = editor.buffer();
    buf.set_text("@pro");
    buf.place_cursor(&buf.end_iter());
    wait(|| widget(win.upcast_ref(), "mention-choice").is_some())?;
    let completed = editor
        .observe_controllers()
        .iter::<glib::Object>()
        .filter_map(Result::ok)
        .filter_map(|c| c.downcast::<gtk::EventControllerKey>().ok())
        .any(|c| {
            c.emit_by_name::<bool>(
                "key-pressed",
                &[&gtk::gdk::Key::Tab, &0u32, &gtk::gdk::ModifierType::empty()],
            )
        });
    assert!(completed);
    let mention_tab = buf.text(&buf.start_iter(), &buf.end_iter(), false);
    assert!(
        attention::message(&mention_tab)
            .mentions
            .unwrap()
            .user_ids
            .iter()
            .any(|id| id.as_str() == probe)
    );
    buf.set_text("@pro");
    buf.place_cursor(&buf.end_iter());
    wait(|| widget(win.upcast_ref(), "mention-choice").is_some())?;
    get("mention-choice")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    let mention = buf.text(&buf.start_iter(), &buf.end_iter(), false);
    assert!(
        attention::message(&mention)
            .mentions
            .unwrap()
            .user_ids
            .iter()
            .any(|id| id.as_str() == probe)
    );
    let event = env::var("MATRIX_TEST_EVENT")?;
    let fixture = matrix_sdk::ruma::RoomId::parse(env::var("MATRIX_TEST_ROOM")?)?;
    let link = fixture
        .matrix_to_event_uri(matrix_sdk::ruma::EventId::parse(event)?)
        .to_string();
    editor
        .buffer()
        .set_text(&format!("{mention}[Meeting notes]({link})"));
    get("send-message")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    wait(|| editor.buffer().char_count() == 0)?;
    run("dm", probe, peer, "dm")?;
    assert!(details.text().contains(&room_id));
    fn linked(w: &gtk::Widget) -> Option<gtk::Label> {
        if let Some(l) = w.downcast_ref::<gtk::Label>()
            && l.label().contains("<a href=")
            && l.text().contains("Meeting notes")
        {
            return Some(l.clone());
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            if let Some(l) = linked(&c) {
                return Some(l);
            }
            child = c.next_sibling();
        }
        None
    }
    let timeline = get("timeline");
    wait(|| linked(&timeline).is_some())?;
    let list = timeline.clone().downcast::<gtk::ListView>().unwrap();
    let last = list.model().unwrap().n_items() - 1;
    let received = list
        .model()
        .unwrap()
        .item(last)
        .and_downcast::<glib::BoxedAnyObject>()
        .unwrap();
    assert!(timeline_view::mentions_user(&received, probe));
    list.emit_by_name::<()>("activate", &[&last]);
    get("message-reply")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    editor.buffer().set_text("I read the notes");
    get("send-message")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    fn has_excerpt(w: &gtk::Widget) -> bool {
        if w.widget_name() == "reply-quote"
            && w.is_visible()
            && w.first_child()
                .and_downcast::<gtk::Label>()
                .is_some_and(|l| l.text().contains("↳") && l.text().contains("Meeting notes"))
            && w.next_sibling()
                .and_downcast::<gtk::Label>()
                .is_some_and(|l| l.text().contains("I read the notes"))
        {
            return true;
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            if has_excerpt(&c) {
                return true;
            }
            child = c.next_sibling();
        }
        false
    }
    wait(|| has_excerpt(&timeline))?;
    fn original_button(w: &gtk::Widget) -> Option<gtk::Button> {
        if let Some(b) = w.downcast_ref::<gtk::Button>()
            && b.is_visible()
            && b.action_name().as_deref() == Some("win.jump-to-reply")
        {
            return Some(b.clone());
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            if let Some(b) = original_button(&c) {
                return Some(b);
            }
            child = c.next_sibling();
        }
        None
    }
    let original = original_button(&timeline).expect("direct chat reply navigation");
    assert_eq!(original.widget_name(), "reply-quote");
    let target = original.action_target_value().unwrap();
    original.emit_clicked();
    wait(|| list.model().unwrap().is_selected(last))?;
    gtk::prelude::WidgetExt::activate_action(win, "win.open-thread", Some(&target))?;
    wait(|| get("thread-send").is_sensitive() && get("thread-messages").is_mapped())?;
    get("thread-close")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    linked(&timeline)
        .unwrap()
        .emit_by_name::<bool>("activate-link", &[&link]);
    wait(|| details.text().contains(fixture.as_str()) && get("history-forward").is_sensitive())?;
    run("dm", probe, peer, "dm")?;
    run("dm", peer, probe, "dm")?;
    wait(|| has_excerpt(&timeline))?;
    let original_row = widget(&timeline, target.str().unwrap()).ok_or("Missing original DM")?;
    let read = widget(&original_row, "read-by")
        .unwrap()
        .downcast::<gtk::MenuButton>()
        .unwrap();
    let heading = read.parent().unwrap().downcast::<gtk::Box>().unwrap();
    assert_eq!(heading.orientation(), gtk::Orientation::Horizontal);
    assert!(
        heading
            .first_child()
            .and_then(|card| card.first_child())
            .and_then(|icon| icon.next_sibling())
            .and_then(|content| content.last_child())
            .is_some_and(|body| body.is::<gtk::Label>())
    );
    read.popup();
    wait(|| {
        widget(read.upcast_ref(), "receipt-readers")
            .and_downcast::<gtk::Label>()
            .is_some_and(|label| label.text().lines().any(|id| id == probe))
    })?;
    read.popdown();
    run("dm", probe, peer, "dm")?;
    let import = get("import-room-layout").downcast::<gtk::Button>().unwrap();
    import.emit_clicked();
    wait(|| import.is_sensitive())?;
    assert!(widget(win.upcast_ref(), "room-group-People").is_some());
    exercise_long_message(editor, get)?;
    run("create", probe, "Project handoff", "create")?;
    wait(|| banner.is_visible())?;
    run("invitations", peer, "", "decline")?;
    wait(|| !banner.is_visible())?;
    run("invite", probe, peer, "invite")?;
    wait(|| banner.is_visible())?;
    let join = details.text().lines().nth(1).unwrap().to_string();
    run("join", peer, &join, "join")?;
    run("leave", peer, "", "leave")?;
    run("join", peer, "#fixture:localhost", "join")?;
    assert!(details.text().contains(fixture.as_str()));
    assert!(details.text().lines().any(|line| line == peer));
    Ok(())
}

fn check_timeline_copy(
    win: &gtk::Window,
    list: &gtk::ListView,
    reverse: bool,
) -> Result<(), backend::Failure> {
    fn collect(
        w: &gtk::Widget,
        list: &gtk::ListView,
        win: &gtk::Window,
        rows: &mut Vec<(i32, i32, gtk::Label)>,
    ) {
        if let Some(label) = w.downcast_ref::<gtk::Label>()
            && label.is_selectable()
            && label.is_mapped()
            && label.text().contains("Selectable café message")
            && let Some(bounds) = label.compute_bounds(list)
            && bounds.y() >= 0.
            && bounds.y() + bounds.height() < list.height() as f32
            && let Some(bounds) = label.compute_bounds(win)
        {
            rows.push((bounds.x() as i32 + 1, bounds.y() as i32 + 5, label.clone()));
        }
        let mut child = w.first_child();
        while let Some(node) = child {
            collect(&node, list, win, rows);
            child = node.next_sibling();
        }
    }
    win.fullscreen();
    wait(|| win.is_fullscreen())?;
    let settle = Instant::now();
    wait(|| settle.elapsed() > Duration::from_millis(800))?;
    let mut rows = Vec::new();
    wait(|| {
        rows.clear();
        collect(list.upcast_ref(), list, win, &mut rows);
        rows.len() >= 5
    })?;
    rows.sort_by_key(|row| row.1);
    for chunk in [0..3, 2..5] {
        let [first, middle, last] = &rows[chunk.clone()] else {
            unreachable!()
        };
        let endpoints = if reverse {
            [last.0 + 20, last.1, first.0, first.1]
        } else {
            [first.0, first.1, last.0 + 20, last.1]
        };
        list.clipboard().set_text("");
        let mut probe = std::process::Command::new("/usr/bin/python3")
            .arg("tests/compositor.py")
            .args(endpoints.map(|n| n.to_string()))
            .spawn()?;
        wait(|| probe.try_wait().ok().flatten().is_some())?;
        assert!(probe.wait()?.success());
        let text = glib::MainContext::default()
            .block_on(list.clipboard().read_text_future())?
            .unwrap_or_default();
        assert!(
            text.contains(middle.2.text().as_str()) && text.contains('\n'),
            "Incomplete clipboard: {text:?}"
        );
        if chunk.start > 0 {
            let previous = &rows[1].2;
            assert!(previous.selection_bounds().is_none());
            assert!(
                previous
                    .attributes()
                    .is_none_or(|a| a.attributes().is_empty()),
                "Previous message still has selection styling"
            );
        }
    }
    Ok(())
}
