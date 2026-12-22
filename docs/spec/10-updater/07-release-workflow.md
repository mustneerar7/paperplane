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
- Run one job per target. For now there is only `macos-aarch64`, whose file is the DMG.
- Give each job the Google client, the updater's variables and, from step 06 on, its own signing secrets.
- A last job attests every file with `actions/attest-build-provenance` and collects them into a draft release.
- It is the only job with `contents: write`, and runs none of the project's code.
- Skip the attestations while the repository is private, since GitHub offers them there only to Enterprise Cloud.

### 3. Safety in a public repository
- From step 06 on, keep the signing secrets in an environment named `release`, limited to `v*` tags and approved by hand.
- Never use `pull_request_target`, so code from a fork never runs with secrets.
- Pin every action to a commit hash, and restore no cache in the release jobs.
- Protect `v*` tags with a ruleset, so a published one cannot move.

### 4. Publishing
- Add `scripts/publish-release.sh <tag>`, which needs `gh` and `minisign`.
- Download the draft's files into an empty folder.
- Run `gh attestation verify` on each, with `--repo`, `--signer-workflow`, and `--source-ref` and `--source-digest` for this tag.
- Check that the app has the right version, and has the feed and the public key built in.
- Write `latest.json` from the files' names, sizes and hashes.
- Show the version, the targets and the hashes, and ask before signing.
- Sign it with `minisign`, and run the updater's own checks on the feed and the files from a local server.
- Upload the feed with its signature, and publish with `gh release edit --draft=false --latest`.
- Download the public feed and compare it with the signed one, since that is what users will get.

### 5. Keys
- Create two `minisign` key pairs, each with a password, and store the spare offline.
- To change keys, release a version that trusts the new one first, and sign that with the old one.
- If the key leaks, do the same at once with the spare, and say so in the release notes.

### 6. A bad release
- Mark the last good release as latest again, so nobody else updates to the bad one.
- Fix users who already have it with a higher version, since there are no downgrades.
