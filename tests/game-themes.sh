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
# Optional search fixture exercises the entire provider path without accessing the network.
if [ "${2:-}" = search ]; then
    mkdir -p "$fixture/bin"
    printf '%s\n' '{"online":true,"search":true}' > "$CONSOLE_DE_WAYLAND_ROOT/state/game-themes.json"
    ffmpeg -nostdin -v error -i "$XDG_DATA_HOME/ps5-wc/music/steam/42.wav" -c:a aac "$fixture/audio.m4a"
    rm "$XDG_DATA_HOME/ps5-wc/music/steam/42.wav"
    cat > "$fixture/bin/yt-dlp" <<'PROVIDER'
#!/bin/sh
set -eu
for arg do last=$arg; done
echo "$last" >> "$HOME/queries"
case "$last" in
    "ytsearch10:demo main theme OST")
        echo '{"title":"Demo main theme trailer","id":"example1234","duration":110}'
        echo '{"title":"Demo Main Theme OST","id":"example5678","duration":150}' ;;
    "https://www.youtube.com/watch?v=example5678") cat "$HOME/audio.m4a" ;;
    *) exit 1 ;;
esac
PROVIDER
    chmod +x "$fixture/bin/yt-dlp"
    export PATH="$fixture/bin:$PATH"
fi
"$binary" --ignored carousel_music_disk_output --nocapture
if [ "${2:-}" = search ]; then
    test "$(wc -l < "$HOME/queries")" -eq 2
    test "$(find "$XDG_CACHE_HOME/ps5-wc/game-themes" -name '42-*.ogg' | wc -l)" -eq 1
fi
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
