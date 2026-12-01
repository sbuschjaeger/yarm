"""Read the running GTK client's controls through the isolated AT-SPI registry."""
import gi
import time

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

required = {"Room messages", "Message composer"}


def controls(node, remaining=48):
    if node is None or remaining == 0:
        return
    yield node.get_name(), node.get_role()
    for index in range(node.get_child_count()):
        yield from controls(node.get_child_at_index(index), remaining - 1)


deadline = time.monotonic() + 15
while time.monotonic() < deadline:
    accessible = list(controls(Atspi.get_desktop(0)))
    names = {name for name, _ in accessible}
    if required <= names and any(role == Atspi.Role.PAGE_TAB for _, role in accessible):
        break
    time.sleep(.2)
else:
    raise RuntimeError(f"Missing accessibility controls: {required - names}, tab role present: "
                       f"{any(role == Atspi.Role.PAGE_TAB for _, role in accessible)}; "
                       f"chat controls: {[(n, r.value_nick) for n, r in accessible if n and ('chat' in n.lower() or 'Design room' in n)][:20]}")
