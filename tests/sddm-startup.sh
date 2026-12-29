#!/bin/sh
# Exercise the actual theme and plugin without taking a seat or using the host's speakers.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
stage=$(mktemp -d)
trap 'rm -r -- "$stage"' EXIT
theme="$root/sddm/ps5-wc"
# The greeter should refresh an already awake NVIDIA codec as well as
# sleeping ones. Exercise the real helper against a synthetic sound tree.
python3 -B - "$theme/audio/prepare.py" "$stage" <<'PYTHON'
from pathlib import Path
from unittest.mock import patch
import runpy
import sys

wake = runpy.run_path(sys.argv[1])["wake_hdmi"]
stage = Path(sys.argv[2])
cards, codecs = stage / "sound", stage / "asound"
for i, (vendor, state) in enumerate([
    ("0x10de", "D0"), ("0x10de", "D3hot"), ("0x10de", "D3cold"),
    ("0x1022", "D0"), ("0x1002", "D3cold"), ("0x10de", "unknown"),
    ("0x10de", "D0"),
]):
    device = cards / f"card{i}" / "device"
    device.mkdir(parents=True)
    (device / "vendor").write_text(vendor)
    (device / "power_state").write_text(state)
    if i < 6:
        codec = codecs / f"card{i}" / "codec#0"
        codec.parent.mkdir(parents=True)
        codec.write_bytes(b"Codec: HDMI\n")

reads = []
original = Path.open
def record(path, *args, **kwargs):
    if path.name.startswith("codec#"):
        assert args == ("rb",)
        reads.append(path.parent.name)
    return original(path, *args, **kwargs)

with patch.object(Path, "open", record):
    wake(cards, codecs)
assert sorted(reads) == ["card0", "card1", "card2"], reads
PYTHON
sh "$root/sddm/controller/build" "$stage/controller"
cp "$theme/controller/qmldir" "$stage/controller/"
cp "$theme/StartupIntro.qml" "$theme/ParticleSweep.qml" "$theme/boot-playstation.svg" "$stage/"
mkdir "$stage/audio"
ln -s "$root/assets/sfx/PS5_Home_Menu.mp3" "$stage/audio/music.mp3"
cat > "$stage/tst_intro.qml" <<'QML'
import QtQuick
import QtTest
import "controller" as Input

Item {
    id: screen
    width: 800
    height: 450
    property real elapsed: 10.82
    ParticleSweep { id: field; anchors.fill: parent }
    Component {
        id: sequence
        StartupIntro { enabledAtLaunch: true }
    }

    Component {
        id: sound
        Input.GreeterAudio {
            directory: Qt.resolvedUrl("audio/")
            window: screen.Window.window
            active: true
        }
    }

    TestCase {
        name: "Startup"
        when: windowShown

        function test_motionAt120Hz() {
            // Sample four positions inside a single frame of the old 30 Hz clip.
            let previous = grabImage(field)
            for (let i = 1; i < 4; ++i) {
                field.elapsed = 10.82 + i / 120
                waitForRendering(field, 500)
                const current = grabImage(field)
                verify(!previous.equals(current))
                previous = current
            }
        }

        function test_sessionReleasesAllGreeterViews() {
            const first = createTemporaryObject(sound, screen)
            tryCompare(first, "playing", true)
            first.releaseForSession()
            first.active = false
            // The current view is draining its final audio while SDDM starts the session.
            verify(first.playing)
            // This new SDDM view missed LoginSucceeded entirely.
            const late = createTemporaryObject(sound, screen)
            tryCompare(first, "playing", false, 1000)
            wait(150)
            compare(late.playing, false)
            late.active = false
            first.resetVolume()
            first.active = true
            tryCompare(first, "playing", true)
            first.active = false
        }

        function test_skip() {
            const intro = createTemporaryObject(sequence, parent)
            intro.start()
            tryVerify(() => intro.elapsed > intro.startOffset)
            intro.finish(true)
            wait(50)
            compare(intro.elapsed, intro.backdropEnd)
            verify(!intro.showing && !intro.playingBackdrop)
            compare(intro.profileOpacity, 1)
        }

        function test_profileRevealWhileAnimating() {
            const intro = createTemporaryObject(sequence, parent)
            intro.elapsed = 14.25
            verify(intro.profileOpacity > 0 && intro.profileOpacity < 1)
            intro.elapsed = intro.duration
            verify(!intro.showing && intro.playingBackdrop)
            compare(intro.profileOpacity, 1)
            intro.elapsed = intro.backdropEnd
            verify(!intro.playingBackdrop)
        }
    }
}
QML
runner="$(pkg-config --variable=bindir Qt6Core)/qmltestrunner"
if [ ! -x "$runner" ]; then runner=qmltestrunner; fi
SDL_AUDIO_DRIVER=dummy QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software "$runner" -input "$stage"
