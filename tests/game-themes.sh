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
if [ "${2:-}" = search ] || [ "${2:-}" = login ]; then
    mkdir -p "$fixture/bin"
    prefetch=false
    if [ "$2" = login ]; then prefetch=true; fi
    printf '{"online":true,"search":true,"prefetch":%s}\n' "$prefetch" > "$CONSOLE_DE_WAYLAND_ROOT/state/game-themes.json"
    ffmpeg -nostdin -v error -i "$XDG_DATA_HOME/ps5-wc/music/steam/42.wav" -c:a aac "$fixture/audio.m4a"
    rm "$XDG_DATA_HOME/ps5-wc/music/steam/42.wav"
    cat > "$fixture/bin/yt-dlp" <<'PROVIDER'
#!/bin/sh
set -eu
for arg do last=$arg; done
echo "$last" >> "$HOME/queries"
case "$last" in
    "ytsearch20:demo theme song only")
        echo '{"title":"Demo main theme trailer","id":"example1234","duration":110,"view_count":99000}'
        echo '{"title":"Demo Official Main Theme OST","id":"example2345","duration":110,"view_count":100}'
        echo '{"title":"Demo Theme Song","id":"example5678","duration":150,"view_count":1200}' ;;
    "ytsearch20:another game theme song only")
        echo '{"title":"Another Game Theme Song","id":"example6789","duration":150,"view_count":1500}' ;;
    "ytsearch20:no match theme song only") exit 0 ;;
    "ytsearch20:fresh game theme song only")
        echo '{"title":"Fresh Game Theme Song","id":"example7890","duration":150,"view_count":1500}' ;;
    "https://www.youtube.com/watch?v=example7890") cat "$HOME/audio.m4a" ;;
    "https://www.youtube.com/watch?v=example6789") cat "$HOME/audio.m4a" ;;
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
elif [ "${2:-}" = login ]; then
    test "$(wc -l < "$HOME/queries")" -eq 5
    test "$(find "$XDG_CACHE_HOME/ps5-wc/game-themes" -name '*.ogg' | wc -l)" -eq 2
    grep -Fx 'https://www.youtube.com/watch?v=example5678' "$HOME/queries"
    # Evict one track. Login, a reordered catalog and one new install must
    # leave both the evicted track and the previous failed lookup alone.
    rm "$XDG_CACHE_HOME"/ps5-wc/game-themes/43-*.ogg
    rm "$SDL_AUDIO_DISK_OUTPUT_FILE"
    PS5_WC_ADD_TEST_GAME=1 "$binary" --ignored carousel_music_disk_output --nocapture
    test "$(wc -l < "$HOME/queries")" -eq 7
    test "$(grep -c '^ytsearch20:no match ' "$HOME/queries")" -eq 1
    test "$(grep -c '^ytsearch20:another game ' "$HOME/queries")" -eq 1
    test "$(find "$XDG_CACHE_HOME/ps5-wc/game-themes" -name '45-*.ogg' | wc -l)" -eq 1
    # A fresh process must still play its existing preview while offline.
    printf '#!/bin/sh\necho unexpected >> "$HOME/queries"\nexit 1\n' > "$fixture/bin/yt-dlp"
    rm "$SDL_AUDIO_DISK_OUTPUT_FILE"
    PS5_WC_ADD_TEST_GAME=1 "$binary" --ignored carousel_music_disk_output --nocapture
    test "$(wc -l < "$HOME/queries")" -eq 7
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
