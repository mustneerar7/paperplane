# Decisions (checked 2026-12-13)

## Toolchain
- The machine runs rustc and cargo 1.100.1 from Homebrew, with clippy and rustfmt but no rustup.
- Only Xcode Command Line Tools are installed, and `xcrun metal` is missing.

## UI framework: GPUI 0.3.0 from crates.io
- Use `gpui = "0.3.0"` plus `gpui_platform = "0.3.0"`, both Apache-2.0.
- In 0.3 the app starts with `gpui_platform::application()`, not `Application::new()`.
- GPUI follows the latest stable Rust and promises no MSRV, so we keep the toolchain current.
- The macOS backend compiles Metal shaders with `xcrun metal` at build time.
- We enable `gpui_platform`'s `runtime_shaders` feature so the build works without full Xcode.
- Dropping `runtime_shaders` once full Xcode is installed gives faster startup for release builds.
- Start the app with `Application::new_inaccessible`, since GPUI 0.3's accessibility adapter crashes when a window closes itself.
- The crash is an AppKit `NSRangeException` in `_NSTouchBarFinderObservation`: dropping the adapter resets the view's class while AppKit still observes it.
- Nothing is lost yet, as no element declares a role, but VoiceOver support needs a GPUI where this is fixed.
- GPUI's own `examples/testing.rs` is a counter with actions, focus and tests, and it is our reference.

## UI add-ons: deferred
- `gpui-component 0.13` depends on `gpui-pre =0.3.16`, a different package from `gpui 0.3.0`.
- A hello-world counter needs no widget library, so we revisit this when the mail UI starts.
- `gpui-tokio-bridge 0.1` targets GPUI 0.2.2, so we write our own small bridge.

## Async runtime boundary
- GPUI runs its own executor, while reqwest and the Gmail stack need tokio.
- Core owns one multi-thread tokio runtime, and the UI never calls tokio directly.
- Results come back through `futures::channel::oneshot`, which any executor can await.
- Live events use `tokio::sync::broadcast`, whose receivers do not need a tokio runtime.

## Database: Diesel 2.4.1 on bundled SQLite
- Use `diesel` with features `sqlite`, `r2d2` and `returning_clauses_for_sqlite_3_35`.
- Use `diesel_migrations 2.4.0` with `embed_migrations!` so the schema ships inside the binary.
- Use `libsqlite3-sys` with the `bundled` feature, at the version Diesel resolves to (0.40 worked).
- A local prototype passed tests for in-memory DBs, WAL, foreign keys, FTS5 and upsert with RETURNING.
- Diesel is synchronous, so core calls it inside `spawn_blocking` on its tokio runtime.
- SeaORM 2.0.4 was rejected because it pulls in sqlx and checks less at compile time.
- sqlx 0.9 was rejected because it is not an ORM and its macros need a live DB or offline data.
- rusqlite 0.44 was rejected because the brief asked for an ORM-style layer.

## Mail protocol for Gmail: REST API, not IMAP
- The Gmail API gives native labels, threads and `historyId` incremental sync.
- IMAP with XOAUTH2 needs the broad `https://mail.google.com/` scope.
- IMAP and SMTP stay the plan for non-Gmail providers behind the same `MailProvider` trait.

## Auth and secrets
- Google sign-in uses a Desktop OAuth client, the system browser, a loopback redirect and PKCE S256.
- `oauth2 5.0.0` handles PKCE, state and URL building.
- `oauth2 5.0.0` depends on reqwest 0.12, so we pin reqwest 0.12 workspace-wide to keep one copy.
- `gmail.modify` and `gmail.readonly` both allow `users.settings.sendAs.list`, so importing a signature needs no new consent.
- Refresh tokens live in the macOS Keychain through `keyring 4.2`, never in SQLite.
- `keyring 4.2`'s default `v1` feature keeps the classic `Entry` API on the native Keychain store.
- The Google client id and secret come from a local config file that git ignores, or else from the build.
- `scripts/build-dmg.sh` compiles them in from `.env`, since Google does not treat a Desktop client's secret as confidential.

## Other crates
- tokio 1.54, futures 0.3, thiserror 2, anyhow 1, tracing 0.1 and tracing-subscriber.
- directories 6 resolves the data and config folders.
- serde and serde_json handle Gmail API payloads, and mail-parser 1.0 handles raw messages.
- mail-builder 2.0, from the authors of mail-parser, builds the messages core sends.
- The db crate uses serde_json to store a draft's formatted body, so core keeps no serde derives.
- unicode-segmentation 1.14 finds grapheme boundaries for text input, and GPUI already depends on it.

## Attachments (checked 2026-12-19)
- Gmail's API description gives `messages.send` an upload path, `/upload/gmail/v1/users/{userId}/messages/send`.
- That upload accepts `message/*` and at most 36,700,160 bytes.
- Google's upload guide lists `uploadType` as `media`, `multipart` or `resumable`, and suggests the first for 5 MB or less.
- A `multipart` upload is `multipart/related`, with a JSON part and then a `message/rfc822` part of raw bytes.
- Gmail adds a message to a thread only with `threadId`, RFC 2822 reply headers and a matching subject.
- Gmail's help gives 25 MB as the attachment limit for personal accounts, and Workspace admins set their own.
- `format=metadata` returns ids, labels and headers only, so sync cannot see whether a message has files.
- Received files are read from the `format=raw` download by position, so no attachment ids are stored.
- mail-parser 1.0 leaves pictures in the text of mail without HTML out of `attachments()`, so they are added to the list.
- mail-parser parses at most 10,000 parts of a message by default.
- A draft's files are copies in a folder beside the database, and SQLite holds only their details.
- BLOBs in SQLite were rejected, since the database file would grow with every big draft and not shrink by itself.
- mime_guess 2.0 guesses a picked file's type from its extension.
- GPUI 0.3 ignores a file drop that follows a key press until the mouse moves, so the compose window passes it a move.
- GPUI 0.3's test platform panics on `reveal_path`, so tests record what the thread window would open or reveal.
- Not yet checked: that the API takes 25 MB of files for a personal account, and `threadId` in a multipart upload.

## Updates (checked 2026-12-22)
- This repository's GitHub Releases hosts the updates, which works once the repository is public.
- One minisign signature on the feed covers the version and the hash of every file.
- The signing key stays on the developer's computer, so GitHub alone cannot ship an update.
- We write our own updater, because neither existing crate we read does all that we need.
- velopack 1.2.161 checks the hash of a package, but we found no signature check in it.
- cargo-packager-updater 0.2.3 checks minisign signatures, but its last release was in July 2025.
- minisign-verify 0.3.2 only verifies, so the app contains no code that could sign.
- The 0.1.87 release is signed ad hoc, and its designated requirement is the hash of that build.
- We are not buying certificates until enough people use the app, and updates install without them.
- GPUI 0.3's `App::restart` waits for the process to end, and then opens the path it was given.
- GPUI 0.3 polls the quit hooks' futures after it drops the windows, and waits 200 ms for them.
- Tested on macOS 27.3: the login Keychain refuses the next build of a self-signed app, as its partition list holds the build's hash.
- Tested on macOS 27.3: any build may delete a Keychain item and save it again, without a prompt.
- Tested on macOS 27.3: an app in `/Applications` replaces itself without a prompt, signed ad hoc or self-signed.
- Not yet checked: the same for an app that came through a browser and "Open Anyway".
- Microsoft calls self-signed certificates unsuitable for public distribution, so Windows gets none either.

## Windows (checked 2026-12-23)
- These come from reading GPUI 0.3's source and from a type check on a Mac, and not from running on Windows.
- `cargo clippy` for `x86_64-pc-windows-msvc` passes on all crates and tests, with a stand-in for the C compiler.
- GPUI's release build compiles its shaders with `fxc.exe`, which only runs on Windows, so release builds need a Windows machine.
- GPUI draws no window buttons on Windows, and `start_window_move` and `titlebar_double_click` do nothing there.
- `window_control_area` marks an area as a window button or as a bar to drag, and GPUI passes that to Windows.
- `KeyBinding::new` rejects `secondary-` and panics, while `KeyBinding::load` accepts it.
- Windows reports Ctrl+Shift+8 as Ctrl and `*`, and only `KeyBinding::load` changes the shortcut to match.
- `hide_other_apps` and `unhide_other_apps` are `unimplemented!()` on Windows.
- `File::try_lock` is in std since Rust 1.89, so one running copy needs no crate and no unsafe code.
- Not yet checked: that `activate_window` brings the app to the front when another program has the focus.

## Search (checked 2026-12-30)
- Title search uses `LIKE` on `threads.subject`, and not the `messages_fts` index.
- Timed in the `sqlite3` 3.54 shell with 25,000 threads and 50,000 messages, on the tables of the first mail migration.
- `LIKE` took under 1 ms when every title matched, as it stops at a full page, and 10 ms when none did.
- FTS5 took 40 ms for a word in every title, since it collects all matches before it sorts them by date.
- FTS5 found "Café" for `cafe` and "ÉCOLE" for `école`, which `LIKE` does not.
- FTS5 only matches from the start of a word, so it missed `案内` in "請求書のご案内".
- FTS5 indexes each message's subject, which can differ from the title that the thread shows.
- `messages_fts` stays for a later search of senders and text.

## Crate names
- Package names carry a prefix (`paperplane-core`), because a crate called `core` would shadow std's `core`.
