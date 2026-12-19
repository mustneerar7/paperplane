//! The window root and the views inside it.

mod account_menu;
mod components;
mod compose;
mod layout;
mod list_options;
mod navigation;
mod pages;
mod pull_to_refresh;
mod root;
mod settings;
mod sidebar;
mod sign_in;
mod sync_warning;
mod thread;

pub(crate) use components::{RecipientInput, RichEditor, TextInput};
pub(crate) use compose::ComposeView;
pub(crate) use navigation::label_look;
pub(crate) use root::RootView;
pub(crate) use settings::SettingsView;
pub(crate) use thread::ThreadView;
