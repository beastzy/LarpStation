# Interface sound checks

The default desktop plays 12 recorded effects. Eight have close waveform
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
and closing effects for Control Center. The unused file named
`PS5_Control_Center.mp3` most closely resembles a general notification.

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
