# Project layout and development

```text
assets/
  icons/       Shell and Control Center artwork
  ui/          Welcome, Settings, and status-panel images
  sfx/         Menu music and sound effects
bin/           Runtime helper for Steam game suspension and audio
docs/          Installation, controls, troubleshooting, and demo media
rust/          Smithay workspace and the LarpStation compositor
rust/anvil/    LarpStation binary, Wayland seat, and compositor-owned dashboard
build-rust     Cargo build wrapper
install.sh     Dependency setup, build, and session registration
install-session
               GDM/SDDM desktop-entry installer
uninstall.sh   Remove this checkout’s session entries and launchers
start          Native, nested, and offline preview launcher
```

Run `./build-rust --locked` for a development build. Add `--release` for
the build installed by `install.sh`. The launcher prefers the release
binary when both exist.

Open the current build in a nested window with `./start --nested`.
To render a dashboard screenshot without opening a Wayland session:

```sh
./start --render-home /tmp/ps5-wc.png games
```

The accepted views are `welcome`, `games`, `launch`, `control-controller`, `apps`, `header`, `library`,
`app-library`, `search`, `settings`, `sound`, `control`, `music`, `music-idle`,
`music-app`, `music-stream`, `switcher`, `switcher-app`, `switcher-empty`, `switcher-close`, `create`,
`share-shortcuts`, `dock-edit`, `control-power`, `control-sound`, `control-mic`,
`control-empty`, `control-notifications`, `control-profile`, `control-bluetooth`,
`control-gallery`,
`play`, `activities`, `hub`, `collections`, `gallery`, `welcome-hub`, `welcome-open`, `welcome-edit`,
`showcase`, `achievements`, `control-live`, `control-goal` and `displays`.
The additional views **settings-search**, **welcome-quiet**, **gallery-image**
and **wallpaper-preview** exercise the Settings results, Quiet layout draft,
screenshot actions and final wallpaper crop. The last two use the newest
screenshot in Media Gallery. The previews leave preferences unchanged.

Use `play` and `activities` to compare the two positions of the same game page.
Both use the first game. The preview reads any cached headline without
contacting Steam. Both live card previews supply sample media and recording states without
starting a player or recorder. The `achievements` and `control-goal` previews
use the first game's local Steam data. When a locked achievement is available
and no pin exists, `control-goal` selects one in memory for the preview.
Demo captures live under `docs/media/`. The compositor loads its bundled
art and sound from `assets/`. Keep user settings and captured
screens outside committed media unless they are intentionally part of a demo.

## Regression checks

Run `sh tests/session-launch.sh`, `python3 tests/build-jobs.py` and
`sh tests/installer-families.sh` on a build host with the development
packages installed. The installer test uses distribution fixtures and dry
runs. It does not install packages or exercise real display managers.

The audio worker loads recorded effects once. Input handlers in `home/feedback.rs`
compare UI state before and after an action. A dedicated sound from the
handler suppresses the generic cue. Run the ignored `interface_disk_mix`
and `login_disk_mix` tests individually with `SDL_AUDIO_DRIVER=disk` and a
fresh `SDL_AUDIO_DISK_OUTPUT_FILE` for each run.

The five legacy synthesized chimes in `assets/sfx/` are inactive. Those
events load optional local recordings from `state/sfx/` only. See [Sound and
app notifications](CONTROLS.md#sound-and-app-notifications).
The achievement cue compares successive Steam snapshots for the same
account. It can play when returning to Home after Steam updates its cache.
Do Not Disturb suppresses achievement and background update chimes.

## Controller and Wi-Fi checks

The `controller-test`, `wifi`, `bluetooth`, `audio-output` and `storage`
views for `--render-home` use sample data. Run
`python3 tests/accessories.py PATH_TO_ANVIL_TEST_BINARY` to exercise
discovery, pairing confirmation, connection and removal on a private
bus and verify audio selection against a temporary pactl stand-in.
Run `python3 tests/wifi.py PATH_TO_ANVIL_TEST_BINARY` with PyGObject and
dbus-daemon installed. The test uses a private bus for scanning, saved
connections, new profiles and failed activation cleanup.

The `music` and `music-idle` previews show Spotify during playback and at rest.
Use `music-app` for a browser player and `music-stream` for app volume controls.
Use `music-setup`, `music-connect`, `music-library` and `music-tracks` for the
account and library views. These previews use fixture data and leave real
playback untouched. Run `python3 tests/spotify-library.py PATH_TO_ANVIL_TEST_BINARY`
to exercise the local callback, token rotation, playlist playback and logout
with temporary stand-ins for curl and secret-tool. It needs loopback port
43821 free. With dbus-python, PyGObject and dbus-daemon
installed, run `python3 tests/spotify.py PATH_TO_ANVIL_TEST_BINARY` to verify
metadata, playback events, transport, shuffle, repeat, seeking and playlist activation via MPRIS on a private bus.
Run `PATH_TO_ANVIL_TEST_BINARY --ignored --nocapture local_spotify_metadata`
on a desktop with a single Spotify profile and at least one cached saved
playlist. The check only prints the number of matches and leaves playback alone.

For a read-only check with a non-Spotify player already playing, run
`PATH_TO_ANVIL_TEST_BINARY --ignored --nocapture active_desktop_player`
in the desktop session. This checks detection without sending a playback command.

Spotify defaults to the installed desktop client or the web player. To ship a
build with an approved public OAuth client, set
`LARPSTATION_SPOTIFY_SHARED_CLIENT_ID` when building with `./build-rust`.
Register `http://127.0.0.1:43821/callback` for that application. The public
ID is embedded in the binary. Never supply a secret. A saved personal Client ID
overrides `LARPSTATION_SPOTIFY_CLIENT_ID` at runtime, which in turn overrides
the build default. A shared login does not write the ID to a personal profile.
See [Spotify access tiers](https://developer.spotify.com/personal/documentation/web-api/concepts/access-tiers)
before distributing a build that uses a shared app.

The `launch` preview simulates a long wait with an available Steam window.
Use `control-controller` to inspect the Controller panel. Run
`python3 tests/game-session.py` to exercise the audio guard's mute and
restore commands with fake streams and process discovery.

The native login report records the first wallpaper presentation.
“Home accepted first direction” and “First Home scene prepared after
navigation” measure input and scene preparation. They exclude scanout.
For Steam launches, follow the serial through the command response, first
matching buffered surface, composition and DRM page flip. The flip event
measures when the compositor received confirmation. Check the separate
“Game keyboard focus assigned” result at launch and resume.

With debug logging enabled on native input, “Controller handoff” includes the time spent
waiting for held controls or a grab retry. “First controller press after
release” measures time until the next physical button or D-pad press.
This includes the player's reaction time. Confirm in the game that it
responds to that first press without a pointer click.
