# LarpStation Setup

[**Download the beta AppImage**](https://github.com/beastzy/LarpStation/releases/download/installer-v0.1.0-beta.1/LarpStation-Installer-x86_64.AppImage) · [SHA-256 checksum](https://github.com/beastzy/LarpStation/releases/download/installer-v0.1.0-beta.1/LarpStation-Installer-x86_64.AppImage.sha256)

Open `LarpStation-Installer-x86_64.AppImage` from your Linux desktop as a regular user. If needed, enable **Allow executing file as program** in the file’s properties.

The Rust wizard starts with a controller welcome screen. A keyboard and mouse also work. To experience the complete first-run flow without installing software or opening accounts, use `--preview`. Preview simulates a new machine even on a PC that already runs LarpStation.

| Action | Keyboard | Controller |
| --- | --- | --- |
| Move | Arrow keys | D-pad or left stick up/down |
| Select | Enter or Space | Cross / A |
| Go back | Escape | Circle / B |
| Toggle installation log | L or F2 | Triangle / Y |
| Scroll log | Arrows, Page Up, Page Down | D-pad or shoulder buttons |
| Follow newest output | End | Scroll to the bottom |
| Toggle sound | M | Square / X |
| Toggle full screen | F11 | |

The log shows commands, package output and errors. It keeps the last 1,500 display lines in memory. Closing the log leaves the installation running. The percentage estimates progress across installation steps.

## Choices

- **Release** — Choose Beta for Larp-In and newer display libraries. Main builds from source and needs a compatible version of libdisplay-info. If setup detects an existing session, it preserves the registered checkout. Use **Settings → System → Updates** to update that installation.
- **Profile** — Keep your Linux avatar or choose a LarpStation badge when no photo exists. On supported GNOME and KDE desktops, **Add a Linux user** opens the system account settings. To install another user’s apps, sign in as that user and start setup there.
- **Login screen** — Adding Larp-In keeps the distribution’s login screen selected. Choose **Use Larp-In** from Updates to switch later.
- **Apps** — Steam, Spotify and Red (YouTube TV client) are optional. Missing apps install from Flathub for the current user. Existing installations are detected and kept. Each selected app offers a separate sign-in step that you can skip. Sign in inside the app, then return to setup. The wizard does not verify account status.
- **Review** — Select **Install LarpStation** or **Apply choices** after reviewing the plan. A graphical password prompt may appear when sudo needs administrator approval. The system account settings and individual apps handle their own authentication.
- **Finish** — Sign out and choose **LarpStation** in the session picker. A new installation lives in `~/.local/share/larpstation/beta` or `~/.local/share/larpstation/main`. Keep that folder for the launcher and branch updates.

## Requirements

The installer targets x86-64 Linux with glibc 2.34 or newer, X11 or Wayland, Python 3.9+ and sudo. Package installation requires internet access. See the [distribution requirements](../docs/INSTALLATION.md) for the desktop, controller and optional Qt 6 login screen.

The AppImage includes both release snapshots without the tour videos. Beta checks its included compositor executable against the host libraries and checkout revision. When the binary is incompatible, the desktop installer builds locally. This can take several minutes and needs additional free space. The installer uses a graphical environment for password entry.

If FUSE mounting is unavailable, use the runtime’s temporary extraction mode.

```sh
./LarpStation-Installer-x86_64.AppImage --appimage-extract-and-run
```

Append `--preview`, `--windowed`, `--mute` or `--reduced-motion` to adjust startup. To remove the desktop, run `./uninstall.sh` from the installed checkout. Separately installed apps remain available.

## Build and verify

Run from a beta checkout with local Git references for `origin/main` and `origin/beta`. Use the same Rust toolchain and native dependencies as the desktop, plus Bash, GNU make, a C compiler, binutils, curl, xz, tar, librsvg tools, SDL2 development files, Wayland and X11 development files, and Noto Sans Light, Regular, Medium and Noto Sans Mono Regular. Set `NOTO_DIR` and `NOTO_LICENSE` if your distribution places them outside the default paths in the script.

```sh
./installer/build-appimage.sh
(cd dist && sha256sum -c LarpStation-Installer-x86_64.AppImage.sha256)
cargo test --manifest-path installer/Cargo.toml --locked --release
./tests/appimage-sandbox.sh
```

The build downloads checksum-pinned tools and development files to `target/setup/tools` and uses the local project assets. A checksum mismatch stops the build. The test uses Bubblewrap with the network disabled, real local Git checkouts and simulated package installation. It requires a compatible beta binary for the host. The resulting executable and checksum are in `dist/`.

LarpStation is independent of Sony. Steam, Spotify and Red retain their own branding. The app icons come from the corresponding Linux installations. See the [project audio credits](../assets/sfx/CREDITS.md) for the existing sound assets.
