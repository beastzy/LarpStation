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
at size 24. The installer keeps a private copy in `state/icons/` even when the
theme is already installed in `~/.icons`. The session draws named Wayland
cursors and supplies XWayland with the same theme and size. Flatpak apps
launched from LarpStation receive read-only access to this cursor directory
for that launch. GNOME preferences and persistent Flatpak overrides stay
unchanged. Games and apps can still hide the pointer or draw a custom one.
After updating, sign out and sign back in to load the new compositor.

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
- `./install.sh --no-apps` skips both. Routine updates, theme-only installs and
  `--skip-deps` leave apps alone. You can add them from **Updates**.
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

## Larp-In login screen

Larp-In uses SDDM with a separate configuration and theme. It includes the
profile picker, controller plugin, startup animation and audio. The installer
offers SDDM if it is missing. An existing SDDM keeps its theme and settings.

To add optional components later, open **Settings → System → Updates**.
If you're upgrading from an older build, install the update first, sign back
in and reopen Updates. The screen offers **Install Larp-In**, **Install Steam**
and **Install Spotify** for components it cannot find. Select one and confirm.
Applications install for your user via Flathub. You can return to Updates
to add another component without rebuilding the desktop.

After Larp-In installs, choose **Switch** to use it after reboot or **Cancel**
to keep your current login screen. In Updates, **Use Larp-In** and
**Restore original login screen** let you change this later.
Choose **LarpStation** in the desktop session picker for normal use.

On the command line, use `./install.sh --sddm-theme` to include Larp-In or
`./install.sh --no-sddm-theme` to skip it. For an existing checkout,
`./install.sh --component larp-in` installs the login screen only.
This requires systemd with a working `display-manager.service` alias, Qt 6
SDDM and SDL3. Debian users need Debian 13 or later. Keep the current
distribution manager selected if the package manager asks for a default.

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

### Switching at sign-in

* On Larp-In and supported GDM greeters, open **Change Login Manager**.
  Choose **Larp-In** or your original manager and confirm **Switch and Restart**.
  This control is restricted to the active local greeter on seat0.
  GDM needs GNOME Shell 45–51 and a supported greeter dconf profile.
* If your greeter has no **Change Login Manager** menu, sign in to
  **LarpStation** and choose **Settings → System → Updates → Use Larp-In**.
  Restart to switch login screens.

The desktop session picker lists **LarpStation** alongside your other
desktops. Updating removes older Larp-In session shortcuts from this
installation while keeping the login manager and its selection intact.

The boot selector leaves the distribution's display-manager alias intact.
Only the Larp-In service sees the custom SDDM configuration. Its settings
are in `/etc/larp-in/conf.d` and its theme in
`/usr/share/larp-in/themes/larp-in`. If needed, add `larp-in.disable=1` to
the kernel command line for one boot to use the distribution default.
Uninstalling removes the selector and restores the original login path.

## Update or remove

The installer records the upstream repository, branch and installed commit. In a native LarpStation session the first check runs after 30 seconds, then every six hours. An available update appears in **Control Center → Notifications**. Offline checks retry after 15 minutes. You can also run `./bin/ps5-wc-updates check` from the checkout. Detached-commit installations have no branch to follow.

To check immediately from the desktop, open **Settings → System → Updates**.
If an update is available, **What’s new in LarpStation** shows the branch,
revision and pending commit summaries, newest first (up to 100). Use **Up**
and **Down** on the D-pad or keyboard, scroll, or click the arrows to turn
pages. Choose **Update** to install the reviewed version. If the branch
changes before installation, check again to review the new changes.

When administrator authentication is needed, type your password
or use the outlined on-screen keyboard. Use the D-pad or arrow keys to move,
Cross/A or Enter to select a key, and **Unlock** to submit. The updater uses
the recorded upstream branch and requires a checkout that can fast-forward.
After installation, **Later** keeps the current session open, **Log Out**
returns to sign-in, and **Restart** reboots the computer. Save your work
before leaving the session. The next sign-in loads the new build. Changing
the login manager separately still requires a restart. Failed updates leave
a log in `state/update.log`.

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
