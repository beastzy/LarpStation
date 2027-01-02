#!/bin/sh
# No network or package operations. All discovery paths are fixture-local.
set -eu
project=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
root=$(mktemp -d)
trap 'rm -r -- "$root"' EXIT
mkdir -p "$root/bin" "$root/home"
ln -s "$project/assets" "$root/assets"
for tool in head tar mkdir gzip grep; do ln -s "$(command -v "$tool")" "$root/bin/$tool"; done
sed -e "s|/usr/sbin/sddm|$root/sbin/sddm|g; s|/usr/libexec/|$root/libexec/|g" \
    -e "s|/usr/share/larp-in/themes/|$root/themes/|g" \
    -e "s|/etc/systemd/|$root/systemd/|g" -e "s|/etc/larp-in/|$root/larp-in/|g" -e "s|/etc/sddm.conf.d/zz-ps5-wc-beta.conf|$root/dropin|g" \
    -e "s|/usr/share/sddm/themes/ps5-wc/.ps5-wc-install|$root/marker|g" \
    -e "s|/usr/local/share/icons|$root/local/icons|g;s|/usr/share/icons|$root/icons|g" \
    -e "s|/snap/bin/|$root/snap/bin/|g;s|/usr/games/|$root/games/|g" \
    "$project/bin/ps5-wc-components" > "$root/components"
. "$root/components"
export HOME="$root/home" XDG_DATA_HOME="$root/home/.local/share"
unset PS5_WC_UPDATE_SOCKET
dry_run=true
theme_only=false
skip_deps=false
apps=auto
theme=auto
family=arch
run() { printf '%s\n' "$*"; }

plan() (
    PATH=$root/bin
    choose_components
    install_apps
    printf 'theme=%s package=%s\n' "$theme" "$sddm_package"
)
missing=$(plan)
for text in 'Install Steam' 'Install Spotify' 'Install SDDM'; do
    printf '%s\n' "$missing" | grep -Fq "$text"
done
all=$(apps=yes theme=yes plan)
for text in 'sudo pacman' 'remote-add --user' 'flathub com.spotify.Client' 'flathub com.valvesoftware.Steam' 'theme=yes package=sddm'; do
    printf '%s\n' "$all" | grep -Fq "$text"
done
# Simulate accepting only Steam. A missing app must not cause another to be installed.
one=$(offer_component() { case "$1" in 'Install Steam '*) return 0;; *) return 1;; esac; }; plan)
case "$one" in *com.spotify*|*theme=yes*) exit 1;; *com.valvesoftware.Steam*) :;; *) exit 1;; esac
for command in steam spotify sddm; do ln -s /bin/true "$root/bin/$command"; done
native=$(plan)
case "$native" in *'Install Steam'*|*'Install Spotify'*|*'Install SDDM'*) exit 1;; *'SDDM is installed.'*) :;; *) exit 1;; esac
printf '# Installed by %s\n' "$root" > "$root/dropin"
owned=$(plan)
case "$owned" in *'Would ask'*|*'flatpak install'*) exit 1;; *'theme=yes package=') :;; *) exit 1;; esac
printf '# Installed by /other\n' > "$root/dropin"
case "$(plan)" in *'theme=no package=') :;; *) exit 1;; esac

rm -- "$root/bin/steam" "$root/bin/spotify"
cat > "$root/bin/flatpak" <<'MOCK'
#!/bin/sh
case "$*" in
    'info --user com.valvesoftware.Steam'|'info --system com.spotify.Client') exit 0;;
    *) exit 1;;
esac
MOCK
chmod +x "$root/bin/flatpak"
case "$(apps=yes plan)" in *'flatpak install'*|*'remote-add'*) exit 1;; esac
rm -- "$root/bin/flatpak"
ln -s /bin/true "$root/bin/snap"
case "$(plan)" in *'Would ask'*) exit 1;; esac
rm -- "$root/bin/snap"
for mode in 'update' 'skip' 'theme'; do
    out=$(case "$mode" in
        update) PS5_WC_UPDATE_SOCKET=fixture plan ;;
        skip) skip_deps=true plan ;;
        theme) theme_only=true theme=yes plan ;;
    esac)
    case "$out" in *Steam*|*Spotify*|*'flatpak install'*) exit 1;; esac
done

# The graphical updater may explicitly install one component even with no terminal.
for choice in steam spotify; do
    out=$(PS5_WC_UPDATE_SOCKET=fixture component=$choice apps=$choice plan)
    case "$choice" in
        steam) printf '%s' "$out" | grep -q 'flathub com.valvesoftware.Steam'
            case "$out" in *com.spotify*) exit 1;; esac ;;
        spotify) printf '%s' "$out" | grep -q 'flathub com.spotify.Client'
            case "$out" in *com.valvesoftware*) exit 1;; esac ;;
    esac
done
# A disconnected or incomplete greeter install should offer repair, not activation.
mkdir -p "$root/larp-in/conf.d" "$root/libexec" "$root/systemd/system-generators" \
    "$root/systemd/system" "$root/themes/larp-in/controller"
printf '# Installed by %s\n' "$root" > "$root/larp-in/owner"
printf 'Larp-In\n' > "$root/larp-in/selected"
touch "$root/larp-in/conf.d/larp-in.conf" "$root/systemd/system/larp-in.service" \
    "$root/themes/larp-in/Main.qml"
ln -s /bin/true "$root/libexec/ps5-wc-login-manager-beta"
ln -s /bin/true "$root/systemd/system-generators/larp-in"
status() ( PATH=$root/bin; component=status; apps=no; choose_components; )
test -z "$(status)"
touch "$root/themes/larp-in/controller/libps5wccontroller.so"
test -z "$(status)"
printf 'SDDM\nLarp-In\n' > "$root/larp-in/managers"
test "$(status)" = "$(printf 'larp-in\nselected')"
# A host-only cursor is invisible to Flatpak. An existing theme with only
# scalable artwork must not cause the private Xcursor install to be skipped.
theme=Bibata-Material-Noir-Light
mkdir -p "$HOME/.icons/$theme/cursors" "$XDG_DATA_HOME/icons/$theme/cursors_scalable"
printf 'host cursor' > "$HOME/.icons/$theme/cursors/default"
run() { "$@"; }
dry_run=false
install_cursor
test -r "$root/state/icons/Bibata-Material-Noir-Light/cursors/default"
test -r "$root/state/icons/Bibata-Material-Noir-Light/cursors_scalable/left_ptr/left_ptr.svg"
test "$(cat "$HOME/.icons/$theme/cursors/default")" = "host cursor"
test ! -e "$XDG_DATA_HOME/icons/$theme/cursors"
for alias in Adwaita default; do
    for shape in left_ptr hand2 xterm ew-resize; do
        test "$root/state/icons/$alias/cursors/$shape" -ef "$root/state/icons/$theme/cursors/$shape"
    done
done
# Upgrades from an existing private installation only need missing aliases.
rm "$root/state/icons/Adwaita/cursors"
install_cursor
test -r "$root/state/icons/Adwaita/cursors/default"
run() { exit 1; }
install_cursor
printf '%s\n' 'Optional component checks passed.'
