//! Paperplane UI: GPUI views and the app-wide store.
//!
//! Layer rule: the UI depends on core alone and never learns that SQLite exists.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod actions;
mod bridge;
mod store;
mod theme;
mod views;

use gpui::App;

use crate::theme::Theme;

// Grows a `core` parameter when the store arrives in step 03.
pub fn init(cx: &mut App) {
    cx.set_global(Theme::light());
}

pub fn run() {}
