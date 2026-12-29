# Installation and updates

From a writable checkout, run as your regular login user:

```sh
./install.sh
```

The installer uses sudo for system dependencies and the shared GDM/SDDM
session file. It uses an existing Rust 1.88+ toolchain or installs stable
Rust inside the checkout, then compiles a release build with the checked-in
Cargo lockfile. Keep the checkout at its installed path because the session
entry launches it there and settings, logs, and captures are stored there.
The installer verifies that the compiled compositor matches the checked-out
commit before registering it. `./start --version` shows the revision of the
binary the login screen will run.

The installer limits parallel Rust compilation using available memory, Linux
cgroup v2 memory and CPU quotas, and the CPUs available to the session. It uses
one to eight jobs. Set `CARGO_BUILD_JOBS=1 ./install.sh` to force a single job.

## Cursor and optional components

LarpStation uses [Bibata Material Noir Light](../assets/cursors/README.md)
at size 24. The installer reuses an existing copy or extracts the bundled
theme into `state/icons/` for this checkout. No download is needed for
the cursor. The session sets its own cursor environment and leaves GNOME
preferences unchanged. Applications and games can supply their own pointers.

Run `./install.sh` in a terminal for individual prompts. The installer
checks native commands, user and system Flatpaks, and Snaps before offering
Steam or Spotify. Press Enter to skip an offer. For each app you accept,
the installer uses a per-user Flathub package
([Steam](https://github.com/flathub/com.valvesoftware.Steam) or
[Spotify](https://github.com/flathub/com.spotify.Client)).
The first download may include Flatpak and the app's runtime. Sign in
through each app after installation. You can retry a failed download
without removing a working desktop.

- `./install.sh --with-apps` installs both missing apps without app prompts.
- `./install.sh --no-apps` skips both. Updates from Settings, theme-only
  installs and `--skip-deps` also skip optional apps.
- `./install.sh --with-apps --sddm-theme --dry-run` previews the full plan.

Without a terminal, the installer skips optional offers unless you request
them with flags. It keeps the greeter up to date when this checkout owns
the theme. Uninstalling the session leaves Steam, Spotify and system
packages in place.

## Upgrading from PS5-WC

Keep the existing checkout in place. Use **Settings → System → Updates** or run the following from your existing checkout if its origin is the official repository.

```sh
git remote set-url origin https://github.com/beastzy/LarpStation.git
git pull --ff-only
./install.sh --skip-deps
```

The launcher now runs `larpstation`. The previous session ID, settings, captures, and internal `ps5-wc` paths stay compatible. Session registration changes the display name to **LarpStation**. Updates continue to follow the installed branch.

## Distributions

Automatic dependency installation supports Arch and CachyOS, Fedora, and
Debian and Ubuntu releases with SDL3 development packages. A native session
uses DRM/KMS and needs working graphics drivers plus a seat managed by
logind or seatd. Steam is optional and provides the Games library.

On other distributions, the installer checks for existing tools and pkg-config
modules and lists missing dependencies. It leaves package selection to you.
This check covers the build environment. Graphics drivers, seat access, and
runtime applications still need to work on the target system.

Install a C toolchain, pkg-config, and development
packages for Wayland, libxkbcommon, libudev, DRM, libdisplay-info, GBM, EGL/GLES,
libinput, libseat, libevdev, Pixman, SDL3, libsndfile, Cairo, Pango, GLib/GIO,
GTK 3, GdkPixbuf, and librsvg. Install XWayland for X11 programs, Python 3.9+
for the game-session helper, `pactl` and `playerctl` for audio and media
controls, and Foot for the terminal shortcut. Then run:

```sh
./install.sh --skip-deps
```

See the [installation test results](INSTALLATION-TESTS.md) for the package
plans, virtual graphics adapters and build limits tested. On Debian and
Ubuntu, the installer checks APT candidates after updating the package lists.
The stock Debian 12 and Ubuntu 24.04 repositories tested lacked SDL3 development
packages. Disabling the login theme alone will not resolve that dependency.

## Session registration

After installing, sign out and choose **LarpStation** from the session picker.
The entry is normally installed under `/usr/share/wayland-sessions`.
Updates reuse the checkout's registered session ID and remove duplicate entries for that checkout.

- Preview system changes with `./install.sh --dry-run`.
- Use `--session-id ID` to choose the entry filename.
- Set `PS5_WC_SESSION_DIR` if your display manager uses a custom directory.
- Run `./install-session` to register an existing build.

To run from an active local TTY, use `./start --tty`. To open in an existing
desktop, use `./start --nested`.

Some SDDM session wrappers split the launcher path at spaces. A checkout
path without whitespace works with those wrappers. If XWayland or the
system-managed `/tmp/.X11-unix` directory is missing, LarpStation logs a
warning and keeps native Wayland clients available. X11 applications and
Steam startup require a working XWayland setup.

## SDDM login theme

If SDDM is missing, the installer offers SDDM and the bundled LarpStation
greeter together. If SDDM is already installed, it offers just the missing
theme and its dependencies. The theme applies to all users and includes
the profile picker, controller plugin, startup animation, audio and login
manager switcher. A theme owned by another checkout is left in place.

Use `./install.sh --no-sddm-theme` to keep your current greeter or
`./install.sh --sddm-theme` to request SDDM and the LarpStation theme.
Choose GDM or SDDM through **Change Login Manager** when both are
available. The desktop session is listed as **LarpStation** in either manager.

Use `./install.sh --sddm-theme-only` to install the theme and SDDM without
rebuilding LarpStation. On Debian, the theme requires Debian 13 or later for a
Qt 6 SDDM greeter and SDL3.

After installing the theme on Debian,
run `sudo dpkg-reconfigure sddm` in the guest and select **sddm**.
Reboot the guest when ready. At the SDDM screen, select **LarpStation**
from the session picker.

In the SDDM profile picker, use the D-pad to choose a profile and Cross/A
to select it. Press Down to focus the desktop session picker, then Left or
Right to choose a session and Cross/A to confirm. Circle/B goes back. A compact keyboard opens below the selected profile.
Use the arrow keys or D-pad to move, then Enter or Cross/A to select a key.
The symbol layout and Shift are on the bottom row. Choose **Sign In** to
submit. You can also type directly in the password field.
The controller must already be paired or plugged in and accessible to the
active SDDM seat. For `--skip-deps`, provide Qt 6.4 or later with the Qt Quick
and QML development tools,
SDL3 and libsndfile development files, pkg-config, and a C++17 compiler.

The SDDM theme plays background music and navigation sounds while the
greeter is active. When its own PulseAudio-compatible sound server is
available, the greeter resets its output and playback stream to 100%.
The Wayland greeter starts PipeWire during loading to reduce the delay
before the music starts after logout. When LarpStation is selected, the
greeter reads the NVIDIA HDMI codec header at profile selection and submission.
It can refresh the header every 2.4 seconds for up to 12 seconds during
password entry. This helps prevent an idle controller from delaying speaker
discovery. GPU power settings and the selected output stay unchanged.

After successful authentication, the greeter fades out and releases its
output. The desktop checks the selected speaker, buffers the first music
and effects together, and waits for the microphone state to settle.
On a slow audio startup the wallpaper stays visible until the output
opens, with a limit of 2.65 seconds from mixer startup. Navigation can
skip the entrance immediately. The microphone mute setting stays unchanged.
Set `AudioEnabled=false` in the theme’s `theme.conf.user` to mute it.
The SDDM theme plays the Welcome animation once per boot before revealing
the profile picker. The particle sweep follows the greeter's display refresh
and uses the same timeline as the warning and profile reveal. Signing out
brings the picker back immediately.
Press a key, use the D-pad or a controller button, or click to skip the intro.
Signing in through this theme then opens the LarpStation dashboard. Set
`StartupIntroEnabled=false` in the theme’s `theme.conf.user` to reveal the
picker immediately. Reduced Motion controls the compositor's own intro
when another login path is used. Updating removes the
retired LarpStation boot intro and restores the previous boot theme when this
checkout installed it.

### Wayland greeter handoff

Use `./install.sh --sddm-theme-only --sddm-wayland` with labwc installed
to run the SDDM theme on Wayland. The greeter keeps its wallpaper surface
mapped after authentication so the display can retain that frame while
GNOME or LarpStation starts. The login manager still owns authentication and
starts the selected session normally. This setting takes effect the next
time SDDM starts.

Beta updates from **Settings → System → Updates** enable this handoff
for the active LarpStation SDDM theme when labwc and the Qt 6 Wayland platform
plugin are available and SDDM uses its default X11 configuration. Existing
display server overrides are respected. Run `./bin/ps5-wc-sddm-theme disable-wayland`
from the installed checkout to restore the prior setting and keep it on
future updates.

### Switch between GDM and SDDM

On systemd installations with both managers present, the beta installer
enables **Change Login Manager** on the LarpStation SDDM screen and adds a
labeled **Change Login Manager** button to GDM's top bar on supported GNOME Shell versions.
Choose **GDM** or **SDDM**, then confirm **Switch and Restart** at the
login screen. The switch is available to the active local greeter on
seat0. Restart still follows the system's usual power permissions.

Re-run the beta installer if you add a second manager later. The GDM
button requires GNOME Shell 45–51 and a supported greeter dconf profile.
The switch supports both fixed greeter accounts and GDM accounts allocated when the login screen starts.
Uninstalling removes the controls and keeps the currently configured
login manager.

## Update or remove

The installer records the upstream repository, branch and installed commit. In a native LarpStation session the first check runs after 30 seconds, then every six hours. An available update appears in **Control Center → Notifications**. Offline checks retry after 15 minutes. You can also run `./bin/ps5-wc-updates check` from the checkout. Detached-commit installations have no branch to follow.

To check immediately from the desktop, open **Settings → System → Updates**.
If an update is available, choose **Update** to watch installation progress
on the dedicated update screen. When administrator authentication is needed, type your password
or use the outlined on-screen keyboard. Use the D-pad or arrow keys to move,
Cross/A or Enter to select a key, and **Unlock** to submit. The updater uses
the recorded upstream branch and requires a checkout that can fast-forward.
After installation, choose whether to reboot. Choosing **No** closes the
dialog. The next sign-in loads the new build. Failed updates leave a log in
`state/update.log`.

From the installed branch, run `git pull --ff-only` and then `./install.sh --skip-deps`. Run the installer
without that option when the update requires new packages.

From another desktop or a local TTY, run this in the installed checkout:

```sh
./uninstall.sh
```

The uninstaller removes the session entries that point to this checkout
and its compiled debug and release launchers. It uses sudo for the session
files. Source, settings, captures, Steam data, and system packages stay in
place. Use `./uninstall.sh --dry-run` to preview the files it will remove.
If you used a custom `PS5_WC_SESSION_DIR` to install, use the same setting
when uninstalling.

The installer includes FFmpeg for recording and mpv for capture playback.
On Fedora it uses ffmpeg-free. The recorder selects H.264 when available and
otherwise uses FFmpeg's MPEG-4 encoder. Capture files and the replay buffer
live inside the checkout's ignored state directory.
