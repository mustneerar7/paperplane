# Step 03 — Logging

## What
- `tracing` output to the terminal and to a log file.

## Why
- Sync and auth bugs happen in the background, and logs are the only way to see them.

## What we want
- Each run writes readable logs, filtered by `RUST_LOG`, and secrets never appear in them.

## Algorithm

### 1. Subscriber
- Use `tracing-subscriber` with an `EnvFilter`.
- Default the filter to `info` for our crates and `warn` for everything else.
- Write human-readable output to stderr.

### 2. File
- Also write to `<logs>/paperplane.log`.
- Add rolling and pruning later with `tracing-appender`, when log size starts to matter.

### 3. Panics
- Install a panic hook that logs the panic message and location before the default hook runs.

### 4. Secret hygiene
- Never log tokens, auth codes or full message bodies.
- Secret types print `***` in `Debug`, so careless `?field` logging stays safe.
