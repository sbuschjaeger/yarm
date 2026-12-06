"""Hide the installed client, then reopen it through its exported tray menu."""
import os
import sys
import time
from pathlib import Path
import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gio, GLib


def wait(check):
    end = time.monotonic() + 20
    while time.monotonic() < end:
        result = check()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {check.__name__}")


def descendants(node):
    if node:
        yield node
        for index in range(node.get_child_count()):
            yield from descendants(node.get_child_at_index(index))


def tray_button():
    for node in descendants(Atspi.get_desktop(0)):
        if "Minimize to tray" in (node.get_name(), node.get_description()):
            if node.get_state_set().contains(Atspi.StateType.SHOWING):
                return node
    return None


marker = Path(sys.argv[1])
wait(marker.is_file)
check_window = os.getenv("YARM_TEST_TRAY_MENU_ONLY") != "1"
if check_window:
    button = wait(tray_button)
    assert button.do_action(0)
    wait(lambda: not tray_button())
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
destination, path = marker.read_text().splitlines()


def call(path, interface, method, params):
    return bus.call_sync(destination, path, interface, method, params, None,
                         Gio.DBusCallFlags.NONE, 5000, None).unpack()


menu, = call(path, "org.freedesktop.DBus.Properties", "Get",
             GLib.Variant("(ss)", ("org.kde.StatusNotifierItem", "Menu")))
_, layout = call(menu, "com.canonical.dbusmenu", "GetLayout",
                 GLib.Variant("(iias)", (0, -1, ["label"])))


def activate(label):
    item = next(i for i, props, _ in layout[2] if props.get("label") == label)
    call(menu, "com.canonical.dbusmenu", "Event",
         GLib.Variant("(isvu)", (item, "clicked", GLib.Variant("i", 0), 0)))


activate("Open YARM")
if check_window:
    wait(tray_button)
activate("Quit YARM")
