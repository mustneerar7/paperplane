#!/bin/sh
# Checks the app in a release's DMG, and writes the unsigned feed for it beside the DMG:
#
#     scripts/release-feed.sh dist/Paperplane-0.1.120-arm64.dmg
#
# The Release workflow runs it, with the update settings and the release notes that the DMG was
# built with.
set -eu
cd "$(dirname "$0")/.."

fail() {
    echo "error: $*" >&2
    exit 1
}

[ $# -eq 1 ] || fail "usage: scripts/release-feed.sh <dmg>"
dmg=$1
: "${GITHUB_REPOSITORY:?}"
[ -n "${PAPERPLANE_UPDATE_FEED:-}" ] || fail "the variable PAPERPLANE_UPDATE_FEED is not set"
[ -n "${PAPERPLANE_UPDATE_KEYS:-}" ] || fail "the variable PAPERPLANE_UPDATE_KEYS is not set"
version=$(scripts/version.sh)

volume=$(mktemp -d)
trap 'hdiutil detach -quiet "$volume" 2>/dev/null || true; rmdir "$volume"' EXIT
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$volume" "$dmg"
app="$volume/Paperplane.app"
binary="$app/Contents/MacOS/paperplane"
built=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
min_os=$(plutil -extract LSMinimumSystemVersion raw "$app/Contents/Info.plist")

[ "$built" = "$version" ] || fail "the app is version $built instead of $version"
[ "$(lipo -archs "$binary")" = arm64 ] || fail "the app is not built for Apple silicon"
codesign --verify --strict "$app" || fail "the app's signature is broken"
# An app without them would never find another update.
grep -qaF "$PAPERPLANE_UPDATE_FEED" "$binary" || fail "the app has no feed built in"
grep -qaF "$PAPERPLANE_UPDATE_KEYS" "$binary" || fail "the app has no update keys built in"

releases="https://github.com/$GITHUB_REPOSITORY/releases"
jq -n \
    --arg version "$version" \
    --arg notes "$releases/tag/v$version" \
    --arg url "$releases/download/v$version/$(basename "$dmg")" \
    --argjson size "$(stat -f %z "$dmg")" \
    --arg sha256 "$(shasum -a 256 "$dmg" | cut -d ' ' -f 1)" \
    --arg min_os "$min_os" \
    --arg whats_new "${PAPERPLANE_RELEASE_NOTES:-}" \
    '{
        schema: 1,
        version: $version,
        notes_url: $notes,
        platforms: {
            "macos-aarch64": { url: $url, size: $size, sha256: $sha256, min_os: $min_os }
        }
    } + if $whats_new == "" then {} else { notes: $whats_new } end' | tee "$(dirname "$dmg")/latest.json"
