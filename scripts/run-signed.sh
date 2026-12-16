#!/bin/sh
# Cargo starts every binary through this. The app is signed first, if setup-dev-signing.sh
# has been run: the Keychain takes an unsigned build for a new app after every rebuild, and
# asks for the password again.

identity="Paperplane Development"

if [ "$(basename "$1")" = paperplane ] &&
    security find-certificate -c "$identity" >/dev/null 2>&1; then
    codesign --force --sign "$identity" --identifier dev.paperplane.Paperplane "$1" 2>/dev/null ||
        echo "warning: could not sign $1, so the Keychain may ask for your password" >&2
fi
exec "$@"
