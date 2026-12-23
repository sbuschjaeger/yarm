use crate::{
    State,
    backend::{Failure, Focus, room_name},
    chats::Chats,
    search::Open,
};
use gtk::{glib, prelude::*};
mod directory;
use matrix_sdk::{
    Client, Room,
    ruma::{
        MatrixToUri, MatrixUri, OwnedEventId, OwnedRoomOrAliasId, OwnedServerName, UserId,
        api::client::room::create_room,
        events::{InitialStateEvent, room::encryption::RoomEncryptionEventContent},
        matrix_uri::MatrixId,
    },
};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use tokio::runtime::Runtime;

fn permalink(s: &str) -> Option<(MatrixId, Vec<OwnedServerName>)> {
    MatrixToUri::parse(s)
        .map(|u| (u.id().clone(), u.via().to_vec()))
        .ok()
        .or_else(|| {
            MatrixUri::parse(s)
                .ok()
                .map(|u| (u.id().clone(), u.via().to_vec()))
        })
}

fn joined_room(client: &Client, id: &str) -> Option<Room> {
    client.joined_rooms().into_iter().find(|r| {
        r.room_id().as_str() == id
            || r.canonical_alias().is_some_and(|a| a.as_str() == id)
            || r.alt_aliases().iter().any(|a| a.as_str() == id)
    })
}

enum Change {
    Open(Room, Option<OwnedEventId>),
    Left(Room),
    Invited,
}

async fn perform(
    kind: &str,
    client: Client,
    input: &str,
    invitees: Vec<matrix_sdk::ruma::OwnedUserId>,
    room: Option<Room>,
) -> Result<Change, Failure> {
    let selected = || room.clone().ok_or("Select a room first");
    match kind {
        "dm" => {
            let id = UserId::parse(input)?;
            let room = match client.get_dm_room(&id) {
                Some(r) => r,
                None => client.create_dm(&id).await?,
            };
            Ok(Change::Open(room, None))
        }
        "create" => {
            if input.is_empty() {
                return Err("Enter a room name".into());
            }
            let mut req = create_room::v3::Request::new();
            req.name = Some(input.into());
            req.invite = invitees;
            req.preset = Some(create_room::v3::RoomPreset::PrivateChat);
            req.initial_state.push(
                InitialStateEvent::with_empty_state_key(
                    RoomEncryptionEventContent::with_recommended_defaults(),
                )
                .to_raw_any(),
            );
            Ok(Change::Open(client.create_room(req).await?, None))
        }
        "join" => {
            let (id, event, via): (OwnedRoomOrAliasId, _, _) = match permalink(input) {
                Some((MatrixId::Room(id), via)) => (id.into(), None, via),
                Some((MatrixId::RoomAlias(id), via)) => (id.into(), None, via),
                Some((MatrixId::Event(id, event), via)) => (id, Some(event), via),
                Some(_) => return Err("Choose a room or message link".into()),
                None => (input.parse()?, None, Vec::new()),
            };
            let existing = joined_room(&client, id.as_str());
            let room = match existing {
                Some(r) => r,
                None => client.join_room_by_id_or_alias(&id, &via).await?,
            };
            Ok(Change::Open(room, event))
        }
        "accept" => {
            let r = selected()?;
            r.join().await?;
            Ok(Change::Open(r, None))
        }
        "leave" | "decline" => {
            let r = selected()?;
            r.leave().await?;
            Ok(Change::Left(r))
        }
        "invite" => {
            selected()?
                .invite_user_by_id(&UserId::parse(input)?)
                .await?;
            Ok(Change::Invited)
        }
        _ => Err("Unknown conversation action".into()),
    }
}

#[derive(Clone)]
struct Controls {
    state: Rc<RefCell<State>>,
    open: Open,
    chats: Chats,
    runtime: Arc<Runtime>,
    window: glib::WeakRef<gtk::ApplicationWindow>,
    overlay: glib::WeakRef<gtk::Overlay>,
}
impl Controls {
    fn show(&self, kind: &'static str, initial: &str, source: Option<&str>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let s = self.state.borrow();
        let current = s.selected.as_ref().map(|(_, r)| r.clone());
        let fixed = matches!(kind, "invite" | "leave");
        let clients: Vec<_> = s
            .accounts
            .values()
            .map(|(a, _)| a.client.clone())
            .filter(|c| {
                if kind == "invitations" && !initial.is_empty() {
                    return source == c.user_id().map(|u| u.as_str());
                }
                !fixed
                    || current
                        .as_ref()
                        .is_some_and(|r| r.client().user_id() == c.user_id())
            })
            .collect();
        let selected = source.or_else(|| s.selected.as_ref().map(|(a, _)| a.as_str()));
        let current_index = clients
            .iter()
            .position(|c| c.user_id().map(|id| id.as_str()) == selected)
            .unwrap_or(0);
        let index = if kind == "invitations"
            && clients
                .get(current_index)
                .is_none_or(|c| c.invited_rooms().is_empty())
        {
            clients
                .iter()
                .position(|c| !c.invited_rooms().is_empty())
                .unwrap_or(current_index)
        } else {
            current_index
        };
        drop(s);
        let title = match kind {
            "dm" => "Start a direct message",
            "create" => "Create a private room",
            "join" => "Open or join a room",
            "invite" => "Invite someone",
            "leave" => "Leave room",
            _ => "Room invitations",
        };
        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        body.set_margin_start(18);
        body.set_margin_end(18);
        body.set_margin_top(18);
        body.set_margin_bottom(18);
        let picker = matches!(kind, "join" | "dm" | "invite");
        let (dialog, close): (Option<gtk::Window>, Rc<dyn Fn()>) = if picker {
            let Some(overlay) = self.overlay.upgrade() else {
                return;
            };
            let Some(content) = overlay.child() else {
                return;
            };
            if !content.is_sensitive() {
                return;
            }
            let prior_focus = gtk::prelude::GtkWindowExt::focus(&window).map(|w| w.downgrade());
            let backdrop = gtk::CenterBox::new();
            backdrop.set_widget_name("directory-backdrop");
            backdrop.set_orientation(gtk::Orientation::Vertical);
            body.add_css_class("palette-card");
            body.set_halign(gtk::Align::Center);
            body.set_size_request(300, -1);
            body.append(
                &gtk::Label::builder()
                    .label(title)
                    .xalign(0.)
                    .css_classes(["title-3"])
                    .build(),
            );
            backdrop.set_center_widget(Some(&body));
            overlay.add_overlay(&backdrop);
            content.set_sensitive(false);
            let search = window
                .lookup_action("search")
                .and_downcast::<gtk::gio::SimpleAction>();
            if let Some(a) = &search {
                a.set_enabled(false);
            }
            let close: Rc<dyn Fn()> = Rc::new(glib::clone!(
                #[weak]
                backdrop,
                #[weak]
                overlay,
                #[weak]
                content,
                move || {
                    overlay.remove_overlay(&backdrop);
                    content.set_sensitive(true);
                    if let Some(w) = prior_focus.as_ref().and_then(|w| w.upgrade()) {
                        w.grab_focus();
                    }
                    if let Some(a) = &search {
                        a.set_enabled(true);
                    }
                }
            ));
            let keys = gtk::EventControllerKey::new();
            keys.connect_key_pressed(glib::clone!(
                #[strong]
                close,
                move |_, key, _, _| {
                    if key == gtk::gdk::Key::Escape {
                        close();
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
            ));
            backdrop.add_controller(keys);
            (None, close)
        } else {
            let dialog = gtk::Window::builder()
                .transient_for(&window)
                .modal(true)
                .title(title)
                .default_width(420)
                .child(&body)
                .build();
            let close: Rc<dyn Fn()> = Rc::new(glib::clone!(
                #[weak]
                dialog,
                move || dialog.close()
            ));
            (Some(dialog), close)
        };
        let owners: Vec<_> = clients
            .iter()
            .map(|c| c.user_id().unwrap().as_str())
            .collect();
        let accounts = gtk::DropDown::from_strings(&owners);
        accounts.set_widget_name("conversation-account");
        accounts.set_selected(index as u32);
        accounts.set_sensitive(clients.len() > 1);
        body.append(&gtk::Label::builder().label("Account").xalign(0.).build());
        body.append(&accounts);
        if fixed && let Some(r) = &current {
            body.append(&gtk::Label::new(Some(&room_name(r))));
        }
        let entry = gtk::Entry::builder()
            .text(initial)
            .placeholder_text(match kind {
                "create" => "Room name",
                "join" => "Room ID, alias or Matrix link",
                _ => "Name, @user:server, server or #room-tag",
            })
            .build();
        entry.set_widget_name("conversation-input");
        let invitations = kind == "invitations";
        entry.set_visible(!invitations && kind != "leave");
        body.append(&entry);
        if picker {
            entry.set_icon_from_icon_name(
                gtk::EntryIconPosition::Primary,
                Some("system-search-symbolic"),
            );
            directory::install(
                &body,
                &accounts,
                &entry,
                &clients,
                current.clone(),
                kind,
                self.runtime.clone(),
            );
        }
        let recipients = Rc::new(RefCell::new(Vec::<matrix_sdk::ruma::OwnedUserId>::new()));
        let person = gtk::Entry::builder()
            .placeholder_text("Name, Matrix ID, server or #room-tag")
            .build();
        if kind == "create" {
            let section = gtk::Expander::builder()
                .label("Invite people (optional)")
                .build();
            section.set_widget_name("create-invite-people");
            person.set_widget_name("create-invite-query");
            let people = gtk::Box::new(gtk::Orientation::Vertical, 6);
            section.set_child(Some(&people));
            body.append(&section);
            people.append(&person);
            directory::install(
                &people,
                &accounts,
                &person,
                &clients,
                current.clone(),
                "create",
                self.runtime.clone(),
            );
            let chips = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let add = gtk::Button::with_label("Add to invitation list");
            people.append(&add);
            people.append(&chips);
            add.connect_clicked(glib::clone!(
                #[strong]
                recipients,
                #[strong]
                person,
                #[strong]
                chips,
                move |_| {
                    let Ok(id) = UserId::parse(person.text().trim()) else {
                        person.set_placeholder_text(Some(
                            "Select a search result or enter a full Matrix ID",
                        ));
                        person.grab_focus();
                        return;
                    };
                    if !recipients.borrow().contains(&id) {
                        recipients.borrow_mut().push(id.clone());
                        let chip = gtk::Button::with_label(&format!("{id}  ×"));
                        chip.set_tooltip_text(Some("Remove invitee"));
                        chip.connect_clicked(glib::clone!(
                            #[weak]
                            chips,
                            #[strong]
                            recipients,
                            move |button| {
                                recipients.borrow_mut().retain(|other| other != &id);
                                chips.remove(button);
                            }
                        ));
                        chips.append(&chip);
                    }
                    person.set_text("");
                }
            ));
            accounts.connect_selected_notify(glib::clone!(
                #[strong]
                recipients,
                #[strong]
                person,
                move |_| {
                    recipients.borrow_mut().clear();
                    person.set_text("");
                    while let Some(child) = chips.first_child() {
                        chips.remove(&child);
                    }
                }
            ));
        }
        let pending = gtk::DropDown::from_strings(&[]);
        pending.set_visible(invitations);
        body.append(&pending);
        let error = gtk::Label::builder().wrap(true).xalign(0.).build();
        error.set_widget_name("conversation-status");
        body.append(&error);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        body.append(&buttons);
        let cancel = gtk::Button::with_label("Cancel");
        buttons.append(&cancel);
        cancel.connect_clicked(glib::clone!(
            #[strong]
            close,
            move |_| close()
        ));
        let invited = Rc::new(RefCell::new(Vec::<Room>::new()));
        for (op, label) in if invitations {
            vec![("decline", "Decline"), ("accept", "Accept")]
        } else {
            vec![(
                kind,
                match kind {
                    "leave" => "Leave",
                    "dm" => "Open chat",
                    "invite" => "Send invitation",
                    "join" => "Open or join",
                    _ => "Create",
                },
            )]
        } {
            let go = gtk::Button::with_label(label);
            go.set_widget_name(&format!("conversation-{op}"));
            go.add_css_class(if matches!(op, "leave" | "decline") {
                "destructive-action"
            } else {
                "suggested-action"
            });
            buttons.append(&go);
            if op != "decline" {
                if let Some(dialog) = &dialog {
                    dialog.set_default_widget(Some(&go));
                    entry.set_activates_default(true);
                } else {
                    entry.connect_activate(glib::clone!(
                        #[weak]
                        go,
                        move |_| go.emit_clicked()
                    ));
                }
            }
            let controls = self.clone();
            go.connect_clicked(glib::clone!(
                #[strong]
                accounts,
                #[strong]
                clients,
                #[strong]
                current,
                #[strong]
                pending,
                #[strong]
                recipients,
                #[strong]
                person,
                #[strong]
                invited,
                #[strong]
                entry,
                #[strong]
                close,
                #[weak]
                body,
                #[weak]
                error,
                move |_| {
                    let Some(client) = clients.get(accounts.selected() as usize).cloned() else {
                        error.set_text("Sign in first");
                        return;
                    };
                    let room = if invitations {
                        invited.borrow().get(pending.selected() as usize).cloned()
                    } else {
                        current.clone()
                    };
                    if invitations
                        && room
                            .as_ref()
                            .is_none_or(|r| r.state() != matrix_sdk::RoomState::Invited)
                    {
                        error.set_text("This invitation is no longer available");
                        return;
                    }
                    let input = entry.text().trim().to_owned();
                    let mut invitees = recipients.borrow().clone();
                    if op == "create" && !person.text().trim().is_empty() {
                        let Ok(id) = UserId::parse(person.text().trim()) else {
                            error.set_text(
                                "Choose an invitee from the results or enter a full Matrix ID",
                            );
                            return;
                        };
                        if !invitees.contains(&id) {
                            invitees.push(id);
                        }
                    }
                    body.set_sensitive(false);
                    let controls = controls.clone();
                    let owner = client.user_id().unwrap().to_string();
                    let job = controls
                        .runtime
                        .spawn(async move { perform(op, client, &input, invitees, room).await });
                    let close = close.clone();
                    glib::spawn_future_local(async move {
                        let result = job.await.map_err(Failure::from).and_then(|r| r);
                        body.set_sensitive(true);
                        match result {
                            Ok(change) => {
                                close();
                                if controls.state.borrow().accounts.contains_key(&owner) {
                                    match change {
                                        Change::Open(r, event) => {
                                            (controls.open)(r, event.map(Focus::Event))
                                        }
                                        Change::Left(r) => controls.chats.remove_room(&r),
                                        Change::Invited => {}
                                    }
                                }
                            }
                            Err(e) => error.set_text(&e.to_string()),
                        }
                    });
                }
            ));
        }
        if invitations {
            let initial = initial.to_owned();
            let refresh = move |a: &gtk::DropDown| {
                let mut rooms = clients
                    .get(a.selected() as usize)
                    .map(Client::invited_rooms)
                    .unwrap_or_default();
                if !initial.is_empty() {
                    rooms.retain(|r| r.room_id().as_str() == initial);
                }
                let names: Vec<_> = rooms
                    .iter()
                    .map(|r| format!("{} · {}", room_name(r), r.room_id()))
                    .collect();
                pending.set_model(Some(&gtk::StringList::new(
                    &names.iter().map(String::as_str).collect::<Vec<_>>(),
                )));
                pending.set_selected(
                    rooms
                        .iter()
                        .position(|r| r.room_id().as_str() == initial)
                        .unwrap_or(0) as u32,
                );
                error.set_text(if rooms.is_empty() {
                    "No pending invitations for this account"
                } else {
                    ""
                });
                *invited.borrow_mut() = rooms;
            };
            refresh(&accounts);
            accounts.connect_selected_notify(refresh);
        }
        if let Some(dialog) = dialog {
            dialog.present();
        } else {
            entry.grab_focus();
        }
    }
}

pub(super) fn install(
    window: &gtk::ApplicationWindow,
    overlay: &gtk::Overlay,
    state: Rc<RefCell<State>>,
    open: Open,
    chats: Chats,
    runtime: Arc<Runtime>,
) {
    let controls = Controls {
        state,
        open,
        chats,
        runtime,
        window: window.downgrade(),
        overlay: overlay.downgrade(),
    };
    for kind in ["dm", "create", "join", "invitations", "invite", "leave"] {
        let action = gtk::gio::SimpleAction::new(kind, None);
        let controls = controls.clone();
        action.connect_activate(move |_, _| controls.show(kind, "", None));
        window.add_action(&action);
    }
    let review = gtk::gio::SimpleAction::new(
        "review-invitation",
        Some(&<(String, String)>::static_variant_type()),
    );
    let review_controls = controls.clone();
    review.connect_activate(move |_, arg| {
        if let Some((owner, room)) = arg.and_then(|v| v.get::<(String, String)>()) {
            review_controls.show("invitations", &room, Some(&owner));
        }
    });
    window.add_action(&review);
    let link = gtk::gio::SimpleAction::new(
        "matrix-link",
        Some(&<(String, String)>::static_variant_type()),
    );
    link.connect_activate(move |_, arg| {
        let Some((owner, url)) = arg.and_then(|v| v.get::<(String, String)>()) else {
            return;
        };
        if let Some((id, _)) = permalink(&url) {
            if let MatrixId::User(user) = id {
                controls.show("dm", user.as_str(), Some(&owner));
                return;
            }
            let (room, event) = match &id {
                MatrixId::Room(id) => (id.as_str(), None),
                MatrixId::RoomAlias(id) => (id.as_str(), None),
                MatrixId::Event(id, e) => (id.as_str(), Some(e.clone())),
                _ => return,
            };
            let joined = controls
                .state
                .borrow()
                .accounts
                .get(&owner)
                .and_then(|(a, _)| joined_room(&a.client, room));
            if let Some(r) = joined {
                (controls.open)(r, event.map(Focus::Event));
            } else {
                controls.show("join", &url, Some(&owner));
            }
        }
    });
    window.add_action(&link);
}

pub(super) fn is_matrix_link(url: &str) -> bool {
    yarm::verify::is_matrix_link(url)
}
