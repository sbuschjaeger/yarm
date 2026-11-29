use gtk::prelude::*;

fn main() -> gtk::glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.example.MatrixNativeDev")
        .build();
    app.connect_activate(|app| {
        libspelling::init();
        let buffer = sourceview5::Buffer::new(None);
        let composer = sourceview5::View::with_buffer(&buffer);
        let spelling =
            libspelling::TextBufferAdapter::new(&buffer, &libspelling::Checker::default());
        composer.insert_action_group("spelling", Some(&spelling));
        composer.set_extra_menu(Some(&spelling.menu_model()));
        spelling.set_enabled(true);
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Matrix composer feasibility test")
            .default_width(640)
            .default_height(320)
            .child(&composer)
            .build();
        window.present();
    });
    app.run()
}
