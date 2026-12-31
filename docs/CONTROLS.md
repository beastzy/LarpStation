# Controls

| Keyboard | Controller | Action |
| --- | --- | --- |
| Arrow keys | D-pad | Navigate |
| Enter | A / Cross | Select |
| Esc | B / Circle | Back or close a panel |
| Tab / Shift+Tab | RB / LB | Cycle through Games, Apps, and Settings |
| Home or Super+Shift+Space | Tap Guide | Open or dismiss Control Center |
| Super+G | Hold Guide | Return Home |

From a carousel, press Up to reach the top bar. Use Left and Right to move
across it. Down returns to the active page.

| Shortcut | Action |
| --- | --- |
| L | Open the game or app library |
| F2 | Open Settings |
| F3 | Search games, apps, settings or captures |
| Menu or right-click | Show options for the selected tile |
| F7 | Save a screenshot to `state/screenshots/` |
| Print Screen | Open Create |
| Super+Enter | Open Foot |
| Ctrl+Alt+Delete or Super+Q | End the session |

With the default **Quick Capture** preset, tap Create, Share, or Capture to save a
screenshot. With Control Center open, tap it to open the Create menu.
Hold it for 700 ms to start recording, then hold it again to stop. These
gestures work on the dashboard and during gameplay. A short banner confirms
when a screenshot is saved, a recording starts, or the finished video is saved.
Print Screen opens the Create menu. On Cyclone 2 USB receivers the installer grants the active
local user access to the physical Share button. Reconnect the receiver if
you installed with it plugged in and a hold still produces a screenshot.
## Launch and return

Play shows the game's artwork. After five seconds, a status line distinguishes
waiting for Steam from waiting for a game window. When **Show Steam** appears,
press Options or F10 to bring an available Steam window forward without
launching the game again. Tap Guide or press Home to return to the artwork.
Back or Esc leaves the wait. Steam may finish starting a game it already
received. The cover stays up for 500 ms after a matching game surface appears.

In **Game Hub → When I Go Home**, choose the behavior for this game.
The setting applies the next time you leave the active game.

- **Park and mute** is the default. LarpStation pauses the game processes
  and mutes their audio. Some online sessions will disconnect.
- **Keep running and mute** hides the window and mutes its game audio while
  the processes continue. This can help online games stay connected. It uses
  more power, and the game can still advance or disconnect. Games that read
  controllers directly may see input when another game is active.

Choose Continue or the Switcher entry to return to the game. Muting requires
a working PulseAudio or PipeWire Pulse server with `pactl`.

## Libraries and Home favorites

Each carousel has up to eight tiles including its Library shortcut.
Games starts with Welcome Hub, followed by up to six games and Game Library.
The most recently opened game comes first after Welcome Hub. Apps shows
up to seven apps followed by App Library. Search and both libraries
include the full catalog.
Use Options → Pin to Home to keep up to five favorites per carousel.
Older pins that don't fit on Home stay in Library → Favorites. New pins
become available when the count drops below five.

Highlight a Library tile to see the installed and favorite counts and a
preview of up to three games or apps. Confirm opens the full Library.
Press Down to focus Open Library, then Right and Confirm to search that
catalog. Back returns focus to the carousel.

Inside either Library, use RB and LB or Tab and Shift+Tab to switch between
Installed and Favorites. Game Library also has a Collections tab. To browse
another collection, move Up from the first row to the sort button, then
Right to the collection name. Press Select to open the collection list.
Choose a name to jump straight to its games. Back keeps the current
collection and selection.
Move Up from the sort button to focus the tabs.

Square, X or F8 cycles the sort order. Press Left from the first column to reach the sort button beside the grid.
Both libraries offer alphabetical order in either direction and recently
opened items. Games also offers Most played using locally cached Steam
playtime. Games without known playtime sort after those with recorded hours.

Each tab remembers its selection for the session. Open a Settings category
with Enter, Cross/A, Right, or a click. Back returns to the category list.
Press Back again to return to the previous library or Home tile.

The Apps carousel uses the App Library's black wave wallpaper throughout.
The app name and actions follow the usual focus delay.

## Controllers and Network

Open **Control Center → Accessories** to see the controller connection and
battery status. Choose **Bluetooth Accessories** to reconnect a paired
controller. For a USB receiver, check its connection and wake the pad.
Back returns to Accessories. Guide takes you back to the interrupted game.

To check inputs, open **Settings → Controllers and Network → Test Controller
Buttons**. Press the D-pad, face buttons, Options, both shoulders and triggers, and click
both sticks. Green marks each tested input and the outline shows the last
press. This checks the 15 buttons mapped by Home. Guide and Capture keep
their usual functions. Press Back twice in succession or Esc once to exit.
The screen respects the Confirm and Back swap and combines inputs from
connected controllers.

Choose Wi-Fi to scan with NetworkManager. Select a network to join, then
confirm a saved or open connection or enter a personal Wi-Fi password
using the controller keyboard. On a physical keyboard, type the password
and press Enter. With a controller, select Connect on the bottom row.
Back cancels password entry. Leaving after submitting lets the connection
finish in the background. Select Refresh to scan again.

The list uses the first managed Wi-Fi adapter. LarpStation supports visible
open and WPA/WPA2/WPA3 Personal networks. New profiles are private to
the signed-in user and are saved by NetworkManager after activation.
Hidden networks, enterprise authentication and other network services
still need separate setup. LarpStation leaves the radio and system permissions
unchanged.

### Bluetooth Accessories

Open Settings → Controllers and Network → Bluetooth Accessories. Wake a
saved device and select it to reconnect. For a new device, put it in
pairing mode and choose **Find Nearby Accessories**. Select the accessory
as it appears during the ten-second scan. Confirm Pair and, if prompted,
check that the six digits match before selecting Matches. Back cancels
a code prompt. Use Options, F10 or the Forget button on a saved accessory
to review removal. Keep another input device available before confirming.

This uses the first powered BlueZ adapter for discovery. It leaves radio
power, global pairing settings and the default pairing agent alone.
Devices requiring you to type a legacy PIN into the computer still need
the system Bluetooth tools. Battery level appears when BlueZ reports it.

## Storage

Open Settings → System → Storage. Choose a Steam library for a list of
titles sorted by the installed sizes reported in Steam's manifests.
Back restores the previous row. Refresh takes another snapshot.

Drive totals include other files on the same filesystem. The individual
LarpStation rows show allocated file blocks, count hard links once and report
temporary replay segments separately from recordings. Steam totals can
include shared content and tools. These estimates do not predict how
much space deleting a file would free. The page has no delete actions.

## Game Hubs and collections

In Game Library, press Triangle, Y, F6, or C to open Collections. Back
returns to the same library position. Back from the library restores the
carousel tile or Welcome Hub card that opened it.

From a Steam game tile, press Down to focus Play, then Down again to scroll
to **Activities**. The title, Play controls and cards move together over the
game wallpaper. Use Left and Right to choose a card, then confirm to open it.
Up or Back returns to Play. You can also scroll with a mouse or trackpad,
click the Activities heading, or click a card. Reduced Motion skips the slide.

| Card | What it shows | Select to open |
| --- | --- | --- |
| Game Hub | Developer, playtime and last played date when available | Game actions and presets |
| Achievements | Pinned or locked goal, earned count and progress | Steam achievement list and pin controls |
| Official News | Latest developer announcement and date | The article or the game's news feed in Steam |
| Media Gallery | Capture count and latest screenshot | Screenshots and recordings for this game |

When you enter Activities, LarpStation requests public announcements from
Steam using the numeric game ID. The news request includes no Steam account ID
or credentials. Headlines are cached under `state/steam-news/` for an hour.
Offline, the last saved headline stays visible. Play history and achievement
data come from local Steam files. Captures come from LarpStation.

The Options menu also includes Game Hub and Collections. H opens the selected
Game Hub, and C opens collections from Games or Game Library.

Game Hubs offer Play or Continue, captures, Steam achievements, collection
membership, and a saved performance preset. Playtime comes from the most
recently signed-in Steam account's local registry when present.

Open **Game Hub → Steam Achievements**. Move up or down to read the selected
achievement's description and unlock date when available. Select a locked
achievement to pin it. Select it again to remove the pin, or select another
locked achievement to replace it. Each Steam account has one pin per game.
The achievements card on Welcome Hub still cycles through games.

The list uses Steam's local cache. Hidden details stay concealed until earned.
If player data is unavailable, launch the game in Steam and let it sync.
During play, LarpStation checks for changes to the running game's stats every
five seconds. Unlock notifications depend on when Steam writes those changes.
The first sync and account switches do not trigger unlock notifications.

Choose Add to Collection, then New Collection, to name a collection using the
controller keyboard. Choose Save to finish. Selecting an existing collection
adds or removes the current game. Back restores the previous tile and library
scroll position.

Low Latency requests VRR on a supporting display and permits direct scanout.
Compatibility uses fixed refresh and compositing. Display Settings restores
the output's saved VRR preference and normal scanout behavior. Presets apply
when the game receives focus and are restored when returning Home.

## Create and Media Gallery

Open Create with Print Screen or tap Share while Control Center is open. It provides
Take Screenshot, Start/Stop Recording, Enable/Disable Replay Buffer, Save
Recent Gameplay, Media Gallery and Share Shortcuts. Manual recording and
replay buffering share one encoder. Enabling one finishes the other.

Select **Share Shortcuts** and use Left or Right to choose a preset. Try
Share while the editor is open to see what it would do without capturing.
Select saves your choice and Back discards it.

| Preset | Tap | Hold for 700 ms | Double tap |
| --- | --- | --- | --- |
| Quick Capture | Screenshot, or Create in Control Center | Start or stop recording | Two single taps |
| Console | Open Create | Screenshot | Save Recent Gameplay |

Console waits 300 ms to distinguish a single tap from a double tap. If
replay is off, double tapping shows where to enable it for future clips.

Recordings and saved replays use 1920×1080 at 60 fps. They preserve the
display aspect ratio with letterboxing. The recorder samples changing frames
on the display timeline and reuses the last image when the screen is still.
Encoding runs on a worker. Low-refresh displays and games that render below
60 fps supply fewer unique frames. Screenshots keep the display's full resolution.

Replay buffering is opt-in and retains about 30 seconds, capped at
128 MiB plus the segment being written. Save Recent Gameplay includes the
frame at the press. The save may take another two seconds while the current
segment finishes. You can keep playing during the export.
The encoder uses the audio output selected when recording
starts. Restart recording after changing that output. FFmpeg uses H.264 when
libx264 is available and MPEG-4 video otherwise.

Captures stay in state/screenshots/ and state/recordings/, grouped by Steam
app ID or Desktop. G opens Media Gallery from Home. Select a screenshot for
a larger view, or a recording for fullscreen playback. In the Create menu’s
gallery, Left/Right browses captures and Select plays a video. Mouse clicks
on the left/right edges also browse.

### Favorites and Welcome wallpapers

In the full Media Gallery, use the shoulder buttons or Tab and Shift+Tab
to switch between All, Screenshots, Recordings and Favorites. Press the
left face button (Square or X on most pads) or F8 to add or remove the
highlighted item. A heart marks each favorite.

Select a screenshot, choose **Use on Welcome**, then check the full-screen
crop and choose **Apply**. Back cancels the preview. Reopen that screenshot
and choose **Reset background** to restore Midnight. Your screenshots stay
in place. The wallpaper uses the original file and falls back to Black Wave
if the file goes missing. Back from the screenshot returns to the same
capture, even when a new capture arrived during preview.

### Search

Press F3 or select the magnifying glass. Switch between Games, Apps,
Settings and Captures with the shoulder buttons or Tab and Shift+Tab.
Search Settings for a category, option or common term such as “wifi”,
“volume” or “wallpaper”. Selecting a result highlights the setting.
Press Select again to use it or Back to return to the results.

Search captures by game, filename or type. Words can appear in any order.
Back from a screenshot returns to the same search result. Search remembers
your query and the position in each tab for the session. Use Square, X, F8, Delete or Clear to start over.
Press Up from the top row of results to focus the search field. Select it
to open the on-screen keyboard, or click the field. Options or Menu also
opens it directly. Type with a physical keyboard at any time in Search.

| Controller | Keyboard | On-screen keyboard action |
| --- | --- | --- |
| D-pad and Cross/A | Arrows and Enter | Choose a key or suggestion |
| Triangle/Y | F6 or Space | Insert a space |
| Square/X | F8 or Backspace | Delete the character before the cursor |
| L1/R1 | Shift+Tab / Tab | Move the text cursor |
| L2 | Select ⇧ | Toggle uppercase |
| R3 | F10 | Cycle letters, symbols and accents |
| R2 or Options | Menu or select Done | Return to results |
| Circle/B | Esc | Return to the search field |

Select ••• for more symbols. Selecting a suggestion fills the field and
returns to results. Select a result separately to open it.

During playback, Cross/A toggles pause, Circle/B exits, and D-pad Left/Right
seeks. Returning Home pauses the player. Switcher resumes it.

## Screen and Video

Open Settings, then Display, then Screen and Video. Select a display and an
advertised resolution/refresh-rate combination. Keep Changes confirms the
mode. Back or 15 seconds without confirmation restores the previous mode.
Confirmed modes are saved per output, including disconnected monitors.
VRR is offered when the native DRM output reports support.

System and Control Center both offer Suspend. LarpStation applies the game’s Home setting
before requesting system sleep and restores its window and input when its
seat session becomes active again. Physical suspend/resume and USB/Bluetooth
controller wake depend on the machine and need an in-session check.
The current renderer outputs SDR. HDR output is still pending.

## Welcome Hub

Select the first Games tile or press W to see the preview. Press Down or
Select to enter Welcome Hub. Back from the cards restores the carousel.
The Hub remembers the last card during the session. Welcome and Gallery
hints follow keyboard or controller input. Sony and Nintendo controllers
use their own button labels. Other controllers use Xbox-style labels.
Swapping Confirm and Back also swaps the controller hints.

| Controller | Keyboard | Action |
| --- | --- | --- |
| D-pad Up | Up | Move up one row, then return to the carousel from the top row or toolbar |
| Triangle / Y | F6 | Focus the toolbar |
| Options or R3 | Menu or F10 | Start editing or save changes |
| Cross / A or Square / X in edit mode | Enter or F8 | Pick up or place a widget |
| D-pad | Arrows | Move the selection or the picked-up widget |
| L1 / R1 in edit mode | Shift+Tab / Tab | Shrink or enlarge a paired widget |
| Circle / B in edit mode | Esc | Discard the draft and restore focus |
| L3 | F9 | Enter Showcase |

The toolbar has Edit widgets, Layouts, Background and Customize Hub.
Choose Background and press Confirm to cycle through Midnight, Blue,
Ember and Black Wave. Gallery becomes available after you apply a screenshot.
Black Wave uses the same wallpaper as App Library. The selection is saved
immediately. Back returns to Welcome Hub.

In Layouts, preview Standard, Play, Media or Quiet with Left and Right,
then confirm or cancel. Quiet shows Recently Played, Steam Achievements
and Customize Hub. Switching away restores your prior widget visibility
unless you changed the visible widgets in Quiet. Each pair shares three
rows. Resizing one widget adjusts its partner. Game Library stays at the end of the full layout.

Showcase fades the widgets away and leaves the wallpaper and clock.
It starts manually by default. In Customize Hub, choose 1, 5 or 10
minutes to enable idle entry while inside Welcome. Recording and replay
buffering prevent entry. Press a navigation button or move the mouse
to return to the previous selection. Showcase does not lock the session.

To cycle favorite screenshots, open **Customize Hub → Showcase slideshow**
and select **Favorites**. This starts off. Only Showcase rotates photos,
roughly every five seconds. Recordings stay in the album. Reduced Motion
skips the crossfade. Waking restores your regular wallpaper and selection.

Recently Played uses the latest playtime entry from the local Steam account
and opens the Game Hub for an installed title. Steam Downloads shows pending
downloads and the progress reported by Steam's local manifests. Select the
card to manage downloads in Steam. Steam cards
refresh while Welcome Hub or a Game Hub is visible. Steam Achievements shows the
game name, unlocked achievements, and total achievements from the active Steam
account's local cache. A dash means Steam has not cached that count. Select the
card to cycle through the games in carousel order.
Media Gallery previews the latest screenshot from the gallery.

## Control Center customization

The default row follows the [PS5 control center](https://www.playstation.com/en-us/support/games/customize-ps5-control-center/).
From left to right it shows Home, Switcher, Notifications, Game Base, Music,
Sound, Mic, Accessories, Profile and Power. Existing custom layouts keep the
relative order of the remaining icons. Game Base replaces Create.

While playing a game, playing media or recording, press Up from the dock
to expand the live cards. Left and Right stop at the ends. Select the game
to return, music for playback controls or the recording to stop and save.
Back closes playback controls first. Down or Back from the row restores
the previous dock item.

The game card shows the current gameplay above the title. When focused,
it also shows your pinned achievement and its description.
It changes to **Goal achieved** once Steam reports the unlock. Select **Return
to game** or tap Guide to resume. Now Playing opens the same player as the Music button.

Tap Guide to reopen Control Center at the previous selection. Press Options
or the keyboard Menu key on the icon row to edit the dock. Home and Power
stay at the ends. Use Left or Right to move a control and Down to hide it.
Press Up to browse hidden controls and Select to restore one. Down returns
to the dock. Press Options to save from either row, or Select on the dock.
Back or closing the dock cancels unsaved changes.

- **Switcher** uses the artwork of the game or app you most recently opened
  or resumed in this session. The artwork is 50% larger than a standard
  symbol and grows another 25% on focus. Browsing the panel
  leaves the icon unchanged. Before the first launch or when artwork is
  unavailable, the standard Switcher symbol appears.
  The panel shows up to four open games and apps at a time. Browse with
  Left and Right, then press Select or click a cover to resume that window.
  Down moves to Resume. Move Right to Close, or use Options on a cover to
  focus Close directly. Select twice to confirm. Back cancels the action
  and returns to the covers. Switching away from a running game uses its
  When I Go Home setting. Running · Muted identifies a game left active.
  The header follows the selected game or app. Active games show their
  current frames inside the cards, with the game icon centered on the bottom edge.
  Games that pause rendering can hold their last frame. Parked games stay
  suspended and show their last attached frame when available. A cover
  appears when the compositor cannot read a frame.
- **Game Base** opens Steam Friends for friends and chat.
- **Sound** and **Mic** show the default device with a green dot. Use Left
  and Right to change the level, Select to set the default and Options to
  toggle mute. With a pointer, click the level bar or the minus and plus buttons.
  Speakers and headphones go up to 153% using either the volume keys or
  **Sound**. The white tick marks 100%. The amber section shows additional
  gain, which can distort louder audio. Each login starts at 100%.
  Microphone and individual app controls still stop at 100%.
- **Accessories** shows controller status. Open Bluetooth Accessories to
  search, pair or reconnect without leaving Control Center.
- **Power** presents Log Out, Shut Down, Suspend and Cancel in a row.
  Use Left or Right to choose, then Select to activate. Back also cancels.
- **Profile** opens your Steam profile or takes you to the Log Out action.
- **Notifications** keeps up to 20 recent entries in memory. Select a
  saved capture to view it in Media Gallery. Back returns to the same
  notification. Use Options on
  a notification to remove it. Do Not Disturb silences background alerts
  and hides their banners. You’ll still hear the sign-in sounds and see
  microphone and controller status, capture confirmations and volume changes.
- During a Steam game, Control Center can show cached achievement counts.
  Steam controls when these become available.

## Music in Control Center

**Control Center → Music** follows the active player. When another app plays
audio, the player shows its name, available track details and controls.
The accent comes from the app icon when possible. If the app has no media
controls, LarpStation can still adjust its individual audio stream through
PulseAudio or PipeWire's PulseAudio service. Use minus and plus for 5% steps
and the speaker button to mute or unmute that stream. The system volume
stays unchanged. An app that keeps a silent audio stream open may still
appear active.

Music opens on the Spotify playlist carousel. Use **Left** and **Right** to
browse four covers at a time. Saved playlists come first. A short library
gets extra recommendations, marked **Spotify picks** in the heading when
selected. The covers use bundled illustrations. The compact player below
shows the current track's artwork when available.

Press **Select** on a playlist to request playback in Control Center.
When the desktop client is closed, LarpStation asks it to start minimized.
Press **Down** for playback or app volume controls. Press **Up** from
the carousel or click its heading to reveal the Spotify actions.

LarpStation uses a connected Spotify library, then playlists shared by the
desktop client over MPRIS. If neither is available, it looks for saved
playlist names and URIs in the local Spotify desktop cache. This read-only
fallback works with a single cached profile. It skips ambiguous profiles
and entries with missing names. Cached titles may be out of date or
unavailable after a Spotify update. Open Spotify and let the library sync
if a playlist is missing. Web player sign-in alone does not expose playlists
to Control Center.

### Spotify playback

Select **Control Center → Music → Open Spotify** to open or focus the
Spotify desktop app. If it isn't installed, **Web player** opens Spotify in
your default browser. Use your existing session or sign in there if prompted.
No developer setup is required.

When the desktop player responds without a track, select **Play** if
available or choose a playlist. The panel follows the player's reported
playback state. An empty queue says nothing about your account login.
Browser controls depend on what the browser exposes.

### Connecting a personal library

If you already connected a library, choose **Your Library** to browse it.
If your installation includes a Spotify app ID, choose **Your Library →
Sign in with Spotify** and approve access in your browser. You can always
choose **Open Spotify** or **Web player** instead.

To use your own Spotify app for playlist browsing inside Control Center,
follow these steps.

1. Open **Music → Advanced → Developer dashboard** or visit the
   [Spotify dashboard](https://developer.spotify.com/dashboard) in a browser.
   Create a personal Web API app for your account. Spotify requires Premium
   for the [personal app owner](https://developer.spotify.com/personal/documentation/web-api/concepts/access-tiers).
2. Register the exact redirect URI `http://127.0.0.1:43821/callback`.
   Return to Music with Guide and enter your 32-character public Client ID
   using the D-pad keypad or a physical keyboard. Never enter a client secret.
3. Select **Sign in with Spotify**. Approve playlist access and playback
   control in the browser on this computer. Spotify handles your password.
   Music reopens after approval. To change the ID later, sign out and open **Advanced**.
4. Move Up or Down through playlists. Left and Right turn pages. Select a
   playlist to see its tracks, then choose a track or move Up to **Play all**.
   Back restores your previous selection. Above the playlist list, choose
   **Refresh** or move Right to **Sign out**.

To remove a personal override, sign out of the library, choose **Advanced**,
then move Up to **Use default**. This restores the installation’s default
connection. It leaves your Spotify desktop and browser sessions alone.

Spotify controls which playlists and tracks your app may read. Playback via
the Web API requires [Spotify Premium and an active device](https://developer.spotify.com/personal/documentation/web-api/tutorials/control-playback).
Start or pause a song in Spotify on that account first. Connecting your
library does not sign the Spotify desktop app in. The transport and cover
art below reflect local desktop playback.

Your public Client ID is saved in `$XDG_CONFIG_HOME/larpstation/spotify-client-id`
(usually under `~/.config`). You can also supply `LARPSTATION_SPOTIFY_CLIENT_ID`
when no saved ID exists. LarpStation uses [authorization code with PKCE](https://developer.spotify.com/personal/documentation/web-api/concepts/authorization-code-pkce-flow).
It keeps the access token in memory and saves the refresh token through
`secret-tool` when an unlocked Secret Service keyring is available. Otherwise
the login lasts for this session. Sign out removes the saved login for this
app. Use [Spotify account apps](https://www.spotify.com/account/apps/) to
revoke authorization at Spotify.

### Desktop playback

| Input | Action |
| --- | --- |
| Left or Right on the carousel | Browse playlists |
| Select | Activate the focused playlist or control |
| Up from the carousel | Show Spotify actions |
| Left or Right on the top row | Switch between the two actions |
| Down from the top row | Return to the selected playlist |
| Down from the carousel | Focus playback or app volume controls when available |
| Left or Right on playback | Move between shuffle, previous, play/pause, next and repeat |
| Down from playback | Focus the timeline when seeking is supported |
| Left or Right on the timeline | Seek 10 seconds backward or forward |
| Select on the timeline | Return to playback controls |
| Up from playback or the timeline | Return to the selected playlist |
| Back | Return to the dock or the Now Playing card |

The panel skips unavailable controls. Repeat cycles through off, all and one.
Click the timeline to jump to a position. Other media players use playerctl for previous,
play/pause and next.

Home and game theme music fade out during detected playback. Game audio and system
effects keep their own levels. The player reads metadata from the session
media interface. It loads local covers or requests a Spotify image by ID from
`i.scdn.co` while Control Center is open. Covers stay in memory. If no cover is available,
the player shows the Spotify logo or a colored audio icon.

## Sound and app notifications

Settings → Sound → Output Device or Microphone lists devices with their
current levels or mute status. Select a device to set the system default
using pactl. Select Refresh after plugging in a new headset. Apps with
their own routing may keep using the previous device. Choosing a microphone
leaves it muted if it was already muted.

Settings → Sound provides independent Home Music and Sound Effects levels.
Use Left and Right to change them in five-percent steps. Opening Control
Center lowers Home music temporarily. These controls leave game audio and
the system mixer unchanged.

Sound Effects controls recorded navigation, selection, Back, text input,
options, dialog, Control Center, screenshot and sign-in sounds. Set it to
zero to keep music without interface sounds. Play and resume use the same
confirmation as other selections.

The desktop keyboards in Search, collection names, Spotify setup, Wi-Fi
and updates distinguish moving between keys, typing and deleting.
SDDM keeps its existing typing sound.
Physical password entry stays silent, including spaces. See the
[interface sound checks](SOUND-CHECKS.md) for recording comparisons.

Settings → Sound → Interface Sounds starts on PS5. Use Left or Right to
preview and save the PS1, PS2, PS3 or PS4 navigation set. The choice changes
movement, selection and Back on the desktop. The shared SDDM screen keeps
the default set.

Steam notifications use the regular trophy sound for a new unlock and
the Platinum sound for reaching 100% with an unchanged achievement total.
The first scan after an account change sets a baseline silently. Do Not
Disturb suppresses trophy sounds and banners.

For your own recordings, see [sound files and fallbacks](SOUND-CHECKS.md#local-recordings).
Sign back in to load new effect files.

Settings → Sound → Game Theme Music controls carousel previews, crossfades
and cache size. Choose Online Sources → New games only for one automatic
lookup per Steam AppID, or Search on focus to wait until a game is highlighted.
Select Rescan Music to retry missing themes manually.
Open a game's Options → Change Theme Music to select a
local track, switch to Home music or restore automatic matching.
See [Game theme music](GAME-THEMES.md) for supported sources and setup.

Settings → Notifications → App Alerts is off by default. Enable it and log
back in to let native LarpStation handle basic Linux desktop notifications when
no other notification service owns the session bus name. Nested mode never
claims it. The banner shows the app and summary for about 3.6 seconds.
While Red or the built-in capture player has focus, desktop alerts go
directly to Notifications without a banner or sound.
Summaries can contain sensitive information. Message bodies, app-specific
actions and custom expiration times are not supported.
