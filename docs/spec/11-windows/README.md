# Module 11 — Windows port (M6)

## What we are building
- The five changes without which Paperplane cannot be used on Windows.
- Window buttons, Ctrl shortcuts, no Mac-only actions, one running copy, and a program that starts on a clean PC.

## Why
- All the code compiles for Windows, but the window cannot be moved, resized to full or closed with the mouse.
- Every shortcut asks for the Windows key, so copy, paste and send do not work.
- A second start opens the same mail twice and deletes files that the first copy is using.

## What we want
- Someone who has only used Windows can read, write and send mail without noticing that the app began on a Mac.
- The Mac app looks and behaves as before, apart from step 04.
- Everything that differs by system can be tested on a Mac, except what Windows itself does.

## How it fits together
- `ui` asks `cx.platform_info().os` which system it runs on, since a test can set that and cannot set `cfg!`.
- `cfg` stays only where code does not compile elsewhere, as in `send_off.rs`.
- `app` owns the lock and the signal between two copies, and `ui` only brings a window to the front.
- `core`, `db`, `gmail` and `updater` do not change.

## Scope limits for M6
- 64-bit Intel and AMD PCs only, on Windows 10 or later.
- No installer, signing or updates, which stay in [module 10](../10-updater/09-windows-installer.md).
- No menu bar, since almost everything in it has a button or a shortcut elsewhere.

## Left for later, but before anyone else gets a build
- Mark saved files as coming from the internet, so that Windows checks them when they are opened.
- Use the system's proxy and certificates, which office networks and some antivirus programs need.
- Move the data from Roaming to Local AppData, before the first install makes that hard.
- Clean `< > " | ? *` and names such as `CON` out of the names of received files.
- Let clicks through the send-off's window, as the Mac does.
- Hide the console window, add the icon, replace Menlo, and say "Explorer" instead of "Finder".

## What already exists
- `cargo clippy` passes for `x86_64-pc-windows-msvc` on all crates and tests, checked from a Mac with a stand-in for the C compiler.
- GPUI has a Windows backend, and `keyring` stores secrets in the Credential Manager.
- Linking, starting the app and running the tests on Windows have never been tried.

## What must happen first
- A CI job on `windows-latest` that builds, tests and keeps the `.exe`, as nothing here can be proven without it.
- A real or virtual Windows computer for step 06's manual check.

## Steps
- [01 — Title bar](01-title-bar.md)
- [02 — Shortcuts](02-shortcuts.md)
- [03 — Mac-only actions](03-mac-only-actions.md)
- [04 — One running copy](04-one-running-copy.md)
- [05 — Starting on a clean PC](05-clean-pc.md)
- [06 — Tests](06-tests.md)

## Delivery order
- First step 05, which is the smallest and is needed to try the others on a second computer.
- Then steps 03 and 02 together, since both change the list of shortcuts.
- Then step 01, and step 04 last, as they do not depend on each other.
- Step 06's tests are written with the step they cover.

## Open questions
- Should one running copy apply to the Mac too, as step 04 proposes?
- Should the empty strip above the sidebar show the app's name on Windows, where no buttons fill it?
- Should Ctrl+Q quit, or only Alt+F4 and the close button, as in many Windows apps?
