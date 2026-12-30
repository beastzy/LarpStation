#!/bin/sh
# Offline integration test. Only the fixture can see the fake sudo and Cargo.
# Use the actual installer, cursor archive, registration script and launcher.
set -eu
source=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
base=$(mktemp -d)
trap 'rm -r -- "$base"' EXIT
base=$(readlink -f "$base")
for distro in arch cachyos debian ubuntu linuxmint fedora nobara; do
    root="$base/$distro"
    mkdir -p "$root/bin" "$root/mock" "$root/home" "$root/rust/target/release" "$root/run"
    for name in assets data; do ln -s "$source/$name" "$root/$name"; done
    cp "$source/start" "$source/install-session" "$source/build-rust" "$root/"
    cp "$source/bin/ps5-wc-build-jobs" "$root/bin/"
    sed -e 's|/etc/os-release|"$root/os-release"|g' \
        -e 's|/etc/udev/rules.d|$root/rules|g' "$source/install.sh" > "$root/install.sh"
    sed -e 's|/usr/sbin/sddm|$root/sbin/sddm|g' -e 's|/etc/larp-in/|$root/larp-in/|g' -e 's|/etc/sddm.conf.d/|$root/|g; s|/usr/share/sddm/themes/|$root/themes/|g' \
        -e 's|/usr/local/share/icons|"$root/local/icons"|g; s|/usr/share/icons|"$root/icons"|g' \
        -e 's|/usr/games/|$root/games/|g; s|/snap/bin/|$root/snap/|g' \
        "$source/bin/ps5-wc-components" > "$root/bin/ps5-wc-components"
    for tool in awk cat cmp dirname grep gzip head ln mkdir mktemp mv python3 readlink rm rmdir tar touch; do
        ln -s "$(command -v "$tool")" "$root/mock/$tool"
    done
    if command -v desktop-file-validate >/dev/null; then
        ln -s "$(command -v desktop-file-validate)" "$root/mock/desktop-file-validate"
    fi
    printf 'ID=%s\n' "$distro" > "$root/os-release"
    cat > "$root/mock/stub" <<'STUB'
#!/bin/sh
set -eu
name=${0##*/}
echo "$name $*" >> "$FIX/commands"
case "$name" in
    id) echo 1000 ;;
    sudo)
        if [ "$1" = -A ]; then shift; fi
        if [ "$1" = env ]; then shift 2; fi
        case "$1" in
            install)
                case "$5" in "$FIX"/sessions/*.desktop|"$FIX"/rules/*.rules) ;; *) exit 2 ;; esac
                "$INSTALL" -Dm644 -- "$4" "$5" ;;
            apt-get|pacman|dnf)
                case " $* " in *' sddm '*)
                    ln -s stub "$FIX/mock/sddm"
                    ln -s stub "$FIX/mock/sddm-greeter-qt6" ;;
                esac
                case " $* " in *' flatpak '*) ln -s stub "$FIX/mock/flatpak" ;; esac ;;
            udevadm) : ;;
            *) exit 2 ;;
        esac ;;
    flatpak)
        case "$1" in
            info) test -f "$FIX/$3" ;;
            install) touch "$FIX/$6" ;;
        esac ;;
    apt-cache) [ ! -e "$FIX/missing-$2" ] && echo '  Candidate: 3.2.0' || : ;;
    rustc) echo 'rustc 1.92.0' ;;
    git) echo current ;;
    cargo)
        if [ "$1" = build ]; then ln -sf "$FIX/mock/stub" "$FIX/rust/target/release/larpstation"; fi ;;
    ps5-wc-sddm-theme)
        if [ "$1" = install ]; then echo "# Installed by $FIX" > "$FIX/zz-ps5-wc-beta.conf"; fi ;;
    larpstation)
        case "$1" in
            --version|--build-revision) echo current ;;
            --tty-udev)
                test "$CONSOLE_DE_WAYLAND_MODE" = native
                test "$XDG_SESSION_TYPE" = wayland
                test "$XCURSOR_THEME" = Bibata-Material-Noir-Light ;;
            *) exit 2 ;;
        esac ;;
esac
STUB
    chmod +x "$root/mock/stub"
    for name in id sudo git cargo rustc apt-cache yt-dlp; do ln -s stub "$root/mock/$name"; done
    for name in sddm-theme greeter-switch boot updates; do ln -s "$root/mock/stub" "$root/bin/ps5-wc-$name"; done
    isolated() {
        env -i FIX="$root" HOME="$root/home" XDG_RUNTIME_DIR="$root/run" TMPDIR="$root/run" \
            PS5_WC_SESSION_DIR="$root/sessions" INSTALL="$(command -v install)" PATH="$root/mock" "$@"
    }
    if [ "$distro" = ubuntu ]; then
        touch "$root/missing-libsdl3-dev"
        if isolated /bin/sh "$root/install.sh" --sddm-theme > "$root/error" 2>&1; then exit 1; fi
        grep -q 'No APT candidate.*libsdl3-dev' "$root/error"
        test ! -d "$root/sessions"
        rm "$root/missing-libsdl3-dev"
    fi
    isolated /bin/sh "$root/install.sh" --sddm-theme --with-apps > "$root/output"
    isolated /bin/sh "$root/install.sh" --with-apps >> "$root/output"
    test "$(grep -c '^flatpak install ' "$root/commands")" = 2
    test "$(grep -c '^ps5-wc-sddm-theme install' "$root/commands")" = 2
    test "$(grep -c '^sudo install .*\.desktop$' "$root/commands")" = 1
    test -r "$root/state/icons/Bibata-Material-Noir-Light/cursors/default"
    test -f "$root/com.valvesoftware.Steam"
    test -f "$root/com.spotify.Client"
    set -- "$root"/sessions/*.desktop
    test "$#" = 1
    grep -Fxq 'Name=LarpStation' "$1"
    grep -Fxq "Exec=$root/start --session-picker" "$1"
    isolated "$root/start" --session-picker
    grep -Fxq 'larpstation --tty-udev' "$root/commands"
    case "$distro" in
        fedora|nobara) grep -q '^sudo dnf install -y --setopt=install_weak_deps=False sddm .* systemd-udev ' "$root/commands" ;;
        debian|ubuntu|linuxmint) grep -q '^sudo apt-get install .* udev .* sddm .* xserver-xorg-core ' "$root/commands" ;;
        *) grep -q '^sudo pacman .* sddm ' "$root/commands" ;;
    esac
    # The updater selects one component at a time and never runs Cargo.
    rm "$root/com.spotify.Client"
    : > "$root/commands"
    isolated /usr/bin/env PS5_WC_UPDATE_SOCKET=test /bin/sh "$root/install.sh" --component spotify
    test -f "$root/com.spotify.Client"
    test "$(grep -c '^flatpak install ' "$root/commands")" = 1
    isolated /usr/bin/env PS5_WC_UPDATE_SOCKET=test /bin/sh "$root/install.sh" --component larp-in >> "$root/output"
    grep -q '^ps5-wc-greeter-switch install' "$root/commands"
    if grep -q '^cargo ' "$root/commands"; then exit 1; fi
    printf '%s install, repeat and launch checks passed.\n' "$distro"
done
