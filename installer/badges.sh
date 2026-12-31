#!/bin/sh
set -eu
target=$1
i=0
for colors in '75ebff 4161dc 161839' 'ffcf87 e66344 490f3b' 'e3e6fe 9496b4 25273b'; do
    set -- $colors
    {
        printf '<svg xmlns="http://www.w3.org/2000/svg" width="420" height="420"><defs><linearGradient id="gradient" x2="0.5" y2="1"><stop stop-color="#%s"/><stop offset="0.6" stop-color="#%s"/><stop offset="1" stop-color="#%s"/></linearGradient></defs>' "$1" "$2" "$3"
        echo '<circle cx="210" cy="210" r="208" fill="url(#gradient)"/><g transform="translate(84 107) scale(1.19)">'
        sed -n '/<g class/,/<\/g>/p' docs/media/larpstation.svg |sed 's/#0053bf/#ffffff/'
        echo '</g></svg>'
    } | rsvg-convert -o "$target/badge$i.png"
    i=$((i+1))
done
