# Instructions for Developers
It is a Cargo workspace of layered crates (core, db, gmail, secrets, ui, app), with Gmail as the first provider.

## Requirements

- Rust 1.100 (pinned in `rust-toolchain.toml`).
- Xcode Command Line Tools (macOS), or the Visual Studio C++ build tools with a Windows SDK.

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
- Only one copy runs per data folder. If Paperplane is already open, `cargo run` brings that one
  to the front and ends, so quit it first or set `PAPERPLANE_HOME`.
- `RUST_LOG=debug cargo run -p paperplane` shows more; the default is `info` for Paperplane
  and `warn` for everything else.
- When launched from a terminal, the window may open behind it: click Paperplane in the Dock.

## Trying the Windows app

Each release has `Paperplane-<version>-x86_64-setup.exe`. It installs for the current user, without
admin rights, and the app then updates itself. It is not signed, so Windows may warn when it
is opened: choose **More info**, then **Run anyway**.

Pull requests do not build it. To try one before a release, run the Release workflow by hand, which
publishes nothing, and download the installer at the bottom of the run.

Uninstalling keeps the mail in `%LOCALAPPDATA%\paperplane`, and the sign-in in the Credential
Manager.

## Building the Windows installer

On Windows, with PowerShell 7.4 or later:

```powershell
scripts\build-windows.ps1 -WithoutGoogle   # writes dist\Paperplane-<version>-x86_64-setup.exe
```

That app needs a `google-client.toml` in `%LOCALAPPDATA%\paperplane\Paperplane\config` to sign in.
Without `-WithoutGoogle` it builds in the Google client from the environment, like a release.
`scripts\check-windows.ps1 <installer>` installs, starts and uninstalls the app, so it only runs on
a PC that does not have Paperplane.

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
- The Release workflow builds one on GitHub. Run by hand from the Actions tab, it publishes
  nothing and keeps the DMG as an artifact of the run. It needs the two values from `.env` as repository secrets with the
  same names.
- Settings → About shows the version as `0.1.<number of commits>`, which `crates/app/build.rs`
  works out from git at build time. The DMG's name and its Finder version carry the same number.
- The icon is `packaging/macos/AppIcon.svg`. Run `scripts/make-icon.sh` after changing it.
- The DMG window's background is `packaging/macos/dmg-background.svg`. Run
  `scripts/make-dmg-background.sh` after changing it. The window size and icon positions are in
  `scripts/dmg-layout.py`; the build downloads two Python packages to write them.

## Releasing

GitHub does the whole release: a DMG for Macs with Apple silicon, and an installer for 64-bit
Windows.

1. End the pull request's description with the notes for users:

   ```md
   ## Release notes

   Paperplane now tells you when there is a new version.

   - **Update notice:** …
   ```

   Everything after that heading becomes the notes, up to 20 KB. They show on the release's
   page, where the workflow adds how to install, and in Settings → About under "What's new".
   About draws headings, lists, links and bold text, but no images.
2. Give the pull request the `release` label, and merge it.

Installed apps find the release within 6 hours, download it, and offer **Restart to update**.

CI tests the pull request, and the Release workflow does not repeat that. It checks that CI passed,
builds both apps and updates an installed app to each, signs the feed, checks it and the files with
the updater's own code, and publishes. A failure at any stage ends the release. A merge without the label publishes nothing.

Update the branch before you merge if `main` has moved, as CI only tested it with the older `main`.

- If you forgot the label or the notes, add them to the merged pull request, then choose
  **Re-run all jobs** on the merge's Release run.
- To try a release without publishing it, run the workflow by hand from the Actions tab. It
  does everything else, and keeps the DMG and the installer as artifacts.

The feed is `latest.json`, which installed Mac apps read to find an update. An app trusts it only
with a signature from a key that was built into it. The Windows app has no updater yet.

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

   Move `paperplane-spare.key` to a place that is not on this Mac and not on GitHub, and keep a
   backup of `paperplane.key`. If both are lost, installed apps can never be updated again.
3. Give GitHub the feed's address and the two public keys, which are not secret:

   ```sh
   gh variable set PAPERPLANE_UPDATE_FEED --body \
       "https://github.com/mustneerar7/paperplane/releases/latest/download/latest.json"
   gh variable set PAPERPLANE_UPDATE_KEYS --body \
       "$(sed -n 2p ~/.minisign/paperplane.pub),$(sed -n 2p ~/.minisign/paperplane-spare.pub)"
   ```

4. Give GitHub the signing key and its password, which are secret. The second command asks for
   the password:

   ```sh
   gh secret set PAPERPLANE_SIGNING_KEY < ~/.minisign/paperplane.key
   gh secret set PAPERPLANE_SIGNING_PASSWORD
   ```

5. Create the label: `gh label create release --description "Merging publishes a new version"`.

A build without the two variables has no updater, which is what forks and local builds want.

Whoever controls the GitHub account can publish an update that every installed app accepts, so
protect the account with a passkey.

### While the repository is private

- Installed apps cannot see the feed, so they find no update. Never build a GitHub token into
  the app to get around that: anyone with the app could read it.
- GitHub does not attest builds of a private repository, so the workflow skips that step.

### When the repository goes public

- Protect `main`: only pull requests, with CI passing, and no force pushes.
- Protect `v*` tags, so that a published one cannot be moved or deleted.
- Move the two signing secrets to an environment that only `main` can use.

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
