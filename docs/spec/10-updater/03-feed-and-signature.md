# Step 03 — Feed and signature

## What
- `crates/updater` (`paperplane-updater`), with the feed's format, its download and its signature check.

## Why
- HTTPS only proves that GitHub sent a file, and not that we made it.
- One signature on the feed covers the version and every file's hash together.

## What we want
- A changed version, address, size or hash makes the whole feed invalid.
- An older feed that is served again never installs anything.

## Algorithm

### 1. Crate
- Depend on core, `reqwest`, `serde`, `serde_json`, `semver`, `sha2`, `minisign-verify`, `tokio` and `tracing`.
- Among our own crates it depends on core alone, and only `app` depends on it.

### 2. Address
- The feed is `https://github.com/mustneerar7/paperplane/releases/latest/download/latest.json`.
- GitHub points `latest` at the newest full release, and skips drafts and prereleases.
- The signature is at the same address plus `.minisig`.
- This is a plain download and not the GitHub API, so the API's limits do not apply.

### 3. Format
- `schema` is `1`, and a reader refuses a number it does not know.
- `version` is the release's version, and `notes_url` is its page.
- `notes` is what is new, in Markdown. It is optional, and releases up to 0.1.100 have none.
- `platforms` maps a target, such as `macos-aarch64`, to its file.
- Each file has `url`, `size`, `sha256` and an optional `min_os`.
- Point each `url` at the release's own tag, never at `latest`.
- Ignore unknown fields, so a later version can add some.

### 4. HTTP client
- Build a client of its own, since the shared one refuses redirects and GitHub's downloads need them.
- Follow at most 5 redirects, and only to HTTPS addresses.
- Send only `Paperplane/<version>` as the User-Agent, and no id of the user or the computer.
- Limit the feed to 64 KB and the request to 30 seconds.

### 5. Signature
- Check the feed's exact bytes with `minisign-verify` before parsing any of them.
- Accept a signature from any key in `PAPERPLANE_UPDATE_KEYS`, and refuse the legacy format.
- Build in two keys, the one in use and a spare kept offline, so losing one does not strand users.
- A release published between the two downloads makes them differ, so fetch both once more before failing.

### 6. Choosing
- Do nothing unless the feed's version is greater than `Core::version()`.
- Do nothing when the feed has no file for this target, and log it.
- Do nothing when `min_os` is newer than this system, so an old Mac is not given an app it cannot start.
- A 404 for the feed means that there is no update, as before the first release with a feed.

### 7. Limits of this design
- Someone who controls the network can hide a new release, but cannot forge one.
- Someone with the signing key can ship anything, and step 07 says who can reach it.
