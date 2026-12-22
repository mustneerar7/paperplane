#!/bin/sh
# Prints the version that Settings shows, which crates/app/build.rs works out the same way.
set -eu
cd "$(dirname "$0")/.."

version=$(cargo pkgid -p paperplane | sed 's/.*[#@]//')
if commits=$(git rev-list --count HEAD 2>/dev/null); then
    version="${version%.*}.$commits"
fi
echo "$version"
