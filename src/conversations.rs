use crate::{
    State,
    backend::{Failure, Focus, room_name},
    chats::Chats,
    search::Open,
};
use gtk::{glib, prelude::*};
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
        let dialog = gtk::Window::builder()
            .transient_for(&window)
            .modal(true)
            .title(title)
            .default_width(420)
            .build();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        body.set_margin_start(18);
        body.set_margin_end(18);
        body.set_margin_top(18);
        body.set_margin_bottom(18);
        dialog.set_child(Some(&body));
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
                _ => "@user:server",
            })
            .build();
        entry.set_widget_name("conversation-input");
        let invitations = kind == "invitations";
        entry.set_visible(!invitations && kind != "leave");
        body.append(&entry);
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
            #[weak]
            dialog,
            move |_| dialog.close()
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
                dialog.set_default_widget(Some(&go));
                entry.set_activates_default(true);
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
                invited,
                #[strong]
                entry,
                #[weak]
                dialog,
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
                    body.set_sensitive(false);
                    let controls = controls.clone();
                    let owner = client.user_id().unwrap().to_string();
                    let job = controls
                        .runtime
                        .spawn(async move { perform(op, client, &input, room).await });
                    glib::spawn_future_local(async move {
                        let result = job.await.map_err(Failure::from).and_then(|r| r);
                        body.set_sensitive(true);
                        match result {
                            Ok(change) => {
                                if controls.state.borrow().accounts.contains_key(&owner) {
                                    match change {
                                        Change::Open(r, event) => {
                                            (controls.open)(r, event.map(Focus::Event))
                                        }
                                        Change::Left(r) => controls.chats.remove_room(&r),
                                        Change::Invited => {}
                                    }
                                }
                                dialog.close();
                            }
                            Err(e) => error.set_text(&e.to_string()),
                        }
                    });
                }
            ));
        }
        if invitations {
            let refresh = move |a: &gtk::DropDown| {
                let rooms = clients
                    .get(a.selected() as usize)
                    .map(Client::invited_rooms)
                    .unwrap_or_default();
                let names: Vec<_> = rooms
                    .iter()
                    .map(|r| format!("{} · {}", room_name(r), r.room_id()))
                    .collect();
                pending.set_model(Some(&gtk::StringList::new(
                    &names.iter().map(String::as_str).collect::<Vec<_>>(),
                )));
                pending.set_selected(0);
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
        dialog.present();
    }
}

pub(super) fn install(
    window: &gtk::ApplicationWindow,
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
    };
    for kind in ["dm", "create", "join", "invitations", "invite", "leave"] {
        let action = gtk::gio::SimpleAction::new(kind, None);
        let controls = controls.clone();
        action.connect_activate(move |_, _| controls.show(kind, "", None));
        window.add_action(&action);
    }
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
    permalink(url).is_some()
}
