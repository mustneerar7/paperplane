//! Paperplane core: domain types, ports and services for the mail client.
//!
//! Layer rule: core depends on no other workspace crate and on neither GPUI nor Diesel,
//! so the UI and storage layers plug in through the ports defined here.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod error;
mod events;
mod model;
mod ports;
mod runtime;
mod services;

// Public re-exports go here as later steps add the types other crates need.
