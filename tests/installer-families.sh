#!/bin/sh
# Run only dry runs, using temporary os-release fixtures and no package actions.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
fixture=$(mktemp -d)
trap 'rm -r -- "$fixture"' 0
for path in assets bin install-session; do ln -s "$root/$path" "$fixture/$path"; done
sed 's|/etc/os-release|"$root/os-release"|g' "$root/install.sh" > "$fixture/install.sh"
check() {
    printf 'ID=%s\nID_LIKE="%s"\n' "$1" "$2" > "$fixture/os-release"
    plan=$(sh "$fixture/install.sh" --dry-run --no-sddm-theme)
    printf '%s\n' "$plan" | grep -F -- "$3" >/dev/null
    printf '%s\n' "$plan" | grep -F -- '--release --jobs ' >/dev/null
}
unset CARGO_BUILD_JOBS
check arch '' 'sudo pacman'
check debian '' 'sudo apt-get'
check ubuntu debian 'sudo apt-get'
check fedora '' 'sudo dnf'
check derivative 'custom arch' 'sudo pacman'
check custom '' 'Using existing build dependencies'
if PKG_CONFIG_LIBDIR="$fixture" PKG_CONFIG_PATH= sh "$fixture/install.sh" --dry-run --no-sddm-theme > "$fixture/error" 2>&1; then
    exit 1
fi
grep 'Missing tools or pkg-config modules.*sdl3' "$fixture/error" >/dev/null
printf '%s\n' 'Installer family dry runs passed.'
