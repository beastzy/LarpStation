#!/bin/sh
# Exercise the real launcher's profile selection and SDDM 0.21 command splitting.
set -eu

source_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
fixture=$(mktemp -d /tmp/ps5-wc-session.XXXXXX)
trap 'rm -r -- "$fixture"' 0
cp "$source_dir/start" "$source_dir/install-session" "$fixture/"
mkdir -p "$fixture/rust/target/debug" "$fixture/rust/target/release" "$fixture/state"
for profile in debug release; do
    binary="$fixture/rust/target/$profile/larpstation"
    cat > "$binary" <<SCRIPT
#!/bin/sh
[ "\$1" = --build-revision ] || exit 2
[ "\$XCURSOR_THEME" = Bibata-Material-Noir-Light ] && [ "\$XCURSOR_SIZE" = 24 ] || exit 3
case "\$XCURSOR_PATH" in "$fixture/state/icons:"*) ;; *) exit 4 ;; esac
case ":\$XDG_DATA_DIRS:" in *:/var/lib/flatpak/exports/share:*) ;; *) exit 5 ;; esac
printf '%s\\n' '$profile'
SCRIPT
    chmod +x "$binary"
done

test "$(XDG_DATA_DIRS=/usr/share "$fixture/start" --build-revision)" = release
printf '%s\n' debug > "$fixture/state/installed-profile"
test "$("$fixture/start" --build-revision)" = debug
printf '%s\n' release > "$fixture/state/installed-profile"
test "$("$fixture/start" --build-revision)" = release

entry=$("$fixture/install-session" --print)
printf '%s\n' "$entry" | grep -Fxq 'Name=LarpStation'
mv "$fixture/rust/target/release/larpstation" "$fixture/rust/target/release/ps5-wc"
test "$("$fixture/start" --build-revision)" = release
exec_value=$(printf '%s\n' "$entry" | sed -n 's/^Exec=//p')
test "$exec_value" = "$fixture/start --session-picker"

# Substitute the harmless version probe for native startup. Debian 13's
# wrapper expands the same single command-line argument unquoted.
command_line="${exec_value% --session-picker} --build-revision"
test "$(sh -c 'exec $1' sddm "$command_line")" = release

# Reproduce both old greeter shortcuts, including desktop quoting for spaces.
checkout="$fixture/Example Checkout"
wayland="$fixture/wayland-sessions"
x11="$fixture/xsessions"
mkdir -p "$checkout" "$wayland" "$x11" "$fixture/mock"
cp "$source_dir/install-session" "$checkout/"
cat > "$fixture/mock/sudo" <<'SCRIPT'
#!/bin/sh
set -eu
test "$1" = rm && test "$2" = -- || exit 2
case "$3" in
    "$FIXTURE"/wayland-sessions/larp-in.desktop|"$FIXTURE"/xsessions/larp-in.desktop) rm -- "$3" ;;
    *) exit 2 ;;
esac
SCRIPT
chmod +x "$fixture/mock/sudo"
clean() {
    PATH="$fixture/mock:$PATH" FIXTURE="$fixture" PS5_WC_SESSION_DIR="$wayland" \
        "$checkout/install-session" --clean-switch-sessions "$@"
}
"$checkout/install-session" --print > "$wayland/larpstation.desktop"
for dir in "$wayland" "$x11"; do
    mode=--larp-in
    if [ "$dir" = "$x11" ]; then mode=--larp-in-x11; fi
    sed -e 's/^Name=.*/Name=Larp-In/' -e 's/^Comment=.*/Comment=Choose Larp-In for the next startup/' \
        -e "s/--session-picker$/$mode/" "$wayland/larpstation.desktop" > "$dir/larp-in.desktop"
done
test "$(clean --dry-run | grep -c 'Would remove obsolete Larp-In session')" = 2
test -f "$wayland/larp-in.desktop" && test -f "$x11/larp-in.desktop"
clean
clean
test ! -e "$wayland/larp-in.desktop"
test ! -e "$x11/larp-in.desktop"
"$checkout/install-session" --print | cmp - "$wayland/larpstation.desktop"
# Preserve foreign files, edited entries and symlinks.
printf 'Name=Larp-In\nExec=/other/start --larp-in\n' > "$wayland/larp-in.desktop"
ln -s "$wayland/larpstation.desktop" "$x11/larp-in.desktop"
clean
test -f "$wayland/larp-in.desktop"
test -L "$x11/larp-in.desktop"
printf '%s\n' 'Session launcher tests passed.'
