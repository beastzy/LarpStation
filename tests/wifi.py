"""Run the Rust Wi-Fi test with a private D-Bus and no access to real adapters."""
import os
import subprocess
import sys

from gi.repository import Gio, GLib

NM = "org.freedesktop.NetworkManager"
ROOT = "/org/freedesktop/NetworkManager"
PROFILE = NM + ".Settings.Connection"
V = GLib.Variant
calls = []


def method(bus, sender, path, interface, name, parameters, invocation):
    def reply(signature="", *values):
        invocation.return_value(V("(" + signature + ")", values))

    args = parameters.unpack()
    if name == "GetDevices":
        reply("ao", ["/wifi"])
    elif name == "RequestScan":
        calls.append("scan")
        reply()
    elif name == "GetSettings":
        reply("a{sa{sv}}", {"802-11-wireless": {"ssid": V("ay", b"Home")}})
    elif name == "ActivateConnection":
        assert args == ("/saved", "/wifi", "/home")
        calls.append("saved")
        reply("o", "/active")
    elif name == "AddAndActivateConnection2":
        settings, device, ap, options = args
        assert options == {"persist": "memory"} and device == "/wifi"
        if ap == "/strong":
            assert settings["802-11-wireless-security"]["psk"] == "a" * 10
            reply("ooa{sv}", "/new", "/active", {})
        else:
            assert ap == "/guest" and "802-11-wireless-security" not in settings
            reply("ooa{sv}", "/failed", "/inactive", {})
    else:
        calls.append(name + path)
        reply()


def run(address):
    flags = Gio.DBusConnectionFlags
    bus = Gio.DBusConnection.new_for_address_sync(
        address, flags.AUTHENTICATION_CLIENT | flags.MESSAGE_BUS_CONNECTION, None, None)
    bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                  "RequestName", V("(su)", (NM, 0)), None, Gio.DBusCallFlags.NONE, 2000, None)

    def register(path, iface, props, methods=None):
        xml = f'<node><interface name="{iface}">'
        for key, (sig, _) in props.items():
            xml += f'<property name="{key}" type="{sig}" access="read"/>'
        for key, (inputs, outputs) in (methods or {}).items():
            xml += f'<method name="{key}">'
            for direction, types in [("in", inputs), ("out", outputs)]:
                for sig in types:
                    xml += f'<arg type="{sig}" direction="{direction}"/>'
            xml += '</method>'
        info = Gio.DBusNodeInfo.new_for_xml(xml + "</interface></node>").interfaces[0]

        def get_prop(conn, sender, obj, interface, key):
            if key == "LastScan":
                return V("x", len(calls))
            return V(*props[key])

        bus.register_object(path, info, method, get_prop, None)

    register(ROOT, NM, {"Version": ("s", "ps5-wc-test"), "WirelessEnabled": ("b", True)}, {
        "GetDevices": ([], ["ao"]), "ActivateConnection": ("ooo", "o"),
        "AddAndActivateConnection2": (["a{sa{sv}}", "o", "o", "a{sv}"], ["o", "o", "a{sv}"])})
    register("/wifi", NM + ".Device", {"DeviceType": ("u", 2), "Managed": ("b", True),
                                       "AvailableConnections": ("ao", ["/saved"])})
    register("/wifi", NM + ".Device.Wireless", {
        "ActiveAccessPoint": ("o", "/home"), "LastScan": ("x", 0),
        "AccessPoints": ("ao", ["/weak", "/strong", "/home", "/guest"])},
        {"RequestScan": (["a{sv}"], [])})
    for path, name, strength, secure in [
            ("/home", "Home", 30, False), ("/weak", "Work", 40, True),
            ("/strong", "Work", 87, True), ("/guest", "Guest", 22, False)]:
        register(path, NM + ".AccessPoint", {
            "Ssid": ("ay", name.encode()), "Strength": ("y", strength), "Flags": ("u", int(secure)),
            "RsnFlags": ("u", 256 if secure else 0), "WpaFlags": ("u", 0)})
    register("/saved", PROFILE, {}, {"GetSettings": ([], ["a{sa{sv}}"])})
    register("/new", PROFILE, {}, {"Save": ([], [])})
    register("/failed", PROFILE, {}, {"Delete": ([], [])})
    for path, state in [("/active", 2), ("/inactive", 4)]:
        register(path, NM + ".Connection.Active", {"State": ("u", state)})

    loop = GLib.MainLoop()
    proc = subprocess.Popen([sys.argv[1], "--ignored", "simulated_network_manager"],
                            env=dict(os.environ, PS5_WC_WIFI_TEST_ADDRESS=address))

    def check():
        if proc.poll() is None:
            return True
        loop.quit()
        return False

    GLib.timeout_add(50, check)
    loop.run()
    assert proc.returncode == 0
    assert calls == ["scan", "saved", "Save/new", "Delete/failed"], calls


with subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address=1"],
                      stdout=subprocess.PIPE, text=True) as daemon:
    try:
        run(daemon.stdout.readline().strip())
    finally:
        daemon.terminate()
