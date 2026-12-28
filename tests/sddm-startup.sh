#!/bin/sh
# Exercise the actual theme and plugin without taking a seat or opening audio.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
stage=$(mktemp -d)
trap 'rm -r -- "$stage"' EXIT
theme="$root/sddm/ps5-wc"
sh "$root/sddm/controller/build" "$stage/controller"
cp "$theme/controller/qmldir" "$stage/controller/"
cp "$theme/StartupIntro.qml" "$theme/ParticleSweep.qml" "$theme/boot-playstation.svg" "$stage/"
cat > "$stage/tst_intro.qml" <<'QML'
import QtQuick
import QtTest

Item {
    width: 800
    height: 450
    property real elapsed: 10.82
    ParticleSweep { id: field; anchors.fill: parent }
    Component {
        id: sequence
        StartupIntro { enabledAtLaunch: true }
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
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software "$runner" -input "$stage"
