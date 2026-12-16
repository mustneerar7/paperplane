use gpui::{Hsla, Pixels, Styled, Svg, svg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IconName {
    Check,
    DotsThree,
    EnvelopeSimple,
    Hash,
    Minus,
    Moon,
    NotePencil,
    PaperPlaneTilt,
    Plus,
    Star,
    Sun,
    Tag,
    TagChevron,
    Trash,
    Tray,
    UserCircle,
    Warning,
    WarningOctagon,
}

impl IconName {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 18] = [
        Self::Check,
        Self::DotsThree,
        Self::EnvelopeSimple,
        Self::Hash,
        Self::Minus,
        Self::Moon,
        Self::NotePencil,
        Self::PaperPlaneTilt,
        Self::Plus,
        Self::Star,
        Self::Sun,
        Self::Tag,
        Self::TagChevron,
        Self::Trash,
        Self::Tray,
        Self::UserCircle,
        Self::Warning,
        Self::WarningOctagon,
    ];

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Check => "icons/check.svg",
            Self::DotsThree => "icons/dots-three.svg",
            Self::EnvelopeSimple => "icons/envelope-simple.svg",
            Self::Hash => "icons/hash.svg",
            Self::Minus => "icons/minus.svg",
            Self::Moon => "icons/moon.svg",
            Self::NotePencil => "icons/note-pencil.svg",
            Self::PaperPlaneTilt => "icons/paper-plane-tilt.svg",
            Self::Plus => "icons/plus.svg",
            Self::Star => "icons/star.svg",
            Self::Sun => "icons/sun.svg",
            Self::Tag => "icons/tag.svg",
            Self::TagChevron => "icons/tag-chevron.svg",
            Self::Trash => "icons/trash.svg",
            Self::Tray => "icons/tray.svg",
            Self::UserCircle => "icons/user-circle.svg",
            Self::Warning => "icons/warning.svg",
            Self::WarningOctagon => "icons/warning-octagon.svg",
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
