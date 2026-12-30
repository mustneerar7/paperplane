use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, ElementId, Hsla, IntoElement, Pixels, Styled, Svg,
    Transformation, percentage, svg,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IconName {
    Archive,
    ArrowBendDoubleUpLeft,
    ArrowBendUpLeft,
    ArrowBendUpRight,
    ArrowClockwise,
    CaretDown,
    CaretUpDown,
    Check,
    DotsThree,
    DownloadSimple,
    EnvelopeOpen,
    EnvelopeSimple,
    File,
    GearSix,
    Google,
    Info,
    LinkSimple,
    ListBullets,
    ListNumbers,
    MagnifyingGlass,
    Moon,
    NotePencil,
    NotePencilPencil,
    NotePencilSheet,
    PaperPlaneTilt,
    PaperPlaneTiltFill,
    Paperclip,
    Plus,
    Quotes,
    Signature,
    Star,
    StarFill,
    Sun,
    Tag,
    TagChevron,
    TextB,
    TextHOne,
    TextHTwo,
    TextItalic,
    TextStrikethrough,
    TextUnderline,
    Trash,
    TrashCan,
    TrashLid,
    Tray,
    TrayArrowDown,
    UserCircle,
    Warning,
    WarningOctagon,
    WindowClose,
    WindowMaximize,
    WindowMinimize,
    WindowRestore,
    X,
}

impl IconName {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 54] = [
        Self::Archive,
        Self::ArrowBendDoubleUpLeft,
        Self::ArrowBendUpLeft,
        Self::ArrowBendUpRight,
        Self::ArrowClockwise,
        Self::CaretDown,
        Self::CaretUpDown,
        Self::Check,
        Self::DotsThree,
        Self::DownloadSimple,
        Self::EnvelopeOpen,
        Self::EnvelopeSimple,
        Self::File,
        Self::GearSix,
        Self::Google,
        Self::Info,
        Self::LinkSimple,
        Self::ListBullets,
        Self::ListNumbers,
        Self::MagnifyingGlass,
        Self::Moon,
        Self::NotePencil,
        Self::NotePencilPencil,
        Self::NotePencilSheet,
        Self::PaperPlaneTilt,
        Self::PaperPlaneTiltFill,
        Self::Paperclip,
        Self::Plus,
        Self::Quotes,
        Self::Signature,
        Self::Star,
        Self::StarFill,
        Self::Sun,
        Self::Tag,
        Self::TagChevron,
        Self::TextB,
        Self::TextHOne,
        Self::TextHTwo,
        Self::TextItalic,
        Self::TextStrikethrough,
        Self::TextUnderline,
        Self::Trash,
        Self::TrashCan,
        Self::TrashLid,
        Self::Tray,
        Self::TrayArrowDown,
        Self::UserCircle,
        Self::Warning,
        Self::WarningOctagon,
        Self::WindowClose,
        Self::WindowMaximize,
        Self::WindowMinimize,
        Self::WindowRestore,
        Self::X,
    ];

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Archive => "icons/archive.svg",
            Self::ArrowBendDoubleUpLeft => "icons/arrow-bend-double-up-left.svg",
            Self::ArrowBendUpLeft => "icons/arrow-bend-up-left.svg",
            Self::ArrowBendUpRight => "icons/arrow-bend-up-right.svg",
            Self::ArrowClockwise => "icons/arrow-clockwise.svg",
            Self::CaretDown => "icons/caret-down.svg",
            Self::CaretUpDown => "icons/caret-up-down.svg",
            Self::Check => "icons/check.svg",
            Self::DotsThree => "icons/dots-three.svg",
            Self::DownloadSimple => "icons/download-simple.svg",
            Self::EnvelopeOpen => "icons/envelope-open.svg",
            Self::EnvelopeSimple => "icons/envelope-simple.svg",
            Self::File => "icons/file.svg",
            Self::GearSix => "icons/gear-six.svg",
            Self::Google => "icons/google.svg",
            Self::Info => "icons/info.svg",
            Self::LinkSimple => "icons/link-simple.svg",
            Self::ListBullets => "icons/list-bullets.svg",
            Self::ListNumbers => "icons/list-numbers.svg",
            Self::MagnifyingGlass => "icons/magnifying-glass.svg",
            Self::Moon => "icons/moon.svg",
            Self::NotePencil => "icons/note-pencil.svg",
            Self::NotePencilPencil => "icons/note-pencil-pencil.svg",
            Self::NotePencilSheet => "icons/note-pencil-sheet.svg",
            Self::PaperPlaneTilt => "icons/paper-plane-tilt.svg",
            Self::PaperPlaneTiltFill => "icons/paper-plane-tilt-fill.svg",
            Self::Paperclip => "icons/paperclip.svg",
            Self::Plus => "icons/plus.svg",
            Self::Quotes => "icons/quotes.svg",
            Self::Signature => "icons/signature.svg",
            Self::Star => "icons/star.svg",
            Self::StarFill => "icons/star-fill.svg",
            Self::Sun => "icons/sun.svg",
            Self::Tag => "icons/tag.svg",
            Self::TagChevron => "icons/tag-chevron.svg",
            Self::TextB => "icons/text-b.svg",
            Self::TextHOne => "icons/text-h-one.svg",
            Self::TextHTwo => "icons/text-h-two.svg",
            Self::TextItalic => "icons/text-italic.svg",
            Self::TextStrikethrough => "icons/text-strikethrough.svg",
            Self::TextUnderline => "icons/text-underline.svg",
            Self::Trash => "icons/trash.svg",
            Self::TrashCan => "icons/trash-can.svg",
            Self::TrashLid => "icons/trash-lid.svg",
            Self::Tray => "icons/tray.svg",
            Self::TrayArrowDown => "icons/tray-arrow-down.svg",
            Self::UserCircle => "icons/user-circle.svg",
            Self::Warning => "icons/warning.svg",
            Self::WarningOctagon => "icons/warning-octagon.svg",
            Self::WindowClose => "icons/window-close.svg",
            Self::WindowMaximize => "icons/window-maximize.svg",
            Self::WindowMinimize => "icons/window-minimize.svg",
            Self::WindowRestore => "icons/window-restore.svg",
            Self::X => "icons/x.svg",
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

/// Shows that something is being loaded.
pub(crate) fn spinning_arrow(id: impl Into<ElementId>, size: Pixels, color: Hsla) -> AnyElement {
    let spin = Animation::new(Duration::from_millis(800)).repeat();
    icon(IconName::ArrowClockwise, size, color)
        .with_animation(id, spin, |arrow, turn| {
            arrow.with_transformation(Transformation::rotate(percentage(turn)))
        })
        .into_any_element()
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
