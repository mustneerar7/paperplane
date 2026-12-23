#!/bin/sh
# Rebuilds AppIcon.icns, and AppIcon.ico for Windows. Run it after changing AppIcon.svg. The one
# for Windows needs ImageMagick: brew install imagemagick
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

# Windows icons reach the edge, so this leaves out the margin that Apple's shape has.
sed 's/viewBox="0 0 1024 1024"/viewBox="92 92 840 840"/' AppIcon.svg >"$dir/windows.svg"
sips -s format png -z 1024 1024 "$dir/windows.svg" --out "$dir/windows.png" >/dev/null
magick "$dir/windows.png" -define icon:auto-resize=256,64,48,40,32,24,20,16 ../windows/AppIcon.ico
