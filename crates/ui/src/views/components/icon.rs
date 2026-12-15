use gpui::{Hsla, Pixels, Styled, Svg, svg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IconName {
    Hash,
    Minus,
    Moon,
    NotePencil,
    PaperPlaneTilt,
    Plus,
    Sun,
    TagChevron,
    Trash,
    Tray,
    UserCircle,
}

impl IconName {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 11] = [
        Self::Hash,
        Self::Minus,
        Self::Moon,
        Self::NotePencil,
        Self::PaperPlaneTilt,
        Self::Plus,
        Self::Sun,
        Self::TagChevron,
        Self::Trash,
        Self::Tray,
        Self::UserCircle,
    ];

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Hash => "icons/hash.svg",
            Self::Minus => "icons/minus.svg",
            Self::Moon => "icons/moon.svg",
            Self::NotePencil => "icons/note-pencil.svg",
            Self::PaperPlaneTilt => "icons/paper-plane-tilt.svg",
            Self::Plus => "icons/plus.svg",
            Self::Sun => "icons/sun.svg",
            Self::TagChevron => "icons/tag-chevron.svg",
            Self::Trash => "icons/trash.svg",
            Self::Tray => "icons/tray.svg",
            Self::UserCircle => "icons/user-circle.svg",
        }
    }
}

// GPUI paints an SVG as a mask in its text colour, so without one nothing shows.
pub(crate) fn icon(name: IconName, size: Pixels, color: Hsla) -> Svg {
    svg()
        .path(name.path())
        .size(size)
        .flex_none()
        .text_color(color)
}

#[cfg(test)]
mod tests {
    use gpui::AssetSource;

    use super::*;
    use crate::assets::Assets;

    #[test]
    fn every_icon_is_embedded() {
        for name in IconName::ALL {
            assert!(
                Assets.load(name.path()).unwrap().is_some(),
                "{} is missing",
                name.path()
            );
        }
    }
}
