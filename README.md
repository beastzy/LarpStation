<p align="center">
  <img src="docs/media/larpstation.png" width="100%" alt="LarpStation — A Wayland desktop for Linux">
</p>

<p align="center">
  <a href="#install"><strong>Install</strong></a> &nbsp; · &nbsp;
  <a href="#tour">Watch the tour</a> &nbsp; · &nbsp;
  <a href="docs/CONTROLS.md">Controls</a> &nbsp; · &nbsp;
  <a href="docs/TROUBLESHOOTING.md">Troubleshooting</a> &nbsp; · &nbsp;
  <a href="https://github.com/beastzy/LarpStation/tree/main">Main branch</a>
</p>

**LarpStation** is a controller-first Wayland desktop for Linux. Launch a Steam game, bring up Control Center, save a replay, and switch back to your apps without leaving the couch. The shell, window manager, and input handling run together in one Rust compositor built on Smithay.

**Beta** includes the optional Larp-In login screen, controller setup, Wi-Fi, Bluetooth, game theme music, and a customizable Welcome Hub. [See the beta controls](docs/CONTROLS.md).

## Tour

<p align="center">
  <a href="https://raw.githubusercontent.com/beastzy/LarpStation/beta/docs/media/larpstation-tour.mp4">
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcset="https://raw.githubusercontent.com/beastzy/LarpStation/beta/docs/media/welcome.png">
      <source type="image/webp" srcset="https://raw.githubusercontent.com/beastzy/LarpStation/beta/docs/media/larpstation-tour.webp">
      <img src="docs/media/larpstation-tour.gif" width="100%" alt="LarpStation tour from the Welcome Hub through Games, Control Center, Create, both libraries, Search and Settings">
    </picture>
  </a>
</p>

<p align="center">
  <a href="https://raw.githubusercontent.com/beastzy/LarpStation/beta/docs/media/larpstation-tour.mp4"><strong>Watch with sound · 1080p60</strong></a> &nbsp; · &nbsp;
  <a href="https://raw.githubusercontent.com/beastzy/LarpStation/beta/docs/media/larpstation-tour.gif">Open the HD GIF</a> &nbsp; · &nbsp;
  <a href="#screenshots">Screenshots</a>
</p>

Follow a 62-second tour from the Welcome Hub to a game’s options, Control Center, and both libraries. Then search for Steam with the on-screen keyboard, test the controller, and return Home. Captured on [LarpStation beta](https://github.com/beastzy/LarpStation/tree/beta) with sample activity.

## Install

[**Download the beta AppImage for x86-64 Linux**](https://github.com/beastzy/LarpStation/releases/download/installer-v0.1.0-beta.1/LarpStation-Installer-x86_64.AppImage) · [SHA-256 checksum](https://github.com/beastzy/LarpStation/releases/download/installer-v0.1.0-beta.1/LarpStation-Installer-x86_64.AppImage.sha256)

The [graphical installer](installer/README.md) supports keyboard, mouse and controller navigation on x86-64 Linux. It offers a preview mode, a live installation log and optional setup for Larp-In, Steam, Spotify and Red.

### Terminal installation

Clone the beta branch as the user who will run the desktop.

```sh
git clone --branch beta https://github.com/beastzy/LarpStation.git LarpStation-beta
cd LarpStation-beta
./install.sh
```

The installer checks for Steam, Spotify and SDDM. **Larp-In** is a separate SDDM login screen that preserves your original login theme. You can accept each offer separately. It also includes the **Bibata Material Noir Light** cursor at size 24.

To add missing components later, open **Settings → System → Updates**. Confirm **Use Larp-In** to switch login screens at the next boot. Choose **LarpStation** in your session picker to start the desktop. See the [installation guide](docs/INSTALLATION.md) for package sources and login options.

| From the checkout | Command |
| --- | --- |
| Preview the installation | `./install.sh --dry-run` |
| Include missing apps and Larp-In | `./install.sh --with-apps --sddm-theme` |
| Keep your existing apps and login theme | `./install.sh --no-apps --no-sddm-theme` |
| Preview inside your desktop | `./start --nested` |
| Start from a Linux TTY | `./start --tty` |
| Preview removal | `./uninstall.sh --dry-run` |
| Remove the installed session | `./uninstall.sh` |

**Already installed as PS5-WC?** Update from **Settings → System → Updates**. Keep your checkout in its current directory so the launcher, captures, and settings stay together. [Installation and upgrade guide](docs/INSTALLATION.md)

## Screenshots

| Welcome Hub | Games |
| --- | --- |
| ![Welcome Hub with Steam downloads, achievements and controller status](docs/media/welcome.png) | ![Hollow Knight Silksong selected with achievement progress](docs/media/games.png) |
| **Control Center** | **Create** |
| ![Control Center over the Games carousel](docs/media/control-center.png) | ![Create menu with screenshot and recording controls](docs/media/create.png) |
| **Game Library** | **App Library** |
| ![Installed games in the Game Library](docs/media/game-library.png) | ![Installed apps in the App Library](docs/media/app-library.png) |

<details>
<summary><strong>Apps, Search, Settings and controller testing</strong></summary>

| Apps | Search |
| --- | --- |
| ![Apps carousel with Spotify selected](docs/media/apps.png) | ![Search with the on-screen keyboard](docs/media/keyboard.png) |
| **Settings** | **Controller test** |
| ![Settings categories](docs/media/settings.png) | ![Controller test showing seven detected buttons](docs/media/controller.png) |

</details>

### Sign in with a controller

The optional SDDM theme includes a profile picker and an on-screen keyboard. The theme applies to everyone using this machine’s SDDM login screen.

![LarpStation sign-in preview with sample profiles](docs/media/beta-login.png)

## Inside LarpStation

| Area | What you can do |
| --- | --- |
| Home | Browse Games and Apps, pin favorites, search your library, and check Welcome Hub. |
| Activities | Scroll below Play for game details, achievements, official Steam news and captures. |
| Game Hubs | Review playtime, pin a Steam achievement, choose display presets, and set how each game behaves at Home. |
| Control Center | Check a pinned goal, reconnect a controller, control playback, switch windows, and return to play. |
| Create | Take screenshots, record gameplay, and save recent moments with the optional replay buffer. |
| Displays | Choose resolution, refresh rate, and variable refresh on supported native outputs. |
| Linux sessions | Run Wayland and XWayland clients on DRM/KMS or preview in a window. |
| Game themes | Play a local soundtrack or opt in to [automatic music discovery](docs/GAME-THEMES.md). |
| Devices | Test controller buttons, pair Bluetooth accessories, set up Wi-Fi, and check storage. |

[Controls](docs/CONTROLS.md) · [Supported distributions](docs/INSTALLATION.md) · [Development](docs/DEVELOPMENT.md) · [Report an issue](https://github.com/beastzy/LarpStation/issues)

---

<p align="center"><img src="docs/media/larpstation.svg" alt="LarpStation" width="58"></p>

LarpStation is an independent project inspired by the PlayStation interface. It is unaffiliated with Sony Interactive Entertainment. The vendored [Smithay and Anvil source](rust/LICENSE.txt) retains its MIT license. Game artwork and bundled media have separate rights.
