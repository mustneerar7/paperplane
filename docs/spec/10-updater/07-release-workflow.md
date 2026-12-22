# Step 07 — Release workflow

## What
- Building every file on GitHub, and publishing them with a signed feed from the developer's computer.

## Why
- Building on GitHub shows the public which commit a release came from.
- Signing by hand means that neither a stolen GitHub login nor a bad workflow can reach users.

## What we want
- A release takes a tag, a wait and one local command.
- Users see a release only when all its files are there.

## Algorithm

### 1. Trigger
- Rename `dmg.yml` to `release.yml`, and run it for `v*` tags.
- Fail when the tag is not `v` plus the version that `build.rs` works out, or is not on `main`.

### 2. Builds
- Run one job per target, starting with `macos-aarch64`.
- Give each job the Google client, the updater's variables and its own signing secrets.
- Attest every file with `actions/attest-build-provenance`.
- A last job collects the files into a draft release, and is the only one with `contents: write`.

### 3. Safety in a public repository
- Keep the signing secrets in an environment named `release`, limited to `v*` tags and approved by hand.
- Never use `pull_request_target`, so code from a fork never runs with secrets.
- Pin every action to a commit hash, and restore no cache in the release jobs.
- Protect `v*` tags with a ruleset, so a published one cannot move.

### 4. Publishing
- Add `scripts/publish-release.sh <tag>`, which needs `gh` and `minisign`.
- Download the draft's files into an empty folder.
- Run `gh attestation verify` on each, with `--repo`, `--signer-workflow` and `--source-ref` for this tag.
- Write `latest.json` from the files' names, sizes and hashes.
- Show the version, the targets and the hashes, and ask before signing.
- Sign it with `minisign`, upload it with its signature, and publish with `gh release edit --draft=false --latest`.
- Download the public feed and check its signature, since that is what users will get.

### 5. Keys
- Create two `minisign` key pairs, each with a password, and store the spare offline.
- To change keys, release a version that trusts the new one first, and sign that with the old one.
- If the key leaks, do the same at once with the spare, and say so in the release notes.

### 6. A bad release
- Mark the last good release as latest again, so nobody else updates to the bad one.
- Fix users who already have it with a higher version, since there are no downgrades.
