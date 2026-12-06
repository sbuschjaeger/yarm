"""Private StatusNotifier host for installed-package acceptance tests."""
import sys
from pathlib import Path
from gi.repository import Gio, GLib

ready = Path(sys.argv[1])
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
iface = Gio.DBusNodeInfo.new_for_xml("""
<node><interface name="org.kde.StatusNotifierWatcher">
 <method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
 <property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
 <property name="ProtocolVersion" type="i" access="read"/>
 <property name="RegisteredStatusNotifierItems" type="as" access="read"/>
</interface></node>
""").interfaces[0]


def register(_bus, sender, _path, _iface, _method, args, reply):
    item = args.unpack()[0]
    name, path = (sender, item) if item.startswith("/") else (item, "/StatusNotifierItem")
    ready.write_text(name + "\n" + path)
    reply.return_value(None)


def get_property(_bus, _sender, _path, _iface, prop):
    return {"IsStatusNotifierHostRegistered": GLib.Variant("b", True),
            "ProtocolVersion": GLib.Variant("i", 0),
            "RegisteredStatusNotifierItems": GLib.Variant("as", [])}[prop]


bus.register_object("/StatusNotifierWatcher", iface, register, get_property, None)
Gio.bus_own_name_on_connection(bus, "org.kde.StatusNotifierWatcher", Gio.BusNameOwnerFlags.NONE, None, None)
GLib.MainLoop().run()
