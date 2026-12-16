use super::{Layout, State, room_name};
use gtk::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};

struct Choice {
    label: String,
    search: String,
    key: (String, String),
    checked: Cell<bool>,
}

pub(super) fn present(
    parent: &gtk::Window,
    state: Rc<RefCell<State>>,
    layout: Rc<RefCell<Layout>>,
    save: Rc<dyn Fn()>,
    selected: BTreeSet<(String, String)>,
) {
    let dialog = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .title("Move conversations")
        .default_width(430)
        .default_height(500)
        .build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body.set_margin_top(12);
    body.set_margin_bottom(12);
    dialog.set_child(Some(&body));
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Find rooms or people")
        .build();
    search.set_widget_name("bulk-search");
    body.append(&search);
    let mut choices = Vec::new();
    for (account, rooms) in &state.borrow().rooms {
        for room in rooms {
            let name = room_name(room);
            let id = room.room_id().to_string();
            choices.push(Choice {
                search: format!("{name}\n{account}\n{id}").to_lowercase(),
                label: format!("{name}\n{account}"),
                checked: Cell::new(selected.contains(&(account.clone(), id.clone()))),
                key: (account.clone(), id),
            });
        }
    }
    let initial = choices.iter().filter(|c| c.checked.get()).count();
    choices.sort_by(|a, b| a.search.cmp(&b.search));
    let model = gio::ListStore::new::<glib::BoxedAnyObject>();
    for choice in choices {
        model.append(&glib::BoxedAnyObject::new(choice));
    }
    let query = Rc::new(RefCell::new(String::new()));
    let filter = gtk::CustomFilter::new(glib::clone!(
        #[strong]
        query,
        move |obj| {
            obj.downcast_ref::<glib::BoxedAnyObject>()
                .unwrap()
                .borrow::<Choice>()
                .search
                .contains(query.borrow().as_str())
        }
    ));
    search.connect_search_changed(glib::clone!(
        #[strong]
        filter,
        move |entry| {
            *query.borrow_mut() = entry.text().to_lowercase();
            filter.changed(gtk::FilterChange::Different);
        }
    ));
    let visible = gtk::FilterListModel::new(Some(model.clone()), Some(filter));
    let apply = gtk::Button::with_label("Move");
    apply.set_widget_name("bulk-apply");
    apply.add_css_class("suggested-action");
    apply.set_sensitive(initial > 0);
    if initial > 0 {
        apply.set_label(&format!("Move ({initial})"));
    }
    let count = Rc::new(Cell::new(initial));
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(glib::clone!(
        #[strong]
        apply,
        move |_, obj| {
            let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
            let check = gtk::CheckButton::new();
            check.connect_toggled(glib::clone!(
                #[weak]
                item,
                #[strong]
                count,
                #[strong]
                apply,
                move |button| {
                    let Some(obj) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
                        return;
                    };
                    let choice = obj.borrow::<Choice>();
                    let active = button.is_active();
                    if choice.checked.replace(active) == active {
                        return;
                    }
                    let n = if active {
                        count.get() + 1
                    } else {
                        count.get() - 1
                    };
                    count.set(n);
                    apply.set_sensitive(n > 0);
                    apply.set_label(&if n == 0 {
                        "Move".to_owned()
                    } else {
                        format!("Move ({n})")
                    });
                }
            ));
            item.set_child(Some(&check));
        }
    ));
    factory.connect_bind(|_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().unwrap();
        let obj = item.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
        let choice = obj.borrow::<Choice>();
        let check = item.child().and_downcast::<gtk::CheckButton>().unwrap();
        check.set_label(Some(&choice.label));
        check.set_tooltip_text(Some(&choice.key.1));
        check.set_active(choice.checked.get());
    });
    let list = gtk::ListView::new(Some(gtk::NoSelection::new(Some(visible))), Some(factory));
    list.set_widget_name("bulk-list");
    body.append(
        &gtk::ScrolledWindow::builder()
            .vexpand(true)
            .child(&list)
            .build(),
    );
    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let groups: Vec<_> = std::iter::once(String::new())
        .chain(layout.borrow().groups.iter().map(|g| g.name.clone()))
        .collect();
    let labels: Vec<_> = groups
        .iter()
        .map(|g| {
            if g.is_empty() {
                "Ungrouped"
            } else {
                g.as_str()
            }
        })
        .collect();
    let target = gtk::DropDown::from_strings(&labels);
    target.update_property(&[gtk::accessible::Property::Label("Destination group")]);
    target.set_widget_name("bulk-destination");
    target.set_hexpand(true);
    footer.append(&target);
    let cancel = gtk::Button::with_label("Cancel");
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| dialog.close()
    ));
    footer.append(&cancel);
    footer.append(&apply);
    body.append(&footer);
    apply.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            let group = &groups[target.selected() as usize];
            let selected: BTreeSet<_> = model
                .iter::<glib::BoxedAnyObject>()
                .filter_map(Result::ok)
                .filter_map(|obj| {
                    let c = obj.borrow::<Choice>();
                    c.checked.get().then(|| c.key.clone())
                })
                .collect();
            let mut layout = layout.borrow_mut();
            let state = state.borrow();
            let rooms = state
                .rooms
                .iter()
                .flat_map(|(account, rooms)| rooms.iter().map(move |r| (account, r)));
            let mut additions = Vec::new();
            let mut existing = Vec::new();
            for (account, r) in rooms {
                if layout.placement(r).0 == *group {
                    existing.push(r);
                } else if selected.contains(&(account.clone(), r.room_id().to_string())) {
                    additions.push(r);
                }
            }
            let changed = !additions.is_empty()
                && (group.is_empty() || layout.groups.iter().any(|g| g.name == *group));
            if changed {
                layout.sort_rooms(&state, &mut existing);
                layout.sort_rooms(&state, &mut additions);
                for (index, r) in existing.into_iter().chain(additions).enumerate() {
                    layout.place(r, group.clone(), index as i64);
                }
            }
            drop(state);
            drop(layout);
            if changed {
                save();
            }
            dialog.close();
        }
    ));
    dialog.present();
    search.grab_focus();
}
