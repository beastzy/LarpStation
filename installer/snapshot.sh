#!/bin/sh
# A shallow checkout per channel. Only the unneeded tour images/videos are
# promised by the upstream remote. No personal configuration is packaged.
set -eu
out=$1
music=$(git hash-object assets/sfx/PS5_Home_Menu.mp3)
for branch in beta main; do
    git rev-parse --verify "origin/$branch^{commit}" > "$out/$branch"
done
{
    for branch in beta main; do
        rev=$(cat "$out/$branch")
        echo "$rev"
        git rev-parse "$rev^{tree}"
        git ls-tree -r -t "$rev" | awk -v music="$music" '$3 != music && ($2 == "tree" || $4 !~ /^docs\/media\//) {print $3}'
    done
} | LC_ALL=C sort -u | git pack-objects --threads=3 --stdout > "$out/desktop.pack"
