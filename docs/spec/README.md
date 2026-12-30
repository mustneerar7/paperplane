# Paperplane — Spec

## What we are building
- Paperplane is a native desktop email client written in Rust.
- The code is a Cargo workspace split into layers: core, db, ui, providers and a thin app binary.
- Gmail is the first provider, and every later provider plugs into the same core traits.

## Why we are building it this way
- Separate layers let us test mail logic without a window and swap the UI without touching storage.
- GPUI gives a GPU-rendered native UI with an explicit, observable state model.
- SQLite keeps all mail local, fast to search and usable offline.

## What we want first (milestone M0: scaffold)
- A blank window that says "Hello, world" and shows a counter with + and − buttons.
- The counter lives in a GPUI app-wide store that views observe and re-render from.
- The counter value travels UI → core → db and survives an app restart.
- No Gmail code yet, only the empty traits it will implement.

## Non-goals for now
- No styled component library, no themes beyond one palette, no mail UI.
- No packaging, signing or auto-update.

## How to read this spec
- Each numbered folder is one module of the plan.
- Each module folder has a README with its goal and an ordered list of step files.
- Each step file says what, why, what we want, then the algorithm as short bullets.
- Work the steps in order, and finish a module before starting the next one.

## Format rules for every spec file
- Every section is a heading followed by bullets.
- Every bullet is one sentence at most.
- No file is longer than 100 lines.

## Modules
- [01-workspace](01-workspace/README.md) — turn the stub into a multi-crate workspace.
- [02-core](02-core/README.md) — domain types, ports, runtime, event bus, services.
- [03-db](03-db/README.md) — SQLite through Diesel, migrations and repositories.
- [04-ui](04-ui/README.md) — GPUI app, global store, hello-world counter view.
- [05-app](05-app/README.md) — the binary that wires every layer together.
- [06-gmail-auth](06-gmail-auth/README.md) — Google sign-in with OAuth, PKCE and the Keychain.
- [07-gmail-sync](07-gmail-sync/README.md) — first inbox sync through the Gmail API.
- [08-compose](08-compose/README.md) — compose, format and send mail, with Cc, Bcc and signatures.
- [09-attachments](09-attachments/README.md) — attach, send, open, save and forward files.
- [10-updater](10-updater/README.md) — find, verify and install new versions on macOS, Windows and Linux.
- [11-windows](11-windows/README.md) — make the app usable on Windows.
- [12-search](12-search/README.md) — find threads by their title.

## Milestones
- M0 Scaffold: modules 01 to 05.
- M1 Gmail login: module 06.
- M2 First inbox: module 07.
- M3 Compose and send: module 08.
- M4 Attachments: module 09.
- M5 Updater: module 10.
- M6 Windows port: module 11.
- M7 Search: module 12.
- Later: full-text search, more providers, packaging.

## Decisions and verified facts
- Read [decisions.md](decisions.md) before starting, since it records versions and why each was picked.
