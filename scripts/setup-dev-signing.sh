#!/bin/sh
# Run once per Mac. Puts a self-signed certificate in the login keychain, which
# run-signed.sh signs development builds with. To undo it, delete "Paperplane Development"
# in Keychain Access.
set -eu

identity="Paperplane Development"

if security find-certificate -c "$identity" >/dev/null 2>&1; then
    echo "\"$identity\" is already set up."
    exit 0
fi

umask 077
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

cat >"$dir/config" <<END
[req]
distinguished_name = name
x509_extensions = extensions
prompt = no
[name]
CN = $identity
[extensions]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
END
/usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -config "$dir/config" \
    -keyout "$dir/key.pem" -out "$dir/cert.pem" 2>/dev/null
# The password only exists because `security` cannot import a file without one.
/usr/bin/openssl pkcs12 -export -inkey "$dir/key.pem" -in "$dir/cert.pem" \
    -name "$identity" -out "$dir/identity.p12" -passout pass:setup
security import "$dir/identity.p12" -P setup -T /usr/bin/codesign >/dev/null

echo "Created \"$identity\". Now start the app with: cargo run -p paperplane"
