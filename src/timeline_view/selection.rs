use gtk::{gdk, gio, glib, pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

type Position = (u32, usize); // Event index and UTF-8 byte offset within its displayed label.

#[derive(Clone, Default)]
pub(super) struct Selection(Rc<State>);

#[derive(Default)]
struct State {
    labels: RefCell<HashMap<gtk::ListItem, gtk::Label>>,
    anchor: Cell<Option<Position>>,
    end: Cell<Option<Position>>,
}

impl Selection {
    pub fn bind(&self, item: &gtk::ListItem, label: &gtk::Label) {
        self.paint(item.position(), label);
        self.0
            .labels
            .borrow_mut()
            .insert(item.clone(), label.clone());
    }

    pub fn unbind(&self, item: &gtk::ListItem) {
        if let Some(label) = self.0.labels.borrow_mut().remove(item) {
            label.select_region(0, 0);
            label.set_attributes(Some(&pango::AttrList::new()));
        }
    }

    fn bounds(&self) -> Option<(Position, Position)> {
        let a = self.0.anchor.get()?;
        let b = self.0.end.get()?;
        (a != b).then_some((a.min(b), a.max(b)))
    }

    fn slice(&self, index: u32, text: &str) -> Option<std::ops::Range<usize>> {
        let ((first, start), (last, end)) = self.bounds()?;
        if !(first..=last).contains(&index) {
            return None;
        }
        let start = if index == first { start } else { 0 };
        let end = if index == last { end } else { text.len() };
        text.get(start..end).map(|_| start..end)
    }

    fn paint(&self, index: u32, label: &gtk::Label) {
        let Some(range) = self.slice(index, &label.text()) else {
            label.set_attributes(Some(&pango::AttrList::new()));
            return;
        };
        let attrs = pango::AttrList::new();
        // Keep the copied range legible even over syntax-highlighted text.
        for color in [
            pango::AttrColor::new_background(0x1717, 0x4646, 0x7575),
            pango::AttrColor::new_foreground(65535, 65535, 65535),
        ] {
            let mut attr: pango::Attribute = color.into();
            attr.set_start_index(range.start as u32);
            attr.set_end_index(range.end as u32);
            attrs.insert(attr);
        }
        label.set_attributes(Some(&attrs));
    }

    fn refresh(&self) {
        for (item, label) in self.0.labels.borrow().iter() {
            self.paint(item.position(), label);
        }
    }

    fn hit(&self, list: &gtk::ListView, x: f64, y: f64, starting: bool) -> Option<Position> {
        let point = gtk::graphene::Point::new(x as f32, y as f32);
        let labels = self.0.labels.borrow();
        let (_, item, label, local) = labels
            .iter()
            .filter_map(|(item, label)| {
                if !label.is_mapped() {
                    return None;
                }
                let local = list.compute_point(label, &point)?;
                let h = label.height() as f32;
                let distance = (-local.y()).max(local.y() - h).max(0.);
                if starting && (distance > 0. || local.x() < 0. || local.x() > label.width() as f32)
                {
                    return None;
                }
                Some((distance, item, label, local))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let (ox, oy) = label.layout_offsets();
        let (_, byte, trailing) = label.layout().xy_to_index(
            ((local.x() - ox as f32) * pango::SCALE as f32) as i32,
            ((local.y() - oy as f32) * pango::SCALE as f32) as i32,
        );
        let text = label.text();
        let offset = byte as usize
            + text
                .get(byte as usize..)?
                .chars()
                .take(trailing as usize)
                .map(char::len_utf8)
                .sum::<usize>();
        Some((item.position(), offset))
    }

    fn text(&self, model: &gio::ListStore) -> Option<String> {
        let ((first, _), (last, _)) = self.bounds()?;
        let mut lines = Vec::new();
        let plain = gtk::Label::new(None);
        for index in first..=last {
            let obj = model.item(index)?.downcast::<glib::BoxedAnyObject>().ok()?;
            let row = obj.borrow::<super::Row>();
            row.render(&plain);
            let text = plain.text();
            lines.push(text[self.slice(index, &text)?].to_owned());
        }
        Some(lines.join("\n"))
    }

    pub fn install(self, list: &gtk::ListView, model: &gio::ListStore) {
        let pointer = gtk::EventControllerLegacy::new();
        pointer.set_propagation_phase(gtk::PropagationPhase::Capture);
        let pressed = Cell::new(false);
        pointer.connect_event(glib::clone!(
            #[strong(rename_to=s)]
            self,
            #[weak]
            list,
            #[weak]
            model,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |ctrl, event| {
                match event.event_type() {
                    gdk::EventType::ButtonPress | gdk::EventType::ButtonRelease => {}
                    gdk::EventType::MotionNotify if pressed.get() => {}
                    _ => return glib::Propagation::Proceed,
                }
                let Some(root) = ctrl.widget() else {
                    return glib::Propagation::Proceed;
                };
                let Some((x, y)) = event.position() else {
                    return glib::Propagation::Proceed;
                };
                let Some(native) = root.native() else {
                    return glib::Propagation::Proceed;
                };
                if native.surface() != event.surface() {
                    return glib::Propagation::Proceed;
                }
                let (tx, ty) = native.surface_transform();
                let point = gtk::graphene::Point::new((x + tx) as f32, (y + ty) as f32);
                let Some(local) = root.compute_point(&list, &point) else {
                    return glib::Propagation::Proceed;
                };
                let pos = |starting| s.hit(&list, local.x() as f64, local.y() as f64, starting);
                let primary = || {
                    event
                        .downcast_ref::<gdk::ButtonEvent>()
                        .is_some_and(|b| b.button() == 1)
                };
                match event.event_type() {
                    gdk::EventType::ButtonPress if primary() => {
                        let inside = root
                            .pick(x + tx, y + ty, gtk::PickFlags::DEFAULT)
                            .is_some_and(|w| w.is_ancestor(&list));
                        let anchor = inside.then(|| pos(true)).flatten();
                        pressed.set(anchor.is_some());
                        s.0.anchor.set(anchor);
                        for label in s.0.labels.borrow().values() {
                            if label.selection_bounds().is_some() {
                                label.select_region(0, 0);
                            }
                        }
                        if s.0.end.take().is_some() {
                            s.refresh();
                        }
                    }
                    gdk::EventType::MotionNotify if pressed.get() => {
                        if !event
                            .modifier_state()
                            .contains(gdk::ModifierType::BUTTON1_MASK)
                        {
                            pressed.set(false);
                            return glib::Propagation::Proceed;
                        }
                        if let Some(end) = pos(false)
                            && let Some(anchor) = s.0.anchor.get()
                            && (anchor.0 != end.0 || s.0.end.get().is_some())
                        {
                            if s.0.end.get().is_none() {
                                for (item, label) in s.0.labels.borrow().iter() {
                                    if item.position() == anchor.0 {
                                        label.select_region(0, 0);
                                        label.grab_focus();
                                        break;
                                    }
                                }
                            }
                            s.0.end.set(Some(end));
                            s.refresh();
                            return glib::Propagation::Stop;
                        }
                    }
                    gdk::EventType::ButtonRelease if primary() && pressed.replace(false) => {
                        if let Some(text) = s.text(&model) {
                            list.primary_clipboard().set_text(&text);
                        }
                    }
                    _ => {}
                }
                glib::Propagation::Proceed
            }
        ));
        list.connect_realize(glib::clone!(
            #[strong]
            pointer,
            move |list| {
                if let Some(root) = list.root().and_downcast::<gtk::Window>() {
                    root.add_controller(pointer.clone());
                }
            }
        ));
        list.connect_unrealize(move |_| {
            if let Some(root) = pointer.widget() {
                root.remove_controller(&pointer);
            }
        });
        let key = gtk::EventControllerKey::new();
        key.set_propagation_phase(gtk::PropagationPhase::Capture);
        key.connect_key_pressed(glib::clone!(
            #[strong(rename_to=s)]
            self,
            #[weak]
            list,
            #[weak]
            model,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                if state.contains(gdk::ModifierType::CONTROL_MASK)
                    && matches!(key, gdk::Key::c | gdk::Key::C)
                    && let Some(text) = s.text(&model)
                {
                    list.clipboard().set_text(&text);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        list.add_controller(key);
        model.connect_items_changed(move |_, at, _, _| {
            if self.bounds().is_some_and(|(_, last)| at <= last.0) {
                self.0.anchor.set(None);
                self.0.end.set(None);
                self.refresh();
            }
        });
    }
}
