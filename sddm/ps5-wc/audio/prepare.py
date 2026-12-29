#!/usr/bin/env python3
"""Start playback at unity gain on the login account's own Pulse server."""

import json
import os
from pathlib import Path
import subprocess
import sys
import time


def pactl(server, *args):
    try:
        result = subprocess.run(
            ["pactl", "--server", server, *args],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=0.30,
        )
        return result.stdout.strip() if result.returncode == 0 else None
    except (OSError, subprocess.TimeoutExpired):
        return None


def set_unity(server, target, index):
    return (
        pactl(server, f"set-{target}-volume", index, "100%") is not None
        and pactl(server, f"set-{target}-mute", index, "0") is not None
    )


def prepare_output(server):
    sink = pactl(server, "get-default-sink")
    if not sink or sink == "auto_null":
        return False
    # PulseAudio may keep the greeter's sink suspended across a quick logout.
    # Servers without explicit suspend/resume can still play normally.
    pactl(server, "suspend-sink", sink, "0")
    return set_unity(server, "sink", sink)


def prepare_stream(server, pid):
    raw = pactl(server, "--format=json", "list", "sink-inputs")
    try:
        inputs = json.loads(raw) if raw else []
    except json.JSONDecodeError:
        return False
    for stream in inputs:
        props = stream.get("properties", {})
        if str(props.get("application.process.id")) == pid and props.get("media.name") == "LarpStation Login":
            return set_unity(server, "sink-input", str(stream["index"]))
    return False


def wake_hdmi(cards=Path("/sys/class/sound"), codecs=Path("/proc/asound")):
    """Keep NVIDIA HDMI discovery warm during the short sign-in window."""
    for card in cards.glob("card[0-9]*"):
        device = card / "device"
        try:
            if ((device / "vendor").read_text().strip() != "0x10de"
                    or (device / "power_state").read_text().strip() not in {"D0", "D3hot", "D3cold"}):
                continue
            # D0 can be just about to autosuspend. Reading a single header
            # refreshes the idle timer without opening a PCM or changing policy.
            codec = next((codecs / card.name).glob("codec#[0-9]*"), None)
            if codec:
                with codec.open("rb") as header:
                    header.readline(128)
        except OSError:
            continue


def main():
    if os.environ.get("XDG_SESSION_CLASS") != "greeter":
        return 1
    runtime = Path(os.environ.get("XDG_RUNTIME_DIR", ""))
    if not runtime.is_absolute() or not runtime.is_dir() or runtime.stat().st_uid != os.getuid():
        return 1
    socket = runtime / "pulse/native"
    server = f"unix:{socket}"
    stage = sys.argv[1:]
    if stage == ["--wake-hdmi"]:
        wake_hdmi()
        return 0
    if stage == ["--release"]:
        if not socket.is_socket():
            return 1
        return int(pactl(server, "suspend-sink", "@DEFAULT_SINK@", "1") is None)
    started = time.monotonic()
    deadline = started + (0.55 if stage else 2.10)
    while time.monotonic() < deadline:
        if socket.is_socket():
            ready = prepare_stream(server, stage[0]) if stage else prepare_output(server)
            if ready:
                return 0
        elif time.monotonic() - started >= 0.25:
            return 1
        time.sleep(0.065)
    return 1


if __name__ == "__main__":
    sys.exit(main())
