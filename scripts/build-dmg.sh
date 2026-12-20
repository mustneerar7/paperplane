#!/bin/sh
# Builds dist/Paperplane.app and a DMG of it. The Google client comes from .env, or from the
# environment when there is no .env.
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

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"
hdiutil create -quiet -volname Paperplane -srcfolder "$staging" -format UDZO "$dmg"

echo "Built $dmg"
