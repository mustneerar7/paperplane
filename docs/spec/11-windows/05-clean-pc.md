# Step 05 — Starting on a clean PC

## What
- Building Microsoft's C runtime into the program.

## Why
- By default the program needs `VCRUNTIME140.dll`, which Windows does not come with.
- Without it the app does not start, and Windows only shows an error about the missing file.
- Computers of developers and of CI have the file, so nobody would notice before a user does.

## What we want
- One `.exe` that starts on a fresh Windows without installing anything else.

## Algorithm

### 1. Setting
- In `.cargo/config.toml`, add `-C target-feature=+crt-static` for `x86_64-pc-windows-msvc`.
- The `cc` crate reads the same setting, so SQLite and ring are built to match.
- Leave `RUSTFLAGS` unset in CI, since that variable replaces the setting instead of adding to it.

### 2. Check
- Run the lints and tests on Windows in `checks.yml`, and build and check the installer in the `build-windows` job of `ci.yml`, once they pass.
- Keep the installer before checking it, so there is one to try even when the check fails.
- After the release build in CI, list what the program needs with `dumpbin /dependents`.
- Fail when the list has `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll` or `MSVCP140.dll`.
- Libraries that come with Windows, such as `KERNEL32.dll` and `d3d11.dll`, are fine.
- `scripts/check-windows.ps1` does this, and the Release workflow runs it on the installer it publishes.

### 3. Tests
- Turn off line ending changes in `.gitattributes`, since tests compare files byte by byte.

### 4. Cost
- The program grows a little, and a fix in Microsoft's runtime needs a new release from us.
