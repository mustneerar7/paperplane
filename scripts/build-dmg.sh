#!/bin/sh
# Builds dist/Paperplane.app and a DMG of it, with the window laid out by dmg-layout.py. The
# Google client comes from .env, or from the environment when there is no .env.
#
# SIGN_IDENTITY picks the certificate. By default it is the one from setup-dev-signing.sh, or
# an ad hoc signature without it. Neither is notarised, so other Macs warn at the first open.
set -eu
cd "$(dirname "$0")/.."

if [ -f .env ]; then
    set -a
    . ./.env
    set +a
fi
case "${PAPERPLANE_GOOGLE_CLIENT_ID:-}" in
*?.apps.googleusercontent.com) ;;
*)
    echo "error: PAPERPLANE_GOOGLE_CLIENT_ID is missing or wrong; see .env.example" >&2
    exit 1
    ;;
esac
if [ -z "${PAPERPLANE_GOOGLE_CLIENT_SECRET:-}" ]; then
    echo "error: PAPERPLANE_GOOGLE_CLIENT_SECRET is missing; see .env.example" >&2
    exit 1
fi
export PAPERPLANE_GOOGLE_CLIENT_ID PAPERPLANE_GOOGLE_CLIENT_SECRET

if [ -z "${SIGN_IDENTITY:-}" ]; then
    SIGN_IDENTITY="Paperplane Development"
    security find-certificate -c "$SIGN_IDENTITY" >/dev/null 2>&1 || SIGN_IDENTITY=-
fi

cargo build --release --locked -p paperplane

version=$(cargo pkgid -p paperplane | sed 's/.*[#@]//')
# The number Settings shows, which crates/app/build.rs works out the same way.
if commits=$(git rev-list --count HEAD 2>/dev/null); then
    version="${version%.*}.$commits"
fi
app=dist/Paperplane.app
dmg="dist/Paperplane-$version-$(uname -m).dmg"

rm -rf "$app" "$dmg"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/paperplane "$app/Contents/MacOS/"
cp packaging/macos/AppIcon.icns "$app/Contents/Resources/"
cp packaging/macos/Info.plist "$app/Contents/"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"

codesign --force --options runtime --sign "$SIGN_IDENTITY" "$app"
codesign --verify --strict "$app"

# The window layout names the background by its path on the mounted volume.
if [ -e /Volumes/Paperplane ]; then
    echo "error: eject the Paperplane disk image first" >&2
    exit 1
fi

work=$(mktemp -d)
trap 'hdiutil detach -quiet /Volumes/Paperplane 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir "$work/volume"
cp -R "$app" "$work/volume/"
ln -s /Applications "$work/volume/Applications"
cp packaging/macos/dmg-background.tiff "$work/volume/.background.tiff"

python3 -m venv "$work/venv"
"$work/venv/bin/pip" install --quiet --disable-pip-version-check ds_store==1.3.4 mac_alias==2.2.4

hdiutil create -quiet -volname Paperplane -srcfolder "$work/volume" -format UDRW "$work/writable.dmg"
hdiutil attach -quiet -nobrowse -noautoopen "$work/writable.dmg"
"$work/venv/bin/python" scripts/dmg-layout.py /Volumes/Paperplane
hdiutil detach -quiet /Volumes/Paperplane
hdiutil convert -quiet "$work/writable.dmg" -format UDZO -o "$dmg"

echo "Built $dmg"
