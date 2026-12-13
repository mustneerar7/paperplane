# Module 02 — Core (`paperplane-core`)

## What we are building
- The application's brain: domain types, services and the traits other layers implement.
- A tokio runtime and an event bus that every layer shares through one `Core` handle.

## Why
- Mail logic must be testable without a window, a real database or the network.
- Core defines interfaces ("ports"), and db, secrets and gmail provide the implementations ("adapters").
- This lets `ui` depend on `core` alone and never learn that SQLite exists.

## What we want
- `paperplane-core` depends on neither GPUI nor Diesel.
- A `Core` handle that is cheap to clone and offers services plus an event stream.
- A counter service, persisted through a settings port, that proves the layering in M0.

## Rules
- Public functions return core error and domain types, never library types.
- Services are async, and their results reach the UI through executor-neutral channels.
- Each port is a `Send + Sync` trait object held in an `Arc`.

## Module layout inside the crate
- `error.rs` holds the core error type.
- `model/` holds the domain types.
- `ports.rs` holds the repository and secret-store traits.
- `runtime.rs` holds the tokio runtime wrapper.
- `events.rs` holds the event enum and the bus.
- `services/` holds the counter service now, and accounts and sync later.
- `provider.rs` holds the auth and mail provider traits from M1 on.
- `lib.rs` holds the `Core` facade and its builder.

## Steps
- [01 — Crate skeleton](01-crate-skeleton.md)
- [02 — Errors](02-errors.md)
- [03 — Domain types](03-domain-types.md)
- [04 — Ports](04-ports.md)
- [05 — Runtime](05-runtime.md)
- [06 — Event bus](06-event-bus.md)
- [07 — Core facade and counter service](07-core-and-counter-service.md)
- [08 — Provider traits (M1)](08-provider-traits.md)
- [09 — Tests](09-tests.md)
