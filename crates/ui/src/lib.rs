//! Paperplane UI: GPUI views and the app-wide store.
//!
//! Layer rule: the UI depends on core alone and never learns that SQLite exists.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod actions;
mod bridge;
mod store;
mod theme;
mod views;

pub fn run() {}
