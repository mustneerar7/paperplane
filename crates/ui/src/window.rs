use gpui::{SharedString, TitlebarOptions, point, px};

pub(crate) fn titlebar(title: impl Into<SharedString>) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        traffic_light_position: Some(point(px(18.), px(18.))),
    }
}
