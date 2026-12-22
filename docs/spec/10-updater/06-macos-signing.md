# Step 06 — Signing on macOS

## What
- Signing the released app with an Apple Developer ID, and having Apple notarise it.

## Why
- Releases are signed ad hoc today, and macOS then knows an app only by the hash of that one build.
- Every update would look like a new app, and the Keychain would ask for the password again.
- A Developer ID keeps the same identity across versions, and ends the "Open Anyway" step for new users.

## What we want
- The Keychain keeps trusting Paperplane from one version to the next.
- A downloaded DMG opens without a warning.

## Algorithm

### 1. Certificate
- Join the Apple Developer Program, which costs 99 dollars a year.
- Create a "Developer ID Application" certificate, and keep a copy of its key offline.
- Create an App Store Connect API key for `notarytool`.

### 2. Building
- `scripts/build-dmg.sh` already takes the certificate's name in `SIGN_IDENTITY`.
- Add `--timestamp` to its `codesign` call when the identity is a Developer ID, since Apple requires it.
- Submit the app with `xcrun notarytool submit --wait`, and attach the ticket with `xcrun stapler staple`.
- Do both before the DMG and the update archive are made, so both carry the stapled app.
- Sign, notarise and staple the DMG as well.
- Without the notary key, skip these parts, so a local build works as it does now.

### 3. Update archive
- Write `Paperplane-<version>-<arch>.app.tar.gz` beside the DMG, from the same app.
- Set `COPYFILE_DISABLE=1` for `tar`, so it adds no `._` files that would break the signature.

### 4. Moving over
- The first version with the new signature makes the Keychain ask once more, and its notes should say so.
- Check that a second signed version reads the stored tokens without asking.
- Developer builds keep using the self-signed "Paperplane Development" certificate.

### 5. Until we have the certificate
- We are not buying a Developer ID for now, as decided on 2026-12-22, so sections 1 to 4 wait.
- `PAPERPLANE_APPLE_TEAM` stays empty, and macOS announces updates without installing them.

### 6. A self-signed certificate instead
- An app signed with one certificate of our own keeps its identity across versions, as our developer builds do.
- That may stop the Keychain prompt after each update, though the "Open Anyway" step stays for new users.
- Test it on a second Mac without the certificate, by updating by hand between two versions signed with it.
- If the Keychain stays quiet, sign releases with a certificate made for that, and keep its key in the `release` environment.
- Step 08 could then check for that certificate in place of an Apple team, if App Management allows the swap.
