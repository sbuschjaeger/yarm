#![recursion_limit = "512"]
mod accounts;
mod actions;
mod avatars;
mod backend;
mod chats;
mod desktop;
mod editor;
mod formatting;
mod grammar;
mod media;
mod search;
mod session;
mod sidebar;
mod thread_view;
mod timeline_view;
mod verification;
use backend::Update;
use futures_util::{SinkExt, StreamExt};
use gtk::{glib, prelude::*};
use matrix_sdk::Room;
use matrix_sdk_ui::timeline::Timeline;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};
use tokio::{runtime::Runtime, task::JoinHandle};

type SelectSidebarRoom = Rc<dyn Fn(&Room)>;

#[derive(Default)]
struct State {
    offline: std::collections::BTreeSet<String>,
    select_sidebar_room: Option<SelectSidebarRoom>,
    silenced: std::collections::BTreeSet<String>,
    sliding: BTreeMap<String, Arc<matrix_sdk_ui::room_list_service::RoomListService>>,
    accounts: BTreeMap<String, (session::Account, Option<JoinHandle<()>>)>,
    groups: BTreeMap<(String, String), String>,
    recent: std::collections::VecDeque<(String, String)>,
    rooms: BTreeMap<String, Vec<Room>>,
    selected: Option<(String, Room)>,
    drafts: BTreeMap<(String, String), String>,
    timeline: Option<Arc<Timeline>>,
    events: Vec<Arc<matrix_sdk_ui::timeline::TimelineItem>>,
    pending_route: Option<(String, String, matrix_sdk::ruma::OwnedEventId)>,
    view_focus: Option<backend::Focus>,
    focus_event: Option<matrix_sdk::ruma::OwnedEventId>,
    generation: u64,
    watch: Option<JoinHandle<()>>,
}

fn main() -> glib::ExitCode {
    let runtime = Arc::new(Runtime::new().expect("Tokio runtime"));
    let app = gtk::Application::builder()
        .application_id("org.example.MatrixNativeDev")
        .build();
    app.connect_startup(move |app| build(app, runtime.clone()));
    app.connect_activate(|app| {
        if let Some(window) = app.windows().first() {
            window.present();
        }
    });
    app.run()
}

fn build(app: &gtk::Application, runtime: Arc<Runtime>) {
    adw::init().expect("GNOME UI initialization");
    libspelling::init();
    gtk::gio::resources_register_include!("icons.gresource").expect("Embedded app icon");
    gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap())
        .add_resource_path("/org/example/MatrixNativeDev/icons");
    gtk::Window::set_default_icon_name("org.example.MatrixNativeDev");
    let css = gtk::CssProvider::new();
    css.load_from_string(include_str!("../data/style.css"));
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().unwrap(),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let state = Rc::new(RefCell::new(State::default()));
    let (tx, mut rx) = futures_channel::mpsc::channel(32);
    runtime.spawn(session::resume(tx.clone()));
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let settings = gtk::Box::new(gtk::Orientation::Vertical, 12);
    settings.set_margin_top(18);
    settings.set_margin_bottom(18);
    settings.set_margin_start(20);
    settings.set_margin_end(20);
    let pref_pages = gtk::Stack::new();
    pref_pages.set_vhomogeneous(false);
    let writing = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let desktop_options = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for page in [&writing, &desktop_options] {
        page.set_margin_top(18);
        page.set_margin_start(20);
        page.set_margin_end(20);
    }
    for (id, title, child) in [
        ("accounts", "Accounts", &settings),
        ("composer", "Composer", &writing),
        ("desktop", "Desktop", &desktop_options),
    ] {
        pref_pages.add_titled(
            &gtk::ScrolledWindow::builder().child(child).build(),
            Some(id),
            title,
        );
    }
    let prefs_body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let switch_pages = gtk::StackSwitcher::builder()
        .stack(&pref_pages)
        .halign(gtk::Align::Center)
        .margin_top(10)
        .margin_bottom(8)
        .build();
    prefs_body.append(&switch_pages);
    pref_pages.set_vexpand(true);
    prefs_body.append(&pref_pages);
    let login = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let server = gtk::Entry::builder()
        .placeholder_text("Homeserver URL")
        .build();
    let user = gtk::Entry::builder().placeholder_text("Username").build();
    let password = gtk::PasswordEntry::builder()
        .placeholder_text("Password")
        .build();
    let remember = gtk::CheckButton::with_label("Remember session");
    remember.set_active(true);
    let sign = gtk::Button::with_label("Sign in");
    server.set_widget_name("homeserver");
    user.set_widget_name("username");
    password.set_widget_name("password");
    sign.set_widget_name("sign-in");
    remember.set_widget_name("remember-session");
    login.append(&server);
    login.append(&user);
    login.append(&password);
    let browser = gtk::CheckButton::with_label("Browser login");
    login.append(&browser);
    login.append(&remember);
    login.append(&sign);
    let find = gtk::Button::builder()
        .icon_name("system-search-symbolic")
        .tooltip_text("Find rooms and messages (Ctrl+K)")
        .build();
    find.set_action_name(Some("win.search"));
    let login_details = gtk::Expander::builder()
        .label("Add account")
        .child(&login)
        .expanded(true)
        .build();
    settings.append(&login_details);
    let status = gtk::Label::new(None);
    status.set_widget_name("connection-status");
    let pane = adw::OverlaySplitView::builder()
        .min_sidebar_width(220.)
        .max_sidebar_width(288.)
        .sidebar_width_fraction(0.26)
        .build();
    pane.set_widget_name("room-navigation");
    let adaptive = adw::BreakpointBin::builder()
        .child(&pane)
        .width_request(320)
        .height_request(280)
        .build();
    let small = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 700px").unwrap());
    small.add_setter(&pane, "collapsed", Some(&true.to_value()));
    adw::prelude::BreakpointBinExt::add_breakpoint(&adaptive, small);
    let browse = gtk::Button::builder()
        .icon_name("sidebar-show-symbolic")
        .tooltip_text("Show rooms")
        .visible(false)
        .build();
    browse.set_widget_name("show-rooms");
    pane.connect_collapsed_notify(glib::clone!(
        #[strong]
        browse,
        move |p| {
            browse.set_visible(p.is_collapsed());
            p.set_show_sidebar(!p.is_collapsed());
        }
    ));
    browse.connect_clicked(glib::clone!(
        #[weak]
        pane,
        move |_| pane.set_show_sidebar(true)
    ));
    let conversation = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let heading = gtk::Label::builder().xalign(0.).build();
    heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
    heading.add_css_class("title-3");
    heading.set_text("Matrix");
    let subtitle = gtk::Label::builder()
        .label("Choose a room")
        .xalign(0.)
        .build();
    subtitle.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    subtitle.add_css_class("dim-label");
    subtitle.add_css_class("caption");
    let room_avatar = adw::Avatar::new(34, Some("Matrix"), true);
    let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
    titles.append(&heading);
    let security_line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let lock = gtk::Image::from_icon_name("changes-prevent-symbolic");
    lock.set_pixel_size(12);
    lock.set_tooltip_text(Some("End-to-end encrypted"));
    lock.set_visible(false);
    security_line.append(&lock);
    security_line.append(&subtitle);
    titles.append(&security_line);
    let room_header = gtk::HeaderBar::new();
    room_header.set_show_title_buttons(true);
    room_header.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    room_header.pack_start(&browse);
    room_header.pack_start(&room_avatar);
    room_header.pack_start(&titles);
    room_header.pack_end(&find);
    let room_info = gtk::Label::builder()
        .selectable(true)
        .wrap(true)
        .max_width_chars(40)
        .xalign(0.)
        .build();
    let info_pop = gtk::Popover::builder().child(&room_info).build();
    let info = gtk::MenuButton::builder()
        .icon_name("dialog-information-symbolic")
        .tooltip_text("Room details")
        .popover(&info_pop)
        .build();
    info.set_visible(false);
    room_header.pack_end(&info);

    let avatars = avatars::Avatars::new(runtime.clone());
    let (list, model) = timeline_view::new(runtime.clone(), avatars.clone(), true);
    list.set_widget_name("timeline");
    list.update_property(&[gtk::accessible::Property::Label("Room messages")]);
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&list)
        .build();
    let adjustment = scroll.vadjustment();
    let content_stack = gtk::Stack::new();
    let welcome = adw::StatusPage::builder()
        .icon_name("org.example.MatrixNativeDev")
        .title("Your conversations")
        .description("Add a Matrix account to get started.")
        .build();
    let onboarding = gtk::Button::with_label("Add account");
    onboarding.set_action_name(Some("win.preferences"));
    onboarding.add_css_class("suggested-action");
    onboarding.add_css_class("pill");
    onboarding.set_halign(gtk::Align::Center);
    welcome.set_child(Some(&onboarding));
    content_stack.add_named(&welcome, Some("welcome"));
    content_stack.add_named(&scroll, Some("room"));
    content_stack.set_vexpand(true);
    conversation.append(&content_stack);
    let buffer = sourceview5::Buffer::new(None);
    let composer = sourceview5::View::with_buffer(&buffer);
    composer.set_widget_name("composer");
    composer
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label("Message composer")]);
    composer.set_wrap_mode(gtk::WrapMode::WordChar);
    let spelling = libspelling::TextBufferAdapter::new(&buffer, &libspelling::Checker::default());
    composer.insert_action_group("spelling", Some(&spelling));
    composer.set_extra_menu(Some(&spelling.menu_model()));
    spelling.set_enabled(true);
    let compose_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    compose_row.set_widget_name("compose-row");
    compose_row.set_margin_start(12);
    compose_row.set_margin_end(12);
    compose_row.set_margin_bottom(12);
    compose_row.add_css_class("card");
    compose_row.set_visible(false);
    composer.set_top_margin(10);
    composer.set_bottom_margin(10);
    let compose_overlay = gtk::Overlay::new();
    let placeholder = gtk::Label::builder()
        .label("Message…")
        .halign(gtk::Align::Start)
        .can_target(false)
        .build();
    placeholder.add_css_class("dim-label");
    compose_overlay.set_child(Some(&composer));
    compose_overlay.add_overlay(&placeholder);
    buffer.connect_changed(glib::clone!(
        #[strong]
        placeholder,
        move |b| placeholder.set_visible(b.char_count() == 0)
    ));
    compose_row.append(
        &gtk::ScrolledWindow::builder()
            .hexpand(true)
            .propagate_natural_height(true)
            .max_content_height(140)
            .min_content_height(42)
            .child(&compose_overlay)
            .build(),
    );
    let send = gtk::Button::builder()
        .icon_name("mail-send-symbolic")
        .tooltip_text("Send message")
        .valign(gtk::Align::Center)
        .build();
    send.add_css_class("circular");
    send.add_css_class("suggested-action");
    let picker = gtk::EmojiChooser::new();
    picker.connect_emoji_picked(glib::clone!(
        #[strong]
        buffer,
        move |_, emoji| buffer.insert_at_cursor(emoji)
    ));
    let emoji = gtk::MenuButton::builder()
        .icon_name("face-smile-symbolic")
        .tooltip_text("Choose emoji")
        .popover(&picker)
        .valign(gtk::Align::Center)
        .build();
    emoji.add_css_class("flat");
    compose_row.append(&emoji);
    grammar::install(&buffer, &writing, runtime.clone());
    editor::configure(&composer, &buffer, &send, &writing, &conversation);
    send.set_widget_name("send-message");
    compose_row.append(&send);
    conversation.append(&compose_row);
    let thread = thread_view::ThreadView::new(&conversation, runtime.clone(), avatars.clone());
    let thread_size = adw::BreakpointBin::builder()
        .child(&thread.split)
        .width_request(280)
        .height_request(240)
        .build();
    let compact_thread =
        adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 720px").unwrap());
    compact_thread.add_setter(&thread.split, "collapsed", Some(&true.to_value()));
    adw::prelude::BreakpointBinExt::add_breakpoint(&thread_size, compact_thread);
    thread.split.connect_collapsed_notify(|split| {
        if split.is_collapsed() {
            split.set_show_sidebar(false);
        }
    });
    pane.set_content(Some(&thread_size));
    root.append(&adaptive);
    adaptive.set_vexpand(true);
    settings.append(&status);
    status.set_wrap(true);
    let cancel_login = Rc::new(RefCell::new(None::<tokio::sync::oneshot::Sender<()>>));
    sign.connect_clicked(glib::clone!(
        #[strong]
        runtime,
        #[strong]
        tx,
        #[strong]
        status,
        move |button| {
            if let Some(cancel) = cancel_login.borrow_mut().take() {
                let _ = cancel.send(());
                button.set_sensitive(false);
                return;
            }
            let receiver = browser.is_active().then(|| {
                let (sender, receiver) = tokio::sync::oneshot::channel();
                *cancel_login.borrow_mut() = Some(sender);
                receiver
            });
            let (url, name, pass) = (
                server.text().to_string(),
                user.text().to_string(),
                password.text().to_string(),
            );
            let task = runtime.spawn(session::login(
                url,
                name,
                pass,
                remember.is_active(),
                browser.is_active(),
                receiver,
            ));
            password.set_text("");
            button.set_sensitive(browser.is_active());
            if browser.is_active() {
                button.set_label("Cancel sign-in");
            }
            status.set_text("Signing in…");
            glib::spawn_future_local(glib::clone!(
                #[strong]
                tx,
                #[strong]
                status,
                #[strong]
                button,
                #[strong]
                cancel_login,
                async move {
                    let result = task.await;
                    cancel_login.borrow_mut().take();
                    button.set_label("Sign in");
                    match result {
                        Ok(Ok(client)) => {
                            status.set_text("Synchronizing…");
                            let mut tx = tx;
                            let _ = tx
                                .send(Update::Account {
                                    account: client,
                                    restored: false,
                                })
                                .await;
                        }
                        Ok(Err(e)) => status.set_text(&e.to_string()),
                        Err(e) => status.set_text(&e.to_string()),
                    }
                    button.set_sensitive(true);
                }
            ));
        }
    ));
    let loading_older = Rc::new(std::cell::Cell::new(false));
    scroll.connect_edge_reached(glib::clone!(
        #[strong]
        state,
        #[strong]
        runtime,
        #[strong]
        tx,
        move |_, edge| {
            if edge != gtk::PositionType::Top || loading_older.get() {
                return;
            }
            if let Some(t) = state.borrow().timeline.clone() {
                loading_older.set(true);
                let mut tx = tx.clone();
                let task = runtime.spawn(async move {
                    if let Err(e) = t.paginate_backwards(30).await {
                        let _ = tx.send(Update::Status(e.to_string())).await;
                    }
                });
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    loading_older,
                    async move {
                        let _ = task.await;
                        loading_older.set(false);
                    }
                ));
            }
        }
    ));
    send.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        buffer,
        #[strong]
        runtime,
        #[strong]
        status,
        move |button| {
            let text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .to_string();
            if text.trim().is_empty() {
                return;
            }
            let s = state.borrow();
            let Some(timeline) = s.timeline.clone() else {
                return;
            };
            let generation = s.generation;
            let message =
                matrix_sdk::ruma::events::room::message::RoomMessageEventContent::text_plain(
                    text.clone(),
                );
            let task = runtime.spawn(async move { timeline.send(message.into()).await });
            button.set_sensitive(false);
            glib::spawn_future_local(glib::clone!(
                #[strong]
                button,
                #[strong]
                buffer,
                #[strong]
                state,
                #[strong]
                status,
                async move {
                    match task.await {
                        Ok(Ok(_)) => {
                            if generation == state.borrow().generation
                                && buffer.text(&buffer.start_iter(), &buffer.end_iter(), true)
                                    == text
                            {
                                buffer.set_text("");
                            }
                        }
                        Ok(Err(e)) => status.set_text(&e.to_string()),
                        Err(e) => status.set_text(&e.to_string()),
                    }
                    button.set_sensitive(true);
                }
            ));
        }
    ));
    let newer = gtk::Button::with_label("Load later messages");
    newer.set_visible(false);
    conversation.prepend(&newer);
    newer.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        runtime,
        #[strong]
        tx,
        move |_| {
            if let Some(t) = state.borrow().timeline.clone() {
                let mut tx = tx.clone();
                runtime.spawn(async move {
                    if let Err(e) = t.paginate_forwards(30).await {
                        let _ = tx.send(Update::Status(e.to_string())).await;
                    }
                });
            }
        }
    ));
    let latest = gtk::Button::with_label("Jump to latest");
    latest.set_visible(false);
    conversation.prepend(&latest);
    let chats = chats::Chats::new(glib::clone!(
        #[strong]
        thread,
        #[strong]
        state,
        #[strong]
        buffer,
        #[strong]
        compose_row,
        #[strong]
        content_stack,
        #[strong]
        model,
        #[strong]
        heading,
        #[strong]
        subtitle,
        #[strong]
        info,
        #[strong]
        lock,
        #[strong]
        room_avatar,
        move || {
            thread.close();
            let mut s = state.borrow_mut();
            if let Some((a, r)) = s.selected.take() {
                s.drafts.insert(
                    (a, r.room_id().to_string()),
                    buffer
                        .text(&buffer.start_iter(), &buffer.end_iter(), true)
                        .to_string(),
                );
            }
            if let Some(t) = s.watch.take() {
                t.abort();
            }
            s.generation += 1;
            s.timeline = None;
            s.events.clear();
            model.remove_all();
            buffer.set_text("");
            compose_row.set_visible(false);
            content_stack.set_visible_child_name("welcome");
            heading.set_text("Matrix");
            subtitle.set_text("Choose a room");
            info.set_visible(false);
            lock.set_visible(false);
            room_avatar.set_custom_image(gtk::gdk::Paintable::NONE);
            room_avatar.set_text(None);
        }
    ));
    let open: search::Open = Rc::new(glib::clone!(
        #[strong]
        state,
        #[strong]
        buffer,
        #[strong]
        model,
        #[strong]
        runtime,
        #[strong]
        tx,
        #[strong]
        latest,
        #[strong]
        avatars,
        #[strong]
        compose_row,
        #[strong]
        content_stack,
        #[strong]
        pane,
        #[strong]
        chats,
        #[strong]
        thread,
        move |room: Room, target: Option<backend::Focus>| {
            if let Some(backend::Focus::Thread(root)) = target {
                thread.open(room, root);
                return;
            }
            thread.close();
            chats.select(&room);
            if pane.is_collapsed() {
                pane.set_show_sidebar(false);
            }
            let account = room.client().user_id().unwrap().to_string();
            content_stack.set_visible_child_name("room");
            compose_row.set_visible(true);
            let title = backend::room_name(&room);
            heading.set_text(&title);
            room_avatar.set_text(Some(&title));
            let weak_state = Rc::downgrade(&state);
            let room_id = room.room_id().to_owned();
            let owner = account.clone();
            avatars.bind(&room_avatar, room.client(), room.avatar_url(), move || {
                weak_state.upgrade().is_some_and(|s| {
                    s.borrow()
                        .selected
                        .as_ref()
                        .is_some_and(|(a, r)| *a == owner && r.room_id() == room_id)
                })
            });
            let security = room.encryption_state();
            lock.set_visible(security.is_encrypted());
            let protection = if security.is_encrypted() {
                "End-to-end encrypted"
            } else if security.is_unknown() {
                "Encryption status pending"
            } else {
                "Unencrypted room"
            };
            subtitle.set_text(room.client().user_id().unwrap().server_name().as_str());
            subtitle.set_tooltip_text(Some(&account));
            info.set_visible(true);
            room_info.set_text(&format!(
                "{}\n{}\n{}\n{}{}",
                title,
                room.room_id(),
                account,
                protection,
                room.topic().map(|t| format!("\n\n{t}")).unwrap_or_default()
            ));
            placeholder.set_text(&format!("Message {title}…"));
            let mut s = state.borrow_mut();
            if let Some((a, r)) = s.selected.take() {
                s.drafts.insert(
                    (a, r.room_id().to_string()),
                    buffer
                        .text(&buffer.start_iter(), &buffer.end_iter(), true)
                        .to_string(),
                );
            }
            buffer.set_text(
                s.drafts
                    .get(&(account.clone(), room.room_id().to_string()))
                    .map_or("", String::as_str),
            );
            if let Some(task) = s.watch.take() {
                task.abort();
            }
            let key = (account.clone(), room.room_id().to_string());
            s.recent.retain(|r| r != &key);
            s.recent.push_front(key);
            s.recent.truncate(40);
            s.events.clear();
            s.view_focus = target.clone();
            s.focus_event = match &target {
                Some(backend::Focus::Event(id)) => Some(id.clone()),
                _ => None,
            };
            s.generation += 1;
            s.timeline = None;
            model.remove_all();
            newer.set_visible(matches!(target, Some(backend::Focus::Event(_))));
            latest.set_visible(target.is_some());
            if let Some(select) = &s.select_sidebar_room {
                select(&room);
            }
            s.selected = Some((account, room.clone()));
            if let Some(service) = s
                .sliding
                .get(room.client().user_id().unwrap().as_str())
                .cloned()
            {
                let id = room.room_id().to_owned();
                runtime.spawn(async move {
                    service.set_room_subscriptions(&[&id]).await;
                });
            }
            s.watch = Some(runtime.spawn(backend::watch(room, s.generation, target, tx.clone())));
        }
    ));
    chats.connect(&open);
    latest.connect_clicked(glib::clone!(
        #[strong]
        open,
        #[strong]
        state,
        move |_| {
            let room = state.borrow().selected.as_ref().map(|(_, r)| r.clone());
            if let Some(room) = room {
                open(room, None);
            }
        }
    ));
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&root));
    let toast = adw::ToastOverlay::new();
    toast.set_child(Some(&overlay));
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Matrix")
        .default_width(960)
        .default_height(640)
        .child(&toast)
        .build();
    let show_thread = gtk::gio::SimpleAction::new("open-thread", Some(glib::VariantTy::STRING));
    show_thread.connect_activate(glib::clone!(
        #[strong]
        state,
        #[strong]
        thread,
        move |_, target| {
            let room = state.borrow().selected.as_ref().map(|(_, r)| r.clone());
            if let (Some(room), Some(id)) = (
                room,
                target.and_then(|v| v.str()).and_then(|s| s.parse().ok()),
            ) {
                thread.open(room, id);
            }
        }
    ));
    window.add_action(&show_thread);
    window.connect_visible_notify(glib::clone!(
        #[strong]
        state,
        #[strong]
        model,
        #[strong]
        thread,
        move |window| {
            if !window.is_visible() {
                thread.close();
                let mut s = state.borrow_mut();
                s.generation += 1;
                if let Some(task) = s.watch.take() {
                    task.abort();
                }
                s.timeline = None;
                s.events.clear();
                model.remove_all();
            }
        }
    ));
    window.connect_map(glib::clone!(
        #[strong]
        state,
        #[strong]
        open,
        move |_| {
            let room = {
                let s = state.borrow();
                s.selected
                    .as_ref()
                    .filter(|_| s.watch.is_none())
                    .map(|(_, room)| (room.clone(), s.view_focus.clone()))
            };
            if let Some((room, focus)) = room {
                open(room, focus);
            }
        }
    ));
    let titlebar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    window.set_titlebar(Some(&titlebar));
    titlebar.set_visible(false);
    conversation.prepend(&room_header);
    conversation.prepend(&chats.bar);
    let preferences = gtk::Window::builder()
        .title("Preferences")
        .transient_for(&window)
        .modal(true)
        .hide_on_close(true)
        .default_width(470)
        .default_height(570)
        .child(&prefs_body)
        .build();
    let prefs_action = gtk::gio::SimpleAction::new("preferences", None);
    prefs_action.connect_activate(glib::clone!(
        #[strong]
        preferences,
        move |_, _| preferences.present()
    ));
    window.add_action(&prefs_action);

    let account_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let account_expander = gtk::Expander::builder()
        .label("Account settings")
        .child(&account_box)
        .build();
    settings.append(&account_expander);
    let refresh_accounts = accounts::install(
        &account_box,
        state.clone(),
        runtime.clone(),
        tx.clone(),
        &status,
    );
    let notify = desktop::install(
        &window,
        &desktop_options,
        state.clone(),
        open.clone(),
        runtime.clone(),
        &status,
    );
    actions::install(
        &list,
        &window,
        state.clone(),
        open.clone(),
        runtime.clone(),
        &status,
    );
    let sidebar = sidebar::install(
        &pane,
        state.clone(),
        open.clone(),
        runtime.clone(),
        &status,
        avatars.clone(),
    );
    media::install(
        &window,
        &composer,
        &compose_row,
        state.clone(),
        runtime.clone(),
        &status,
    );
    let dismiss_search = search::install(
        &window,
        &overlay,
        state.clone(),
        open.clone(),
        runtime.clone(),
    );
    let verification_window = window.clone();
    glib::spawn_future_local(async move {
        while let Some(update) = rx.next().await {
            match update {
                Update::Sliding(a, service) => {
                    state.borrow_mut().sliding.insert(a, service);
                }
                Update::Notification(a, r, e, b) => {
                    let s = state.borrow();
                    let enabled = s.accounts.get(&a).is_some_and(|(_, t)| t.is_some())
                        && !s.silenced.contains(&a);
                    drop(s);
                    if enabled {
                        notify(a, r, e, b);
                    }
                }
                Update::Verification(request) => {
                    verification::show(&verification_window, request, runtime.clone(), &status)
                }
                Update::Account { account, restored } => {
                    login_details.set_expanded(false);
                    onboarding.set_visible(false);
                    welcome.set_description(Some(
                        "Select a room in the sidebar or use Ctrl+K to search.",
                    ));
                    preferences.set_visible(false);
                    let name = account.name();
                    let rooms = account.client.joined_rooms();
                    let mut s = state.borrow_mut();
                    if s.accounts.contains_key(&name) {
                        status.set_text("Account already active");
                        if !restored {
                            let mut output = tx.clone();
                            runtime.spawn(async move {
                                if let Err(error) = account.remove().await {
                                    let _ = output
                                        .send(Update::Status(format!(
                                            "Could not clean up duplicate sign-in: {error}"
                                        )))
                                        .await;
                                }
                            });
                        }
                        continue;
                    }
                    verification::listen(&account.client, tx.clone());
                    let client = account.client.clone();
                    let output = tx.clone();
                    if account.flag("notifications-muted") {
                        s.silenced.insert(name.clone());
                    }
                    let paused = account.flag("paused");
                    let task = (!paused).then(|| {
                        runtime.spawn(backend::synchronize(client.clone(), output.clone()))
                    });
                    runtime.spawn(backend::attach_notifications(
                        account.client.clone(),
                        tx.clone(),
                    ));
                    s.accounts.insert(name.clone(), (account, task));
                    if !paused {
                        s.rooms.insert(name, rooms);
                    }
                    drop(s);
                    refresh_accounts();
                    (sidebar.refresh)();
                }
                Update::Paused(name, paused) => {
                    dismiss_search();
                    let mut s = state.borrow_mut();
                    if let Some((account, task)) = s.accounts.get_mut(&name) {
                        if let Some(t) = task.take() {
                            t.abort();
                        }
                        if !paused {
                            *task =
                                Some(runtime.spawn(backend::synchronize(
                                    account.client.clone(),
                                    tx.clone(),
                                )));
                        }
                    }
                    if paused {
                        s.rooms.remove(&name);
                        s.sliding.remove(&name);
                        if s.selected.as_ref().is_some_and(|(a, _)| a == &name) {
                            if let Some((a, r)) = s.selected.take() {
                                s.drafts.insert(
                                    (a, r.room_id().to_string()),
                                    buffer
                                        .text(&buffer.start_iter(), &buffer.end_iter(), true)
                                        .to_string(),
                                );
                            }
                            s.generation += 1;
                            if let Some(t) = s.watch.take() {
                                t.abort();
                            }
                            s.timeline = None;
                            s.events.clear();
                            model.remove_all();
                            buffer.set_text("");
                        }
                    }
                    drop(s);
                    (sidebar.refresh)();
                    if paused {
                        chats.remove_account(&name);
                    }
                    status.set_text(if paused {
                        "Account paused"
                    } else {
                        "Resuming account"
                    });
                }
                Update::Removed(name) => {
                    if state
                        .borrow()
                        .selected
                        .as_ref()
                        .is_some_and(|(a, _)| a == &name)
                    {
                        thread.close();
                    }
                    thread.forget(&name);
                    avatars.forget(&name);
                    dismiss_search();
                    let mut s = state.borrow_mut();
                    if let Some((_, Some(task))) = s.accounts.remove(&name) {
                        task.abort();
                    }
                    s.sliding.remove(&name);
                    s.rooms.remove(&name);
                    s.offline.remove(&name);
                    s.silenced.remove(&name);
                    s.groups.retain(|(a, _), _| a != &name);
                    s.recent.retain(|(a, _)| a != &name);
                    s.drafts.retain(|(a, _), _| a != &name);
                    if s.selected.as_ref().is_some_and(|(a, _)| a == &name) {
                        s.generation += 1;
                        if let Some(w) = s.watch.take() {
                            w.abort();
                        }
                        s.selected = None;
                        s.timeline = None;
                        s.events.clear();
                        buffer.set_text("");
                        model.remove_all();
                    }
                    drop(s);
                    chats.remove_account(&name);
                    (sidebar.forget)(&name);
                    refresh_accounts();
                    (sidebar.refresh)();
                    let empty = state.borrow().accounts.is_empty();
                    onboarding.set_visible(empty);
                    if empty {
                        welcome.set_description(Some("Add a Matrix account to get started."));
                    }
                    if state.borrow().selected.is_none() {
                        content_stack.set_visible_child_name("welcome");
                        compose_row.set_visible(false);
                    }
                    status.set_text("Signed out");
                }
                Update::Connectivity(account, online) => {
                    let mut s = state.borrow_mut();
                    if !s.accounts.contains_key(&account) {
                        continue;
                    }
                    if online {
                        s.offline.remove(&account);
                    } else {
                        s.offline.insert(account.clone());
                    }
                    drop(s);
                    (sidebar.refresh)();
                    status.set_text(&format!(
                        "{account} {}",
                        if online { "connected" } else { "offline" }
                    ));
                }
                Update::Status(msg) => {
                    status.set_text(&msg);
                    toast.add_toast(adw::Toast::new(&msg));
                }
                Update::Timeline(g, t, lines) if g == state.borrow().generation => {
                    let mut s = state.borrow_mut();
                    let first = s.timeline.is_none();
                    let stick =
                        adjustment.upper() - adjustment.page_size() - adjustment.value() < 24.;
                    let changed_last = s.events.last().map(|i| i.unique_id())
                        != lines.last().map(|i| i.unique_id());
                    let at_live_end = !latest.is_visible() && (stick || first);
                    if at_live_end
                        && changed_last
                        && verification_window.is_active()
                        && verification_window.is_visible()
                    {
                        let live = t.clone();
                        runtime.spawn(async move {
                            let _ = live
                                .mark_as_read(matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType::Read)
                                .await;
                        });
                    }
                    s.timeline = Some(t);
                    let focus = s.focus_event.take();
                    if let Some((_, room)) = &s.selected {
                        timeline_view::update(&model, &s.events, &lines, room);
                    }
                    if let Some(id) = focus {
                        if let Some(index) = lines.iter().position(|item| {
                            item.as_event().and_then(|e| e.event_id()) == Some(&id)
                        }) {
                            list.scroll_to(
                                index as u32,
                                gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT,
                                None,
                            );
                            if let Some(select) =
                                list.model().and_downcast::<gtk::SingleSelection>()
                            {
                                glib::timeout_add_local_once(
                                    std::time::Duration::from_millis(1200),
                                    move || select.set_selected(gtk::INVALID_LIST_POSITION),
                                );
                            }
                        } else {
                            status.set_text("The requested event is unavailable");
                        }
                    } else if at_live_end && changed_last && !lines.is_empty() {
                        list.scroll_to(lines.len() as u32 - 1, gtk::ListScrollFlags::NONE, None);
                    }
                    s.events = lines;
                }
                Update::Timeline(..) => {}
                Update::Rooms(account, joined) => {
                    if !state
                        .borrow()
                        .accounts
                        .get(&account)
                        .is_some_and(|(_, t)| t.is_some())
                    {
                        continue;
                    }
                    let mut s = state.borrow_mut();
                    let route = s.pending_route.as_ref().and_then(|(a, r, e)| {
                        if a != &account {
                            return None;
                        }
                        joined
                            .iter()
                            .find(|room| room.room_id().as_str() == r)
                            .map(|room| (room.clone(), e.clone()))
                    });
                    if route.is_some() {
                        s.pending_route = None;
                    }
                    s.rooms.insert(account, joined);
                    drop(s);
                    if let Some((room, event)) = route {
                        open(room, Some(backend::Focus::Event(event)));
                    }

                    (sidebar.refresh)();
                }
            }
        }
    });
}

#[cfg(test)]
mod gui_tests {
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
    fn wait(mut ready: impl FnMut() -> bool) -> Result<(), backend::Failure> {
        let context = glib::MainContext::default();
        let start = Instant::now();
        while !ready() {
            while context.pending() {
                context.iteration(false);
            }
            if start.elapsed() > Duration::from_secs(45) {
                return Err("GUI acceptance timeout".into());
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Ok(())
    }
    #[test]
    #[ignore = "requires tests/local_synapse.py and a graphical session"]
    fn native_send_and_history() -> Result<(), backend::Failure> {
        gtk::init()?;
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
        get("sign-in")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        let rooms = get("room-list").downcast::<gtk::ListView>().unwrap();
        let model = rooms.model().unwrap();
        let fixture_name =
            env::var("MATRIX_TEST_ROOM_NAME").unwrap_or_else(|_| "Fixture room".into());
        let row_for = |account: &str| {
            (0..model.n_items()).find(|&i| {
                model
                    .item(i)
                    .and_downcast::<gtk::StringObject>()
                    .is_some_and(|v| {
                        v.string().contains(&fixture_name) && v.string().contains(account)
                    })
            })
        };
        wait(|| row_for("@probe:localhost").is_some())?;
        let switch = Instant::now();
        rooms.emit_by_name::<()>("activate", &[&row_for("@probe:localhost").unwrap()]);
        let messages = get("timeline").downcast::<gtk::ListView>().unwrap();
        wait(|| messages.model().unwrap().n_items() > 0)?;
        eprintln!(
            "First room switch {:.1} ms",
            switch.elapsed().as_secs_f64() * 1000.
        );
        let buffer = get("composer")
            .downcast::<sourceview5::View>()
            .unwrap()
            .buffer();
        let pss = || -> Result<String, backend::Failure> {
            Ok(std::fs::read_to_string("/proc/self/smaps_rollup")?
                .lines()
                .find(|l| l.starts_with("Pss:"))
                .unwrap_or("unknown")
                .to_owned())
        };
        eprintln!("One account foreground {}", pss()?);
        let bg = get("background-toggle")
            .downcast::<gtk::CheckButton>()
            .unwrap();
        bg.set_active(true);
        win.close();
        wait(|| !win.is_visible())?;
        eprintln!("Background {}", pss()?);
        let mut last = Instant::now();
        let mut warm = Vec::new();
        for _ in 0..8 {
            win.present();
            wait(|| win.is_mapped())?;
            warm.push(last.elapsed().as_secs_f64() * 1000.);
            win.close();
            wait(|| !win.is_visible())?;
            last = Instant::now();
        }
        win.present();
        wait(|| win.is_mapped())?;
        bg.set_active(false);
        eprintln!("Warm window milliseconds {warm:?}");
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
        rooms.emit_by_name::<()>("activate", &[&row_for("@peer:localhost").unwrap()]);
        assert_eq!(buffer.char_count(), 0);
        let tabs = get("chat-tabs");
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
        let selection = model.clone().downcast::<gtk::SingleSelection>().unwrap();
        selection.set_selected(row_for("@probe:localhost").unwrap());
        get("group-assign")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        assert_eq!(row_for("@probe:localhost"), Some(1));
        selection.set_selected(0);
        rooms.emit_by_name::<()>("activate", &[&0u32]);
        assert!(row_for("@probe:localhost").is_none());
        assert!(row_for("@peer:localhost").is_some());
        let edit = get("group-inline-rename")
            .downcast::<gtk::MenuButton>()
            .unwrap();
        let field = edit
            .popover()
            .unwrap()
            .child()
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

        let start = Instant::now();
        gtk::prelude::WidgetExt::activate_action(&win, "win.search", None)?;
        let entry = get("search-query").downcast::<gtk::Entry>().unwrap();
        let results = get("search-results").downcast::<gtk::ListView>().unwrap();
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
        gtk::prelude::WidgetExt::activate_action(
            &win,
            "win.open-thread",
            Some(&env::var("MATRIX_TEST_EVENT")?.to_variant()),
        )?;
        let replies = get("thread-messages").downcast::<gtk::ListView>().unwrap();
        wait(|| replies.is_mapped() && replies.model().unwrap().n_items() > 0)?;
        let reply = get("thread-reply").downcast::<gtk::Entry>().unwrap();
        reply.set_text("A reply from the thread pane");
        reply.emit_activate();
        wait(|| reply.text().is_empty() && replies.model().unwrap().n_items() > 1)?;
        if let Some(path) = env::var_os("MATRIX_TEST_SCREENSHOT") {
            snapshot(path)?;
        }
        let nav = get("room-navigation")
            .downcast::<adw::OverlaySplitView>()
            .unwrap();
        win.set_default_size(520, 640);
        wait(|| nav.is_collapsed() && !nav.shows_sidebar() && get("composer").is_mapped())?;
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
            wait(|| start.elapsed() >= Duration::from_secs(30))?;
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
        buffer.set_text("Native send smoke test");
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
                                    .is_some_and(|m| m.body() == "Native send smoke test")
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
            .await??;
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
            Some("app.open-event")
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
        gtk::gio::bus_unown_name(owner);
        bus.unregister_object(registration)?;
        win.close();
        Ok(())
    }
}
