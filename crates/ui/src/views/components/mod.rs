//! Atomic building blocks shared by the views, one per file.

mod avatar;
mod button;
mod card;
mod icon_circle;

pub(crate) use avatar::avatar;
pub(crate) use button::button;
pub(crate) use card::{card, card_row};
pub(crate) use icon_circle::icon_circle;
