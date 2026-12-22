#!/bin/sh
# Signs and publishes the draft that the Release workflow made for a tag:
#
#     scripts/publish-release.sh v0.1.120
#
# The signing key is ~/.minisign/paperplane.key, or the file in PAPERPLANE_SIGNING_KEY, with its
# public key beside it as a .pub file. Needs an Apple silicon Mac, minisign, and gh signed in.
set -eu
cd "$(dirname "$0")/.."

fail() {
    echo "error: $*" >&2
    exit 1
}

[ $# -eq 1 ] || fail "usage: scripts/publish-release.sh <tag>"
tag=$1
version=${tag#v}
key=${PAPERPLANE_SIGNING_KEY:-$HOME/.minisign/paperplane.key}

for tool in gh jq minisign; do
    command -v "$tool" >/dev/null || fail "$tool is not installed"
done
[ -f "$key" ] || fail "there is no signing key at $key; see docs/for-developers.md"
[ -f "${key%.key}.pub" ] || fail "there is no public key at ${key%.key}.pub"
public=$(sed -n 2p "${key%.key}.pub")
[ -n "$public" ] || fail "${key%.key}.pub is not a minisign public key"
commit=$(git rev-parse -q --verify "refs/tags/$tag^{commit}") || fail "there is no tag $tag here"

repo=$(gh repo view --json nameWithOwner --jq .nameWithOwner)
private=$(gh repo view --json isPrivate --jq .isPrivate)
feed="https://github.com/$repo/releases/latest/download/latest.json"
dmg="Paperplane-$version-arm64.dmg"

work=$(mktemp -d)
trap 'hdiutil detach -quiet "$work/volume" 2>/dev/null || true; rm -rf "$work"' EXIT
files="$work/files"
mkdir "$files"

draft="$work/draft.json"
gh release view "$tag" --repo "$repo" --json isDraft,body,url >"$draft"
[ "$(jq .isDraft "$draft")" = true ] || fail "$tag is already published"
jq -e '.body // "" | test("\\S")' "$draft" >/dev/null ||
    fail "write the release notes first: $(jq -r .url "$draft")"

gh release download "$tag" --repo "$repo" --pattern "$dmg" --dir "$files"

if [ "$private" = true ]; then
    echo "Not checked where the DMG was built: GitHub attests no builds of a private repository."
else
    gh attestation verify "$files/$dmg" --repo "$repo" \
        --signer-workflow "$repo/.github/workflows/release.yml" \
        --source-ref "refs/tags/$tag" --source-digest "$commit"
fi

# An app without the feed or the key would never find another update.
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/volume" "$files/$dmg"
app="$work/volume/Paperplane.app"
binary="$app/Contents/MacOS/paperplane"
built=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
min_os=$(plutil -extract LSMinimumSystemVersion raw "$app/Contents/Info.plist")
[ "$built" = "$version" ] || fail "the app in the DMG is version $built"
[ "$(lipo -archs "$binary")" = arm64 ] || fail "the app is not built for Apple silicon"
codesign --verify --strict "$app" || fail "the app's signature is broken"
grep -qaF "$feed" "$binary" || fail "the app does not look for updates at $feed"
grep -qaF "$public" "$binary" || fail "the app does not trust the key $public"
hdiutil detach -quiet "$work/volume"

jq -n \
    --arg version "$version" \
    --arg notes "https://github.com/$repo/releases/tag/$tag" \
    --arg url "https://github.com/$repo/releases/download/$tag/$dmg" \
    --argjson size "$(stat -f %z "$files/$dmg")" \
    --arg sha256 "$(shasum -a 256 "$files/$dmg" | cut -d ' ' -f 1)" \
    --arg min_os "$min_os" \
    '{
        schema: 1,
        version: $version,
        notes_url: $notes,
        platforms: {
            "macos-aarch64": { url: $url, size: $size, sha256: $sha256, min_os: $min_os }
        }
    }' >"$files/latest.json"

echo
git log -1 --format='%h %s' "$commit"
cat "$files/latest.json"
echo
echo "To try it before anyone gets it, open $files/$dmg"
printf 'Sign and publish Paperplane %s? [y/N] ' "$version"
read -r answer || answer=
case "$answer" in
y | Y | yes) ;;
*) fail "nothing was published" ;;
esac

minisign -S -s "$key" -t "Paperplane $version" \
    -x "$files/latest.json.minisig" -m "$files/latest.json"

echo "Checking the release the way the app does"
checks=$(PAPERPLANE_RELEASE_FOLDER="$files" PAPERPLANE_RELEASE_KEY="$public" \
    cargo test --quiet --locked -p paperplane-updater --lib -- \
    --ignored manual_signed_release 2>&1) || fail "the app would refuse it: $checks"
# Cargo also succeeds when no test has that name.
case "$checks" in
*" 1 passed"*) ;;
*) fail "the check did not run: $checks" ;;
esac

gh release upload "$tag" --repo "$repo" --clobber \
    "$files/latest.json" "$files/latest.json.minisig"
gh release edit "$tag" --repo "$repo" --draft=false --latest

if [ "$private" = true ]; then
    echo "Published. No app sees it while the repository is private."
    exit 0
fi
# GitHub takes a moment to move the latest release.
for _ in 1 2 3 4 5 6 7 8 9 10; do
    if curl -fsSL "$feed" -o "$work/latest.json" &&
        curl -fsSL "$feed.minisig" -o "$work/latest.json.minisig" &&
        cmp -s "$work/latest.json" "$files/latest.json" &&
        cmp -s "$work/latest.json.minisig" "$files/latest.json.minisig"; then
        echo "Published. Apps will find it within a few hours."
        exit 0
    fi
    sleep 3
done
fail "$tag is published, but $feed does not have its feed"
