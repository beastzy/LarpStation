#!/bin/sh
# Opt-in network check. Resolve the installer's actual package lists in
# disposable containers without a host mount, a GPU or elevated privileges.
set -eu
cd "$(dirname -- "$0")/.."
case ${1:-} in
    debian:12-slim|debian:13-slim|ubuntu:24.04|ubuntu:26.04|fedora:43|archlinux:base) ;;
    *) echo 'Specify debian:12-slim, debian:13-slim, ubuntu:24.04, ubuntu:26.04, fedora:43 or archlinux:base.' >&2; exit 2 ;;
esac
case ${2:-full} in full|desktop|greeter) ;; *) exit 2 ;; esac
{
    sed -n '/^check_apt_candidates() {$/,/^}$/p; /^install_dependencies() {$/,/^}$/p' install.sh
    cat <<'CHECK'
set -eu
theme=yes
theme_only=false
sddm_package=sddm
dry_run=false
wayland_greeter=false
case "$1" in desktop) theme=no ;; greeter) theme_only=true ;; esac
die() { echo "$*" >&2; exit 1; }
install_theme_search() { :; } # optional
run() {
    [ "$1" = sudo ] || exit 2
    shift
    tool=$1
    shift
    case "$tool" in
        apt-get)
            if [ "$1" = update ]; then
                apt-get -o Acquire::Languages=none -o APT::Update::Error-Mode=any update
            else
                apt-get -s "$@"
            fi ;;
        dnf)
            [ "$1 $2" = "install -y" ] || exit 2
            shift 2
            LC_ALL=C dnf --assumeno install "$@" > /tmp/plan 2>&1 || {
                cat /tmp/plan
                grep -q "^Transaction Summary" /tmp/plan
            } ;;
        pacman) pacman -Sy --noconfirm && pacman --print "$@" ;;
        *) exit 2 ;;
    esac
}
install_dependencies
CHECK
} | docker run --rm -i --cpus=1 --memory=1g --security-opt=no-new-privileges "$1" sh -s -- "${2:-full}"
