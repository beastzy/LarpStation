# Interface sound checks

The original desktop sound check covered 12 recorded effects. Eight have close waveform
matches in an [independent PS5 recording collection](https://archive.org/details/ps5_sound_collection)
linked by the [PS Sounds Archive](https://github.com/HoshinoLunaDev/PS-Sounds-Archive).
These are community recordings. Sony has not certified the comparisons.

| LarpStation event | Closest reference in the collection | Correlation |
| --- | --- | ---: |
| Navigation | Navigation | 0.971 |
| Select | Navigation Enter | 0.890 |
| Back | Navigation Back | 0.821 |
| Dialog opens | Prompt | 0.957 |
| Control Center opens | Control Center On | 0.703 |
| Control Center closes | Control Center Off | 0.828 |
| Home entrance | Login | 0.782 |
| Device status | Major Notification | 0.854 |

The device sound matches the notification sample. This comparison cannot
establish which PS5 events trigger it. The desktop uses separate opening
and closing effects for Control Center. The file named
`PS5_Control_Center.mp3` matches General Notification most closely (0.720)
and now plays for ordinary desktop alerts.

The [PS5 system effects catalogue](https://downloads.khinsider.com/game-soundtracks/album/playstation-5-system-software-sounds-effects-ps5-gamerip-2020)
also lists text entry, taking a screenshot, opening Options and closing
Options. The independent collection did not contain isolated recordings
of those four events. Their waveform matches remain unverified.

## How to interpret the numbers

Each pair was decoded to mono at 16 kHz and normalized by its total signal
energy. The table shows the largest absolute cross-correlation over time
offsets. A value of 1 means the same waveform after aligning, allowing
for gain and polarity. The scores are not probabilities. This comparison
does not measure console volume, timing relative to visuals, or differences
between firmware versions.

A separate check recorded all 12 events from the compositor using SDL's
disk driver at 44.1 kHz. Each event correlated above 0.998 with its own
local source over the playback window. Navigation and typing use short
tapered windows of 140 ms and 56 ms respectively. This check covers the
mixer output before hardware processing. It excludes music, the greeter
intro, and optional user-supplied effects.

## Additional recordings

The [recording credits](../assets/sfx/CREDITS.md) list the prompt responses,
two trophy sounds, four classic navigation sets and four panel and keyboard
recordings. The PS5 profile is the
default. Classic profiles affect only navigation, selection and Back.
The SDL disk tests cover all 33 bundled effects, test muting, check each
effect for clipping in isolation, and separately check the Home entrance mix.
A matching waveform cannot establish that every event on a console uses the
same recording, volume or timing.

## Local recordings

Use the installed checkout's `state/sfx/` directory. Local effects are
mono or stereo WAV files of up to ten seconds at 8–192 kHz. LarpStation
loads them on its audio worker when the session starts.

| Event | Optional filenames | Default |
| --- | --- | --- |
| Desktop alerts and trophies | `notification.wav`, `achievement.wav`, `platinum.wav` | Recorded alert and trophy cues |
| Actionable alert | `interactive.wav` | Major notification |
| Page and panel changes | `change-space.wav`, `change-panel.wav`, `change-panel-2.wav` | Change Panel on entry or tab change, Change Panel 2 on return |
| Adjustments | `slider.wav`, `switch-on.wav`, `switch-off.wav`, `checkbox-on.wav`, `checkbox-off.wav` | Keyboard Move for sliders, the two panel sounds for on and off |
| Keyboard | `keyboard-open.wav`, `keyboard-move.wav`, `backspace.wav` | Dialog, Keyboard Move, Backspace |
| Errors | `error-dialog.wav`, `error-toast.wav`, `text-error.wav` | `error.wav` or general notification |
| Logout | `logout.wav` | Select |
| Resume and recording | `wake.wav`, `record-start.wav`, `record-saved.wav` | Silent |

### SDDM music

By default the greeter and Home share the existing Home music. The greeter
passes the playback position to the compositor. To opt into separate login
music, place a seekable stereo FLAC recording at `state/sfx/login.flac`
(44.1 kHz, at least one second). Reinstall the theme with
`./install.sh --sddm-theme-only` from the installed checkout. The installer
makes a **system-wide, readable copy** for SDDM. Only use audio you want
available to everyone on the computer. Keep the local file in place so
Home can crossfade from the same playback position over one second.

To return to the default, remove the local file and reinstall the theme.
The original Home music also remains the fallback for a missing or
unsupported login file.
