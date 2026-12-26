# Comparing the console layouts

This pass targets the two-tab Home design, with Welcome first. The baseline is the December 15 study, including the supplied Welcome, Astro and Spider-Man images. The recordings span different firmware versions. The measurements below describe visible edges at 1920 × 1080 unless stated otherwise. They are approximate. Video samples can establish positions and order, but they cannot establish the exact easing curve between frames.

## Screen coverage

Each name in the first column works with `--render-home`. A preview uses the local catalogue. Empty collections, missing display hardware and disconnected controllers produce different content from a populated session.

| Preview | Reference | Layout check and remaining differences |
| --- | --- | --- |
| welcome | [Startup](https://www.youtube.com/watch?v=k_6M31kHTzk&t=10s) | Standalone Welcome screen. SDDM has its own shortened intro and profile picker. |
| games | Supplied Astro screenshot | The first selection starts at 172,126. Both tile sizes are enlarged by 15% to 193.2 and 121.9 px. The next tile starts at 381.2,126. Play starts at 172,835 and shares a bottom edge with Steam achievement progress. |
| header | Supplied Spider-Man screenshot and [profile focus](https://www.youtube.com/watch?v=baCpOEqBMSA&t=120s) | The selected game stays visible. Search, Settings and Profile have captions and centered pointer targets. |
| apps | [Apps](https://www.youtube.com/watch?v=baCpOEqBMSA&t=200s) | Shares the Home rail. Local desktop files supply names, icons and actions. |
| welcome-hub | Supplied Welcome screenshot | Columns start at 180, 716 and 1252. Cards are 504 wide, with a partial fourth column at 1782. Steam and local devices supply content. |
| welcome-open | [Welcome Hub](https://www.playstation.com/en-us/support/account/welcome-hub/) | Raised cards, context header, utilities and footer. The local widgets differ from account services. |
| welcome-edit | [Widget customization](https://www.playstation.com/en-us/support/account/welcome-hub/) | The selected widget keeps its location and the footer changes to editing controls. Exact editor frames unavailable. |
| showcase | [Showcase](https://www.youtube.com/watch?v=zIocbQh4fk4) | Clock and wallpaper remain after the widgets leave. |
| library | [Game Library](https://www.youtube.com/watch?v=baCpOEqBMSA&t=351s) | Five columns, left sort control, 304 square cells, 326 pitch. The first cell begins at 174,280 with a 4 px art inset. The selected title and Steam badge sit on the cover. |
| library-tile, app-library-tile | Home library shortcuts | The icon keeps the grey Hub gradient. After focus settles, the wallpaper fades to the same black wave visible inside the library. Installed and favorite counts sit above Open Library and Search, with up to three local covers or app icons on the right. |
| app-library | [All apps](https://www.youtube.com/watch?v=baCpOEqBMSA&t=200s) | Shared black wave background, with a grey gradient behind local icons. This deliberately keeps the two libraries consistent. |
| collections | Game Library | The same background and list focus style. Local collection management has no directly matched frame. |
| settings | [Screen and Video](https://www.youtube.com/watch?v=baCpOEqBMSA&t=150s) | The [Settings directory](https://www.tomsguide.com/how-to/how-to-change-your-psn-name) uses a centered list of eight local categories and a white focus outline. Category details replace the directory and share its row positions, label alignment and focus outline. |
| sound | Settings | Two local sliders use the same thin outline, dividers and help area. No separate sound frame in the study. |
| displays | Screen and Video | Local connectors, resolution and refresh settings. Preview uses an empty connector list. |
| search | [Search](https://www.youtube.com/watch?v=baCpOEqBMSA&t=361s) | Three text tabs, full-width field and four square result columns. Keyboard input occupies the voice shortcut position. |
| keyboard | [PS5 Search keyboard](https://medium.com/road-to-nextgen-gaming/ps5-user-interface-screenshots-551db45aff5d) | The English keyboard sits below the field and shifts results down by 441 px. Suggestions come from the local catalog. |
| hub | Game page and [trophy guide](https://www.playstation.com/en-au/support/games/how-to-earn-trophies-on-playstation--consoles/) | Full game artwork with a list of local actions and Steam data. Open from Options or the Game Hub card under Play. |
| play, activities | Game Home | Down from Play scrolls the entire page by 714 of 1800 design units in 460 ms. The wallpaper stays fixed. The four cards share a single cached layer. |
| control | [Control Center](https://www.playstation.com/en-us/support/games/customize-ps5-control-center/) | Bottom icon row with inverted selection. Cards appear only when local sources are available. |
| control-live | [Activity cards](https://www.youtube.com/watch?v=7TBPrYJDoDE&t=208s) | Cards expand upward over 220 ms. First column at x 84. Focused size 446 × 535, peers 365 × 405. Baseline near 907. |
| create | [Create](https://www.youtube.com/watch?v=7TBPrYJDoDE&t=486s) | One strip with the last capture on the left, capture controls centered and replay settings on the right. |
| gallery | [Media Gallery](https://www.playstation.com/en-gb/support/games/ps5-media-gallery-view-screenshots/) | Three 16∶9 thumbnails across, selected caption overlaid, tabs for local media types. No console sharing or multi-select controls. |

## Home entrance

The [recording](https://www.youtube.com/watch?v=k_6M31kHTzk&t=20s) shows a different catalogue. WC retains the longer beta entrance from before the layout comparison. Times below are relative to the compositor starting the post-login reveal.

| Elapsed time | Visible cue |
| --- | --- |
| 0 ms | Welcome wallpaper |
| 70 ms | Home sound and first tile enter together, with a 75 ms stagger between tiles |
| 1230 ms | Selected tile starts to expand |
| 1370 ms | Controller and microphone chips fade in together with one sound when device status is available |
| 1590 ms | Header fade begins |
| 1770 ms | Horizontal travel ends |
| 2730 ms | Focus expansion and header fade finish. If discovery is still pending, show the status chips now |
| 2980 ms | Welcome cards or game details start to fade in |
| 3560 ms | Home reveal finishes |

The audio cues follow these visual landmarks. Their timing is an estimate
from the earlier frame study. The existing menu music dips by up to 2.5 dB
under the cues and returns to its saved level 2.4 seconds after the row
starts. Early input cancels any pending entrance sounds.

The separate browse delay remains 250 ms. SDDM targets 295 px for the chosen portrait and 216 px for its neighbors at 1080p. Password entry retains the compact profile.

## Repeat the review

From a built checkout, render a static screen with the desired preview name.

```sh
CONSOLE_DE_WAYLAND_ROOT="$PWD" rust/target/release/ps5-wc --render-home rust/target/library.png library
```

To inspect all 215 Home entrance frames at 60 Hz, use the offscreen GLES test. It writes 960 × 540 PNG files only when the destination variable is set. Use an empty output directory and review local names and artwork before sharing.

```sh
mkdir -p rust/target/entrance
PS5_WC_FRAME_DIR="$PWD/rust/target/entrance" CONSOLE_DE_WAYLAND_ROOT="$PWD" \
LIBGL_ALWAYS_SOFTWARE=1 cargo test --release --manifest-path rust/Cargo.toml \
  -p anvil --locked --lib greeter_entrance_frames -- --ignored
```

The frame test checks for transparent gaps and black frames. Separate tests check the offscreen start, stagger, travel and focus expansion and motion at 60, 90, 120, 144, 165 and 240 Hz. These are synthetic timestamps. A live sign-in, hardware scanout and input-to-display latency require a separate device test. The study does not include a continuous pixel reference for every screen, dialog or transition.
