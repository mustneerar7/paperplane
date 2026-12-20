#!/bin/sh
# Rebuilds packaging/macos/dmg-background.tiff. Run it after changing dmg-background.svg.
set -eu
cd "$(dirname "$0")/../packaging/macos"

dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

sips -s format png -z 360 660 dmg-background.svg --out "$dir/1x.png" >/dev/null
sips -s format png -z 720 1320 dmg-background.svg --out "$dir/2x.png" >/dev/null
tiffutil -cathidpicheck "$dir/1x.png" "$dir/2x.png" -out dmg-background.tiff 2>/dev/null
