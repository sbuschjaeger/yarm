use super::*;
use gtk::{gdk, gio};

#[allow(deprecated, reason = "The attachment confirmation uses GtkDialog")]
pub(super) fn exercise(
    win: &gtk::Window,
    editor: &sourceview5::View,
    status: &gtk::Label,
) -> Result<(), backend::Failure> {
    let dir = glib::user_cache_dir();
    let path = dir.join("attachment-check.txt");
    std::fs::write(&path, "Attachment from the GTK drop target")?;
    let drop = win
        .observe_controllers()
        .iter::<glib::Object>()
        .filter_map(Result::ok)
        .find_map(|controller| controller.downcast::<gtk::DropTarget>().ok())
        .ok_or("Missing attachment drop target")?;
    let files = gdk::FileList::from_array(&[gio::File::for_path(path)]);
    let confirm = |response| -> Result<(), backend::Failure> {
        let find = || {
            gtk::Window::list_toplevels()
                .iter()
                .filter_map(|w| w.clone().downcast::<gtk::Dialog>().ok())
                .find(|d| d.is_visible() && d.title().is_some_and(|s| s.starts_with("Send to ")))
        };
        wait(|| find().is_some())?;
        find().unwrap().response(response);
        wait(|| find().is_none())?;
        Ok(())
    };
    for response in [gtk::ResponseType::Cancel, gtk::ResponseType::Accept] {
        assert!(
            drop.emit_by_name::<bool>("drop", &[&glib::BoxedValue(files.to_value()), &0.0, &0.0])
        );
        confirm(response)?;
    }
    wait(|| status.text() == "Attachment sent")?;
    let jpg = dir.join("preview-check.jpg");
    image::RgbImage::from_pixel(48, 32, image::Rgb([90, 140, 200])).save(&jpg)?;
    let files = gdk::FileList::from_array(&[gio::File::for_path(jpg)]);
    assert!(drop.emit_by_name::<bool>("drop", &[&glib::BoxedValue(files.to_value()), &0., &0.]));
    confirm(gtk::ResponseType::Accept)?;
    fn preview(w: &gtk::Widget) -> bool {
        if let Some(pic) = w.downcast_ref::<gtk::Picture>()
            && pic.tooltip_text().as_deref() == Some("preview-check.jpg")
            && pic.paintable().is_some()
            && pic.is_mapped()
        {
            return true;
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            if preview(&c) {
                return true;
            }
            child = c.next_sibling();
        }
        false
    }
    let timeline = widget(win.upcast_ref(), "timeline")
        .and_downcast::<gtk::ListView>()
        .ok_or("Missing timeline")?;
    let model = timeline.model().unwrap();
    wait(|| {
        if let Some(last) = model.n_items().checked_sub(1) {
            timeline.scroll_to(last, gtk::ListScrollFlags::NONE, None);
        }
        preview(win.upcast_ref())
    })?;
    if env::var_os("MATRIX_TEST_PRIVATE_CLIPBOARD").is_some() {
        let tex = crate::timeline_view::texture(image::RgbaImage::new(4, 4));
        editor.clipboard().set_texture(&tex);
        editor.emit_by_name::<()>("paste-clipboard", &[]);
        confirm(gtk::ResponseType::Cancel)?;
    }
    Ok(())
}
