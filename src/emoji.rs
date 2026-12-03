use gtk::{glib, prelude::*};
use std::rc::Rc;

/// A small palette can open immediately while GTK prepares the searchable chooser.
pub fn palette(picked: impl Fn(&str) + 'static) -> gtk::Popover {
    let pop = gtk::Popover::new();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let grid = gtk::Grid::new();
    let picked = Rc::new(picked);
    for (i, s) in [
        "👍", "❤️", "😂", "🎉", "👀", "🙌", "✅", "🙏", "🔥", "😊", "🤔", "🚀",
    ]
    .into_iter()
    .enumerate()
    {
        let b = gtk::Button::with_label(s);
        b.add_css_class("flat");
        b.set_widget_name(&format!("emoji-choice-{i}"));
        grid.attach(&b, i as i32 % 6, i as i32 / 6, 1, 1);
        b.connect_clicked(glib::clone!(
            #[weak]
            pop,
            #[strong]
            picked,
            move |_| {
                picked(s);
                pop.popdown();
            }
        ));
    }
    body.append(&grid);
    let full = gtk::MenuButton::builder().label("All emoji…").build();
    body.append(&full);
    // Keep the quick grid light until the searchable catalogue is requested.
    full.set_create_popup_func(glib::clone!(
        #[weak]
        pop,
        move |full| {
            let chooser = gtk::EmojiChooser::new();
            let picked = picked.clone();
            chooser.connect_emoji_picked(move |_, s| {
                picked(s);
                pop.popdown();
            });
            full.set_popover(Some(&chooser));
        }
    ));
    pop.set_child(Some(&body));
    pop
}
