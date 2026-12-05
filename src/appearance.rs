use gtk::{glib, pango, prelude::*};
use std::{cell::Cell, rc::Rc};

pub const SPEAKERS: [&str; 8] = [
    "#3584e4", "#219080", "#9141ac", "#dd8430", "#c25077", "#65a342", "#8472cb", "#249bb6",
];

fn bubble_colors(window: &gtk::ApplicationWindow, group: &adw::PreferencesGroup) {
    let path = glib::user_config_dir().join("matrix-native-dev/bubble-color");
    let color = std::fs::read_to_string(&path)
        .ok()
        .and_then(|v| gtk::gdk::RGBA::parse(v).ok())
        .unwrap_or_else(|| gtk::gdk::RGBA::parse("#3584e4").unwrap());
    let dialog = gtk::ColorDialog::builder().with_alpha(false).build();
    let picker = gtk::ColorDialogButton::new(Some(dialog));
    picker.set_rgba(&color);
    picker.set_valign(gtk::Align::Center);
    let row = adw::ActionRow::builder().title("My bubble color").build();
    adw::prelude::ActionRowExt::add_suffix(&row, &picker);
    adw::prelude::PreferencesGroupExt::add(group, &row);
    let provider = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(
        &gtk::prelude::WidgetExt::display(window),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let apply = move |own: &gtk::gdk::RGBA| {
        let rule = |class: &str, tint: &str| {
            format!(
                "window:not(.classic-messages) .message-bubble.{class} {{ background-color: alpha({tint}, 0.16); border-color: alpha({tint}, 0.34); }}\n"
            )
        };
        let mut css = rule("outgoing", &own.to_string());
        for (index, tint) in SPEAKERS.iter().enumerate() {
            let candidate = gtk::gdk::RGBA::parse(*tint).unwrap();
            let distance = (candidate.red() - own.red()).powi(2)
                + (candidate.green() - own.green()).powi(2)
                + (candidate.blue() - own.blue()).powi(2);
            let tint = if distance < 0.12 {
                if own.red() > own.blue() {
                    "#386eb8"
                } else {
                    "#bd7038"
                }
            } else {
                tint
            };
            css.push_str(&rule(&format!("speaker-{index}"), tint));
        }
        provider.load_from_string(&css);
    };
    apply(&color);
    picker.connect_rgba_notify(move |picker| {
        apply(&picker.rgba());
        if let Err(e) = std::fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| std::fs::write(&path, picker.rgba().to_string()))
        {
            glib::g_warning!("matrix-native", "Could not save bubble color: {e}");
        }
    });
}

fn layout_switch(
    window: &gtk::ApplicationWindow,
    group: &adw::PreferencesGroup,
    key: &str,
    title: &str,
    default: bool,
    class: &'static str,
    class_when: bool,
) -> adw::SwitchRow {
    let path = glib::user_config_dir().join("matrix-native-dev").join(key);
    let enabled = std::fs::read_to_string(&path)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default);
    let row = adw::SwitchRow::builder()
        .title(title)
        .active(enabled)
        .build();
    row.set_widget_name(key);
    let apply = move |window: &gtk::ApplicationWindow, active| {
        if active == class_when {
            window.add_css_class(class);
        } else {
            window.remove_css_class(class);
        }
    };
    apply(window, enabled);
    row.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            apply(&window, row.is_active());
            if let Err(e) = std::fs::create_dir_all(path.parent().unwrap())
                .and_then(|_| std::fs::write(&path, row.is_active().to_string()))
            {
                glib::g_warning!("matrix-native", "Could not save layout preference: {e}");
            }
        }
    ));
    adw::prelude::PreferencesGroupExt::add(group, &row);
    row
}

pub fn install(
    window: &gtk::ApplicationWindow,
    host: &gtk::Box,
) -> (adw::SwitchRow, adw::SwitchRow) {
    let settings = gtk::Settings::for_display(&gtk::prelude::WidgetExt::display(window));
    let current = || {
        pango::FontDescription::from_string(
            settings.gtk_font_name().as_deref().unwrap_or("Sans 11"),
        )
    };
    let file = glib::user_config_dir().join("matrix-native-dev/font");
    if let Ok(saved) = std::fs::read_to_string(&file) {
        let font = pango::FontDescription::from_string(&saved);
        if font.family().is_some() && (6 * pango::SCALE..=48 * pango::SCALE).contains(&font.size())
        {
            settings.set_gtk_font_name(Some(&saved));
        }
    }
    let group = adw::PreferencesGroup::builder().title("Appearance").build();
    layout_switch(
        window,
        &group,
        "show-bubbles",
        "Show message bubbles",
        true,
        "classic-messages",
        false,
    );
    let tabs = layout_switch(
        window,
        &group,
        "use-chat-tabs",
        "Use chat tabs",
        true,
        "single-chat",
        false,
    );
    bubble_colors(window, &group);
    let compact = layout_switch(
        window,
        &group,
        "compact-mode",
        "Compact mode",
        false,
        "compact",
        true,
    );
    adw::prelude::ActionRowExt::set_subtitle(
        &compact,
        "Hide account labels in the room list and tighten spacing",
    );
    let style = adw::StyleManager::default();
    let theme_file = glib::user_config_dir().join("matrix-native-dev/color-scheme");
    let scheme = gtk::DropDown::from_strings(&["System", "Light", "Dark", "Lamarr"]);
    scheme.set_widget_name("color-scheme");
    scheme.set_valign(gtk::Align::Center);
    let scheme_row = adw::ActionRow::builder().title("Color scheme").build();
    adw::prelude::ActionRowExt::add_suffix(&scheme_row, &scheme);
    adw::prelude::PreferencesGroupExt::add(&group, &scheme_row);
    let palette = gtk::CssProvider::new();
    palette.load_from_string(include_str!("../data/lamarr.css"));
    let display = gtk::prelude::WidgetExt::display(window);
    let update_palette = move |choice, style: &adw::StyleManager| {
        gtk::style_context_remove_provider_for_display(&display, &palette);
        if choice == 3 && !style.is_high_contrast() {
            gtk::style_context_add_provider_for_display(
                &display,
                &palette,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
    };
    style.connect_high_contrast_notify(glib::clone!(
        #[weak]
        scheme,
        #[strong]
        update_palette,
        move |style| update_palette(scheme.selected(), style)
    ));
    let apply_scheme = move |choice| {
        style.set_color_scheme(match choice {
            1 => adw::ColorScheme::ForceLight,
            2 | 3 => adw::ColorScheme::ForceDark,
            _ => adw::ColorScheme::Default,
        });
        update_palette(choice, &style);
    };
    let choice = std::fs::read_to_string(&theme_file)
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|n| *n < 4)
        .unwrap_or(0);
    scheme.set_selected(choice);
    apply_scheme(choice);
    scheme.connect_selected_notify(move |s| {
        apply_scheme(s.selected());
        if let Err(e) = std::fs::create_dir_all(theme_file.parent().unwrap())
            .and_then(|_| std::fs::write(&theme_file, s.selected().to_string()))
        {
            glib::g_warning!("matrix-native", "Cannot save appearance: {e}");
        }
    });
    let row = adw::ActionRow::builder().title("Font family").build();
    let font = gtk::FontDialogButton::new(Some(gtk::FontDialog::new()));
    font.set_widget_name("font-family");
    font.set_level(gtk::FontLevel::Family);
    font.set_font_desc(&current());
    font.set_valign(gtk::Align::Center);
    adw::prelude::ActionRowExt::add_suffix(&row, &font);
    adw::prelude::ActionRowExt::set_activatable_widget(&row, Some(&font));
    adw::prelude::PreferencesGroupExt::add(&group, &row);
    let size = gtk::SpinButton::with_range(6., 48., 1.);
    size.set_widget_name("font-size");
    size.set_value(current().size() as f64 / pango::SCALE as f64);
    size.set_valign(gtk::Align::Center);
    let row = adw::ActionRow::builder()
        .title("Font size")
        .subtitle("Points")
        .build();
    adw::prelude::ActionRowExt::add_suffix(&row, &size);
    adw::prelude::PreferencesGroupExt::add(&group, &row);
    let reset = gtk::Button::with_label("Use system font");
    reset.set_widget_name("system-font");
    reset.set_halign(gtk::Align::Start);
    let notice = gtk::Label::builder()
        .xalign(0.)
        .wrap(true)
        .visible(false)
        .build();
    host.append(&group);
    host.append(&reset);
    host.append(&notice);
    let resetting = Rc::new(Cell::new(false));
    let apply = Rc::new(glib::clone!(
        #[strong]
        font,
        #[strong]
        size,
        #[strong]
        resetting,
        #[strong]
        file,
        #[strong]
        settings,
        #[strong]
        notice,
        move || {
            if resetting.get() {
                return;
            }
            let Some(mut description) = font.font_desc() else {
                return;
            };
            description.set_size(size.value_as_int() * pango::SCALE);
            let name = description.to_string();
            settings.set_gtk_font_name(Some(&name));
            let result = std::fs::create_dir_all(file.parent().unwrap())
                .map_err(|e| e.to_string())
                .and_then(|_| {
                    glib::file_set_contents(&file, name.as_bytes()).map_err(|e| e.to_string())
                });
            notice.set_visible(result.is_err());
            if let Err(e) = result {
                notice.set_text(&format!("Could not save font: {e}"));
            }
        }
    ));
    font.connect_font_desc_notify(glib::clone!(
        #[strong]
        apply,
        move |_| apply()
    ));
    size.connect_value_changed(move |_| apply());
    reset.connect_clicked(glib::clone!(
        #[strong]
        size,
        move |_| {
            resetting.set(true);
            settings.reset_property("gtk-font-name");
            let desc = pango::FontDescription::from_string(
                settings.gtk_font_name().as_deref().unwrap_or("Sans 11"),
            );
            font.set_font_desc(&desc);
            size.set_value(f64::from(desc.size()) / f64::from(pango::SCALE));
            resetting.set(false);
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    notice.set_text(&format!("Could not reset saved font: {e}"));
                    notice.set_visible(true);
                }
                _ => notice.set_visible(false),
            }
        }
    ));
    for (name, keys, change) in [
        (
            "larger-text",
            &["<Control>plus", "<Control>equal", "<Control>KP_Add"][..],
            1.,
        ),
        (
            "smaller-text",
            &["<Control>minus", "<Control>KP_Subtract"][..],
            -1.,
        ),
    ] {
        let action = gtk::gio::SimpleAction::new(name, None);
        action.connect_activate(glib::clone!(
            #[strong]
            size,
            move |_, _| size.set_value(size.value() + change)
        ));
        let app = window.application().unwrap();
        app.set_accels_for_action(&format!("app.{name}"), keys);
        app.add_action(&action);
    }
    (compact, tabs)
}
