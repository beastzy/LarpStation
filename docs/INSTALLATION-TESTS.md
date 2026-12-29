# LarpStation installation checks

These checks cover three different questions. Can the distribution resolve the dependencies? Does the installer register the right session on a fresh install and an update? Can a Wayland client connect when the native compositor starts?

## Package resolution on x86-64

Each row used a clean distribution container and the distribution's package manager. The three plans were desktop only, desktop with SDDM, and SDDM theme only. This checks repository availability and dependency resolution. It does not authenticate a user through a display manager.

| Environment | Result | Findings |
| --- | --- | --- |
| Arch Linux base | All three plans resolved | Pacman found the desktop and Qt 6 greeter packages. |
| Debian 13 slim | All three resolved | A separate clean build compiled the Rust compositor, ran its version probe and validated its session file. The Qt 6 controller plugin compiled and all six offscreen startup checks passed. |
| Ubuntu 26.04 | All three resolved | SDDM could install without Xorg on a minimal system. The installer now requests the server, libinput driver and xauth for a new default X11 greeter. |
| Fedora 43 | All three resolved | DNF5 rejected the SDDM package after an option in the middle of the package list. Options now precede package names. |
| Debian 12 slim | Desktop blocked | The stock repositories lacked `libdisplay-info-dev` and `libsdl3-dev`. The bundled greeter also requires Qt 6 SDDM. |
| Ubuntu 24.04 | Desktop with SDDM blocked | The repositories lacked `libsdl3-dev` and `qt6-svg-plugins`. Skipping the greeter still leaves the SDL3 requirement. |

APT now reports missing candidates before installation. Full installs request udev explicitly on Debian, Ubuntu and Fedora so the controller rule can be reloaded. An existing SDDM setup keeps its display server.

## Native Wayland startup

The graphics checks booted disposable QEMU/KVM guests with an Arch Linux kernel, seatd, Mesa llvmpipe and the release compositor. A non-root user launched `start --session-picker`. A separate client connected to the resulting socket and queried the registry for `wl_compositor`, `xdg_wm_base`, `wl_seat` and `wl_output`.

| Virtual graphics | vCPUs | RAM | Registry result |
| --- | ---: | ---: | --- |
| Bochs display | 1 | 2 GiB | One output |
| Virtio VGA | 2 | 2 GiB | One output |
| QXL VGA | 4 | 3 GiB | One output |
| Two Virtio adapters | 4 | 4 GiB | Two outputs after giving the second software adapter its own buffers |
| Virtio without the X11 socket directory | 2 | 2 GiB | One native output. Previously the compositor panicked. |
| Virtio without the XWayland executable | 2 | 2 GiB | One native output. X11 clients and Steam startup remain unavailable. |
| No graphics device | 1 | 1.5 GiB | Startup stops with a missing DRM device message, as expected. |

An additional termination check found that SDL could consume the session's stop signal if audio initialized before controller support. Both initialization paths now leave SIGTERM to the session. This check sends a signal directly and does not exercise the logout menu.

The VM check covers startup and protocol discovery. It uses dummy audio and bypasses the graphical sign-in screen. It does not establish frame pacing, physical GPU compatibility, game playback, clean logout or controller behavior. Use a DRM-capable virtual adapter for native login.

## Build limits and repeat installs

The build helper ran under Docker CPU and memory limits. The quotas below are independent of the graphics tests. The job count is a scheduling decision, not a guarantee that compilation fits in the available memory.

| CPU quota | Memory limit | Previous jobs | Current jobs |
| ---: | ---: | ---: | ---: |
| 1 | 2 GiB | 1 | 1 |
| 2 | 12 GiB | 8 | 1 |
| 4 | 8 GiB | 5 | 3 |
| 8 | 4 GiB | 2 | 2 |
| 12 | 16 GiB | 8 | 8 |

The offline integration test covers Arch, CachyOS, Debian, Ubuntu, Linux Mint, Fedora and Nobara identities. It uses the actual installer, cursor archive, desktop registration and session launcher in temporary directories. Package operations, privilege changes, compilation, the greeter and app downloads use stand-ins. Each repeated install kept one session file, reused Steam and Spotify and refreshed the owned greeter.

## Repeat the checks

From the repository root, run the offline checks as a regular user.

```sh
sh tests/installer-components.sh
sh tests/installer-families.sh
sh tests/installer-session.sh
sh tests/session-launch.sh
python3 -B tests/build-jobs.py
sh tests/sddm-startup.sh
```

The optional package test requires Docker and network access. It pulls the named base image, refreshes container metadata and resolves dependencies without installing packages on the host. DNF intentionally declines the transaction after the summary. Docker keeps the image in its cache.

```sh
for image in archlinux:base debian:13-slim ubuntu:26.04 fedora:43; do
    for mode in desktop full greeter; do
        sh tests/installer-packages.sh "$image" "$mode" || exit 1
    done
done
```

To repeat a resource check, send the helper to a Python container with the desired quota and memory limit.

```sh
docker run --rm -i --network=none --cpus=2 --memory=12g python:3.13-slim \
    python3 -B - < bin/ps5-wc-build-jobs
```
