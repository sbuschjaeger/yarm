#![recursion_limit = "512"]
mod accounts;
mod actions;
mod appearance;
mod attention;
mod avatars;
mod backend;
mod chats;
mod conversations;
mod desktop;
mod editor;
mod emoji;
mod grammar;
use yarm::formatting;
mod media;
mod resume;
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
use sourceview5::prelude::BufferExt;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};
use tokio::{runtime::Runtime, task::JoinHandle};

type SelectSidebarRoom = Rc<dyn Fn(Option<&Room>)>;

#[derive(Default)]
struct State {
    offline: std::collections::BTreeSet<String>,
    select_sidebar_room: Option<SelectSidebarRoom>,
    silenced: std::collections::BTreeSet<String>,
    sliding: BTreeMap<String, Arc<matrix_sdk_ui::room_list_service::RoomListService>>,
    accounts: BTreeMap<String, (session::Account, Option<JoinHandle<()>>)>,
    groups: BTreeMap<(String, String), String>,
    activity: BTreeMap<String, BTreeMap<matrix_sdk::ruma::OwnedRoomId, u64>>,
    recent: std::collections::VecDeque<(String, String)>,
    rooms: BTreeMap<String, Vec<Room>>,
    selected: Option<(String, Room)>,
    drafts: BTreeMap<(String, String), String>,
    timeline: Option<Arc<Timeline>>,
    events: Vec<Arc<matrix_sdk_ui::timeline::TimelineItem>>,
    pending_route: Option<(String, String, Option<matrix_sdk::ruma::OwnedEventId>)>,
    view_focus: Option<backend::Focus>,
    hold_unread: bool,
    read_boundary: Option<matrix_sdk::ruma::OwnedEventId>,
    unread_count: u64,
    after_receipt: bool,
    focus_event: Option<matrix_sdk::ruma::OwnedEventId>,
    loading_older: bool,
    reached_start: bool,
    stick_bottom: bool,
    generation: u64,
    watch: Option<JoinHandle<()>>,
    subscribing: Option<JoinHandle<()>>,
}

impl State {
    fn take_notification_room(
        &mut self,
        account: &str,
        rooms: &[Room],
    ) -> Option<(Room, Option<matrix_sdk::ruma::OwnedEventId>)> {
        let (owner, id, _) = self.pending_route.as_ref()?;
        if owner != account {
            return None;
        }
        let room = rooms
            .iter()
            .find(|room| room.room_id().as_str() == id)?
            .clone();
        let (_, _, event) = self.pending_route.take()?;
        Some((room, event))
    }
    fn subscribe_selected(&mut self, runtime: &Runtime) {
        if let Some(task) = self.subscribing.take() {
            task.abort();
        }
        if let Some((owner, room)) = &self.selected
            && let Some(service) = self.sliding.get(owner).cloned()
        {
            let id = room.room_id().to_owned();
            self.subscribing = Some(runtime.spawn(async move {
                service.set_room_subscriptions(&[&id]).await;
            }));
        }
    }
}

const APP_NAME: &str = "YARM: Yet Another Rust Matrix Client";

fn main() -> glib::ExitCode {
    glib::set_application_name(APP_NAME);
    glib::set_prgname(Some("org.example.MatrixNativeDev"));
    let runtime = Arc::new(Runtime::new().expect("Tokio runtime"));
    let app = gtk::Application::builder()
        .application_id("org.example.MatrixNativeDev")
        .build();
    app.connect_startup(move |app| build(app, runtime.clone()));
    app.connect_activate(|app| {
        if let Some(window) = app
            .windows()
            .into_iter()
            .find(|w| w.is::<gtk::ApplicationWindow>())
        {
            window.unminimize();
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
    let workspace = resume::Workspace::default();
    app.connect_shutdown(glib::clone!(
        #[strong]
        workspace,
        #[strong]
        state,
        move |_| {
            for (owner, times) in std::mem::take(&mut state.borrow_mut().activity) {
                workspace.change(&owner, |saved| saved.activity = times);
            }
            workspace.flush();
        }
    ));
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
    let appearance = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for page in [&writing, &desktop_options, &appearance] {
        page.set_margin_top(18);
        page.set_margin_start(20);
        page.set_margin_end(20);
    }
    for (id, title, child) in [
        ("accounts", "Accounts", &settings),
        ("composer", "Composer", &writing),
        ("appearance", "Appearance", &appearance),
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
        .placeholder_text("https://matrix.example.org")
        .build();
    let user = gtk::Entry::builder().placeholder_text("Username").build();
    let password = gtk::PasswordEntry::builder()
        .placeholder_text("Password")
        .build();
    let remember = gtk::CheckButton::with_label("Remember session");
    remember.set_active(true);
    let sign = gtk::Button::with_label("Sign in with password");
    server.set_widget_name("homeserver");
    user.set_widget_name("username");
    password.set_widget_name("password");
    sign.set_widget_name("sign-in");
    remember.set_widget_name("remember-session");
    login.set_margin_top(10);
    let server_label = gtk::Label::builder()
        .label("Homeserver")
        .xalign(0.)
        .css_classes(["caption-heading"])
        .build();
    login.append(&server_label);
    login.append(&server);
    let browser = gtk::Button::with_label("Sign in with browser (SSO)");
    browser.add_css_class("suggested-action");
    browser.set_widget_name("sso-sign-in");
    login.append(&browser);
    login.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    login.append(
        &gtk::Label::builder()
            .label("Password sign-in")
            .xalign(0.)
            .css_classes(["caption-heading"])
            .build(),
    );
    login.append(&user);
    login.append(&password);
    login.append(&sign);
    login.append(&remember);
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
    heading.add_css_class("heading");
    heading.set_text("YARM");
    let room_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    room_header.add_css_class("room-toolbar");
    room_header.append(&browse);
    let room_avatar = adw::Avatar::new(26, Some("YARM"), true);
    room_header.append(&room_avatar);
    heading.set_hexpand(true);
    room_header.append(&heading);

    let room_info = gtk::Label::builder()
        .selectable(true)
        .wrap(true)
        .max_width_chars(40)
        .xalign(0.)
        .build();
    let details = gtk::Box::new(gtk::Orientation::Vertical, 6);
    room_info.set_widget_name("room-details-text");
    details.append(&room_info);
    let info_pop = gtk::Popover::builder().child(&details).build();
    for (name, action) in [
        ("Invite someone…", "win.invite"),
        ("Leave room…", "win.leave"),
    ] {
        let button = gtk::Button::with_label(name);
        button.set_action_name(Some(action));
        button.connect_clicked(glib::clone!(
            #[weak]
            info_pop,
            move |_| info_pop.popdown()
        ));
        details.append(&button);
    }
    let info = gtk::MenuButton::builder()
        .icon_name("dialog-information-symbolic")
        .tooltip_text("Room details")
        .popover(&info_pop)
        .build();
    info.set_visible(false);
    room_header.append(&info);

    let avatars = avatars::Avatars::new(runtime.clone());
    let (list, model) = timeline_view::new(runtime.clone(), avatars.clone(), true);
    list.set_widget_name("timeline");
    list.update_property(&[gtk::accessible::Property::Label("Room messages")]);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    let adjustment = scroll.vadjustment();
    let content_stack = gtk::Stack::new();
    let welcome = adw::StatusPage::builder()
        .icon_name("org.example.MatrixNativeDev")
        .title(APP_NAME)
        .description("A native Matrix client. Because apparently we needed another one.")
        .build();
    let onboarding = gtk::Button::with_label("Add account");
    onboarding.set_action_name(Some("win.preferences"));
    onboarding.add_css_class("suggested-action");
    onboarding.add_css_class("pill");
    onboarding.set_halign(gtk::Align::Center);
    welcome.set_child(Some(&onboarding));
    content_stack.add_named(&welcome, Some("welcome"));
    let room_view = gtk::Overlay::new();
    room_view.set_child(Some(&scroll));
    let empty_timeline = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let empty_label = gtk::Label::builder()
        .label("Loading messages…")
        .wrap(true)
        .max_width_chars(44)
        .build();
    let retry_history = gtk::Button::with_label("Reload history");
    empty_timeline.append(&empty_label);
    empty_timeline.append(&retry_history);
    room_view.add_overlay(&empty_timeline);
    content_stack.add_named(&room_view, Some("room"));
    let locked = adw::Banner::builder()
        .title("Some messages are waiting for encryption keys")
        .button_label("Unlock history")
        .build();
    conversation.append(&locked);
    content_stack.set_vexpand(true);
    conversation.append(&content_stack);
    let buffer = sourceview5::Buffer::new(None);
    let scheme = glib::clone!(
        #[weak]
        buffer,
        move |style: &adw::StyleManager| {
            let name = if style.is_dark() {
                "Adwaita-dark"
            } else {
                "Adwaita"
            };
            buffer.set_style_scheme(
                sourceview5::StyleSchemeManager::default()
                    .scheme(name)
                    .as_ref(),
            );
        }
    );
    let style = adw::StyleManager::default();
    scheme(&style);
    style.connect_dark_notify(scheme);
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
    composer.set_top_margin(5);
    composer.set_bottom_margin(5);
    composer.set_left_margin(4);
    let compose_overlay = gtk::Overlay::new();
    let placeholder = gtk::Label::builder()
        .label("Message…")
        .valign(gtk::Align::Start)
        .margin_top(5)
        .margin_start(4)
        .halign(gtk::Align::Start)
        .can_target(false)
        .build();
    placeholder.add_css_class("dim-label");
    let input_scroll = gtk::ScrolledWindow::builder()
        .child(&composer)
        .hexpand(true)
        .propagate_natural_height(true)
        .min_content_height(30)
        .max_content_height(144)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    input_scroll.set_widget_name("composer-scroll");
    let scroll_pending = Rc::new(std::cell::Cell::new(false));
    buffer.connect_cursor_position_notify(glib::clone!(
        #[weak]
        composer,
        move |buf| {
            if !composer.is_mapped() || scroll_pending.replace(true) {
                return;
            }
            composer.add_tick_callback(glib::clone!(
                #[strong]
                scroll_pending,
                #[strong]
                buf,
                move |view, _| {
                    scroll_pending.set(false);
                    view.scroll_mark_onscreen(&buf.get_insert());
                    glib::ControlFlow::Break
                }
            ));
        }
    ));
    compose_overlay.set_hexpand(true);
    compose_overlay.set_child(Some(&input_scroll));
    compose_overlay.add_overlay(&placeholder);
    buffer.connect_changed(glib::clone!(
        #[strong]
        placeholder,
        #[weak]
        composer,
        move |b| placeholder.set_visible(b.char_count() == 0 && !composer.has_focus())
    ));
    composer.connect_has_focus_notify(glib::clone!(
        #[strong]
        placeholder,
        #[strong]
        buffer,
        move |view| placeholder.set_visible(buffer.char_count() == 0 && !view.has_focus())
    ));
    let entry_column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let inline = actions::Inline::new(&composer);
    entry_column.append(&inline.bar);
    entry_column.append(&compose_overlay);
    compose_row.append(&entry_column);
    let send = gtk::Button::builder()
        .icon_name("mail-send-symbolic")
        .tooltip_text("Send message")
        .valign(gtk::Align::Center)
        .build();
    send.add_css_class("circular");
    send.add_css_class("suggested-action");
    let picker = emoji::palette(glib::clone!(
        #[strong]
        buffer,
        move |emoji| buffer.insert_at_cursor(emoji)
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
    buffer.connect_changed(glib::clone!(
        #[strong]
        inline,
        #[strong]
        workspace,
        #[strong]
        state,
        move |buf| {
            if inline.editing() {
                return;
            }
            let Ok(s) = state.try_borrow() else { return };
            if let Some((a, r)) = &s.selected {
                workspace.change(a, |saved| {
                    let id = r.room_id().to_string();
                    let text = buf.text(&buf.start_iter(), &buf.end_iter(), true);
                    if text.is_empty() {
                        saved.drafts.remove(&id);
                    } else {
                        saved.drafts.insert(id, text.to_string());
                    }
                });
            }
        }
    ));
    attention::rooms(&details, state.clone(), runtime.clone(), &status);
    editor::configure(&composer, &buffer, &send, &writing, &conversation);
    attention::completion(
        &conversation,
        &composer,
        &buffer,
        state.clone(),
        runtime.clone(),
    );
    send.set_widget_name("send-message");
    compose_row.append(&send);
    conversation.append(&compose_row);
    let thread = thread_view::ThreadView::new(
        &conversation,
        runtime.clone(),
        avatars.clone(),
        workspace.clone(),
    );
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
    status.set_wrap(true);
    let cancel_login = Rc::new(RefCell::new(None::<tokio::sync::oneshot::Sender<()>>));
    for (button, sso) in [(&sign, false), (&browser, true)] {
        button.connect_clicked(glib::clone!(
            #[strong]
            runtime,
            #[strong]
            tx,
            #[strong]
            status,
            #[strong]
            sign,
            #[strong]
            browser,
            #[strong]
            cancel_login,
            #[strong]
            user,
            #[strong]
            password,
            #[strong]
            server,
            #[strong]
            remember,
            move |button| {
                if let Some(cancel) = cancel_login.borrow_mut().take() {
                    let _ = cancel.send(());
                    button.set_sensitive(false);
                    return;
                }
                let receiver = sso.then(|| {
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
                    sso,
                    receiver,
                ));
                password.set_text("");
                sign.set_sensitive(false);
                browser.set_sensitive(sso);
                if sso {
                    button.set_label("Cancel sign-in");
                }
                status.set_text("Signing in…");
                glib::spawn_future_local(glib::clone!(
                    #[strong]
                    tx,
                    #[strong]
                    status,
                    #[strong]
                    browser,
                    #[strong]
                    sign,
                    #[strong]
                    cancel_login,
                    async move {
                        let result = task.await;
                        cancel_login.borrow_mut().take();
                        browser.set_label("Sign in with browser (SSO)");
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
                            Ok(Err(e)) => {
                                let msg = e.to_string();
                                status.set_text(&msg);
                                let mut tx = tx;
                                let _ = tx
                                    .send(Update::Log(
                                        yarm::verify::LogLevel::Error,
                                        format!("Sign-in failed: {msg}"),
                                    ))
                                    .await;
                            }
                            Err(e) => {
                                let msg = e.to_string();
                                status.set_text(&msg);
                                let mut tx = tx;
                                let _ = tx
                                    .send(Update::Log(
                                        yarm::verify::LogLevel::Error,
                                        format!("Sign-in task failed: {msg}"),
                                    ))
                                    .await;
                            }
                        }
                        sign.set_sensitive(true);
                        browser.set_sensitive(true);
                    }
                ));
            }
        ));
    }
    let older = gtk::Button::builder()
        .icon_name("go-up-symbolic")
        .tooltip_text("Load older messages")
        .build();
    older.set_widget_name("history-backward");
    older.set_sensitive(false);
    older.add_css_class("flat");
    let load_older = Rc::new(glib::clone!(
        #[strong]
        state,
        #[strong]
        runtime,
        #[strong]
        tx,
        #[strong]
        older,
        move || {
            let (timeline, generation) = {
                let mut s = state.borrow_mut();
                if s.loading_older || s.reached_start {
                    return;
                }
                let Some(t) = s.timeline.clone() else {
                    return;
                };
                s.loading_older = true;
                s.stick_bottom = false;
                (t, s.generation)
            };
            older.set_sensitive(false);
            let mut tx = tx.clone();
            let task = runtime.spawn(async move {
                match backend::paginate_older(&timeline).await {
                    Ok(reached) => reached,
                    Err(e) => {
                        let _ = tx.send(Update::Status(e.to_string())).await;
                        false
                    }
                }
            });
            glib::spawn_future_local(glib::clone!(
                #[strong]
                state,
                #[strong]
                older,
                async move {
                    let reached = task.await.unwrap_or(false);
                    let mut s = state.borrow_mut();
                    if s.generation == generation {
                        s.loading_older = false;
                        s.reached_start |= reached;
                        older.set_sensitive(!s.reached_start && s.timeline.is_some());
                    }
                }
            ));
        }
    ));
    older.connect_clicked(glib::clone!(
        #[strong]
        load_older,
        move |_| load_older()
    ));
    scroll.connect_edge_reached(glib::clone!(
        #[strong]
        load_older,
        #[strong]
        adjustment,
        move |_, edge| {
            if edge == gtk::PositionType::Top && adjustment.upper() > adjustment.page_size() + 1. {
                load_older();
            }
        }
    ));
    scroll.connect_edge_overshot(glib::clone!(
        #[strong]
        load_older,
        move |_, edge| {
            if edge == gtk::PositionType::Top {
                load_older();
            }
        }
    ));
    let follow_send = gtk::CheckButton::with_label("Scroll to the newest message after sending");
    follow_send.set_widget_name("scroll-after-send");
    let follow_file = glib::user_config_dir().join("matrix-native-dev/scroll-after-send");
    follow_send.set_active(std::fs::read_to_string(&follow_file).map_or(true, |v| v == "true"));
    follow_send.connect_toggled(glib::clone!(
        #[strong]
        status,
        move |button| {
            let result = std::fs::create_dir_all(follow_file.parent().unwrap())
                .and_then(|_| std::fs::write(&follow_file, button.is_active().to_string()));
            if let Err(e) = result {
                status.set_text(&e.to_string());
            }
        }
    ));
    writing.append(&follow_send);
    let follow_live = gtk::CheckButton::with_label("Always scroll to new messages in a live chat");
    follow_live.set_widget_name("follow-live");
    let file = glib::user_config_dir().join("matrix-native-dev/follow-live");
    follow_live.set_active(std::fs::read_to_string(&file).is_ok_and(|s| s == "true"));
    follow_live.connect_toggled(move |w| {
        if let Err(e) = std::fs::create_dir_all(file.parent().unwrap())
            .and_then(|_| std::fs::write(&file, w.is_active().to_string()))
        {
            glib::g_warning!("yarm", "Cannot save follow preference: {e}");
        }
    });
    writing.append(&follow_live);
    let latest = gtk::Button::builder()
        .icon_name("go-bottom-symbolic")
        .tooltip_text("Jump to latest")
        .build();
    send.connect_clicked(glib::clone!(
        #[strong]
        inline,
        #[strong]
        follow_send,
        #[strong]
        latest,
        #[strong]
        list,
        #[strong]
        model,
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
            let task = inline.send(timeline, text.clone(), &runtime);
            button.set_sensitive(false);
            glib::spawn_future_local(glib::clone!(
                #[strong]
                inline,
                #[strong]
                follow_send,
                #[strong]
                latest,
                #[strong]
                list,
                #[strong]
                model,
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
                                inline.sent();
                            }
                            if generation == state.borrow().generation && follow_send.is_active() {
                                if state.borrow().view_focus.is_some() {
                                    latest.emit_clicked();
                                } else if let Some(last) = model.n_items().checked_sub(1) {
                                    list.scroll_to(last, gtk::ListScrollFlags::NONE, None);
                                }
                            }
                        }
                        Ok(Err(e)) => status.set_text(&e.to_string()),
                        Err(e) => status.set_text(&e.to_string()),
                    }
                    if generation == state.borrow().generation {
                        button.set_sensitive(true);
                    }
                }
            ));
        }
    ));
    room_header.insert_child_after(&older, Some(&heading));
    let newer = gtk::Button::builder()
        .icon_name("go-down-symbolic")
        .tooltip_text("Load later messages")
        .build();
    newer.set_widget_name("history-forward");
    newer.set_sensitive(false);
    newer.add_css_class("flat");
    room_header.insert_child_after(&newer, Some(&older));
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
    latest.set_sensitive(false);
    latest.add_css_class("flat");
    room_header.insert_child_after(&latest, Some(&newer));
    let clear_conversation = Rc::new(glib::clone!(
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
        room_avatar,
        #[strong]
        info,
        #[strong]
        inline,
        #[strong]
        latest,
        #[strong]
        older,
        #[strong]
        newer,
        #[strong]
        locked,
        move |save_draft: bool| {
            latest.set_sensitive(false);
            older.set_sensitive(false);
            newer.set_sensitive(false);
            locked.set_revealed(false);
            inline.cancel();
            thread.close();
            let mut s = state.borrow_mut();
            if let Some((a, r)) = s.selected.take()
                && save_draft
            {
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
            s.loading_older = false;
            s.reached_start = false;
            s.stick_bottom = false;
            s.events.clear();
            model.remove_all();
            buffer.set_text("");
            compose_row.set_visible(false);
            if let Some(select) = &s.select_sidebar_room {
                select(None);
            }
            content_stack.set_visible_child_name("welcome");
            heading.set_text("YARM");
            room_avatar.set_text(Some("YARM"));
            room_avatar.set_custom_image(gtk::gdk::Paintable::NONE);
            info.set_visible(false);
        }
    ));
    let chats = chats::Chats::new(
        workspace.clone(),
        glib::clone!(
            #[strong]
            clear_conversation,
            move || clear_conversation(true)
        ),
    );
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
        older,
        #[strong]
        latest,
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
        #[strong]
        workspace,
        #[strong]
        inline,
        #[strong]
        composer,
        #[strong]
        send,
        #[strong]
        avatars,
        #[strong]
        room_avatar,
        #[strong]
        placeholder,
        #[strong]
        locked,
        #[strong]
        empty_timeline,
        #[strong]
        empty_label,
        move |room: Room, target: Option<backend::Focus>| {
            if let Some(backend::Focus::Thread(root)) = target {
                thread.open(room, root, &state.borrow().events);
                return;
            }
            let client = room.client();
            let account_id = client.user_id().unwrap().as_str();
            if let Some(backend::Focus::Event(id)) = &target {
                workspace.change(account_id, |s| {
                    s.anchors.insert(room.room_id().to_string(), id.clone());
                });
            } else {
                workspace.change(account_id, |s| {
                    s.anchors.remove(room.room_id().as_str());
                });
            }
            inline.cancel();
            thread.close();
            chats.select(&room);
            if pane.is_collapsed() {
                pane.set_show_sidebar(false);
            }
            let account = room.client().user_id().unwrap().to_string();
            content_stack.set_visible_child_name("room");
            locked.set_revealed(false);
            empty_label.set_text("Loading messages…");
            empty_timeline.set_visible(true);
            compose_row.set_visible(true);
            composer.grab_focus();
            let title = backend::room_name(&room);
            heading.set_text(&title);
            room_avatar.set_text(Some(&title));
            placeholder.set_text(&format!("Message {title}…"));
            let active_room = room.clone();
            avatars.bind(
                &room_avatar,
                client.clone(),
                room.avatar_url(),
                glib::clone!(
                    #[strong]
                    state,
                    move || {
                        state.try_borrow().is_ok_and(|s| {
                            s.selected.as_ref().is_some_and(|(owner, r)| {
                                owner == active_room.client().user_id().unwrap().as_str()
                                    && r.room_id() == active_room.room_id()
                            })
                        })
                    }
                ),
            );
            let security = room.encryption_state();
            let protection = if security.is_encrypted() {
                "End-to-end encrypted"
            } else if security.is_unknown() {
                "Encryption status pending"
            } else {
                "Unencrypted room"
            };
            info.set_visible(true);
            room_info.set_text(&format!(
                "{}\n{}\n{}\n{}{}",
                title,
                room.room_id(),
                account,
                protection,
                room.topic().map(|t| format!("\n\n{t}")).unwrap_or_default()
            ));
            let mut s = state.borrow_mut();
            if let Some((a, r)) = s.selected.take() {
                s.drafts.insert(
                    (a, r.room_id().to_string()),
                    buffer
                        .text(&buffer.start_iter(), &buffer.end_iter(), true)
                        .to_string(),
                );
            }
            let saved = workspace
                .get(&account, |v| v.drafts.get(room.room_id().as_str()).cloned())
                .flatten();
            buffer.set_text(
                s.drafts
                    .get(&(account.clone(), room.room_id().to_string()))
                    .map(String::as_str)
                    .or(saved.as_deref())
                    .unwrap_or(""),
            );
            if let Some(task) = s.watch.take() {
                task.abort();
            }
            let key = (account.clone(), room.room_id().to_string());
            s.recent.retain(|r| r != &key);
            s.recent.push_front(key);
            s.recent.truncate(40);
            s.events.clear();
            s.hold_unread = false;
            s.read_boundary = None;
            s.unread_count = 0;
            s.after_receipt = false;
            s.view_focus = target.clone();
            s.focus_event = match &target {
                Some(backend::Focus::Event(id)) => Some(id.clone()),
                _ => None,
            };
            s.loading_older = false;
            s.reached_start = false;
            s.stick_bottom = target.is_none();
            s.generation += 1;
            s.timeline = None;
            send.set_sensitive(false);
            model.remove_all();
            older.set_sensitive(false);
            newer.set_sensitive(matches!(target, Some(backend::Focus::Event(_))));
            latest.set_sensitive(true);
            if let Some(select) = &s.select_sidebar_room {
                select(Some(&room));
            }
            s.selected = Some((account, room.clone()));
            s.subscribe_selected(&runtime);
            s.watch = Some(runtime.spawn(backend::watch(room, s.generation, target, tx.clone())));
        }
    ));
    retry_history.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        open,
        move |_| {
            let selection = state.borrow().selected.clone();
            let focus = state.borrow().view_focus.clone();
            if let Some((_, room)) = selection {
                open(room, focus);
            }
        }
    ));
    locked.connect_button_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        runtime,
        move |banner| {
            let client = state.borrow().selected.as_ref().map(|(_, r)| r.client());
            if let Some(c) = client
                && let Some(parent) = banner.root().and_downcast::<gtk::Window>()
            {
                accounts::recovery_prompt(&parent, c, runtime.clone());
            }
        }
    ));
    chats.connect(&open);
    let unread_jump = gtk::Button::with_label("Jump to first unread");
    unread_jump.set_widget_name("first-unread");
    details.append(&unread_jump);
    unread_jump.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        open,
        #[strong]
        list,
        #[strong]
        status,
        #[strong]
        info_pop,
        move |_| {
            info_pop.popdown();
            let s = state.borrow();
            let Some((_, room)) = s.selected.clone() else {
                return;
            };
            if let Some(id) = s.read_boundary.clone() {
                drop(s);
                open(room, Some(backend::Focus::Event(id)));
                state.borrow_mut().after_receipt = true;
            } else if s.unread_count > 0 && !s.events.is_empty() {
                let index = s
                    .events
                    .iter()
                    .enumerate()
                    .rev()
                    .filter(|(_, i)| {
                        i.as_event()
                            .is_some_and(|e| !e.is_own() && e.content().as_message().is_some())
                    })
                    .take(s.unread_count as usize)
                    .last()
                    .map_or(0, |(i, _)| i);
                list.scroll_to(index as u32, gtk::ListScrollFlags::FOCUS, None);
                status.set_text("Showing unread messages in loaded history");
            } else {
                status.set_text("No unread messages with a known position");
            }
        }
    ));
    let anchor_timer = Rc::new(RefCell::new(None::<glib::SourceId>));
    adjustment.connect_value_changed(glib::clone!(
        #[strong]
        state,
        #[strong]
        workspace,
        #[strong]
        anchor_timer,
        #[weak]
        scroll,
        move |adj| {
            let Ok(mut s) = state.try_borrow_mut() else {
                return;
            };
            if s.timeline.is_none() || !scroll.is_mapped() {
                return;
            }
            let at_bottom = adj.upper() - adj.page_size() - adj.value() <= 24.;
            if s.view_focus.is_none() && !s.loading_older {
                s.stick_bottom = at_bottom;
            }
            let generation = s.generation;
            drop(s);
            if let Some(source) = anchor_timer.borrow_mut().take() {
                source.remove();
            }
            let timer = anchor_timer.clone();
            let adj = adj.clone();
            let id = glib::timeout_add_local_once(
                std::time::Duration::from_millis(150),
                glib::clone!(
                    #[strong]
                    state,
                    #[strong]
                    workspace,
                    #[weak]
                    scroll,
                    move || {
                        timer.borrow_mut().take();
                        let Ok(s) = state.try_borrow() else {
                            return;
                        };
                        if s.generation != generation || s.timeline.is_none() || !scroll.is_mapped()
                        {
                            return;
                        }
                        let Some((owner, room)) = &s.selected else {
                            return;
                        };
                        let at_bottom = adj.upper() - adj.page_size() - adj.value() <= 24.;
                        let id = room.room_id().as_str();
                        let mut anchor = None;
                        if s.view_focus.is_some() || !at_bottom {
                            let mut picked = scroll.pick(
                                f64::from(scroll.width()) * 0.5,
                                4.,
                                gtk::PickFlags::DEFAULT,
                            );
                            while let Some(w) = picked {
                                if let Ok(event) = matrix_sdk::ruma::EventId::parse(w.widget_name())
                                {
                                    anchor = Some(event);
                                    break;
                                }
                                picked = w.parent();
                            }
                            if anchor.is_none() {
                                return;
                            }
                        }
                        if workspace.get(owner, |v| v.anchors.get(id) != anchor.as_ref())
                            == Some(true)
                        {
                            workspace.change(owner, |v| {
                                if let Some(e) = anchor {
                                    v.anchors.insert(id.to_owned(), e);
                                } else {
                                    v.anchors.remove(id);
                                }
                            });
                        }
                    }
                ),
            );
            *anchor_timer.borrow_mut() = Some(id);
        }
    ));
    latest.connect_clicked(glib::clone!(
        #[strong]
        adjustment,
        #[strong]
        list,
        #[strong]
        model,
        #[strong]
        open,
        #[strong]
        state,
        move |_| {
            let room = state.borrow().selected.as_ref().map(|(_, r)| r.clone());
            if let Some(room) = room {
                if state.borrow().view_focus.is_some() {
                    open(room, None);
                } else if let Some(last) = model.n_items().checked_sub(1) {
                    state.borrow_mut().stick_bottom = true;
                    list.scroll_to(last, gtk::ListScrollFlags::NONE, None);
                    adjustment.set_value((adjustment.upper() - adjustment.page_size()).max(0.));
                }
            }
        }
    ));
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&root));
    let toast = adw::ToastOverlay::new();
    toast.set_child(Some(&overlay));
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title(APP_NAME)
        .default_width(960)
        .default_height(640)
        .child(&toast)
        .build();
    let titlebar = gtk::HeaderBar::new();
    let decoration = gtk::Settings::for_display(&gtk::prelude::WidgetExt::display(&window));
    let sync_decoration = glib::clone!(
        #[weak]
        titlebar,
        move |settings: &gtk::Settings| {
            let layout = settings
                .gtk_decoration_layout()
                .unwrap_or_else(|| ":close".into());
            let (left, right) = layout.split_once(':').unwrap_or(("", layout.as_str()));
            let mut sides = [left.to_owned(), right.to_owned()];
            let side = usize::from(!left.split(',').any(|s| s == "close"));
            let mut buttons: Vec<_> = sides[side].split(',').filter(|s| !s.is_empty()).collect();
            for control in ["minimize", "maximize"] {
                if !layout.split([',', ':']).any(|s| s == control) {
                    let pos = buttons
                        .iter()
                        .position(|s| *s == "close" || control == "minimize" && *s == "maximize")
                        .unwrap_or(buttons.len());
                    buttons.insert(pos, control);
                }
            }
            sides[side] = buttons.join(",");
            titlebar.set_decoration_layout(Some(&sides.join(":")));
        }
    );
    sync_decoration(&decoration);
    decoration.connect_gtk_decoration_layout_notify(sync_decoration);
    titlebar.pack_start(&find);
    window.set_titlebar(Some(&titlebar));
    let (compact, tabs) = appearance::install(&window, &appearance);
    tabs.bind_property("active", &chats.bar, "visible")
        .sync_create()
        .build();
    tabs.connect_active_notify(glib::clone!(
        #[strong]
        state,
        #[strong]
        chats,
        move |tabs| {
            if tabs.is_active()
                && let Some((_, room)) = &state.borrow().selected
            {
                chats.select(room);
            }
        }
    ));
    chats.install_shortcuts(&window);
    let jump = gtk::gio::SimpleAction::new("jump-to-reply", Some(glib::VariantTy::STRING));
    let jump_seq = Rc::new(std::cell::Cell::new(0u64));
    jump.connect_activate(glib::clone!(
        #[strong]
        state,
        #[strong]
        list,
        #[strong]
        thread,
        #[strong]
        open,
        #[strong]
        jump_seq,
        move |_, target| {
            let Some(id) = target
                .and_then(|v| v.str())
                .and_then(|v| v.parse::<matrix_sdk::ruma::OwnedEventId>().ok())
            else {
                return;
            };
            let s = state.borrow();
            let Some((_, room)) = s.selected.clone() else {
                return;
            };
            let index = s
                .events
                .iter()
                .position(|item| item.as_event().and_then(|e| e.event_id()) == Some(id.as_ref()));
            drop(s);
            if let Some(index) = index {
                thread.close();
                list.scroll_to(
                    index as u32,
                    gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT,
                    None,
                );
                let seq = jump_seq.get().wrapping_add(1);
                jump_seq.set(seq);
                list.add_css_class("reply-destination");
                let list = list.clone();
                let jump_seq = jump_seq.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
                    if jump_seq.get() == seq {
                        list.remove_css_class("reply-destination");
                    }
                });
            } else {
                open(room, Some(backend::Focus::Event(id)));
            }
        }
    ));
    window.add_action(&jump);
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
                thread.open(room, id, &state.borrow().events);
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
                s.loading_older = false;
                s.reached_start = false;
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

    let log_buffer = Rc::new(RefCell::new(yarm::verify::LogBuffer::new(
        yarm::verify::MAX_LOG_ENTRIES,
    )));
    let logs_view = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(12)
        .right_margin(12)
        .build();
    logs_view.set_widget_name("logs-view");
    let logs_scroll = gtk::ScrolledWindow::builder()
        .child(&logs_view)
        .vexpand(true)
        .hexpand(true)
        .build();
    let logs_header = gtk::HeaderBar::new();
    let logs_copy = gtk::Button::with_label("Copy");
    logs_copy.set_widget_name("logs-copy");
    let logs_clear = gtk::Button::with_label("Clear");
    logs_clear.set_widget_name("logs-clear");
    logs_header.pack_start(&logs_copy);
    logs_header.pack_start(&logs_clear);
    let logs_window = gtk::Window::builder()
        .title("Logs")
        .titlebar(&logs_header)
        .transient_for(&window)
        .hide_on_close(true)
        .default_width(680)
        .default_height(420)
        .child(&logs_scroll)
        .build();
    logs_window.set_widget_name("logs-window");
    let sync_logs_view = Rc::new(glib::clone!(
        #[strong]
        log_buffer,
        #[strong]
        logs_view,
        move || {
            let text = log_buffer.borrow().format_all();
            let buf = logs_view.buffer();
            if text.is_empty() {
                buf.set_text("No log entries yet.");
            } else {
                buf.set_text(&text);
                let mut end = buf.end_iter();
                logs_view.scroll_to_iter(&mut end, 0.0, false, 0.0, 1.0);
            }
        }
    ));
    logs_copy.connect_clicked(glib::clone!(
        #[strong]
        log_buffer,
        #[weak]
        logs_window,
        move |_| {
            let text = log_buffer.borrow().format_all();
            gtk::prelude::WidgetExt::clipboard(&logs_window).set_text(&text);
        }
    ));
    logs_clear.connect_clicked(glib::clone!(
        #[strong]
        log_buffer,
        #[strong]
        sync_logs_view,
        move |_| {
            log_buffer.borrow_mut().clear();
            sync_logs_view();
        }
    ));
    let record_log = Rc::new(glib::clone!(
        #[strong]
        log_buffer,
        #[strong]
        logs_window,
        #[strong]
        sync_logs_view,
        move |level: yarm::verify::LogLevel, message: &str| {
            let timestamp = glib::DateTime::now_local()
                .ok()
                .and_then(|dt| dt.format("%H:%M:%S").ok())
                .map_or_else(|| "--:--:--".to_owned(), |s| s.to_string());
            log_buffer.borrow_mut().push(&timestamp, level, message);
            if logs_window.is_visible() {
                sync_logs_view();
            }
        }
    ));
    let logs_action = gtk::gio::SimpleAction::new("logs", None);
    logs_action.connect_activate(glib::clone!(
        #[strong]
        logs_window,
        #[strong]
        sync_logs_view,
        move |_, _| {
            sync_logs_view();
            logs_window.present();
        }
    ));
    window.add_action(&logs_action);
    let about = gtk::gio::SimpleAction::new("about", None);
    about.connect_activate(glib::clone!(
        #[weak]
        window,
        move |_, _| {
            adw::AboutWindow::builder()
                .transient_for(&window)
                .modal(true)
                .application_name("YARM: Yet Another Rust Matrix Client")
                .application_icon("org.example.MatrixNativeDev")
                .developer_name("Sebastian Buschjäger")
                .version(env!("CARGO_PKG_VERSION"))
                .comments(env!("CARGO_PKG_DESCRIPTION"))
                .website("https://github.com/sbuschjaeger/yarm")
                .license_type(gtk::License::MitX11)
                .build()
                .present();
        }
    ));
    window.add_action(&about);

    let account_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    settings.append(&account_box);
    let refresh_accounts = accounts::install(
        &account_box,
        state.clone(),
        runtime.clone(),
        tx.clone(),
        &status,
    );
    settings.append(&status);
    actions::install(
        &list,
        &window,
        state.clone(),
        open.clone(),
        runtime.clone(),
        &status,
        inline,
    );
    conversations::install(
        &window,
        &overlay,
        state.clone(),
        open.clone(),
        chats.clone(),
        runtime.clone(),
    );
    let sidebar = sidebar::install(
        &pane,
        &compact,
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
        &composer,
        &overlay,
        state.clone(),
        open.clone(),
        runtime.clone(),
    );
    let notification_open: search::Open = Rc::new(glib::clone!(
        #[strong]
        dismiss_search,
        #[strong]
        preferences,
        #[strong]
        open,
        move |room, target| {
            dismiss_search();
            preferences.set_visible(false);
            open(room, target);
        }
    ));
    let notify = desktop::install(
        &window,
        &desktop_options,
        state.clone(),
        notification_open,
        runtime.clone(),
        &status,
        std::path::Path::new("/.flatpak-info").exists(),
    );
    let verification_window = window.clone();
    let scroll_seq = Rc::new(std::cell::Cell::new(0u64));
    let mut last_restored = 0;
    let mut restored_generation = 0;
    glib::spawn_future_local(async move {
        while let Some(update) = rx.next().await {
            match update {
                Update::Activity(account, times) => {
                    let mut s = state.borrow_mut();
                    if s.accounts.contains_key(&account) {
                        let current = s.activity.entry(account).or_default();
                        let mut changed = false;
                        for (room, ts) in times {
                            let last = current.entry(room).or_default();
                            if ts > *last {
                                *last = ts;
                                changed = true;
                            }
                        }
                        drop(s);
                        if changed {
                            (sidebar.refresh_activity)();
                        }
                    }
                }
                Update::Sliding(a, service) => {
                    let mut s = state.borrow_mut();
                    let selected = s.selected.as_ref().is_some_and(|(owner, _)| owner == &a);
                    s.sliding.insert(a, service);
                    if selected {
                        s.subscribe_selected(&runtime);
                    }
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
                    record_log(
                        yarm::verify::LogLevel::Info,
                        &format!(
                            "{name}: {}",
                            if restored {
                                "account restored"
                            } else {
                                "signed in"
                            }
                        ),
                    );
                    let rooms = account.client.joined_rooms();
                    let mut restore_view = None;
                    if let Some(id) = account.id
                        && !state.borrow().accounts.contains_key(&name)
                    {
                        match runtime.spawn_blocking(move || resume::File::load(id)).await {
                            Ok(Ok((file, mut saved))) => {
                                state
                                    .borrow_mut()
                                    .activity
                                    .insert(name.clone(), std::mem::take(&mut saved.activity));
                                if restored {
                                    restore_view = Some(saved.clone());
                                }
                                workspace.insert(name.clone(), file, saved);
                            }
                            result => status.set_text(&format!(
                                "Could not restore workspace: {}",
                                match result {
                                    Err(e) => e.to_string(),
                                    Ok(Err(e)) => e.to_string(),
                                    _ => unreachable!(),
                                }
                            )),
                        }
                    }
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
                    if !restored {
                        accounts::recovery_prompt(
                            &verification_window,
                            account.client.clone(),
                            runtime.clone(),
                        );
                    }
                    s.accounts.insert(name.clone(), (account, task));
                    if !paused {
                        s.rooms.insert(name.clone(), rooms.clone());
                    }
                    drop(s);
                    refresh_accounts();
                    (sidebar.refresh)();
                    let pending = state.borrow_mut().take_notification_room(&name, &rooms);
                    if let Some((room, event)) = pending {
                        open(room, event.map(backend::Focus::Event));
                    }
                    if !paused && let Some(saved) = restore_view {
                        for id in &saved.tabs {
                            if let Some(r) = rooms.iter().find(|r| r.room_id().as_str() == id) {
                                chats.add(r, false);
                            }
                        }
                        if state.borrow().generation == restored_generation
                            && saved.selected_at > last_restored
                            && state.borrow().pending_route.is_none()
                            && let Some(r) = rooms
                                .iter()
                                .find(|r| Some(r.room_id().as_str()) == saved.active.as_deref())
                        {
                            last_restored = saved.selected_at;
                            open(r.clone(), None);
                            state.borrow_mut().focus_event =
                                saved.anchors.get(r.room_id().as_str()).cloned();
                            restored_generation = state.borrow().generation;
                            workspace.change(&name, |s| s.selected_at = saved.selected_at);
                            if let Some((id, root)) = saved.thread
                                && id == r.room_id().as_str()
                            {
                                thread.open(r.clone(), root, &[]);
                            }
                        }
                    }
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
                        s.offline.remove(&name);
                    }
                    drop(s);
                    if paused {
                        chats.remove_account(&name);
                        if state
                            .borrow()
                            .selected
                            .as_ref()
                            .is_some_and(|(a, _)| a == &name)
                        {
                            clear_conversation(true);
                        }
                    }
                    (sidebar.refresh)();
                    refresh_accounts();
                    status.set_text(if paused {
                        "Account paused"
                    } else {
                        "Resuming account"
                    });
                    record_log(
                        yarm::verify::LogLevel::Info,
                        &format!(
                            "{name}: {}",
                            if paused {
                                "account paused"
                            } else {
                                "resuming account"
                            }
                        ),
                    );
                }
                Update::Removed(name) => {
                    workspace.forget(&name);
                    thread.forget(&name);
                    avatars.forget(&name);
                    dismiss_search();
                    chats.remove_account(&name);
                    if state
                        .borrow()
                        .selected
                        .as_ref()
                        .is_some_and(|(a, _)| a == &name)
                    {
                        clear_conversation(false);
                    }
                    let mut s = state.borrow_mut();
                    if let Some((_, Some(task))) = s.accounts.remove(&name) {
                        task.abort();
                    }
                    s.sliding.remove(&name);
                    s.rooms.remove(&name);
                    s.activity.remove(&name);
                    s.offline.remove(&name);
                    s.silenced.remove(&name);
                    s.groups.retain(|(a, _), _| a != &name);
                    s.recent.retain(|(a, _)| a != &name);
                    s.drafts.retain(|(a, _), _| a != &name);
                    drop(s);
                    (sidebar.forget)(&name);
                    refresh_accounts();
                    (sidebar.refresh)();
                    let empty = state.borrow().accounts.is_empty();
                    onboarding.set_visible(empty);
                    if empty {
                        welcome.set_description(Some("Add a Matrix account to get started."));
                    }
                    status.set_text("Signed out");
                    record_log(yarm::verify::LogLevel::Info, &format!("{name}: signed out"));
                }
                Update::TimelineStart(g, reached) => {
                    let mut s = state.borrow_mut();
                    if s.generation == g {
                        s.reached_start |= reached;
                        older.set_sensitive(
                            !s.reached_start && !s.loading_older && s.timeline.is_some(),
                        );
                    }
                }
                Update::Connectivity(account, online) => {
                    let mut s = state.borrow_mut();
                    if !s.accounts.contains_key(&account) {
                        continue;
                    }
                    let changed = if online {
                        s.offline.remove(&account)
                    } else {
                        s.offline.insert(account.clone())
                    };
                    drop(s);
                    if changed {
                        (sidebar.refresh)();
                    }
                    status.set_text(&format!(
                        "{account} {}",
                        if online { "connected" } else { "offline" }
                    ));
                    if online {
                        record_log(
                            yarm::verify::LogLevel::Info,
                            &format!("{account}: connected"),
                        );
                    } else {
                        record_log(
                            yarm::verify::LogLevel::Warn,
                            &format!("{account}: offline (no connection to server)"),
                        );
                    }
                }
                Update::TimelineError(g, detail) => {
                    record_log(
                        yarm::verify::LogLevel::Error,
                        &format!("Could not load room history: {detail}"),
                    );
                    let s = state.borrow();
                    if s.generation == g {
                        let message = format!("Could not load room history: {detail}");
                        if s.events.is_empty() {
                            empty_label.set_text(&message);
                            empty_timeline.set_visible(true);
                        } else {
                            toast.add_toast(adw::Toast::new(&message));
                        }
                    }
                }
                Update::Status(msg) => {
                    record_log(yarm::verify::LogLevel::Warn, &msg);
                    status.set_text(&msg);
                    toast.add_toast(adw::Toast::new(&msg));
                }
                Update::Log(level, msg) => {
                    record_log(level, &msg);
                }
                Update::ReadBoundary(g, id, count) => {
                    let mut s = state.borrow_mut();
                    if s.generation == g {
                        s.read_boundary = id;
                        s.unread_count = count;
                    }
                }
                Update::Timeline(g, t, lines) if g == state.borrow().generation => {
                    let mut s = state.borrow_mut();
                    let first = s.timeline.is_none();
                    if first {
                        send.set_sensitive(true);
                    }
                    let stick =
                        adjustment.upper() - adjustment.page_size() - adjustment.value() < 24.;
                    let changed_last = s.events.last().map(|i| i.unique_id())
                        != lines.last().map(|i| i.unique_id());
                    let prepended = s.events.first().and_then(|old_first| {
                        let id = old_first.unique_id();
                        lines
                            .iter()
                            .position(|item| item.unique_id() == id)
                            .filter(|&pos| pos > 0)
                    });
                    let at_live_end = s.view_focus.is_none()
                        && (s.stick_bottom || stick || first || follow_live.is_active());
                    if at_live_end
                        && !s.hold_unread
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
                    older.set_sensitive(!s.reached_start && !s.loading_older);
                    let focus = if lines.is_empty() && s.view_focus.is_none() {
                        None
                    } else {
                        s.focus_event.take()
                    };
                    if let Some((_, room)) = &s.selected {
                        timeline_view::update(&model, &s.events, &lines, room, s.timeline.as_ref());
                    }
                    if let Some(id) = focus {
                        s.stick_bottom = false;
                        if let Some(index) = lines.iter().position(|item| {
                            item.as_event().and_then(|e| e.event_id()) == Some(&id)
                        }) {
                            let index = if s.after_receipt {
                                s.after_receipt = false;
                                lines
                                    .iter()
                                    .enumerate()
                                    .skip(index + 1)
                                    .find(|(_, i)| {
                                        i.as_event().is_some_and(|e| {
                                            !e.is_own() && e.content().as_message().is_some()
                                        })
                                    })
                                    .map_or(index, |(i, _)| i)
                            } else {
                                index
                            };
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
                        } else if s.view_focus.is_some() {
                            status.set_text("The requested event is unavailable");
                        } else if !lines.is_empty() {
                            s.stick_bottom = true;
                            list.scroll_to(
                                lines.len() as u32 - 1,
                                gtk::ListScrollFlags::NONE,
                                None,
                            );
                        }
                    } else if at_live_end
                        && !lines.is_empty()
                        && (changed_last || (s.stick_bottom && prepended.is_some()))
                    {
                        list.scroll_to(lines.len() as u32 - 1, gtk::ListScrollFlags::NONE, None);
                        let seq = scroll_seq.get().wrapping_add(1);
                        scroll_seq.set(seq);
                        let frames = std::cell::Cell::new(0);
                        list.add_tick_callback(glib::clone!(
                            #[strong]
                            adjustment,
                            #[strong]
                            state,
                            #[strong]
                            scroll_seq,
                            move |_, _| {
                                let s = state.borrow();
                                if scroll_seq.get() == seq
                                    && s.generation == g
                                    && (s.stick_bottom || changed_last)
                                {
                                    adjustment.set_value(
                                        (adjustment.upper() - adjustment.page_size()).max(0.),
                                    );
                                    // GTK measures tall rows and resizes the composer on subsequent frames.
                                    frames.set(frames.get() + 1);
                                    if frames.get() < 5 {
                                        return glib::ControlFlow::Continue;
                                    }
                                }
                                glib::ControlFlow::Break
                            }
                        ));
                    } else if let Some(shift) = prepended
                        && !s.stick_bottom
                        && adjustment.value() < 24.
                    {
                        list.scroll_to(
                            shift.saturating_sub(1) as u32,
                            gtk::ListScrollFlags::NONE,
                            None,
                        );
                    }
                    if let Some((_, room)) = &s.selected {
                        thread.prepare(room, &lines);
                    }
                    empty_timeline.set_visible(lines.is_empty());
                    if first && lines.is_empty() {
                        empty_label.set_text("No messages loaded in this room");
                    }
                    locked.set_revealed(
                        lines
                            .iter()
                            .filter_map(|i| i.as_event())
                            .any(|e| e.content().is_unable_to_decrypt()),
                    );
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
                    let route = s.take_notification_room(&account, &joined);
                    s.rooms.insert(account, joined);
                    drop(s);
                    if let Some((room, event)) = route {
                        open(room, event.map(backend::Focus::Event));
                    }

                    (sidebar.refresh)();
                }
            }
        }
    });
}

#[cfg(test)]
mod gui_tests;
#[cfg(test)]
mod property_tests;
#[cfg(test)]
mod snapshot_tests;
