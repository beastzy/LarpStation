#!/usr/bin/env bash
# Build in a beta checkout with both origin/main and origin/beta available.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -m) == x86_64 ]] || { echo "This build targets x86-64 Linux." >&2; exit 1; }
dist="$PWD/dist"
out="$PWD/target/setup"
tools="$out/tools"
mkdir -p "$tools"
app=$(mktemp -d "$out/stage.XXXXXX")
trap 'rm -rf -- "$app"' EXIT
mkdir -p "$app/lib" "$app/ui"
fetch() {
    local name=$1 url=$2 digest=$3
    if ! echo "$digest  $tools/$name" | sha256sum -c - >/dev/null 2>&1; then
        curl -fsSL --retry 3 --proto '=https' --proto-redir '=https' -o "$tools/$name" "$url"
        echo "$digest  $tools/$name" | sha256sum -c -
    fi
}
fetch appimagetool https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage e8c1169c4af66c3184d7ee110713d4be04befe671fa358e2c1591ee840553b03
fetch runtime https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64 617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46
fetch SDL.tar.gz https://github.com/libsdl-org/SDL/releases/download/release-2.32.10/SDL2-2.32.10.tar.gz 5f5993c530f084535c65a6879e9b26ad441169b3e25d789d83287040a9ca5165
deb=https://deb.debian.org/debian/pool/main/g/glibc
fetch libc6.deb "$deb/libc6_2.36-9+deb12u14_amd64.deb" ba4f88f73dbc3ae9055f3c20f4523bfdbaf1ad13ff95e258924f77d20b4fbedf
fetch libc6-dev.deb "$deb/libc6-dev_2.36-9+deb12u14_amd64.deb" 0218fc2befcd784c1b0c6292c0a137ce89fad054efaa579ad083bee0f2c01aae
base="$tools/sys"
lib="$base/usr/lib/x86_64-linux-gnu"
sdl="$tools/SDL2-2.32.10"
(
    cd "$tools"
    chmod +x appimagetool
    ./appimagetool --appimage-extract >/dev/null
    # Link against bookworm without installing anything into the host sysroot.
    mkdir -p sys
    for file in libc6.deb libc6-dev.deb; do
        ar p "$file" data.tar.xz | tar -xJ -C sys
    done
    sed -i "s% /lib64/ld-linux-x86-64.so.2% $base/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2%; s% /lib/x86_64% $base/lib/x86_64%g; s% /usr/lib/x86_64% $base/usr/lib/x86_64%g" "$lib"/lib{c,m}.so
    if [[ ! -e "$sdl/build/.libs/libSDL2-2.0.so.0" ]]; then
        tar xf SDL.tar.gz
        cd "$sdl"
        CFLAGS="-O2 -fPIC -ffile-prefix-map=$PWD=SDL -isystem $base/usr/include/x86_64-linux-gnu -isystem $base/usr/include" \
          LDFLAGS="-L$lib" ./configure --disable-static --enable-shared --disable-video-kmsdrm \
            --disable-ibus --disable-fcitx --disable-jack --disable-sndio --disable-pipewire \
            --disable-oss --disable-esd --enable-pulseaudio-shared --disable-arts --disable-nas
        make -j4
    fi
)
cp "$sdl/build/.libs/libSDL2-2.0.so.0" "$app/lib/"
cp "$sdl/LICENSE.txt" "$app/lib/SDL-LICENSE"
fonts=${NOTO_DIR:-/usr/share/fonts/noto}
cp "$fonts"/NotoSans-{Light,Regular,Medium}.ttf "$fonts/NotoSansMono-Regular.ttf" "$app/ui/"
cp "${NOTO_LICENSE:-/usr/share/licenses/noto-fonts/LICENSE}" "$app/ui/Font-License"
cp installer/assets/{steam,red,spotify,pad}.png assets/ui/{settings_startup_gradient,library-wave}.png "$app/ui/"
cp assets/sfx/{PS5_Change,PS5_Select,PS5_Startup,Cancel,PS5_Home_Menu,Prompt_Enter}.mp3 assets/sfx/CREDITS.md "$app/ui/"
sed 's/#0053bf/#ffffff/g' docs/media/larpstation.svg | rsvg-convert -w 400 -o "$app/ui/mark.png"
sed 's/#0053bf/#ffffff/g' docs/media/larpstation.svg | rsvg-convert -w 40 -o "$app/ui/home-mark.png"
installer/badges.sh "$app/ui"
cp "$app/ui/badge0.png" "$app/larpstation-setup.png"
cp installer/{engine.py,askpass,larpstation-setup.desktop} install.sh "$app/"
installer/snapshot.sh "$app"
# Keep local source and Cargo paths out of both published executables.
[[ $(git rev-parse HEAD) == "$(cat "$app/beta")" ]] || { echo "Build from the origin/beta commit." >&2; exit 1; }
export RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$PWD=/src/larpstation --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
bin="$out/desktop/release/larpstation"
./build-rust --target-dir "$out/desktop" --release --locked
[[ $("$bin" --build-revision) == "$(cat "$app/beta")" ]]
install -m755 "$bin" "$app/larpstation"
export CARGO_TARGET_DIR="$out/cargo"
export RUSTFLAGS="$RUSTFLAGS -L native=$lib -C link-arg=-Wl,-rpath,\$ORIGIN/lib"
cargo build --release --locked --manifest-path installer/Cargo.toml
install -m755 "$CARGO_TARGET_DIR/release/larpstation-setup" "$app/AppRun"
for file in "$app/AppRun" "$app/lib/libSDL2-2.0.so.0"; do
    version=$(objdump -T "$file" | grep -oE 'GLIBC_[.0-9]+' | sort -Vu | tail -1)
    if [[ "$(printf '%s\n' "$version" GLIBC_2.36 | sort -V | tail -1)" != GLIBC_2.36 ]]; then
        echo "$file requires $version, check the build sysroot." >&2; exit 1
    fi
done
chmod -R a+rX "$app"
ARCH=x86_64 "$tools/squashfs-root/AppRun" --runtime-file "$tools/runtime" --no-appstream \
    --comp zstd --mksquashfs-opt=-processors --mksquashfs-opt=4 "$app" "$out/LarpStation-Installer-x86_64.AppImage"
cd "$out"
sha256sum LarpStation-Installer-x86_64.AppImage > LarpStation-Installer-x86_64.AppImage.sha256
mkdir -p "$dist"
install -m755 LarpStation-Installer-x86_64.AppImage "$dist/"
install -m644 LarpStation-Installer-x86_64.AppImage.sha256 "$dist/"
printf 'Built %s/LarpStation-Installer-x86_64.AppImage\n' "$dist"
