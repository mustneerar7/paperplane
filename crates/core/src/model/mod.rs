//! Domain types shared by every layer.
//!
//! Types here are small, `Clone` and `Debug`, with no framework derives, so neither the UI
//! nor the database leaks its internals to the other.

mod setting;
mod time;

pub use setting::SettingKey;
pub use time::Timestamp;
