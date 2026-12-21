//! The send-off: a sent message's window folds into a paper plane that flies off the top of the
//! screen.
//!
//! GPUI cannot fold a window, so a see-through window over the whole display draws a sheet of
//! paper, in the theme's colors, where the compose window is, and closes that window once the
//! sheet covers it. The sheet is flat polygons, seen from above: a fold turns a flap about its
//! crease, which from there only moves the flap's far points towards the crease and out the
//! other side. No lines are drawn on it: its parts differ in shade, as paper in the light does,
//! and a grain of fibers and flecks lies over them. Along the wings' edges it is stamped with
//! Paperplane's address and the one the message goes to. GPUI turns no text, so each stamp is
//! an SVG of one line, which it does turn.
//!
//! All of it is behind [`launch`]. To drop the effect, close the window where that is called.

use std::f32::consts::PI;
use std::ops::{Add, Sub};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AppContext, Background, Bounds, Context, Hsla, IntoElement, LineJoin,
    ParentElement, PathBuilder, PathStyle, Pixels, Render, Rgba, SharedString, StrokeOptions,
    Styled, SvgRenderer, SvgTextFont, Task, TransformationMatrix, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, canvas, div, fill,
    linear_color_stop, linear_gradient, point, px, radians, size,
};

use crate::theme::Theme;

/// The stages, in seconds: the sheet lies still over the window, shrinks to a sheet of paper,
/// has its top corners folded in, then its slanted edges, is folded into a plane, and flies.
const HOLD: f32 = 0.14;
const SHRINK: f32 = 0.26;
const FOLD: f32 = 0.24;
const SHAPE: f32 = 0.20;
const FLIGHT: f32 = 0.75;
const TOTAL: f32 = HOLD + SHRINK + FOLD + FOLD + SHAPE + FLIGHT;

/// How long the compose window may stay if the sheet never shows.
const SOURCE_LINGER: Duration = Duration::from_millis(250);

/// The sheet is this many times as tall as half its width.
const SHEET_RATIO: f32 = 2.6;
/// How far down its side the second crease ends, in half widths: 1 + √2.
const SECOND_CREASE: f32 = 2.414;
/// How far the plane pulls back before it goes.
const PULL_BACK: f32 = 14.;
/// How round the paper's corners are.
const SOFT: f32 = 2.5;
/// How much lighter a part is where the light falls on it, and darker at its far end.
const LIGHT: f32 = 0.03;
/// How wide a fiber in the paper is.
const FIBER: f32 = 0.6;

/// What the left wing is stamped with.
const SITE: &str = "Paperplane.co";
const STAMP_FONT: &str = "Menlo, Monaco, Consolas, monospace";
/// The size of a stamp's type, and the smallest it is set in to fit a long address.
const STAMP_SIZE: f32 = 11.;
const STAMP_SMALLEST: f32 = 8.5;
/// The part of a wing's edge a stamp may lie along, from the nose, and its gap from the edge.
const STAMP_FROM: f32 = 0.3;
const STAMP_TO: f32 = 0.9;
const STAMP_INSET: f32 = 5.;

/// Folds the window into a plane, stamped with the address its message goes `to`, and closes
/// it. Without a display to draw on, only closes it.
pub(crate) fn launch(to: Option<String>, window: &mut Window, cx: &mut App) {
    fold_away(to, Source::Sent(window.window_handle()), window, cx);
}

/// Plays the send-off for a message that is not sent: its window is only hidden, and is back
/// once the plane has gone. To tune the send-off by, from a button that is hidden unless asked
/// for; with it go [`Source::Rehearsed`] and [`Hidden`].
pub(crate) fn rehearse(to: Option<String>, window: &mut Window, cx: &mut App) {
    fold_away(to, Source::Rehearsed(Hidden::front()), window, cx);
}

/// The window that folds, and what becomes of it under the sheet.
#[derive(Clone)]
enum Source {
    Sent(AnyWindowHandle),
    Rehearsed(Hidden),
}

impl Source {
    fn put_away(&self, cx: &mut App) {
        match self {
            // Gone already, if the other way to close it came first.
            Self::Sent(window) => drop(window.update(cx, |_, window, _| window.remove_window())),
            Self::Rehearsed(hidden) => hidden.show(false),
        }
    }

    fn bring_back(&self) {
        if let Self::Rehearsed(hidden) = self {
            hidden.show(true);
        }
    }
}

/// The window in front when a rehearsal starts, which is its compose window. GPUI can only
/// close a window, so AppKit makes it see-through and solid again. Taking it off the screen
/// would move it on its return, if it reached under the Dock.
#[cfg(target_os = "macos")]
#[derive(Clone)]
struct Hidden(Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>);

#[cfg(target_os = "macos")]
impl Hidden {
    fn front() -> Self {
        let app =
            objc2::MainThreadMarker::new().map(objc2_app_kit::NSApplication::sharedApplication);
        Self(app.and_then(|app| app.keyWindow()))
    }

    fn show(&self, shown: bool) {
        if let Some(window) = &self.0 {
            window.setAlphaValue(if shown { 1. } else { 0. });
        }
    }
}

/// Elsewhere the window stays where it is.
#[cfg(not(target_os = "macos"))]
#[derive(Clone)]
struct Hidden;

#[cfg(not(target_os = "macos"))]
impl Hidden {
    fn front() -> Self {
        Self
    }

    fn show(&self, _: bool) {}
}

fn fold_away(to: Option<String>, source: Source, window: &mut Window, cx: &mut App) {
    let from = window.bounds();
    let Some(display) = window.display(cx) else {
        source.put_away(cx);
        source.bring_back();
        return;
    };
    let paper = Paper::of(Theme::get(cx));
    let size = (from.size.width.as_f32(), from.size.height.as_f32());
    // The first line of type set reads the system's fonts, which takes too long for a frame.
    let renderer = cx.svg_renderer();
    let stamps = cx.background_spawn(async move {
        let along = fold(TOTAL - FLIGHT, size, 0., &paper).edges?[0].length();
        let set = |text: &str| Stamp::set(&renderer, text, along * (STAMP_TO - STAMP_FROM));
        Some(Stamps {
            lines: [set(SITE), to.as_deref().and_then(set)],
            along,
        })
    });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(display.bounds())),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: Some(display.id()),
        window_background: WindowBackgroundAppearance::Transparent,
        // It never has focus, and would fly at half the frames.
        inactive_frame_interval: None,
        ..WindowOptions::default()
    };
    let folded = source.clone();
    let opening = cx.open_window(options, move |window, cx| {
        cx.new(|cx| SendOff::new(folded, from, paper, stamps, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(error) = opening.await {
            tracing::warn!(%error, "could not open the window for the send-off");
            cx.update(|cx| source.put_away(cx));
            source.bring_back();
        }
    })
    .detach();
}

struct SendOff {
    source: Source,
    from: Bounds<Pixels>,
    paper: Paper,
    grain: Rc<Grain>,
    stamps: Option<Rc<Stamps>>,
    started: Option<Instant>,
    _tasks: [Task<()>; 3],
}

impl SendOff {
    fn new(
        source: Source,
        from: Bounds<Pixels>,
        paper: Paper,
        stamps: Task<Option<Stamps>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        bare_window();
        let stamps = cx.spawn(async move |this, cx| {
            let stamps = stamps.await.map(Rc::new);
            let _ = this.update(cx, |this, _| this.stamps = stamps);
        });
        let lingering = source.clone();
        let linger = cx.spawn(async move |_, cx| {
            cx.background_executor().timer(SOURCE_LINGER).await;
            cx.update(|cx| lingering.put_away(cx));
        });
        let end = cx.spawn_in(window, async move |this, cx| {
            let whole = Duration::from_secs_f32(TOTAL) + SOURCE_LINGER;
            cx.background_executor().timer(whole).await;
            let _ = this.update_in(cx, |_, window, _| window.remove_window());
        });
        Self {
            source,
            from,
            paper,
            grain: Rc::new(Grain::new()),
            stamps: None,
            started: None,
            _tasks: [linger, end, stamps],
        }
    }
}

impl Drop for SendOff {
    fn drop(&mut self) {
        self.source.bring_back();
    }
}

/// Takes the shadow and the edge off the window being opened, which would show across the
/// screen, and lets clicks through to what is under it. GPUI has neither setting; its pop-up
/// level tells the window apart, as nothing else in Paperplane is one.
#[cfg(target_os = "macos")]
fn bare_window() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    const POP_UP_LEVEL: isize = 101;
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    for window in NSApplication::sharedApplication(main_thread).windows() {
        if window.level() == POP_UP_LEVEL {
            window.setHasShadow(false);
            window.setIgnoresMouseEvents(true);
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn bare_window() {}

impl Render for SendOff {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let started = *self.started.get_or_insert_with(|| {
            // The first frame is drawn before the window shows, so the second is the first
            // that is surely on screen over the compose window.
            let source = self.source.clone();
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |_, cx| source.put_away(cx));
            });
            Instant::now()
        });
        let elapsed = started.elapsed().as_secs_f32();
        if elapsed < TOTAL {
            window.request_animation_frame();
        }
        let (from, paper, grain) = (self.from, self.paper, self.grain.clone());
        let stamps = self.stamps.clone();
        let sheet = canvas(
            |_, _, _| (),
            move |_, (), window, cx| {
                // Both are measured from the display's corner.
                let over = window.bounds();
                let center = from.center() - over.origin;
                let room = center.y.as_f32();
                let size = (from.size.width.as_f32(), from.size.height.as_f32());
                let sheet = fold(elapsed, size, room, &paper);
                let center = v(center.x.as_f32(), center.y.as_f32());
                for piece in &sheet.pieces {
                    piece.paint(center, window);
                }
                if let Some(stamps) = &stamps {
                    stamps.paint(&sheet, center, &paper, window, cx);
                }
                grain.paint(&sheet, center, &paper, window);
            },
        );
        div().size_full().child(sheet.size_full())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct V {
    x: f32,
    y: f32,
}

const fn v(x: f32, y: f32) -> V {
    V { x, y }
}

impl V {
    /// Where the point shows once its flap has turned `turn` of a half turn about the crease
    /// from `a` to `b`.
    fn folded(self, a: V, b: V, turn: f32) -> V {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let along = ((self.x - a.x) * dx + (self.y - a.y) * dy) / (dx * dx + dy * dy);
        let foot = v(a.x + dx * along, a.y + dy * along);
        let seen = (PI * turn).cos();
        v(
            foot.x + (self.x - foot.x) * seen,
            foot.y + (self.y - foot.y) * seen,
        )
    }
}

impl Add for V {
    type Output = V;

    fn add(self, other: V) -> V {
        v(self.x + other.x, self.y + other.y)
    }
}

impl Sub for V {
    type Output = V;

    fn sub(self, other: V) -> V {
        v(self.x - other.x, self.y - other.y)
    }
}

impl V {
    fn length(self) -> f32 {
        self.x.hypot(self.y)
    }

    fn times(self, by: f32) -> V {
        v(self.x * by, self.y * by)
    }
}

/// A wing's outer edge, from the nose to the wing's tip.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Edge(V, V);

impl Edge {
    fn length(self) -> f32 {
        (self.1 - self.0).length()
    }
}

fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn blend(from: Rgba, to: Rgba, t: f32) -> Rgba {
    Rgba {
        r: lerp(from.r, to.r, t),
        g: lerp(from.g, to.g, t),
        b: lerp(from.b, to.b, t),
        a: lerp(from.a, to.a, t),
    }
}

fn lit(color: Rgba, by: f32) -> Rgba {
    let lit = |part: f32| (part + by).clamp(0., 1.);
    Rgba {
        r: lit(color.r),
        g: lit(color.g),
        b: lit(color.b),
        a: color.a,
    }
}

/// One flat part of the sheet, measured from the middle of the compose window. Later ones lie
/// over earlier ones.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    points: Vec<V>,
    color: Rgba,
    /// How much lighter than its color the part's top is, and its bottom darker.
    light: f32,
    /// How far the part reaches past its points on every side, which rounds its corners by as
    /// much. Parts that share a corner stay joined there, as each grows the same way.
    soft: f32,
    /// Whether it is paper, with a grain, and not a shadow.
    paper: bool,
}

impl Piece {
    fn new(points: impl Into<Vec<V>>, color: Rgba) -> Self {
        Self {
            points: points.into(),
            color,
            light: LIGHT,
            soft: SOFT,
            paper: true,
        }
    }

    fn shade(&self) -> Background {
        let by = self.light;
        if by == 0. {
            return self.color.into();
        }
        // From the top down.
        linear_gradient(
            180.,
            linear_color_stop(lit(self.color, by), 0.),
            linear_color_stop(lit(self.color, -by), 1.),
        )
    }

    fn holds(&self, p: V) -> bool {
        let Some(mut last) = self.points.last().copied() else {
            return false;
        };
        let mut inside = false;
        for &next in &self.points {
            let crosses = (next.y > p.y) != (last.y > p.y);
            if crosses && p.x < next.x + (last.x - next.x) * (p.y - next.y) / (last.y - next.y) {
                inside = !inside;
            }
            last = next;
        }
        inside
    }

    fn paint(&self, middle: V, window: &mut Window) {
        let at = |p: &V| point(px(p.x + middle.x), px(p.y + middle.y));
        let points: Vec<_> = self.points.iter().map(at).collect();
        if self.soft > 0. {
            // A line with round corners along the part's edge, half of it outside.
            let style = PathStyle::Stroke(StrokeOptions {
                line_width: 2. * self.soft,
                line_join: LineJoin::Round,
                ..StrokeOptions::default()
            });
            let mut line = PathBuilder::fill().with_style(style);
            line.add_polygon(&points, true);
            if let Ok(path) = line.build() {
                window.paint_path(path, self.shade());
            }
        }
        let mut fill = PathBuilder::fill();
        fill.add_polygon(&points, true);
        if let Ok(path) = fill.build() {
            window.paint_path(path, self.shade());
        }
    }
}

/// The paper, in the theme's colors, so it is the window that folds: the window's own color,
/// the paper's face once it is off the window, its back, the back in the shade of another fold,
/// the fold under the plane as it shows between the wings, and the two colors of its grain.
#[derive(Debug, Clone, Copy)]
struct Paper {
    window: Rgba,
    face: Rgba,
    back: Rgba,
    shaded: Rgba,
    keel: Rgba,
    pale: Rgba,
    dark: Rgba,
    ink: Hsla,
}

impl Paper {
    fn of(theme: &Theme) -> Self {
        let (pale, dark) = if theme.is_dark {
            (0.05, 0.22)
        } else {
            (0.5, 0.055)
        };
        let grain = |tone: f32, a: f32| Rgba {
            r: tone,
            g: tone,
            b: tone,
            a,
        };
        Self {
            window: theme.background.into(),
            // A step off the window's color, or the plane would not show over Paperplane.
            face: theme.surface.into(),
            back: theme.surface_hover.into(),
            shaded: theme.surface_active.into(),
            // Darker than the darkest of the paper, which the theme's shades run towards
            // when it is light and away from when it is dark.
            keel: lit(
                if theme.is_dark {
                    theme.surface.into()
                } else {
                    theme.surface_active.into()
                },
                -0.07,
            ),
            pale: grain(1., pale),
            dark: grain(0., dark),
            ink: theme.text_muted,
        }
    }
}

/// The paper's grain: short fibers and flecks, paler and darker than the paper. Each has a
/// place on the sheet, from -1 to 1 across it and down it, and keeps its own size whatever the
/// sheet's.
struct Grain {
    fibers: Vec<Fiber>,
    flecks: Vec<Fleck>,
}

struct Fiber {
    at: V,
    /// From its middle to one end.
    reach: V,
    /// From its middle to where it bends towards.
    bend: V,
    pale: bool,
}

struct Fleck {
    at: V,
    size: f32,
    pale: bool,
}

impl Grain {
    /// The same grain every time, from a fixed seed.
    fn new() -> Self {
        let mut seed = 0x2545_f491_u32;
        let mut roll = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        let mut fibers = Vec::new();
        for _ in 0..520 {
            let at = v(roll() * 2. - 1., roll() * 2. - 1.);
            let (turn, half) = (roll() * PI, 1.5 + roll() * 3.5);
            let along = v(turn.cos(), turn.sin());
            let bend = (roll() - 0.5) * half * 0.8;
            fibers.push(Fiber {
                at,
                reach: v(along.x * half, along.y * half),
                bend: v(-along.y * bend, along.x * bend),
                pale: roll() < 0.5,
            });
        }
        let mut flecks = Vec::new();
        for _ in 0..2600 {
            flecks.push(Fleck {
                at: v(roll() * 2. - 1., roll() * 2. - 1.),
                size: 0.8 + roll() * roll() * 1.4,
                pale: roll() < 0.5,
            });
        }
        Self { fibers, flecks }
    }

    fn paint(&self, sheet: &Sheet, middle: V, paper: &Paper, window: &mut Window) {
        if sheet.grain <= 0. {
            return;
        }
        let place = |at: V| v(at.x * sheet.half.x, at.y * sheet.half.y) + sheet.middle;
        let on_paper = |p: V| {
            sheet
                .pieces
                .iter()
                .any(|piece| piece.paper && piece.holds(p))
        };
        let at = |p: V| point(px(p.x + middle.x), px(p.y + middle.y));
        for pale in [true, false] {
            let mut color = if pale { paper.pale } else { paper.dark };
            color.a *= sheet.grain;
            let mut fibers = PathBuilder::stroke(px(FIBER));
            let mut any = false;
            for fiber in self.fibers.iter().filter(|fiber| fiber.pale == pale) {
                let middle = place(fiber.at);
                let (from, to) = (middle - fiber.reach, middle + fiber.reach);
                if on_paper(from) && on_paper(to) {
                    fibers.move_to(at(from));
                    fibers.curve_to(at(to), at(middle + fiber.bend));
                    any = true;
                }
            }
            if any && let Ok(path) = fibers.build() {
                window.paint_path(path, color);
            }
            for fleck in self.flecks.iter().filter(|fleck| fleck.pale == pale) {
                let middle = place(fleck.at);
                if on_paper(middle) {
                    let half = v(fleck.size / 2., fleck.size / 2.);
                    let bounds =
                        Bounds::new(at(middle - half), size(px(fleck.size), px(fleck.size)));
                    window.paint_quad(fill(bounds, color).corner_radii(px(fleck.size / 2.)));
                }
            }
        }
    }
}

/// The lines of type along the wings' edges, the left wing's first, set for edges this long.
struct Stamps {
    lines: [Option<Stamp>; 2],
    along: f32,
}

/// One line of type, as an SVG of this width and height.
struct Stamp {
    name: SharedString,
    svg: String,
    size: (f32, f32),
}

impl Stamp {
    /// Sets `text` in a line no longer than `room`: smaller if it is long, and cut short if it
    /// is longer still.
    fn set(renderer: &SvgRenderer, text: &str, room: f32) -> Option<Self> {
        let font = |size: f32| SvgTextFont {
            family: STAMP_FONT,
            size,
            weight: "normal",
            style: "normal",
        };
        let width = |text: &str, size: f32| renderer.measure_text_width(text, &font(size)).ok();
        let mut text = text.trim().to_owned();
        let mut wide = width(&text, STAMP_SIZE)?;
        if text.is_empty() || wide <= 0. {
            return None;
        }
        let type_size = (STAMP_SIZE * room / wide).clamp(STAMP_SMALLEST, STAMP_SIZE);
        wide *= type_size / STAMP_SIZE;
        if wide > room {
            let letters = text.chars().count() as f32;
            let kept = (letters * room / wide) as usize;
            text = text.chars().take(kept.saturating_sub(1)).collect();
            text.push('…');
            wide = width(&text, type_size)?.min(room);
        }
        let (wide, high) = (wide.ceil() + 4., (type_size * 1.5).ceil());
        let mut inked = String::new();
        for letter in text.chars() {
            match letter {
                '&' => inked.push_str("&amp;"),
                '<' => inked.push_str("&lt;"),
                '>' => inked.push_str("&gt;"),
                letter => inked.push(letter),
            }
        }
        let (middle, line) = (wide / 2., type_size * 1.05);
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{high}" viewBox="0 0 {wide} {high}"><text x="{middle}" y="{line}" text-anchor="middle" xml:space="preserve" font-family="{STAMP_FONT}" font-size="{type_size}">{inked}</text></svg>"#
        );
        Some(Self {
            // GPUI keeps the picture it draws of an SVG under its name.
            name: format!("send-off/{text}/{type_size}").into(),
            svg,
            size: (wide, high),
        })
    }
}

impl Stamps {
    fn paint(&self, sheet: &Sheet, middle: V, paper: &Paper, window: &mut Window, cx: &App) {
        let Some(edges) = sheet.edges else {
            return;
        };
        if sheet.ink <= 0. {
            return;
        }
        // Clockwise round the plane: up the left wing and down the right one, which leaves the
        // top of the type at the edge on both.
        for ((stamp, edge), down) in self.lines.iter().zip(edges).zip([-1., 1.]) {
            let Some(stamp) = stamp else {
                continue;
            };
            let (run, length) = (edge.1 - edge.0, edge.length());
            if length <= 0. {
                continue;
            }
            let scale = length / self.along;
            let reads = run.times(down / length);
            let inwards = v(-reads.y, reads.x);
            let (wide, high) = stamp.size;
            let at = edge.0
                + run.times((STAMP_FROM + STAMP_TO) / 2.)
                + inwards.times((STAMP_INSET + high / 2.) * scale)
                + middle;
            // Whole pixels, or the picture would be drawn anew for every size they round to.
            let corner = point(
                px((at.x - wide / 2.).round()),
                px((at.y - high / 2.).round()),
            );
            let bounds = Bounds::new(corner, size(px(wide), px(high)));
            let about = bounds.center().scale(window.scale_factor());
            let turned = TransformationMatrix::unit()
                .translate(about)
                .rotate(radians(reads.y.atan2(reads.x)))
                .scale(size(scale, scale))
                .translate(about.map(|side| -side));
            let ink = paper.ink.opacity(sheet.ink);
            let name = stamp.name.clone();
            if let Err(error) =
                window.paint_svg(bounds, name, Some(stamp.svg.as_bytes()), turned, ink, cx)
            {
                tracing::debug!(%error, "could not stamp the plane");
            }
        }
    }
}

/// The sheet at one moment: its parts, half its width and height, where its middle is, how much
/// of its grain shows, and, once it has wings, their edges, the left one's first, and how much
/// of the type along them shows.
struct Sheet {
    pieces: Vec<Piece>,
    half: V,
    middle: V,
    grain: f32,
    edges: Option<[Edge; 2]>,
    ink: f32,
}

/// The outer edges of a plane's wings, which are those of the flaps that lie on them.
fn edges(plane: &[Piece]) -> Option<[Edge; 2]> {
    let edge = |flap: &Piece| Some(Edge(*flap.points.first()?, *flap.points.get(1)?));
    Some([edge(plane.get(2)?)?, edge(plane.get(3)?)?])
}

/// The sheet `elapsed` seconds in, for a window of `size` whose middle is `room` below the top
/// of the screen.
fn fold(elapsed: f32, size: (f32, f32), room: f32, paper: &Paper) -> Sheet {
    let (w, h) = (size.0 / 2., size.1 / 2.);
    // Half the sheet's width and height.
    let b = (size.1 * 0.95).clamp(380., 640.) / 2.;
    let a = 2. * b / SHEET_RATIO;
    let top = v(0., -b);
    let side = |x: f32, down: f32| v(x * a, -b + down * a);
    let still = |pieces: Vec<Piece>| Sheet {
        pieces,
        half: v(a, b),
        middle: v(0., 0.),
        grain: 1.,
        edges: None,
        ink: 0.,
    };

    let mut t = elapsed - HOLD;
    if t < SHRINK {
        let t = ease(t / SHRINK);
        let (x, y) = (lerp(w, a, t), lerp(h, b, t));
        let sheet = [v(-x, -y), v(x, -y), v(x, y), v(-x, y)];
        // The window itself at first: its color and its shape, lit evenly and without a grain.
        let mut piece = Piece::new(sheet, blend(paper.window, paper.face, t));
        piece.light = LIGHT * t;
        piece.soft = SOFT * t;
        return Sheet {
            pieces: vec![piece],
            half: v(x, y),
            grain: t,
            ..still(Vec::new())
        };
    }
    t -= SHRINK;
    if t < FOLD {
        // The top corners, to the middle.
        let turn = ease(t / FOLD);
        let color = if turn < 0.5 { paper.face } else { paper.back };
        let flap = |x: f32| {
            let corner = v(x * a, -b).folded(top, side(x, 1.), turn);
            Piece::new([top, side(x, 1.), corner], color)
        };
        let sheet = [top, side(1., 1.), v(a, b), v(-a, b), side(-1., 1.)];
        return still(vec![Piece::new(sheet, paper.face), flap(-1.), flap(1.)]);
    }
    t -= FOLD;
    if t < FOLD {
        // The slanted edges, to the middle, over what is left showing of the corners.
        let turn = ease(t / FOLD);
        let color = if turn < 0.5 { paper.back } else { paper.shaded };
        let end = |x: f32| side(x, SECOND_CREASE);
        let corner = |x: f32| {
            let under = SECOND_CREASE - 2.;
            Piece::new([top, side(x * under, 1.), side(0., 1.)], paper.back)
        };
        let flap = |x: f32| {
            let edge = side(x, 1.).folded(top, end(x), turn);
            Piece::new([top, end(x), edge], color)
        };
        let sheet = [top, end(1.), v(a, b), v(-a, b), end(-1.)];
        let sheet = Piece::new(sheet, paper.face);
        return still(vec![sheet, corner(-1.), corner(1.), flap(-1.), flap(1.)]);
    }
    t -= FOLD;
    if t < SHAPE {
        let shaped = ease(t / SHAPE);
        let plane = plane(a, b, shaped, paper);
        return Sheet {
            edges: edges(&plane),
            ink: shaped,
            ..still(plane)
        };
    }
    t -= SHAPE;

    let t = (t / FLIGHT).min(1.);
    // It pulls back a little, then goes.
    let pull = 0.16;
    if t < pull {
        let back = v(0., PULL_BACK * ease(t / pull));
        let plane = plane(a, b, 1., paper).into_iter();
        let plane: Vec<_> = plane.map(|piece| piece.placed(1., back)).collect();
        return Sheet {
            edges: edges(&plane),
            ink: 1.,
            middle: back,
            ..still(plane)
        };
    }
    let t = ((t - pull) / (1. - pull)).powf(2.2);
    // Straight up, until all of it is past the top.
    let at = v(0., lerp(PULL_BACK, -room - 2. * b, t));
    let scale = lerp(1., 0.8, t);

    let flat = plane(a, b, 1., paper);
    let plane = flat.iter().map(|piece| piece.clone().placed(scale, at));
    let plane: Vec<_> = plane.collect();
    let lift = lerp(18., 70., t);
    let below = v(at.x + lift * 0.4, at.y + lift);
    // The wings alone, or the rest would darken the shadow twice. Not grown either, which
    // would darken it where the growth lies over the wing.
    let shadow = flat[..2].iter().map(|wing| Piece {
        color: Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 0.14 * (1. - t),
        },
        light: 0.,
        soft: 0.,
        paper: false,
        ..wing.clone().placed(scale, below)
    });
    let shadow: Vec<_> = shadow.collect();
    Sheet {
        edges: edges(&plane),
        ink: 1.,
        half: v(a * scale, b * scale),
        middle: at,
        ..still(shadow.into_iter().chain(plane).collect())
    }
}

impl Piece {
    fn placed(mut self, scale: f32, by: V) -> Self {
        for point in &mut self.points {
            *point = v(point.x * scale + by.x, point.y * scale + by.y);
        }
        self.soft *= scale;
        self
    }
}

/// The plane from above, nose up: `shaped` of the way from the folded sheet to it.
fn plane(a: f32, b: f32, shaped: f32, paper: &Paper) -> Vec<Piece> {
    let narrow = lerp(1., 0.9, shaped);
    let (left, right) = (-narrow, narrow);
    let top = v(0., -b);
    let crease = -b + SECOND_CREASE * a;
    // The wing's edge straightens between the nose and the tip.
    let edge = lerp(a, a * SECOND_CREASE / SHEET_RATIO, shaped);
    let tail = v(0., b);
    let fold = v(0., -b + 2f32.sqrt() * a);
    // Both wings lie flat, so they are of one shade and end in one straight line.
    let wing = |x: f32| Piece::new([top, v(x * edge, crease), v(x * a, b), tail], paper.face);
    let flap = |x: f32| Piece::new([top, v(x * edge, crease), fold], paper.shaded);
    let keel = 0.05 * a * shaped;
    let keel = [top, v(-keel, tail.y), v(keel, tail.y)];
    vec![
        wing(left),
        wing(right),
        flap(left),
        flap(right),
        Piece::new(keel, blend(paper.shaded, paper.keel, shaped)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (640., 560.);
    const ROOM: f32 = 500.;

    fn sheet(elapsed: f32) -> Sheet {
        fold(elapsed, SIZE, ROOM, &Paper::of(&Theme::dark()))
    }

    fn at(elapsed: f32) -> Vec<Piece> {
        sheet(elapsed).pieces
    }

    fn near(one: V, other: V) -> bool {
        (one.x - other.x).abs() < 0.01 && (one.y - other.y).abs() < 0.01
    }

    #[test]
    fn it_starts_as_the_window_in_its_own_color() {
        let sheet = at(0.);
        let corners = [
            v(-320., -280.),
            v(320., -280.),
            v(320., 280.),
            v(-320., 280.),
        ];
        assert_eq!(sheet.len(), 1);
        assert_eq!(sheet[0].points, corners);
        assert_eq!(sheet[0].color, Rgba::from(Theme::dark().background));
        assert_eq!(sheet[0].soft, 0.);
        assert_eq!(sheet[0].light, 0., "lit evenly, as the window is");
        assert_eq!(super::tests::sheet(0.).grain, 0.);
    }

    #[test]
    fn it_is_paper_by_the_time_it_is_folded() {
        let folding = sheet(HOLD + SHRINK);
        assert_eq!(folding.grain, 1.);
        assert_eq!(folding.pieces[0].color, Rgba::from(Theme::dark().surface));
        assert_eq!(folding.pieces[0].soft, SOFT);
    }

    #[test]
    fn its_wings_have_edges_to_stamp_once_it_is_a_plane() {
        assert!(sheet(HOLD + SHRINK + FOLD).edges.is_none());
        let shaping = sheet(TOTAL - FLIGHT - SHAPE + 0.001);
        assert!(shaping.edges.is_some());
        assert!(shaping.ink < 0.01, "the type comes with the wings");
        let plane = sheet(TOTAL - FLIGHT + 0.001);
        let [left, right] = plane.edges.unwrap();
        assert_eq!(plane.ink, 1.);
        assert!(near(left.0, right.0), "both from the nose");
        assert!(left.1.x < 0. && right.1.x > 0.);
        assert!((left.length() - right.length()).abs() < 0.01);
    }

    #[test]
    fn a_stamp_is_set_to_fit_its_wing() {
        let renderer = SvgRenderer::new(std::sync::Arc::new(()));
        let short = Stamp::set(&renderer, SITE, 300.).unwrap();
        assert!(short.size.0 <= 304.);
        assert!(short.svg.contains(">Paperplane.co</text>"));
        assert!(short.svg.contains(r#"font-size="11""#));

        let long = "a.very.long.name.of.someone&co@a-long-department.example.com";
        let long = Stamp::set(&renderer, long, 120.).unwrap();
        assert!(long.size.0 <= 124., "{}", long.size.0);
        assert!(long.svg.contains(r#"font-size="8.5""#));
        assert!(long.svg.contains("…</text>"), "cut short: {}", long.svg);
        assert!(!long.svg.contains("example.com"));

        assert!(Stamp::set(&renderer, "  ", 300.).is_none());
        let escaped = Stamp::set(&renderer, "a&b<c>", 300.).unwrap();
        assert!(escaped.svg.contains(">a&amp;b&lt;c&gt;</text>"));
    }

    #[test]
    fn a_part_holds_only_what_lies_inside_it() {
        let wing = Piece::new([v(0., -10.), v(-8., 10.), v(0., 6.)], Rgba::default());
        assert!(wing.holds(v(-2., 4.)));
        assert!(!wing.holds(v(2., 4.)), "across the middle");
        assert!(!wing.holds(v(-2., 9.)), "in the notch of the tail");
    }

    #[test]
    fn the_grain_is_the_same_every_time_and_within_the_sheet() {
        let (one, other) = (Grain::new(), Grain::new());
        assert_eq!(one.fibers.len(), other.fibers.len());
        for (fiber, same) in one.fibers.iter().zip(&other.fibers) {
            assert_eq!(fiber.at, same.at);
        }
        for fleck in &one.flecks {
            assert!(fleck.at.x.abs() <= 1. && fleck.at.y.abs() <= 1.);
        }
    }

    #[test]
    fn a_folded_point_ends_across_its_crease() {
        let corner = v(-100., -130.);
        let (top, side) = (v(0., -130.), v(-100., -30.));
        assert!(near(corner.folded(top, side, 0.), corner));
        assert!(
            near(corner.folded(top, side, 0.5), v(-50., -80.)),
            "on the crease"
        );
        assert!(
            near(corner.folded(top, side, 1.), v(0., -30.)),
            "on the middle line"
        );
    }

    #[test]
    fn each_stage_starts_where_the_last_one_ended() {
        let outline = |pieces: &[Piece]| {
            let all = pieces.iter().flat_map(|piece| piece.points.iter());
            let xs = all.clone().map(|p| p.x);
            let ys = all.map(|p| p.y);
            [
                xs.clone().fold(f32::MAX, f32::min),
                xs.fold(f32::MIN, f32::max),
                ys.clone().fold(f32::MAX, f32::min),
                ys.fold(f32::MIN, f32::max),
            ]
        };
        let mut stage = HOLD;
        for length in [SHRINK, FOLD, FOLD, SHAPE] {
            stage += length;
            let (before, after) = (outline(&at(stage - 0.0001)), outline(&at(stage)));
            for (before, after) in before.into_iter().zip(after) {
                assert!(
                    (before - after).abs() < 1.,
                    "a jump at {stage}: {before} to {after}"
                );
            }
        }
    }

    #[test]
    fn it_flies_straight_up_past_the_top_of_the_screen() {
        let plane = |elapsed: f32| at(elapsed).pop().unwrap();
        let nose = |elapsed: f32| plane(elapsed).points[0];
        let (early, late) = (nose(TOTAL - FLIGHT * 0.5), nose(TOTAL - FLIGHT * 0.1));
        assert_eq!((early.x, late.x), (0., 0.));
        assert!(late.y < early.y);
        for piece in at(TOTAL) {
            for point in piece.points {
                assert!(point.y < -ROOM, "{point:?} is still on screen");
            }
        }
    }
}
