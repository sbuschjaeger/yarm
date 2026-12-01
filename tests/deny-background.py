"""Private D-Bus fixture for a desktop that rejects background access."""
import os
from pathlib import Path

from gi.repository import Gio, GLib

interface = Gio.DBusNodeInfo.new_for_xml("""
<node><interface name="org.freedesktop.portal.Background">
<property name="version" type="u" access="read"/>
<method name="RequestBackground">
<arg direction="in" type="s"/><arg direction="in" type="a{sv}"/>
<arg direction="out" type="o"/>
</method></interface></node>
""").interfaces[0]


def deny(connection, sender, path, iface, method, parameters, invocation):
    Path(os.environ["XDG_RUNTIME_DIR"], "background-request-seen").touch()
    invocation.return_dbus_error("org.freedesktop.portal.Error.NotAllowed",
                                 "Background access disabled in this test session")


def register(connection, name):
    connection.register_object("/org/freedesktop/portal/desktop", interface, deny,
                               lambda *_: GLib.Variant("u", 2), None)


Gio.bus_own_name(Gio.BusType.SESSION, "org.freedesktop.portal.Desktop",
                 Gio.BusNameOwnerFlags.NONE, register, None, None)
GLib.MainLoop().run()
