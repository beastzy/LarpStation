<p align="center">
  <img src="docs/media/larpstation.png" width="100%" alt="LarpStation — A Wayland desktop for Linux">
</p>

<p align="center">
  <a href="#install"><strong>Install</strong></a> &nbsp; · &nbsp;
  <a href="#tour">Watch the demos</a> &nbsp; · &nbsp;
  <a href="docs/CONTROLS.md">Controls</a> &nbsp; · &nbsp;
  <a href="docs/TROUBLESHOOTING.md">Troubleshooting</a> &nbsp; · &nbsp;
  <a href="https://github.com/beastzy/LarpStation/tree/beta">Beta branch</a>
</p>

**LarpStation** is a controller-first Wayland desktop for Linux. Launch a Steam game, bring up Control Center, save a replay, and switch back to your apps without leaving the couch. The shell, window manager, and input handling run together in one Rust compositor built on Smithay.

Try the [beta branch](https://github.com/beastzy/LarpStation/tree/beta) for the optional SDDM login theme, controller setup, Bluetooth pairing, game theme music, and the latest Welcome Hub improvements.

![LarpStation Games dashboard with Hollow Knight Silksong selected](docs/media/games.png)

## Install

Clone the main branch as the user who will run the desktop.

```sh
git clone https://github.com/beastzy/LarpStation.git
cd LarpStation
./install.sh
```

The installer checks dependencies, builds the compositor, and registers **LarpStation** in your login manager. Sign out and select it in GDM or SDDM. Use `./install.sh --dry-run` to preview the changes.

| From the checkout | Command |
| --- | --- |
| Preview inside your desktop | `./start --nested` |
| Start from a Linux TTY | `./start --tty` |
| Preview removal | `./uninstall.sh --dry-run` |
| Remove the installed session | `./uninstall.sh` |

**Already installed as PS5-WC?** Update from **Settings → System → Updates**. Keep your checkout in its current directory so the launcher, captures, and settings stay together. [Installation and upgrade guide](docs/INSTALLATION.md)

## Tour

### Home and Games

Browse games by cover, check your Steam achievements, and launch into fullscreen play.

![Animated tour of startup, Games and the Game Library](docs/media/welcome-and-games.gif)

### Apps and Control Center

Switch windows, adjust sound, and capture the last moments of a game from the controller.

![Animated tour of Apps, Settings and Control Center](docs/media/apps-and-control-center.gif)

[Watch Home and Games in MP4](docs/media/welcome-and-games.mp4) &nbsp; · &nbsp; [Watch Apps and Control Center in MP4](docs/media/apps-and-control-center.mp4)

<details>
<summary><strong>Screenshot gallery</strong></summary>

| Welcome | Game Library |
| --- | --- |
| ![Welcome screen](docs/media/welcome.png) | ![Game Library](docs/media/game-library.png) |
| **Apps** | **Settings** |
| ![Apps carousel](docs/media/apps.png) | ![Settings](docs/media/settings.png) |

![Control Center](docs/media/control-center.png)

The demos show earlier builds. Layouts and available actions vary by branch, hardware, and installed games.

</details>

## Inside LarpStation

| Area | What you can do |
| --- | --- |
| Home | Browse Games and Apps, pin favorites, search your library, and check Welcome Hub. |
| Game Hubs | Review playtime and achievements, organize collections, and choose display presets. |
| Control Center | Switch windows, control media, change audio devices, or return to a running game. |
| Create | Take screenshots, record gameplay, and save recent moments with the optional replay buffer. |
| Displays | Choose resolution, refresh rate, and variable refresh on supported native outputs. |
| Linux sessions | Run Wayland and XWayland clients on DRM/KMS or preview in a window. |

[Controls](docs/CONTROLS.md) · [Supported distributions](docs/INSTALLATION.md) · [Development](docs/DEVELOPMENT.md) · [Report an issue](https://github.com/beastzy/LarpStation/issues)

---

<p align="center"><img src="docs/media/larpstation.svg" alt="LarpStation" width="58"></p>

LarpStation is an independent project inspired by the PlayStation interface. It is unaffiliated with Sony Interactive Entertainment. The vendored [Smithay and Anvil source](rust/LICENSE.txt) retains its MIT license. Game artwork and bundled media have separate rights.
