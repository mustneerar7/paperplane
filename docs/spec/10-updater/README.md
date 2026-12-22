# Module 10 — Updater (M5)

## What we are building
- An updater that finds a new release, downloads it, checks it, and installs it when the user restarts or quits.
- One shared pipeline for every system, with a small installer each for macOS, Windows and Linux.
- A release workflow that builds, signs and publishes what the updater reads.

## Why
- Users now have to notice a release, download the DMG and replace the app by hand.
- Paperplane can read and send people's mail, so a forged update would be a serious breach.

## What we want
- An update never interrupts the user, and never loses a draft or a message being sent.
- Nothing is installed unless our own key signed for it. The key is a GitHub secret, and step 07 says what that risks.
- A failed update leaves the installed version working.
- A build that someone makes from the public sources never replaces itself with ours.

## How it fits together
- GitHub Releases of this repository hosts the files, so there is no server to run.
- Each release carries `latest.json`, the feed, which lists the version and one file per system.
- `core` owns the schedule, the state and the `Updater` port.
- `crates/updater` implements the port: the feed, the download, the checks and the installers.
- `ui` shows the state and asks for a restart, and `app` wires the crate in.

## Scope limits for M5
- No delta updates, since the whole DMG is only 13 MB.
- No beta channel, no staged rollout and no forced updates.
- No downgrades, since an older version refuses a database that a newer one has migrated.
- No admin prompt: where the app cannot replace itself, it links to the download page.
- Copies from a package manager, such as deb or Flatpak, never update themselves.

## What already exists
- `scripts/build-dmg.sh` and the Release workflow build an arm64 DMG for each release.
- `crates/ui/build.rs` works out the real version, but the log and the User-Agent still say `0.1.0`.
- `db` backs up the database before it migrates, and refuses one with migrations it does not know.
- GPUI has `App::restart` and `App::set_restart_path` on all three systems.
- `ComposeView::save_all` already saves open drafts in the quit hook.

## What must happen first
- The repository must be public, since an installed app cannot download from a private one.
- macOS installs need a signature that stays the same across versions, and step 06 says why.
- Windows and Linux need the app itself to build and run there, which nothing checks today.

## Steps
- [01 — Version and build settings](01-version-and-build-settings.md)
- [02 — Core service](02-core-service.md)
- [03 — Feed and signature](03-feed-and-signature.md)
- [04 — Download and staging](04-download-and-staging.md)
- [05 — UI and restart](05-ui-and-restart.md)
- [06 — Signing on macOS](06-macos-signing.md)
- [07 — Release workflow](07-release-workflow.md)
- [08 — macOS installer](08-macos-installer.md)
- [09 — Windows installer](09-windows-installer.md)
- [10 — Linux installer](10-linux-installer.md)
- [11 — Tests](11-tests.md)

## Delivery order
- First steps 01 to 05 and step 07, which give a version that announces updates and links to them.
- Step 07 comes this early because it publishes the feed, and it needs no Apple account.
- Then steps 06 and 08, after which macOS installs updates, but only once we have a lasting signature.
- Steps 09 and 10 wait for a working build on each system, and not for steps 06 and 08.
- Step 11's tests are written with the step they cover.
- Users of 0.1.87 and earlier install the first version with an updater by hand.

## Open questions
- Is a self-signed certificate enough for macOS to install updates, as step 06 asks?
- Does macOS's App Management protection let the app replace its own bundle without a prompt?
- Should Windows install on a normal quit too, when signing out of Windows could cut it short?
- Which certificate signs the Windows installer, and does it stop the SmartScreen warning?
- Do we want Intel Macs, which only need one more build and one more entry in the feed?
