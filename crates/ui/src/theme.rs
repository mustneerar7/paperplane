//! A minimal colour palette, stored as a GPUI global.

use gpui::{App, Global, Hsla, WindowAppearance, rgb, rgba, transparent_black};
use paperplane_core::Appearance;

pub(crate) const BODY_FONT: &str = "Inter";
pub(crate) const HEADING_FONT: &str = "Raleway";

#[derive(Debug, Clone, Copy)]
pub(crate) struct Theme {
    pub(crate) is_dark: bool,
    pub(crate) background: Hsla,
    pub(crate) surface: Hsla,
    pub(crate) surface_hover: Hsla,
    pub(crate) surface_active: Hsla,
    pub(crate) border: Hsla,
    /// The lines between parts of the window. Hidden for now; use `border`'s colour to show them.
    pub(crate) divider: Hsla,
    pub(crate) text: Hsla,
    pub(crate) text_muted: Hsla,
    pub(crate) accent: Hsla,
    pub(crate) on_accent: Hsla,
    pub(crate) selection: Hsla,
    pub(crate) link: Hsla,
    pub(crate) attention: Hsla,
    pub(crate) star: Hsla,
    pub(crate) danger: Hsla,
}

impl Global for Theme {}

impl Theme {
    pub(crate) fn dark() -> Self {
        Self {
            is_dark: true,
            background: rgb(0x000000).into(),
            surface: rgb(0x23252b).into(),
            surface_hover: rgb(0x2e3138).into(),
            surface_active: rgb(0x3a3d45).into(),
            border: rgb(0x26272c).into(),
            divider: transparent_black(),
            text: rgb(0xe8e9ed).into(),
            text_muted: rgb(0x9a9ea8).into(),
            accent: rgb(0xffffff).into(),
            on_accent: rgb(0x000000).into(),
            selection: rgba(0x0a84ff66).into(),
            link: rgb(0x8ab4f8).into(),
            attention: rgb(0xe3a23b).into(),
            star: rgb(0xfacc15).into(),
            danger: rgb(0xf97066).into(),
        }
    }

    pub(crate) fn light() -> Self {
        Self {
            is_dark: false,
            background: rgb(0xffffff).into(),
            surface: rgb(0xebecef).into(),
            surface_hover: rgb(0xdfe0e5).into(),
            surface_active: rgb(0xd2d4da).into(),
            border: rgb(0xe4e4e7).into(),
            divider: transparent_black(),
            text: rgb(0x18191c).into(),
            text_muted: rgb(0x5f636c).into(),
            accent: rgb(0x000000).into(),
            on_accent: rgb(0xffffff).into(),
            selection: rgba(0x0a84ff40).into(),
            link: rgb(0x1a66d6).into(),
            attention: rgb(0xb7701c).into(),
            star: rgb(0xeab308).into(),
            danger: rgb(0xd92d20).into(),
        }
    }

    pub(crate) fn new(appearance: Appearance) -> Self {
        match appearance {
            Appearance::Light => Self::light(),
            Appearance::Dark => Self::dark(),
        }
    }

    pub(crate) fn system_appearance(cx: &App) -> Appearance {
        match cx.window_appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
        }
    }

    pub(crate) fn appearance(&self) -> Appearance {
        if self.is_dark {
            Appearance::Dark
        } else {
            Appearance::Light
        }
    }

    pub(crate) fn toggle(cx: &mut App) -> Appearance {
        let next = match Self::get(cx).appearance() {
            Appearance::Light => Appearance::Dark,
            Appearance::Dark => Appearance::Light,
        };
        cx.set_global(Self::new(next));
        cx.refresh_windows();
        next
    }

    pub(crate) fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }
}
