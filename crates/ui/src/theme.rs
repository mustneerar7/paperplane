//! A minimal colour palette, stored as a GPUI global.
// Views read the theme from step 06.
#![expect(dead_code, reason = "views read the theme from step 06")]

use gpui::{App, Global, Hsla, rgb};

/// Every colour the UI uses; views never hard-code one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Theme {
    pub(crate) background: Hsla,
    pub(crate) surface: Hsla,
    pub(crate) surface_hover: Hsla,
    pub(crate) text: Hsla,
    pub(crate) text_muted: Hsla,
    pub(crate) accent: Hsla,
}

impl Global for Theme {}

impl Theme {
    // Accents are plain white on dark and black on light until a brand colour is chosen.
    pub(crate) fn dark() -> Self {
        Self {
            background: rgb(0x16171a).into(),
            surface: rgb(0x23252b).into(),
            surface_hover: rgb(0x2e3138).into(),
            text: rgb(0xe8e9ed).into(),
            text_muted: rgb(0x9a9ea8).into(),
            accent: rgb(0xffffff).into(),
        }
    }

    pub(crate) fn light() -> Self {
        Self {
            background: rgb(0xf7f7f8).into(),
            surface: rgb(0xebecef).into(),
            surface_hover: rgb(0xdfe0e5).into(),
            text: rgb(0x18191c).into(),
            text_muted: rgb(0x5f636c).into(),
            accent: rgb(0x000000).into(),
        }
    }

    pub(crate) fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}
