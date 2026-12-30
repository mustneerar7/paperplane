use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

macro_rules! embed {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_bytes!(concat!("../assets/", $path)))),*]
    };
}

const FILES: &[(&str, &[u8])] = embed![
    "icons/archive.svg",
    "icons/arrow-bend-double-up-left.svg",
    "icons/arrow-bend-up-left.svg",
    "icons/arrow-bend-up-right.svg",
    "icons/arrow-clockwise.svg",
    "icons/caret-down.svg",
    "icons/caret-up-down.svg",
    "icons/check.svg",
    "icons/dots-three.svg",
    "icons/download-simple.svg",
    "icons/envelope-open.svg",
    "icons/envelope-simple.svg",
    "icons/file.svg",
    "icons/gear-six.svg",
    "icons/google.svg",
    "icons/info.svg",
    "icons/link-simple.svg",
    "icons/list-bullets.svg",
    "icons/list-numbers.svg",
    "icons/magnifying-glass.svg",
    "icons/moon.svg",
    "icons/note-pencil-pencil.svg",
    "icons/note-pencil-sheet.svg",
    "icons/note-pencil.svg",
    "icons/paper-plane-tilt-fill.svg",
    "icons/paper-plane-tilt.svg",
    "icons/paperclip.svg",
    "icons/plus.svg",
    "icons/quotes.svg",
    "icons/signature.svg",
    "icons/star-fill.svg",
    "icons/star.svg",
    "icons/sun.svg",
    "icons/tag-chevron.svg",
    "icons/tag.svg",
    "icons/text-b.svg",
    "icons/text-h-one.svg",
    "icons/text-h-two.svg",
    "icons/text-italic.svg",
    "icons/text-strikethrough.svg",
    "icons/text-underline.svg",
    "icons/trash-can.svg",
    "icons/trash-lid.svg",
    "icons/trash.svg",
    "icons/tray-arrow-down.svg",
    "icons/tray.svg",
    "icons/user-circle.svg",
    "icons/warning-octagon.svg",
    "icons/warning.svg",
    "icons/window-close.svg",
    "icons/window-maximize.svg",
    "icons/window-minimize.svg",
    "icons/window-restore.svg",
    "icons/x.svg",
];

const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/inter/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/inter/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/inter/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/inter/Inter-Italic.ttf"),
    include_bytes!("../assets/fonts/inter/Inter-SemiBoldItalic.ttf"),
    include_bytes!("../assets/fonts/raleway/Raleway-Medium.ttf"),
    include_bytes!("../assets/fonts/raleway/Raleway-SemiBold.ttf"),
    include_bytes!("../assets/fonts/raleway/Raleway-Bold.ttf"),
];

pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(FILES
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect())
    }
}

pub(crate) fn load_fonts(cx: &App) {
    let fonts = FONTS.iter().map(|bytes| Cow::Borrowed(*bytes)).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        tracing::error!(%error, "could not load the bundled fonts");
    }
}
