//! An icon that plays a short motion once, when it becomes selected.
//!
//! GPUI moves an SVG only as a whole, so an icon is drawn as layers that each take a pose for
//! the time `t`, from 0 to 1. To animate another icon, give it layers in [`layers`]: they
//! should start out looking like the plain icon, and end at rest.

use std::f32::consts::TAU;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, Div, ElementId, Hsla, IntoElement, ParentElement, Pixels,
    RenderOnce, Styled, Transformation, Window, div, ease_in_out, point, radians,
};

use crate::views::components::{IconName, icon};

const DURATION: Duration = Duration::from_millis(350);

type Pose = fn(t: f32, size: Pixels) -> Transformation;

fn layers(name: IconName) -> &'static [(IconName, Pose)] {
    match name {
        IconName::Tray => &[(IconName::Tray, dip)],
        IconName::EnvelopeSimple => &[(IconName::EnvelopeSimple, tilt)],
        IconName::TagChevron => &[(IconName::TagChevron, nudge)],
        IconName::NotePencil => &[
            (IconName::NotePencilSheet, still),
            (IconName::NotePencilPencil, write),
        ],
        IconName::WarningOctagon => &[(IconName::WarningOctagon, shake)],
        IconName::PaperPlaneTilt => &[(IconName::PaperPlaneTilt, fly_through)],
        IconName::Star => &[
            (IconName::Star, |t, _| turn_star(t)),
            (IconName::StarFill, |t, _| turn_star(t).with_alpha(t)),
        ],
        IconName::Trash => &[(IconName::TrashCan, still), (IconName::TrashLid, lift_lid)],
        _ => &[],
    }
}

/// From 0 up to 1 and back to 0, slow at each end.
fn there_and_back(t: f32) -> f32 {
    let eased = ease_in_out(t);
    4. * eased * (1. - eased)
}

fn still(_: f32, _: Pixels) -> Transformation {
    Transformation::default()
}

fn dip(t: f32, size: Pixels) -> Transformation {
    Transformation::translate(point(Pixels::ZERO, size * 0.14 * there_and_back(t)))
}

fn tilt(t: f32, _: Pixels) -> Transformation {
    Transformation::rotate(radians(-0.04 * TAU * there_and_back(t)))
}

fn nudge(t: f32, size: Pixels) -> Transformation {
    Transformation::translate(point(size * 0.18 * there_and_back(t), Pixels::ZERO))
}

fn write(t: f32, size: Pixels) -> Transformation {
    let stroke = (t * 2. * TAU).sin() * there_and_back(t);
    Transformation::translate(point(size * 0.16 * stroke, Pixels::ZERO))
}

fn shake(t: f32, size: Pixels) -> Transformation {
    let swing = (t * 2. * TAU).sin() * (1. - t);
    Transformation::translate(point(size * 0.12 * swing, Pixels::ZERO))
}

/// Out at the top right, then in from the bottom left.
fn fly_through(t: f32, size: Pixels) -> Transformation {
    let reach = size * 0.45;
    let (along, alpha) = if t < 0.5 {
        let out = t * 2.;
        (reach * (out * out), 1. - out)
    } else {
        let left = (1. - t) * 2.;
        (reach * -(left * left), 1. - left)
    };
    Transformation::translate(point(along, -along)).with_alpha(alpha)
}

/// One point of the star's five, so it starts and ends upright.
fn turn_star(t: f32) -> Transformation {
    let left = (1. - t).powi(3);
    Transformation::rotate(radians(-left * TAU / 5.))
}

fn lift_lid(t: f32, size: Pixels) -> Transformation {
    let open = there_and_back(t);
    Transformation::translate(point(Pixels::ZERO, size * -0.12 * open))
        .with_rotation(radians(open * 0.03 * TAU))
}

/// Tells an icon that was just selected from one that first appears selected, which is still.
struct Selection {
    selected: bool,
    plays: bool,
}

impl Selection {
    fn new(selected: bool) -> Self {
        Self {
            selected,
            plays: false,
        }
    }

    fn update(&mut self, selected: bool) -> bool {
        if self.selected != selected {
            self.selected = selected;
            self.plays = selected;
        }
        self.plays
    }
}

#[derive(IntoElement)]
pub(crate) struct AnimatedIcon {
    id: ElementId,
    name: IconName,
    size: Pixels,
    color: Hsla,
    selected: bool,
}

impl AnimatedIcon {
    pub(crate) fn new(id: impl Into<ElementId>, name: IconName, size: Pixels, color: Hsla) -> Self {
        Self {
            id: id.into(),
            name,
            size,
            color,
            selected: false,
        }
    }

    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl RenderOnce for AnimatedIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            name,
            size,
            color,
            selected,
        } = self;
        let selection = window.use_keyed_state(id, cx, |_, _| Selection::new(selected));
        let plays = selection.update(cx, |selection, _| selection.update(selected));

        let layers = layers(name);
        if !selected || layers.is_empty() {
            return icon(name, size, color).into_any_element();
        }
        let pose = move |frame: Div, t: f32| {
            frame.children(layers.iter().map(|(name, pose)| {
                icon(*name, size, color)
                    .absolute()
                    .inset_0()
                    .with_transformation(pose(t, size))
            }))
        };
        let frame = div().relative().flex_none().size(size);
        if plays {
            frame
                .with_animation("motion", Animation::new(DURATION), pose)
                .into_any_element()
        } else {
            pose(frame, 1.).into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;

    #[test]
    fn only_a_change_to_selected_plays() {
        let mut selection = Selection::new(true);
        assert!(!selection.update(true), "it was selected from the start");
        assert!(!selection.update(false));
        assert!(selection.update(true));
        assert!(selection.update(true), "a redraw does not cut it short");
        assert!(!selection.update(false));
    }

    #[test]
    fn every_motion_plays_through_and_ends_at_rest() {
        for name in IconName::ALL {
            for (layer, pose) in layers(name) {
                for step in 0..100 {
                    pose(step as f32 / 100., px(16.));
                }
                let end = pose(1., px(16.));
                assert_eq!(end, Transformation::default(), "{layer:?} of {name:?}");
            }
        }
    }
}
