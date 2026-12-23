"""Emulate Spotify on a private session bus. No account, desktop or network required."""
import os
import subprocess
import sys

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

PLAYER = "org.mpris.MediaPlayer2.Player"
PROPS = "org.freedesktop.DBus.Properties"
PLAYLISTS = "org.mpris.MediaPlayer2.Playlists"
TRACK = "/com/spotify/track/fixture"
calls = []


class Spotify(dbus.service.Object):
    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        assert interface == PLAYER
        if not calls:
            return {"PlaybackStatus": "Stopped", "CanPlay": True, "CanControl": True}
        return {
            "PlaybackStatus": "Playing",
            "Position": dbus.Int64(34_000_000),
            "Shuffle": False, "CanSeek": True, "LoopStatus": "None",
            "Metadata": dbus.Dictionary({
                "mpris:trackid": dbus.ObjectPath(TRACK),
                "mpris:length": dbus.Int64(205_000_000),
                "xesam:title": "Private session",
                "xesam:artist": dbus.Array(["Artist", "Guest"], signature="s"),
            }, signature="sv"),
        }

    @dbus.service.signal(PROPS, signature="sa{sv}as")
    def PropertiesChanged(self, interface, values, invalidated):
        pass

    @dbus.service.method(PROPS, in_signature="ssv")
    def Set(self, interface, key, value):
        assert interface == PLAYER
        calls.append((key, value))

    @dbus.service.method(PLAYLISTS, in_signature="uusb", out_signature="a(oss)")
    def GetPlaylists(self, start, count, order, reverse):
        assert (start, count, order, reverse) == (0, 5, "Alphabetical", False)
        return [("/lists/road", "Road trip", "")]

    @dbus.service.method(PLAYLISTS, in_signature="o")
    def ActivatePlaylist(self, path):
        calls.append(("playlist", path))

    @dbus.service.method(PLAYER, in_signature="s")
    def OpenUri(self, uri):
        calls.append(("open", uri))

    @dbus.service.method(PLAYER)
    def PlayPause(self):
        calls.append("play-pause")
        self.PropertiesChanged(PLAYER, {"PlaybackStatus": "Playing" if len(calls) == 1 else "Paused"}, [])

    @dbus.service.method(PLAYER)
    def Previous(self):
        calls.append("previous")

    @dbus.service.method(PLAYER)
    def Next(self):
        calls.append("next")

    @dbus.service.method(PLAYER, in_signature="ox")
    def SetPosition(self, track_id, position):
        assert track_id == TRACK
        calls.append(("position", position))


def run(address):
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.bus.BusConnection(address)
    name = dbus.service.BusName("org.mpris.MediaPlayer2.spotify", bus=bus, do_not_queue=True)
    player = Spotify(name, "/org/mpris/MediaPlayer2")
    loop = GLib.MainLoop()
    with subprocess.Popen(
        [sys.argv[1], "--ignored", "simulated_spotify"],
        env=dict(os.environ, DBUS_SESSION_BUS_ADDRESS=address, LARPSTATION_TEST_SPOTIFY="private"),
    ) as child:
        def check():
            if child.poll() is None:
                return True
            loop.quit()
            return False
        GLib.timeout_add(25, check)
        GLib.timeout_add_seconds(10, loop.quit)
        loop.run()
        if child.poll() is None:
            child.kill()
        assert child.wait() == 0
    assert calls == ["play-pause", "play-pause", "previous", "next", ("Shuffle", True),
                     ("LoopStatus", "Playlist"), ("position", 44_000_000), ("playlist", "/lists/road"),
                     ("open", "spotify:playlist:37i9dQZF1DWZeKCadgRdKQ")], calls
    player.remove_from_connection()


with subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address=1"],
                      stdout=subprocess.PIPE, text=True) as daemon:
    try:
        run(daemon.stdout.readline().strip())
    finally:
        daemon.terminate()
