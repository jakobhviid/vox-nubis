#!/usr/bin/env bash
# The menu bar item's images (docs/mac-design.md, "Running in the background"), made from Linux's top bar icons, so
# the Mac's are the same drawings (linux/packaging/icons/draw.py): the symbolic cloud with its badges, which the app
# marks as a template for the menu bar to colour, and the blue cloud with its badges (Show in Color). Rendered at the
# menu bar's size, 18 points, at 1x and 2x, into mac/VoxNubis/Assets.xcassets. Needs rsvg-convert (librsvg2-tools);
# run it again when draw.py changes the icons, and commit what it writes.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
icons="$here/../linux/packaging/icons"
assets="$here/VoxNubis/Assets.xcassets"
points=18

command -v rsvg-convert >/dev/null || { echo "menu-bar-icons.sh: rsvg-convert is missing (librsvg2-tools)" >&2; exit 1; }

mkdir -p "$assets"
printf '{\n  "info" : {\n    "author" : "xcode",\n    "version" : 1\n  }\n}\n' > "$assets/Contents.json"

# name, source SVG, rendering intent
image() {
    local name=$1 source=$2 intent=$3 set="$assets/$1.imageset"
    rm -rf "$set"
    mkdir -p "$set"
    rsvg-convert -w "$points" -h "$points" "$icons/$source" -o "$set/$name.png"
    rsvg-convert -w $((points * 2)) -h $((points * 2)) "$icons/$source" -o "$set/$name@2x.png"
    cat > "$set/Contents.json" <<EOF
{
  "images" : [
    { "filename" : "$name.png", "idiom" : "mac", "scale" : "1x" },
    { "filename" : "$name@2x.png", "idiom" : "mac", "scale" : "2x" }
  ],
  "info" : { "author" : "xcode", "version" : 1 },
  "properties" : { "template-rendering-intent" : "$intent" }
}
EOF
}

image MenuBarCloud dev.hviid.VoxNubis-symbolic.svg template
image MenuBarColour dev.hviid.VoxNubis-tray.svg original
for state in unread call ringing; do
    title=${state^}
    image "MenuBarCloud$title" "dev.hviid.VoxNubis-$state-symbolic.svg" template
    image "MenuBarColour$title" "dev.hviid.VoxNubis-tray-$state.svg" original
done
echo "menu-bar-icons.sh: wrote $(find "$assets" -name '*.png' | wc -l) images into $assets"
