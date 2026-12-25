# Step 07 — Release workflow

## What
- Building, signing and publishing every release on GitHub, when a pull request is merged.

## Why
- A release that takes one label is quick to make, and leaves no step to forget.
- Building on GitHub shows the public which commit a release came from.

## What we want
- Merging a pull request with the `release` label publishes a version, and any other merge does not.
- Users see a release only when all its files are there and have passed the app's own checks.

## Algorithm

### 1. Trigger
- Run `release.yml` for every push to `main`, and find the pull request that the commit came from.
- Stop without an error when there is none, or when it has no `release` label.
- Take the release notes from the "Release notes" part of its description, and fail when that is missing.
- Refuse notes over 20 KB, since they go into the feed and apps refuse one over 64 KB.
- A run by hand is a rehearsal, which does everything except publish.

### 2. Build
- Build nothing unless the pull request's CI passed, and do not repeat its lints and tests.
- Run one job per target: `build-mac` makes the DMG, and `build-windows` the installer.
- Give each job the Google client, the release notes and the updater's variables.
- `scripts/build-windows.ps1` writes the installer's part of the feed, and the signing job adds it to the Mac's.
- `scripts/release-feed.sh` checks that the app has the right version, and has the feed and the keys built in.
- It then writes `latest.json` from the file's name, size and hash, and the notes.
- Each build updates an installed app to what it made: `build-mac` replaces a small app with the one in the DMG.
- Use a Mac or Windows only for these builds, and Linux for every other job, as GitHub is often short of Macs.

### 3. Signing
- Start only when both builds have passed.
- Sign the feed with `minisign` in a job of its own, the only one that gets the key and its password.
- That job checks out no code and has no permissions, so neither our code nor a dependency can read the key.
- Download `minisign` itself with a pinned hash.

### 4. Publishing
- Run the updater's own checks on the signed feed and the files, from a local server and without any secrets.
- Refuse a version that is not newer than the latest release.
- Attest every file with `actions/attest-build-provenance`, once the repository is public.
- Create the tag and the release with all its files at once, and make it the latest.
- Download the public feed and compare it with the signed one, since that is what users will get.
- Only the publishing job has `contents: write`, and it runs none of the project's code.

### 5. Safety in a public repository
- Never use `pull_request_target`, so code from a fork never runs with secrets.
- Pin every action to a commit hash.
- The Windows build may restore a cache, which only runs on `main` can write, as it takes twice as long without one.
- Protect `main` with a ruleset that asks for a pull request and passing CI.
- Protect `v*` tags with a ruleset, so a published one cannot move.
- Move the signing secrets to an environment named `release` that only `main` can use.
- Rulesets need a public repository or GitHub Pro, so they wait until we go public.

### 6. Keys
- Create two `minisign` key pairs, each with a password.
- The main one is a GitHub secret, with a backup, and the spare is kept offline and never on GitHub.
- To change keys, release a version that trusts the new one first, and sign that with the old one.
- If the key leaks, do the same at once with the spare, and say so in the release notes.

### 7. What we accept
- The key was meant to stay on the developer's computer. We gave that up on 2026-12-22 for releases without a manual step.
- Whoever takes over the GitHub account can now publish an update that every app accepts.
- A passkey on the account makes that unlikely, and the spare key lets us recover the apps that a forged update has not reached.

### 8. A bad release
- Mark the last good release as latest again, so nobody else updates to the bad one.
- Fix users who already have it with a higher version, since there are no downgrades.
