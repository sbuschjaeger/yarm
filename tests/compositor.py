"""Drive acceptance-test input on a private headless Mutter compositor."""
import os
from pathlib import Path
import subprocess
import sys
import time

from gi.repository import Gio, GLib

if sys.argv[1:2] != ["with-seat"]:
    assert os.environ["MATRIX_TEST_PORT"]
bus = Gio.DBusConnection.new_for_address_sync(
    os.environ["MATRIX_TEST_COMPOSITOR_BUS"],
    Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
    None, None,
)
service = "org.gnome.Mutter.RemoteDesktop"
pid = bus.call_sync(
    "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
    "GetConnectionUnixProcessID", GLib.Variant("(s)", (service,)), None, 0, 5000, None,
).unpack()[0]
assert b"--headless" in Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
session = bus.call_sync(
    service, "/org/gnome/Mutter/RemoteDesktop", service, "CreateSession",
    None, None, 0, 5000, None,
).unpack()[0]


def send(method, signature=None, values=()):
    args = GLib.Variant(signature, values) if signature else None
    bus.call_sync(service, session, service + ".Session", method, args, None, 0, 5000, None)
    time.sleep(.035)


def move(dx, dy):
    send("NotifyPointerMotionRelative", "(dd)", (dx, dy))


send("Start")
try:
    if sys.argv[1:2] == ["with-seat"]:
        move(0, 1)
        for down in (True, False):
            send("NotifyKeyboardKeysym", "(ub)", (0xffe1, down))
        sys.exit(subprocess.run(sys.argv[2:]).returncode)
    if sys.argv[1:] == ["restore"]:
        # Ask the compositor to cycle to the minimized client, as a user would.
        for key, down in [(0xffe9, True), (0xff1b, True), (0xff1b, False), (0xffe9, False)]:
            send("NotifyKeyboardKeysym", "(ub)", (key, down))
        sys.exit(0)
    if sys.argv[1:2] == ["click"]:
        modifier, x, y = sys.argv[2:]
        key = {"ctrl": 0xffe3, "shift": 0xffe1}.get(modifier)
        move(-10000, -10000)
        move(int(x), int(y))
        if key:
            send("NotifyKeyboardKeysym", "(ub)", (key, True))
        for down in (True, False):
            send("NotifyPointerButton", "(ib)", (272, down))
        if key:
            send("NotifyKeyboardKeysym", "(ub)", (key, False))
        sys.exit(0)
    ax, ay, bx, by = map(int, sys.argv[1:])
    move(-10000, -10000)
    move(ax, ay)
    send("NotifyPointerButton", "(ib)", (272, True))
    for _ in range(12):
        move((bx - ax) / 12, (by - ay) / 12)
    send("NotifyPointerButton", "(ib)", (272, False))
    for key, down in [(0xffe3, True), (ord("c"), True), (ord("c"), False), (0xffe3, False)]:
        send("NotifyKeyboardKeysym", "(ub)", (key, down))
finally:
    send("Stop")
