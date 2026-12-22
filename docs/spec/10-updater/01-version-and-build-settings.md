# Step 01 — Version and build settings

## What
- One source for the version, and the settings that turn the updater on in a release build.

## Why
- The updater compares versions, and today only the `ui` crate knows the real one.
- The sources are public, so a build of them must not follow our releases unless we made it.

## What we want
- Settings, the log, the User-Agent, the bundle and the updater all use the same number.
- A plain `cargo run`, and a fork's build, have no updater at all.

## Algorithm

### 1. Version
- Move `build.rs` from `crates/ui` to `crates/app`, unchanged, so `app` gets `PAPERPLANE_VERSION`.
- Pass it to core through `CoreBuilder::version`, and read it back with `Core::version()`.
- Show `core.version()` in Settings → About.
- Use `PAPERPLANE_VERSION` for the start-up log line and the User-Agent.
- Keep the scheme `0.1.<number of commits>`, which `semver` parses and orders correctly.

### 2. Which commits may be released
- Release only from tags on `main`, since two branches can have the same number of commits.
- Never rewrite `main` after a release, since fewer commits would give a lower version.

### 3. Build settings
- Read `PAPERPLANE_UPDATE_FEED`, the feed's address, with `option_env!`.
- Read `PAPERPLANE_UPDATE_KEYS`, the public keys separated by commas, in the same way.
- Read `PAPERPLANE_APPLE_TEAM`, the Developer ID team, which step 08 checks new bundles against.
- Without a feed or a key, `app` registers no updater, as it registers no Gmail provider without a client.
- Fail the build when only one of the two is set, or when a key does not parse.

### 4. Where they come from
- Store the three as GitHub Actions variables, which a fork does not inherit.
- They are not secrets, so the feed's address and the keys may also be printed in the docs.
- Leave them out of `.env.example`, so a local DMG has no updater unless someone adds them.

### 5. Packages
- A deb, Flatpak or other package is built without the settings, so its package manager stays in charge.
