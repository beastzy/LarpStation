#!/bin/sh
# Run against the anvil --lib test binary, with a private home and no live sound output.
set -eu
binary=${1:?Pass the path to the compiled anvil test binary}
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
mkdir -p "$root/rust/target"
fixture=$(mktemp -d "$root/rust/target/theme-playback.XXXXXXXX")
trap 'rm -r -- "$fixture"' EXIT
export HOME="$fixture" XDG_DATA_HOME="$fixture/data" XDG_CACHE_HOME="$fixture/cache"
export CONSOLE_DE_WAYLAND_ROOT="$fixture/root" XDG_CONFIG_HOME="$fixture/config"
export SDL_AUDIO_DRIVER=disk SDL_AUDIO_DISK_OUTPUT_FILE="$fixture/mixed.raw"
mkdir -p "$XDG_DATA_HOME/ps5-wc/music/steam" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$CONSOLE_DE_WAYLAND_ROOT/state"
ffmpeg -nostdin -v error -f lavfi -i "sine=frequency=997:duration=8" "$XDG_DATA_HOME/ps5-wc/music/steam/42.wav"
"$binary" --ignored carousel_music_disk_output --nocapture
# Measure only the test frequency so the continuous Home track doesn't count as a match.
python3 - "$SDL_AUDIO_DISK_OUTPUT_FILE" <<'PY'
import array
import cmath
import math
import sys

with open(sys.argv[1], "rb") as audio:
    samples = array.array("h", audio.read())[::2]
window = 44100 // 4
phase = [cmath.exp(-2j * math.pi * 997 * i / 44100) for i in range(window)]
levels = [
    2 * abs(sum(s*p for s,p in zip(samples[i:i+window], phase))) / window / 32768
    for i in range(0, len(samples)-window+1, window)
]
assert len(levels) >= 28, levels
assert max(levels[:5]) < 0.01 and min(levels[15:19]) > 0.03 and max(levels[-3:]) < 0.01, levels
assert max(map(abs, samples)) < 32767
print("Verified Home → game theme → Home using SDL disk output.")
PY
