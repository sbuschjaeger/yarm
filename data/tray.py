"""GTK 3 indicator helper for the native GTK 4 client."""
import sys
from pathlib import Path

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("AyatanaAppIndicator3", "0.1")
from gi.repository import AyatanaAppIndicator3 as Indicator, Gio, GLib, Gtk

app_id = "org.example.MatrixNativeDev"
icon_path = None
for root in [GLib.get_user_data_dir(), *GLib.get_system_data_dirs()]:
    candidate = Path(root) / "icons/hicolor/256x256/apps" / (app_id + ".png")
    if candidate.is_file():
        icon_path = str(candidate)
        break

indicator = None


def host_ready(*_):
    global indicator
    if indicator is None:
        icon = icon_path or app_id
        indicator = Indicator.Indicator.new(app_id, icon, Indicator.IndicatorCategory.COMMUNICATIONS)
        indicator.set_title("YARM")
        indicator.set_icon_full(icon, "YARM")
        menu = Gtk.Menu()
        for label, action in [("Open YARM", "open"), ("Quit YARM", "quit")]:
            item = Gtk.MenuItem(label=label)
            item.connect("activate", lambda _, command=action: print(command, flush=True))
            menu.append(item)
        menu.show_all()
        indicator.set_menu(menu)
        indicator.connect("connection-changed", lambda _, connected: print(
            "ready" if connected else "disconnected", flush=True))
    indicator.set_status(Indicator.IndicatorStatus.ACTIVE)


def host_gone(*_):
    if indicator is not None:
        indicator.set_status(Indicator.IndicatorStatus.PASSIVE)
        print("disconnected", flush=True)


def parent_gone(*_):
    Gtk.main_quit()
    return False


Gio.bus_watch_name(Gio.BusType.SESSION, "org.kde.StatusNotifierWatcher",
                   Gio.BusNameWatcherFlags.NONE, host_ready, host_gone)
GLib.io_add_watch(sys.stdin, GLib.IO_HUP | GLib.IO_ERR, parent_gone)
Gtk.main()
