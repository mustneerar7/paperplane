use gpui::SpringConfig;

mod flex;
mod page_layout;

pub(crate) use flex::{h_flex, v_flex};
pub(crate) use page_layout::page_layout;

/// How parts of a page open and close: quick, and with no bounce.
pub(crate) const SLIDE: SpringConfig = SpringConfig {
    stiffness: 900.,
    damping: 60.,
    mass: 1.,
};
