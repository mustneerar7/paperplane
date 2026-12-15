//! A minimal colour palette, stored as a GPUI global.

use gpui::{App, Global, Hsla, rgb};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Theme {
    pub(crate) background: Hsla,
    pub(crate) surface: Hsla,
    #[expect(dead_code, reason = "buttons stay unstyled on hover for now")]
    pub(crate) surface_hover: Hsla,
    pub(crate) text: Hsla,
    pub(crate) text_muted: Hsla,
    #[expect(dead_code, reason = "nothing is accented yet")]
    pub(crate) accent: Hsla,
    pub(crate) attention: Hsla,
}

impl Global for Theme {}

impl Theme {
    #[allow(
        dead_code,
        reason = "one theme is installed until it follows the system"
    )]
    pub(crate) fn dark() -> Self {
        Self {
            background: rgb(0x16171a).into(),
            surface: rgb(0x23252b).into(),
            surface_hover: rgb(0x2e3138).into(),
            text: rgb(0xe8e9ed).into(),
            text_muted: rgb(0x9a9ea8).into(),
            accent: rgb(0xffffff).into(),
            attention: rgb(0xe3a23b).into(),
        }
    }

    #[allow(
        dead_code,
        reason = "one theme is installed until it follows the system"
    )]
    pub(crate) fn light() -> Self {
        Self {
            background: rgb(0xf7f7f8).into(),
            surface: rgb(0xebecef).into(),
            surface_hover: rgb(0xdfe0e5).into(),
            text: rgb(0x18191c).into(),
            text_muted: rgb(0x5f636c).into(),
            accent: rgb(0x000000).into(),
            attention: rgb(0xb7701c).into(),
        }
    }

    pub(crate) fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}
