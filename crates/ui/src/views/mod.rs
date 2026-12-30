//! The window root and the views inside it.

mod account_menu;
mod components;
mod compose;
mod flock;
mod label_menu;
mod label_options;
mod layout;
mod list_options;
mod navigation;
mod new_label;
mod pages;
mod pull_to_refresh;
mod root;
mod search_field;
mod send_off;
mod settings;
mod sidebar;
mod sign_in;
mod sync_warning;
mod thread;

pub(crate) use components::{
    BodyText, Bold, BulletList, ClearFormatting, Heading1, Heading2, Italic, Link, NumberedList,
    Quote, Strikethrough, Underline,
};
pub(crate) use components::{RecipientInput, RichEditor, TextInput};
pub(crate) use compose::{ComposeView, SendMessage, ShowBcc, ShowCc};
pub(crate) use navigation::label_look;
pub(crate) use root::RootView;
pub(crate) use settings::SettingsView;
pub(crate) use thread::{Forward, Reply, ReplyAll, SaveFile, ThreadView};
