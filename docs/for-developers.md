# Instructions for Developers
It is a Cargo workspace of layered crates (core, db, gmail, secrets, ui, app), with Gmail as the first provider.

## Requirements

- Rust 1.100 (pinned in `rust-toolchain.toml`).
- Xcode Command Line Tools (macOS).

## Commands

```sh
cargo build                # build every crate
cargo run -p paperplane    # start the app
cargo test --workspace     # run all tests
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings   # what CI checks
```

The first build compiles GPUI and SQLite and takes a while: a cold `cargo build` took
about 1 minute 45 seconds (334 crates) on an Apple M1 with 8 cores. Later builds take seconds.

## Tests

- `cargo test --workspace` never goes online: Google is a local fake (wiremock), and the
  Keychain is an in-memory store. CI runs the tests with the network blocked except for
  localhost, so a test that reaches the internet fails.
- Checks against the real services are ignored by default. Run them by hand:
  - `cargo test -p paperplane -- --ignored --nocapture manual`: a whole Gmail sign-in
    through core and a first sync of the mailbox, saving to a throwaway database and a
    test Keychain entry it deletes again.
  - `PAPERPLANE_GOOGLE_CLIENT=<path to google-client.toml> cargo test -p paperplane-gmail
    -- --ignored --nocapture manual`: the sign-in alone, up to the checked account.
  - `cargo test -p paperplane-secrets -- --ignored`: a Keychain round trip.

  The sign-in tests open your browser and print only the email that signed in, plus counts
  and times for the sync.

## Running

- Data, including `paperplane.db`, lives in `~/Library/Application Support/dev.paperplane.Paperplane`.
- Logs go to the terminal and to `logs/paperplane.log` in that folder.
- `PAPERPLANE_HOME=/tmp/pp cargo run -p paperplane` keeps everything under `/tmp/pp` instead,
  for a throwaway run that starts from scratch.
- `RUST_LOG=debug cargo run -p paperplane` shows more; the default is `info` for Paperplane
  and `warn` for everything else.
- When launched from a terminal, the window may open behind it: click Paperplane in the Dock.

## Building a DMG

```sh
cp .env.example .env     # once, then fill in the Google client's id and secret
scripts/build-dmg.sh     # writes dist/Paperplane-<version>-<arch>.dmg
```

- The Google client is compiled into the app, so users need no `google-client.toml`. Anyone can
  extract it from the app; Google does not treat a Desktop client's secret as confidential.
- The build is for this Mac's processor only.
- The DMG is not notarised, as that needs a paid Apple Developer account. On another Mac, the
  first open is blocked: go to System Settings → Privacy & Security and choose **Open Anyway**.
- The Release workflow builds one on GitHub. Run by hand from the Actions tab, it keeps the DMG
  as an artifact of the run. It needs the two values from `.env` as repository secrets with the
  same names.
- Settings → About shows the version as `0.1.<number of commits>`, which `crates/app/build.rs`
  works out from git at build time. The DMG's name and its Finder version carry the same number.
- The icon is `packaging/macos/AppIcon.svg`. Run `scripts/make-icon.sh` after changing it.
- The DMG window's background is `packaging/macos/dmg-background.svg`. Run
  `scripts/make-dmg-background.sh` after changing it. The window size and icon positions are in
  `scripts/dmg-layout.py`; the build downloads two Python packages to write them.

## Releasing

Only the maintainer can release, as it takes the signing key. A release is for Macs with Apple
silicon.

1. On an up-to-date `main`, tag the commit with its version and push the tag:

   ```sh
   tag=v$(scripts/version.sh)
   git tag "$tag" && git push origin "$tag"
   ```

2. Wait for the Release workflow. It builds the DMG and puts it in a draft release.
3. Write the release notes in the draft on GitHub.
4. Run `scripts/publish-release.sh "$tag"`. It checks the DMG, shows what it will sign, and
   asks. After a yes it signs the feed, tests it with the updater's own code, and publishes.

The feed is `latest.json`, which installed apps read to find an update. An app trusts it only
with a signature from a key that was built into it.

To take a bad release back, make the last good one the latest again with
`gh release edit <tag> --latest`. Apps never go back to an older version, so anyone who already
has the bad one needs a new release with the fix.

### Setting it up once

1. Install the tools: `brew install gh minisign`, then `gh auth login`.
2. Make a signing key and a spare. Give each a password:

   ```sh
   mkdir -p ~/.minisign && chmod 700 ~/.minisign
   minisign -G -s ~/.minisign/paperplane.key -p ~/.minisign/paperplane.pub
   minisign -G -s ~/.minisign/paperplane-spare.key -p ~/.minisign/paperplane-spare.pub
   ```

   Move `paperplane-spare.key` to a place that is not on this Mac, and keep a backup of
   `paperplane.key`. If both are lost, installed apps can never be updated again.
3. Give GitHub the feed's address and the two public keys. They are not secret:

   ```sh
   gh variable set PAPERPLANE_UPDATE_FEED --body \
       "https://github.com/mustneerar7/paperplane/releases/latest/download/latest.json"
   gh variable set PAPERPLANE_UPDATE_KEYS --body \
       "$(sed -n 2p ~/.minisign/paperplane.pub),$(sed -n 2p ~/.minisign/paperplane-spare.pub)"
   ```

A build without these two values has no updater, which is what forks and local builds want.

### While the repository is private

- Installed apps cannot see the feed, so they find no update. Never build a GitHub token into
  the app to get around that: anyone with the app could read it.
- Releasing works as above, as the script downloads the draft with your own `gh` sign-in. It
  tests the signed feed and the DMG on a local server.
- GitHub does not attest builds of a private repository, so the script says that it skipped
  that check.

## Gmail sign-in

A build from `scripts/build-dmg.sh` has a Google OAuth client built in. Any other build signs in
to Gmail with your own, and a `google-client.toml` always wins over the built-in one:

1. In the Google Cloud console, enable the Gmail API and create an OAuth client of type
   **Desktop app**.
2. While the app is in Testing, add each Google account that will sign in as a test user
   (Google Auth Platform → Audience).
3. Put the client's id and secret in `google-client.toml` in the config folder
   (`~/Library/Application Support/dev.paperplane.Paperplane`, or `$PAPERPLANE_HOME/config`):

   ```toml
   client_id = "….apps.googleusercontent.com"
   client_secret = "…"
   ```

   The file is a secret: keep it out of git (`.gitignore` already lists it).
4. Start Paperplane and choose **Sign in with Google**. On Google's consent page, tick the
   box that lets Paperplane read your Gmail. If you miss it, Google asks once more.

Refresh tokens are kept in the macOS Keychain, under `dev.paperplane.Paperplane`.

### Stopping the Keychain prompts

Without a signature, macOS takes every rebuild for a new app and asks for your password
before it may read the Keychain. To stop that, run this once per Mac:

```sh
scripts/setup-dev-signing.sh
```

It puts a self-signed certificate, "Paperplane Development", in your login keychain, and
`cargo run` then signs the app with it. The first start asks once more: choose **Always
Allow**. A binary started without `cargo run` is not signed.

## Spec

The plan lives in [docs/spec/README.md](docs/spec/README.md).
