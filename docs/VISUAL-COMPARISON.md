# Comparing the console layouts

This pass targets the two-tab Home design, with Welcome first. The baseline is the December 15 study, including the supplied Welcome, Astro and Spider-Man images. The recordings span different firmware versions. The measurements below describe visible edges at 1920 × 1080 unless stated otherwise. They are approximate. Video samples can establish positions and order, but they cannot establish the exact easing curve between frames.

## Screen coverage

Each name in the first column works with `--render-home`. A preview uses the local catalogue. Empty collections, missing display hardware and disconnected controllers produce different content from a populated session.

| Preview | Reference | Layout check and remaining differences |
| --- | --- | --- |
| welcome | [Startup](https://www.youtube.com/watch?v=k_6M31kHTzk&t=10s) | Standalone Welcome screen. SDDM has its own shortened intro and profile picker. |
| games | Supplied Astro screenshot | Selected art starts at 172,126 and measures 168 square. The neighbor starts at 356,126. Play starts at 172,835 and shares a bottom edge with Steam achievement progress. |
| header | Supplied Spider-Man screenshot and [profile focus](https://www.youtube.com/watch?v=baCpOEqBMSA&t=120s) | The selected game stays visible. Search, Settings and Profile have captions and centered pointer targets. |
| apps | [Apps](https://www.youtube.com/watch?v=baCpOEqBMSA&t=200s) | Shares the Home rail. Local desktop files supply names, icons and actions. |
| welcome-hub | Supplied Welcome screenshot | Columns start at 180, 716 and 1252. Cards are 504 wide, with a partial fourth column at 1782. Steam and local devices supply content. |
| welcome-open | [Welcome Hub](https://www.playstation.com/en-us/support/account/welcome-hub/) | Raised cards, context header, utilities and footer. The local widgets differ from account services. |
| welcome-edit | [Widget customization](https://www.playstation.com/en-us/support/account/welcome-hub/) | The selected widget keeps its location and the footer changes to editing controls. Exact editor frames unavailable. |
| showcase | [Showcase](https://www.youtube.com/watch?v=zIocbQh4fk4) | Clock and wallpaper remain after the widgets leave. |
| library | [Game Library](https://www.youtube.com/watch?v=baCpOEqBMSA&t=351s) | Five columns, left sort control, 304 square cells, 326 pitch. The first cell begins at 174,280 with a 4 px art inset. The selected title and Steam badge sit on the cover. |
| app-library | [All apps](https://www.youtube.com/watch?v=baCpOEqBMSA&t=200s) | Shared black wave background, with a grey gradient behind local icons. This deliberately keeps the two libraries consistent. |
| collections | Game Library | The same background and list focus style. Local collection management has no directly matched frame. |
| settings | [Screen and Video](https://www.youtube.com/watch?v=baCpOEqBMSA&t=150s) | Left focus begins at 169,185 and measures 407 × 108. Right rows repeat every 99 px. |
| sound | Settings | Two local sliders use the same thin outline, dividers and help area. No separate sound frame in the study. |
| displays | Screen and Video | Local connectors, resolution and refresh settings. Preview uses an empty connector list. |
| search | [Search](https://www.youtube.com/watch?v=baCpOEqBMSA&t=361s) | Three text tabs, full-width field and four square result columns. Keyboard input occupies the voice shortcut position. |
| hub | Game page and [trophy guide](https://www.playstation.com/en-au/support/games/how-to-earn-trophies-on-playstation--consoles/) | Full game artwork with a list of local actions and Steam data. Open explicitly from Options. No extra menu below Play. |
| control | [Control Center](https://www.playstation.com/en-us/support/games/customize-ps5-control-center/) | Bottom icon row with inverted selection. Cards appear only when local sources are available. |
| control-live | [Activity cards](https://www.youtube.com/watch?v=7TBPrYJDoDE&t=208s) | Cards expand upward over 220 ms. First column at x 84. Focused size 446 × 535, peers 365 × 405. Baseline near 907. |
| create | [Create](https://www.youtube.com/watch?v=7TBPrYJDoDE&t=486s) | One strip with the last capture on the left, capture controls centered and replay settings on the right. |
| gallery | [Media Gallery](https://www.playstation.com/en-gb/support/games/ps5-media-gallery-view-screenshots/) | Three 16∶9 thumbnails across, selected caption overlaid, tabs for local media types. No console sharing or multi-select controls. |

## Home entrance

The [recording](https://www.youtube.com/watch?v=k_6M31kHTzk&t=20s) shows a different catalogue. The comparison tracks the selected cover in an 873 × 491 player, using the first visible tile as the time origin. WC applies that path to Welcome. The recording includes a preceding store tile. WC starts with Welcome instead.

| Elapsed ms | Reference left / width | WC left / width, rounded |
| --- | --- | --- |
| 300 | 168 / 44 | 168 / 44 |
| 600 | 117 / 48 | 117 / 48 |
| 900 | 104 / 58 | 104 / 58 |
| 1033 | 89 / 72 | 89 / 72 |
| 1367 | 79 / 78 | 78 / 76 |

The header starts fading in at 880 ms. Peripheral notices start at 1367 ms when enabled. Content fades in from 1500 to 1800 ms. The separate browse delay remains 250 ms. The greeter path shows the wallpaper for 70 ms before starting this sequence. SDDM targets 295 px for the chosen portrait and 216 px for its neighbors at 1080p. Password entry retains the compact profile.

## Repeat the review

From a built checkout, render a static screen with the desired preview name.

```sh
CONSOLE_DE_WAYLAND_ROOT="$PWD" rust/target/release/ps5-wc --render-home rust/target/library.png library
```

To inspect all 113 Home entrance frames at 60 Hz, use the offscreen GLES test. It writes 960 × 540 PNG files only when the destination variable is set. Use an empty output directory and review local names and artwork before sharing.

```sh
mkdir -p rust/target/entrance
PS5_WC_FRAME_DIR="$PWD/rust/target/entrance" CONSOLE_DE_WAYLAND_ROOT="$PWD" \
LIBGL_ALWAYS_SOFTWARE=1 cargo test --release --manifest-path rust/Cargo.toml \
  -p anvil --locked --lib greeter_entrance_frames -- --ignored
```

The frame test checks for transparent gaps and black frames. Separate tests check cover positions at the five timestamps and motion at 60, 90, 120, 144, 165 and 240 Hz. These are synthetic timestamps. A live sign-in, hardware scanout and input-to-display latency require a separate device test. The study does not include a continuous pixel reference for every screen, dialog or transition.
