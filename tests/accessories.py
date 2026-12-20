"""Exercise Bluetooth and sound settings without connecting to the host services."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from gi.repository import Gio, GLib

V = GLib.Variant
DEVICE = "/org/bluez/hci0/dev_11_22_33_44_55_66"
ADAPTER = "/org/bluez/hci0"
AGENT = "/org/ps5wc/Pairing"
calls = []


def method(bus, sender, path, interface, name, parameters, invocation):
    if name == "GetManagedObjects":
        objects = {ADAPTER: {"org.bluez.Adapter1": {"Powered": V("b", True)}}}
        if "StartDiscovery" in calls and "RemoveDevice" not in calls:
            objects[DEVICE] = {
                "org.bluez.Device1": {
                    "Adapter": V("o", ADAPTER), "Alias": V("s", "Test pad"),
                    "Paired": V("b", "Pair" in calls), "Connected": V("b", "Connect" in calls),
                    "RSSI": V("n", -42)},
                "org.bluez.Battery1": {"Percentage": V("y", 78)}}
        invocation.return_value(V("(a{oa{sa{sv}}})", (objects,)))
        return
    calls.append(name)
    if name == "RegisterAgent":
        assert parameters.unpack() == (AGENT, "DisplayYesNo")
    if name == "Pair":
        bus.call_sync(sender, AGENT, "org.bluez.Agent1", "RequestConfirmation",
                      V("(ou)", (DEVICE, 1234)), None, Gio.DBusCallFlags.NONE, 3000, None)
    if name == "RemoveDevice":
        assert parameters.unpack() == (DEVICE,)
    invocation.return_value(None)


def bluetooth(address):
    flags = Gio.DBusConnectionFlags
    bus = Gio.DBusConnection.new_for_address_sync(
        address, flags.AUTHENTICATION_CLIENT | flags.MESSAGE_BUS_CONNECTION, None, None)
    bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                  "RequestName", V("(su)", ("org.bluez", 0)), None, Gio.DBusCallFlags.NONE, 2000, None)

    def register(path, iface, methods):
        xml = f'<node><interface name="{iface}">'
        for key, (inputs, outputs) in methods.items():
            xml += f'<method name="{key}">'
            for direction, types in [("in", inputs), ("out", outputs)]:
                for sig in types:
                    xml += f'<arg type="{sig}" direction="{direction}"/>'
            xml += '</method>'
        info = Gio.DBusNodeInfo.new_for_xml(xml + "</interface></node>").interfaces[0]
        bus.register_object(path, info, method, None, None)

    register("/", "org.freedesktop.DBus.ObjectManager", {"GetManagedObjects": ("", ["a{oa{sa{sv}}}"])})
    register(ADAPTER, "org.bluez.Adapter1", {"StartDiscovery": ("", ""), "StopDiscovery": ("", ""),
                                            "RemoveDevice": ("o", "")})
    register("/org/bluez", "org.bluez.AgentManager1", {"RegisterAgent": ("os", ""),
                                                       "UnregisterAgent": ("o", "")})
    register(DEVICE, "org.bluez.Device1", {"Pair": ("", ""), "Connect": ("", ""), "CancelPairing": ("", "")})
    loop = GLib.MainLoop()
    proc = subprocess.Popen([sys.argv[1], "--ignored", "simulated_bluez", "--nocapture"],
                            env=dict(os.environ, PS5_WC_TEST_BLUEZ=address))

    def check():
        if proc.poll() is None:
            return True
        loop.quit()
        return False

    GLib.timeout_add(50, check)
    GLib.timeout_add_seconds(15, loop.quit)
    loop.run()
    if proc.poll() is None:
        proc.kill()
        proc.wait()
    assert proc.returncode == 0
    assert calls == ["StartDiscovery", "StopDiscovery", "RegisterAgent", "Pair", "UnregisterAgent",
                     "Connect", "RemoveDevice"], calls


def audio():
    with tempfile.TemporaryDirectory() as tmp:
        script = Path(tmp) / "pactl"
        script.write_text("""#!/bin/sh
set -eu
cd "$TEST_ROOT"
case "$1" in
    set-default-*) printf '%s' "$2" > "${1#set-default-}" ;;
    get-default-*) cat "${1#get-default-}" || echo speakers ;;
    list)
        printf 'Name: speakers\\nDescription: Speakers\\nMute: no\\n\\n'
        printf 'Name: headset\\nDescription: Headset\\nMute: yes\\n\\n'
        if [ "$2" = sources ]; then printf 'Name: speakers.monitor\\n'; fi ;;
    *) exit 1 ;;
esac
""")
        script.chmod(0o755)
        subprocess.run([sys.argv[1], "--ignored", "simulated_sound_devices"],
                       env=dict(os.environ, PATH=tmp + ":/usr/bin", TEST_ROOT=tmp, PS5_WC_TEST_SOUND="private"),
                       timeout=10, check=True)
        for kind in ("sink", "source"):
            assert (Path(tmp) / kind).read_text() == "headset"


audio()
with subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address=1"],
                      stdout=subprocess.PIPE, text=True) as daemon:
    try:
        bluetooth(daemon.stdout.readline().strip())
    finally:
        daemon.terminate()
