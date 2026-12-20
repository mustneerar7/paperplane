#!/bin/sh
# Rebuilds packaging/macos/AppIcon.icns. Run it after changing AppIcon.svg.
set -eu
cd "$(dirname "$0")/../packaging/macos"

dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
set="$dir/AppIcon.iconset"
mkdir "$set"

sips -s format png -z 1024 1024 AppIcon.svg --out "$dir/icon.png" >/dev/null
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z $size $size "$dir/icon.png" --out "$set/icon_${size}x${size}.png" >/dev/null
    sips -z $double $double "$dir/icon.png" --out "$set/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$set" -o AppIcon.icns
