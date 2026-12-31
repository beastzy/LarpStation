#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../dist"
d=$(mktemp -d "$PWD/trial.XXXXXX")
trap 'rm -rf -- "$d"' EXIT
(cd "$d" && ../LarpStation-Installer-x86_64.AppImage --appimage-extract >/dev/null)
mkdir -p "$d"/{sessions,bin}
cat > "$d/bin/sudo" <<'EOF'
#!/bin/sh
set -eu
test "$1" = -A && shift
echo "Isolated test   $*"
case "$1" in
 pacman|apt-get|dnf|udevadm) sleep 0.1 ;;
 install) case "$5" in
    /home/test/sessions/*.desktop) exec "$@" ;;
    /etc/udev/rules.d/*) : ;;
    *) exit 77 ;;
 esac ;;
 *) exit 98;;
esac
EOF
cat > "$d/bin/flatpak" <<'EOF'
#!/bin/sh
case "$1" in
    info) test -f "/home/test/$3" ;;
    install) touch "/home/test/$6" ;;
    remote-add) : ;;
    *) exit 17 ;;
esac
EOF
chmod +x "$d/bin/"*
bwrap --unshare-net --die-with-parent --ro-bind / / --tmpfs /home --tmpfs /tmp --tmpfs /run --tmpfs /var --dev /dev --proc /proc \
    --ro-bind "$d/squashfs-root" /run/app --bind "$d" /home/test --tmpfs /usr/share/wayland-sessions \
    --clearenv --setenv HOME /home/test --setenv PATH /home/test/bin:/usr/bin \
    --setenv PS5_WC_SESSION_DIR /home/test/sessions --setenv GIT_ALLOW_PROTOCOL file \
    --chdir /run/app /bin/bash -euc '
        python3 -I -u engine.py install --channel beta --avatar ui/badge1.png --app red --app spotify
        cd /home/test/.local/share/larpstation/beta
        test -s profile.png; test -f /home/test/com.ktechpit.red
        test -f /home/test/com.spotify.Client || command -v spotify
        test ! -e /home/test/com.valvesoftware.Steam
        test -z "$(git status --porcelain)"
        test "$(./start --build-revision)" = "$(cat /run/app/beta)"
        grep -q "refs/heads/beta" state/update-source.json
        grep -q "start --session-picker" /home/test/sessions/*.desktop
        cd /run/app
        python3 -B -c "from engine import *;unpack(\"main\",BASE / \"main\")"
        cd /home/test/.local/share/larpstation/main
        test -z "$(git status --porcelain)"
        test "$(git rev-parse HEAD)" = "$(cat /run/app/main)"
        echo "SANDBOX OK"
    '
