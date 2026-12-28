//! The flock on the welcome page: a paper plane leads a few thousand others in from the lower
//! left, the view draws back as they pick up speed, and once they have gone off at the upper
//! right, the leading one rolls over and lands as Paperplane's logo.
//!
//! Every plane is the logo, folded along its middle. GPUI has no 3D, so each frame turns the
//! planes and projects them here, and draws each wing as one flat shape in the shade the light
//! gives it, the farthest plane first. A plane's own axes run to its nose, to its left wing
//! and up out of its back. The world's run right, up and to the viewer, a plane is about one
//! unit long, and the leading plane stays at a depth of 0.
//!
//! Where a plane is depends only on the time since the start, in seconds.

use std::f32::consts::{SQRT_2, TAU};
use std::ops::{Add, Mul, Sub};

use gpui::{Bounds, PathBuilder, Pixels, Point, Rgba, Window, point, px, rgb};

use crate::theme::Theme;

/// When the leading plane is in its place, and when the slit in it is cut, which leaves the logo.
pub(crate) const LANDED: f32 = 5.;
pub(crate) const FINISHED: f32 = 5.4;

const COUNT: usize = 5200;
/// When the leading plane turns to its place, as the last of the others go.
const TURNS: f32 = 3.75;
/// When the last of the others are about to go.
const TAIL: f32 = 4.05;

/// Half the height of the view, at a distance of 1.
const HALF_VIEW: f32 = 0.364;
/// How far the viewer is, at first and once the view has drawn back.
const NEAR: f32 = 2.3;
const FAR: f32 = 22.;
/// How fast the flock crosses the view, in heights of it a second, at first and at the end.
const SLOW: f32 = 0.55;
const FAST: f32 = 2.5;

/// How far each wing is raised, in radians.
const RISE: f32 = 0.3;
/// How much the flock heads away from the viewer.
const AWAY: f32 = 0.4;
/// How much of its color the farthest plane loses to the background.
const HAZE: f32 = 0.82;

/// The logo's half on one side of its middle line, from the middle of its 256-unit picture:
/// the rounded corners at the nose and the wing's tip, where the notch in its tail is, and the
/// slit. Each corner has a middle, and the angles its arc runs between.
const PICTURE: f32 = 256.;
const CORNER: f32 = 16.;
const NOSE: ([f32; 2], [f32; 2]) = ([124.46, 0.], [0., 1.08]);
const TIP: ([f32; 2], [f32; 2]) = ([-52.3, 94.5], [1.08, 3.47]);
const NOTCH: [f32; 2] = [-40.43, 10.69];
const SLIT_END: f32 = 45.29;
const SLIT_WIDTH: f32 = 16.;

/// A plane drawn at least this long, in pixels, shows its round corners, and its keel.
const CLOSE: f32 = 44.;
/// How far a wing reaches under the other, in pixels, or the background would show between.
const OVERLAP: f32 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq)]
struct V {
    x: f32,
    y: f32,
    z: f32,
}

const fn v(x: f32, y: f32, z: f32) -> V {
    V { x, y, z }
}

impl V {
    fn dot(self, other: V) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    fn cross(self, other: V) -> V {
        v(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    fn unit(self) -> V {
        self * self.dot(self).sqrt().recip()
    }
}

impl Add for V {
    type Output = V;

    fn add(self, other: V) -> V {
        v(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for V {
    type Output = V;

    fn sub(self, other: V) -> V {
        self + other * -1.
    }
}

impl Mul<f32> for V {
    type Output = V;

    fn mul(self, by: f32) -> V {
        v(self.x * by, self.y * by, self.z * by)
    }
}

/// Which way a plane points: its nose, its left wing and its back.
#[derive(Debug, Clone, Copy)]
struct Axes {
    nose: V,
    left: V,
    back: V,
}

impl Axes {
    /// Towards the upper right, and `away` from the viewer.
    fn heading(away: f32) -> Self {
        let nose = v(1., 1., -away).unit();
        let left = v(-1., 1., 0.).unit();
        let back = nose.cross(left);
        Self { nose, left, back }
    }

    fn turned(self, roll: f32, pitch: f32, yaw: f32) -> Self {
        let ((sr, cr), (sp, cp), (sy, cy)) = (roll.sin_cos(), pitch.sin_cos(), yaw.sin_cos());
        Self {
            nose: self.at(cy * cp, sy * cp, -sp),
            left: self.at(cy * sp * sr - sy * cr, sy * sp * sr + cy * cr, cp * sr),
            back: self.at(cy * sp * cr + sy * sr, sy * sp * cr - cy * sr, cp * cr),
        }
    }

    fn at(&self, along: f32, out: f32, up: f32) -> V {
        self.nose * along + self.left * out + self.back * up
    }
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// How far `t` is from `start` to `end`, from 0 to 1.
fn part(t: f32, start: f32, end: f32) -> f32 {
    ((t - start) / (end - start)).clamp(0., 1.)
}

/// Slow at both ends.
fn ease(t: f32) -> f32 {
    t * t * t * (t * (t * 6. - 15.) + 10.)
}

fn blend(from: Rgba, to: Rgba, t: f32) -> Rgba {
    Rgba {
        r: mix(from.r, to.r, t),
        g: mix(from.g, to.g, t),
        b: mix(from.b, to.b, t),
        a: 1.,
    }
}

fn distance(t: f32) -> f32 {
    NEAR * (FAR / NEAR).powf(ease(part(t, 0.35, 3.7)))
}

fn settled(t: f32) -> f32 {
    ease(part(t, TURNS, LANDED))
}

/// Where the leading plane is, right and up from its place, in heights of the view.
fn lead(t: f32) -> [f32; 2] {
    let left = 1. - settled(t);
    let coming = 1. - (1. - part(t, 0.05, 2.3)).powi(3);
    let along = mix(-1.05, -0.11, coming) * left;
    let sway = (t * 1.9 + 0.4).sin() * 0.018 * left;
    [along - sway, along + sway]
}

/// The way the flock has come by each moment.
struct Way(Vec<f32>);

impl Way {
    const STEPS: f32 = 240.;

    fn new() -> Self {
        let mut way = 0.;
        let steps = (LANDED * Self::STEPS) as usize + 2;
        let steps = (0..steps).map(|step| {
            let now = way;
            let t = (step as f32 + 0.5) / Self::STEPS;
            let pace = mix(SLOW, FAST, part(t, 0.2, 3.6).powf(1.6));
            way += pace * 2. * HALF_VIEW * distance(t) / Self::STEPS;
            now
        });
        Self(steps.collect())
    }

    fn at(&self, t: f32) -> f32 {
        let step = (t * Self::STEPS).clamp(0., (self.0.len() - 2) as f32);
        let whole = step as usize;
        mix(self.0[whole], self.0[whole + 1], step - whole as f32)
    }
}

/// One of the flock: where it starts on the way, how far it is to the side and up from the
/// middle of the flock, how it is turned, and how it sways.
struct Plane {
    start: f32,
    speed: f32,
    side: f32,
    height: f32,
    size: f32,
    roll: f32,
    pitch: f32,
    yaw: f32,
    sway: f32,
    pace: f32,
    phase: f32,
    /// How light its paper is, from -1 to 1.
    tone: f32,
}

impl Plane {
    fn at(&self, t: f32, way: f32, axes: &Axes) -> V {
        let sway = (t * self.pace + self.phase).sin() * self.sway;
        axes.at(self.start + self.speed * way, self.side + sway, self.height)
    }

    fn axes(&self, t: f32, flock: &Axes) -> Axes {
        let lean = (t * self.pace + self.phase).cos() * 0.25;
        flock.turned(self.roll - lean, self.pitch, self.yaw + lean * 0.25)
    }
}

/// What every plane is measured against at one moment, for telling whether it may join.
struct Moment {
    t: f32,
    way: f32,
    distance: f32,
    lead: [f32; 2],
}

fn random(mut seed: u32) -> impl FnMut() -> f32 {
    move || {
        seed = seed.wrapping_add(0x6d2b_79f5);
        let mut t = (seed ^ (seed >> 15)).wrapping_mul(1 | seed);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        ((t ^ (t >> 14)) >> 8) as f32 / (1 << 24) as f32
    }
}

pub(crate) struct Flock {
    planes: Vec<Plane>,
    way: Way,
    axes: Axes,
    /// The outline of the wing on the left, with round corners and without.
    round: Vec<[f32; 2]>,
    sharp: Vec<[f32; 2]>,
}

impl Flock {
    /// For a view this many times as wide as it is high. The same flock every time. It takes
    /// some milliseconds, too long for a frame.
    pub(crate) fn new(aspect: f32) -> Self {
        let mut roll = random(11);
        let way = Way::new();
        let axes = Axes::heading(AWAY);
        let moments: Vec<_> = (0..230)
            .map(|step| step as f32 * 0.02)
            .map(|t| Moment {
                t,
                way: way.at(t),
                distance: distance(t),
                lead: lead(t),
            })
            .collect();
        let last = way.at(TAIL);
        let mut planes = Vec::with_capacity(COUNT);
        for _ in 0..COUNT * 6 {
            if planes.len() == COUNT {
                break;
            }
            let plane = Self::draw(&mut roll, last);
            if moments.iter().all(|now| fits(&plane, now, aspect, &axes)) {
                planes.push(plane);
            }
        }
        Self {
            planes,
            way,
            axes,
            round: wing_outline(6),
            sharp: wing_outline(0),
        }
    }

    fn draw(roll: &mut impl FnMut() -> f32, last: f32) -> Plane {
        // Mostly near 0, and rarely past 2 either way.
        let bell = |roll: &mut dyn FnMut() -> f32| {
            (-2. * (1. - roll()).ln()).sqrt() * (TAU * roll()).cos()
        };
        let speed = mix(0.8, 1.2, roll());
        // Spread along the way, so that the last of them have gone soon after `TAIL`.
        let start = mix(14. - speed * last, 15., roll().powf(0.85));
        // The front is narrow, so that it comes from the corner.
        let spread = 4.6 * mix(0.3, 1., ease(part(-start, -1., 13.)));
        Plane {
            start,
            speed,
            side: bell(roll) * spread,
            height: mix(-11., 9., roll()),
            size: mix(0.75, 1.2, roll()),
            roll: bell(roll) * 0.42,
            pitch: bell(roll) * 0.2 - 0.1,
            yaw: bell(roll) * 0.13,
            sway: mix(0.05, 0.22, roll()),
            pace: mix(1., 2.4, roll()),
            phase: roll() * TAU,
            tone: roll() * 2. - 1.,
        }
    }

    /// Draws the flock `t` seconds in, over all of `page`, with the leading plane bound for
    /// `place`, which is square.
    pub(crate) fn paint(
        &self,
        t: f32,
        page: Bounds<Pixels>,
        place: Bounds<Pixels>,
        paper: &Paper,
        window: &mut Window,
    ) {
        let view = View::new(t, page);
        for shape in self.shapes(t, &view, place, paper) {
            shape.paint(window);
        }
        self.paint_slit(t, place, paper, window);
    }

    /// The flock's parts, the farthest first, and then the leading plane's.
    fn shapes(&self, t: f32, view: &View, place: Bounds<Pixels>, paper: &Paper) -> Vec<Shape> {
        let mut shapes = Vec::new();
        if t < LANDED {
            let way = self.way.at(t);
            let mut seen: Vec<_> = self
                .planes
                .iter()
                .map(|plane| (plane, plane.at(t, way, &self.axes)))
                .filter(|(plane, at)| view.shows(*at, plane.size))
                .collect();
            seen.sort_unstable_by(|(_, one), (_, other)| one.z.total_cmp(&other.z));
            for (plane, at) in seen {
                let away = view.distance - at.z;
                let far = ((away - view.distance) / (view.distance * 0.75)).clamp(0., 1.);
                let look = Look {
                    lit: paper.lit,
                    shade: paper.shade,
                    under: paper.under,
                    tone: plane.tone * 0.12,
                    over: paper.background,
                    covered: far * HAZE,
                };
                let axes = plane.axes(t, &self.axes);
                self.fold(at, plane.size, RISE, &axes, view, &look, &mut shapes);
            }
        }

        let settled = settled(t);
        let flat = ease(part(t, LANDED - 0.5, LANDED));
        let height = 2. * HALF_VIEW * view.distance;
        let from_middle = place.center() - view.middle;
        let [right, up] = lead(t);
        let at = v(
            (right + from_middle.x / view.height * settled) * height,
            (up - from_middle.y / view.height * settled) * height,
            0.,
        );
        let size = (place.size.width / view.height * height).powf(settled);
        // One roll on the way to its place.
        let roll = 0.35 * (t * 1.7 + 1.).sin() * (1. - settled) + settled * TAU;
        let axes = Axes::heading(AWAY * (1. - settled)).turned(roll, -0.12 * (1. - settled), 0.);
        let look = Look {
            lit: paper.lead_lit,
            shade: paper.lead_shade,
            under: paper.lead_shade,
            tone: 0.,
            over: paper.ink,
            covered: flat,
        };
        self.fold(
            at,
            size,
            RISE * (1. - flat),
            &axes,
            view,
            &look,
            &mut shapes,
        );
        shapes
    }

    /// Adds the parts of one plane, with its wings raised by `rise`, the farthest first.
    #[expect(clippy::too_many_arguments)]
    fn fold(
        &self,
        at: V,
        size: f32,
        rise: f32,
        axes: &Axes,
        view: &View,
        look: &Look,
        shapes: &mut Vec<Shape>,
    ) {
        let close = view.scale(at.z) * size >= CLOSE;
        let half = if close { &self.round } else { &self.sharp };
        let on_screen =
            |along: f32, out: f32, up: f32| view.project(at + axes.at(along, out, up) * size);
        let to_viewer = v(0., 0., view.distance) - at;
        let (up, out) = rise.sin_cos();
        let wing = |side: f32, under: bool| {
            let mut points: Vec<_> = half
                .iter()
                .map(|[x, y]| on_screen(*x, y * out * side, y * up))
                .collect();
            let (nose, notch) = (half[0][0], half[half.len() - 1][0]);
            let mut middle = [on_screen(notch, 0., 0.), on_screen(nose, 0., 0.)];
            if under {
                let to_other = view.direction(axes.left * -side);
                middle = middle.map(|p| p + to_other * OVERLAP);
            }
            points.extend(middle);
            let normal = axes.at(0., -side * up, out);
            Shape {
                points,
                color: look.wing(normal, to_viewer),
            }
        };
        // The wing whose tip is farther from the viewer lies under the other.
        let left_tip = axes.at(0., out, up).z;
        let right_tip = axes.at(0., -out, up).z;
        let first = if left_tip < right_tip { 1. } else { -1. };
        let wings = [wing(first, true), wing(-first, false)];
        let keel = (close && rise > 0.).then(|| {
            let deep = -0.17 * rise / RISE;
            Shape {
                points: vec![
                    on_screen(0.5, 0., 0.),
                    on_screen(NOTCH[0] / PICTURE, 0., 0.),
                    on_screen(-0.27, 0., deep),
                ],
                color: look.finish(look.under),
            }
        });
        if axes.back.dot(to_viewer) > 0. {
            shapes.extend(keel);
            shapes.extend(wings);
        } else {
            shapes.extend(wings);
            shapes.extend(keel);
        }
    }

    fn paint_slit(&self, t: f32, place: Bounds<Pixels>, paper: &Paper, window: &mut Window) {
        let cut = ease(part(t, LANDED, FINISHED));
        if cut <= 0. {
            return;
        }
        let unit = place.size.width / PICTURE;
        // The middle line runs at 45°.
        let on_line = |along: f32| {
            let by = unit * (along / SQRT_2);
            place.center() + point(by, -by)
        };
        let tail = NOTCH[0] - SLIT_WIDTH / 2.;
        let mut line = PathBuilder::stroke(unit * SLIT_WIDTH);
        line.move_to(on_line(tail));
        let end = on_line(mix(tail, SLIT_END, cut));
        line.line_to(end);
        if let Ok(path) = line.build() {
            window.paint_path(path, paper.background);
        }
        let mut tip = PathBuilder::fill();
        let round = (0..24).map(|step| {
            let angle = step as f32 / 24. * TAU;
            end + point(angle.cos(), angle.sin()).map(|side| unit * (SLIT_WIDTH / 2. * side))
        });
        tip.add_polygon(&round.collect::<Vec<_>>(), true);
        if let Ok(path) = tip.build() {
            window.paint_path(path, paper.background);
        }
    }
}

/// Whether the plane is out of view at the start, and never in the way of the leading one or
/// so close to the viewer that it fills the view.
fn fits(plane: &Plane, now: &Moment, aspect: f32, axes: &Axes) -> bool {
    let at = plane.at(now.t, now.way, axes);
    let away = now.distance - at.z;
    if away < 0.1 {
        return true;
    }
    // From the middle of the view, where its top edge is at 1.
    let half = away * HALF_VIEW;
    let (x, y, reach) = (at.x / half, at.y / half, plane.size * 0.5 / half);
    let shows = x.abs() < aspect + reach && y.abs() < 1. + reach;
    if shows && (now.t == 0. || reach > 0.62) {
        return false;
    }
    let [right, up] = now.lead;
    let lead = 0.45 / (now.distance * HALF_VIEW);
    let clear = (x - right * 2.).hypot(y - up * 2.) >= reach * 0.8 + lead;
    clear || at.z < -plane.size - 0.6
}

/// The points of the wing on the left, from the nose round to the notch, with `steps` to each
/// round corner, or with a point for each corner if there are none.
fn wing_outline(steps: usize) -> Vec<[f32; 2]> {
    let on_arc =
        |[x, y]: [f32; 2], angle: f32| [x + CORNER * angle.cos(), y + CORNER * angle.sin()];
    let arc = |(middle, [from, to]): ([f32; 2], [f32; 2])| {
        (0..=steps).map(move |step| on_arc(middle, mix(from, to, step as f32 / steps as f32)))
    };
    let mut points: Vec<_> = if steps == 0 {
        let (tip, [from, to]) = TIP;
        vec![on_arc(NOSE.0, 0.), on_arc(tip, (from + to) / 2.)]
    } else {
        arc(NOSE).chain(arc(TIP)).collect()
    };
    points.push(NOTCH);
    let sized = points.iter().map(|point| point.map(|side| side / PICTURE));
    sized.collect()
}

/// What the viewer sees at one moment.
struct View {
    distance: f32,
    middle: Point<Pixels>,
    height: Pixels,
    aspect: f32,
}

impl View {
    fn new(t: f32, page: Bounds<Pixels>) -> Self {
        Self {
            distance: distance(t),
            middle: page.center(),
            height: page.size.height,
            aspect: page.size.width / page.size.height,
        }
    }

    /// How many pixels a unit takes up at this depth.
    fn scale(&self, z: f32) -> f32 {
        self.height.as_f32() / (2. * HALF_VIEW * (self.distance - z))
    }

    fn project(&self, at: V) -> Point<Pixels> {
        let scale = self.scale(at.z);
        self.middle + point(px(at.x * scale), px(-at.y * scale))
    }

    /// One pixel on screen, the way `to` points.
    fn direction(&self, to: V) -> Point<Pixels> {
        let length = to.x.hypot(to.y).max(0.001);
        point(px(to.x / length), px(-to.y / length))
    }

    fn shows(&self, at: V, size: f32) -> bool {
        let away = self.distance - at.z;
        let half = away * HALF_VIEW;
        away > size && at.x.abs() < half * self.aspect + size && at.y.abs() < half + size
    }
}

/// A plane's colors, and how far another one covers them.
struct Look {
    lit: Rgba,
    shade: Rgba,
    under: Rgba,
    tone: f32,
    over: Rgba,
    covered: f32,
}

impl Look {
    fn wing(&self, normal: V, to_viewer: V) -> Rgba {
        const LIGHT: V = v(-0.599, 0.531, 0.599);
        let normal = if normal.dot(to_viewer) < 0. {
            normal * -1.
        } else {
            normal
        };
        let light = part(normal.dot(LIGHT), 0.05, 0.98);
        let light = light * light * (3. - 2. * light);
        self.finish(blend(
            self.shade,
            self.lit,
            (light + self.tone).clamp(0., 1.),
        ))
    }

    fn finish(&self, color: Rgba) -> Rgba {
        blend(color, self.over, self.covered)
    }
}

/// The paper of the flock and of the leading plane, in the light and out of it.
#[derive(Clone, Copy)]
pub(crate) struct Paper {
    lit: Rgba,
    shade: Rgba,
    under: Rgba,
    lead_lit: Rgba,
    lead_shade: Rgba,
    /// What the leading plane ends up in, which is the logo's color.
    ink: Rgba,
    background: Rgba,
}

impl Paper {
    pub(crate) fn of(theme: &Theme) -> Self {
        let [lit, shade, under, lead_lit, lead_shade] = if theme.is_dark {
            [0x6d717d, 0x1c1d22, 0x131417, 0xffffff, 0x8f939f]
        } else {
            [0xf3f4f7, 0xb0b4bf, 0x979ba7, 0x4a4d57, 0x08090a]
        }
        .map(rgb);
        Self {
            lit,
            shade,
            under,
            lead_lit,
            lead_shade,
            ink: theme.text.into(),
            background: theme.background.into(),
        }
    }
}

/// One flat part of a plane, on screen.
struct Shape {
    points: Vec<Point<Pixels>>,
    color: Rgba,
}

impl Shape {
    fn paint(&self, window: &mut Window) {
        let mut fill = PathBuilder::fill();
        fill.add_polygon(&self.points, true);
        if let Ok(path) = fill.build() {
            window.paint_path(path, self.color);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::size;

    use super::*;

    const PAGE: (f32, f32) = (973., 600.);

    fn page() -> Bounds<Pixels> {
        Bounds::new(Point::default(), size(px(PAGE.0), px(PAGE.1)))
    }

    fn place() -> Bounds<Pixels> {
        Bounds::new(point(px(450.), px(180.)), size(px(72.), px(72.)))
    }

    fn shapes(flock: &Flock, t: f32) -> Vec<Shape> {
        let paper = Paper::of(&Theme::light());
        flock.shapes(t, &View::new(t, page()), place(), &paper)
    }

    fn shows(shape: &Shape) -> bool {
        shape.points.iter().any(|p| page().contains(p))
    }

    #[test]
    fn the_view_is_empty_at_first_and_full_later() {
        let flock = Flock::new(PAGE.0 / PAGE.1);
        assert_eq!(flock.planes.len(), COUNT);
        let count = |t| shapes(&flock, t).iter().filter(|s| shows(s)).count();
        assert_eq!(count(0.), 0);
        assert!(count(3.) > 1000, "{} parts", count(3.));
        // The two wings of the leading plane.
        assert_eq!(count(LANDED), 2);
    }

    #[test]
    fn the_flock_flies_to_the_upper_right_and_gathers_speed() {
        let way = Way::new();
        let axes = Axes::heading(AWAY);
        let along = axes.at(1., 0., 0.);
        assert!(along.x > 0. && along.y > 0.);
        // In heights of the view.
        let pace = |t: f32| (way.at(t + 0.1) - way.at(t)) / distance(t);
        assert!(pace(3.5) > 3. * pace(0.1));
        assert!(distance(3.7) > 9. * distance(0.));
    }

    #[test]
    fn the_leading_plane_comes_from_the_lower_left_and_lands_as_the_logo() {
        let flock = Flock::new(PAGE.0 / PAGE.1);
        let [right, up] = lead(0.);
        assert!(right < -0.8 && up < -0.5);

        let landed = shapes(&flock, LANDED);
        let points = landed.iter().flat_map(|shape| &shape.points);
        let near = |one: f32, other: f32| (one - other).abs() < 0.6;
        let unit = 72. / PICTURE;
        let edge = |of: fn(&Point<Pixels>) -> Pixels, pick: fn(f32, f32) -> f32, start: f32| {
            points.clone().map(|p| of(p).as_f32()).fold(start, pick)
        };
        // The logo's picture reaches from 8 to 232 of 256 both ways.
        assert!(near(edge(|p| p.x, f32::min, f32::MAX), 450. + 8. * unit));
        assert!(near(edge(|p| p.x, f32::max, f32::MIN), 450. + 232. * unit));
        assert!(near(edge(|p| p.y, f32::min, f32::MAX), 180. + 24. * unit));
        assert!(near(edge(|p| p.y, f32::max, f32::MIN), 180. + 248. * unit));
        for shape in landed.iter().rev().take(2) {
            assert_eq!(shape.color, Rgba::from(Theme::light().text));
        }
    }
}
