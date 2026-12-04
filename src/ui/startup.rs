//! The launch scene: a steel app tile lifts out of its grid and dissolves.
//!
//! It speaks the language of the family's intros: polished steel on the window colour with quiet
//! corner lights, a glint across the metal, an accent charge with two pulse rings, and an iris
//! that opens onto the real Applications view. A 3x3 grid of steel app tiles settles in as a wave.
//! The centre tile is selected, lifts out of its slot and dissolves into accent dust, swept from
//! one corner to the other, while a clean-up scan under the name sweeps away leftover ticks. The
//! neighbours close the gap, the steel charges, two rings leave the vacated slot, and the iris
//! opens from it. A click or Esc runs the ending at once.
//!
//! The scene is drawn every frame as one antialiased mesh for the CPU rasterizer. Its clock is
//! the wall clock from the first presented frame, so a late paint skips ahead instead of
//! stretching the intro.

mod brush;

use crate::{
    i18n::Language,
    settings::{Settings, Theme},
};
use brush::{Brush, Fill, HalfPlane, Ink, rounded_rect};
use egui::{
    Align2, Color32, Context, FontFamily, FontId, Id, LayerId, Order, Painter, Pos2, Rect, Sense,
    Shape, Vec2, pos2, vec2,
};
#[cfg(any(windows, test))]
use std::time::Duration;

// The stages in milliseconds of intro time.
const WAVE_STAGGER: f32 = 42.;
const TILE_VISIBLE: f32 = 170.;
const TILE_SETTLE: f32 = 420.;
const SELECT_START: f32 = 300.;
const SELECT_FULL: f32 = 460.;
const LIFT_START: f32 = 380.;
const LIFT_END: f32 = 720.;
const DISSOLVE_START: f32 = 640.;
const DISSOLVE_END: f32 = 900.;
const CLOSE_START: f32 = 860.;
const CLOSE_END: f32 = 1200.;
const GLINT_START: f32 = 380.;
const GLINT_END: f32 = 1080.;
const PULSES: [(f32, f32); 2] = [(760., 1.), (880., 0.7)];
const PULSE_LENGTH: f32 = 420.;
const TITLE_START: f32 = 200.;
const TITLE_VISIBLE: f32 = 460.;
const RULE_START: f32 = 420.;
const RULE_DRAWN: f32 = 700.;
const SCAN_START: f32 = 480.;
const SCAN_END: f32 = 900.;
const SCAN_GONE: f32 = 1060.;
const CAPTION_START: f32 = 500.;
const CAPTION_VISIBLE: f32 = 760.;
const TEXT_GONE_START: f32 = 1210.;
const EXIT_START: f32 = 1320.;
const EXIT_END: f32 = 1640.;
/// The iris opens from the vacated slot onto the Applications view between this time and the end.
const OPEN_START: f32 = 1380.;
const END: f32 = 1720.;
/// A click or Esc runs the ending over this time.
const DISMISS: f32 = 340.;

/// The share of the iris that is clear; the rest is its soft edge.
const IRIS_CLEAR: f32 = 0.68;
/// How much the mark grows as it flies past the viewer.
const FLIGHT: f32 = 0.32;
/// The charge stops short of a full tint so the bevels stay readable.
const CHARGE_DEPTH: f32 = 0.82;

// The mark in its own units: a 150-unit grid of 42-unit tiles around the vacated slot at 0, 0.
const MARK: f32 = 150.;
const PITCH: f32 = 54.;
const HALF: f32 = 21.;
const ROUND: f32 = 9.5;
const RIM: f32 = 2.3;
/// The direction of the glint and of the sweep that dissolves the chosen tile.
const SWEEP: Vec2 = vec2(0.870_022, -0.493_013);
const SPARKS: u32 = 104;
const LEFTOVERS: u32 = 15;
const RULE_HALF: f32 = 112.;
const TITLE_HEIGHT: f32 = 32.;
const CAPTION_HEIGHT: f32 = 19.;
const TITLE: &str = "AppUninstaller";
/// The bold face that `design::configure` registers for the title.
pub(crate) const TITLE_FAMILY: &str = "bold";

const WHITE: Color32 = Color32::WHITE;
const BLACK: Color32 = Color32::BLACK;
const WARM: Color32 = Color32::from_rgb(0xe1, 0xc9, 0x92);

#[derive(Default)]
enum Playback {
    /// Waiting for the first presented frame, which starts the clock.
    Pending,
    Live {
        start: f64,
        dismissed: Option<f64>,
    },
    /// Held at one point of the timeline, for screenshots.
    Still(f32),
    #[default]
    Complete,
}

#[derive(Default)]
pub(super) struct Splash {
    playback: Playback,
    pub(super) drawn: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    millis: f32,
    /// How far a click or Esc has run the ending, 0..1.
    dismissed: f32,
}

impl Frame {
    fn at(millis: f32) -> Self {
        Self {
            millis,
            dismissed: 0.,
        }
    }

    fn open(self) -> f32 {
        span(self.millis, OPEN_START, END).max(self.dismissed)
    }

    fn leave(self) -> f32 {
        span(self.millis, EXIT_START, EXIT_END).max(self.dismissed)
    }

    #[cfg(test)]
    fn reveals_desktop(self) -> bool {
        self.open() > 0.
    }
}

impl Splash {
    pub(super) fn start(&mut self) {
        self.playback = Playback::Pending;
    }

    pub(super) fn freeze(&mut self, millis: f32) {
        self.playback = Playback::Still(millis);
    }

    #[cfg(any(windows, test))]
    pub(super) fn presented(&mut self, ctx: &Context, render_time: Duration) {
        if matches!(self.playback, Playback::Pending) {
            let frame_time = ctx.input(|input| input.time);
            self.playback = Playback::Live {
                start: frame_time + render_time.as_secs_f64(),
                dismissed: None,
            };
            ctx.request_repaint();
        }
    }

    pub(super) fn begin_frame(
        &mut self,
        ctx: &Context,
        settings: &Settings,
        reduced_motion: bool,
    ) -> Option<Frame> {
        self.drawn = false;
        if !settings.show_splash_on_launch || reduced_motion {
            self.playback = Playback::Complete;
            return None;
        }
        let now = ctx.input(|input| input.time);
        let playing = matches!(
            self.playback,
            Playback::Pending
                | Playback::Live {
                    dismissed: None,
                    ..
                }
        );
        if playing
            && ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    || input.pointer.any_pressed()
            })
        {
            let start = match self.playback {
                Playback::Live { start, .. } => start,
                _ => now,
            };
            self.playback = Playback::Live {
                start,
                dismissed: Some(now),
            };
        }
        match self.playback {
            Playback::Pending => Some(Frame::at(0.)),
            Playback::Still(millis) => Some(Frame::at(millis)),
            Playback::Live { start, dismissed } => {
                let millis = ((now - start) * 1000.).max(0.) as f32;
                let dismissed = dismissed.map_or(0., |at| {
                    ((now - at) * 1000. / f64::from(DISMISS)).clamp(0., 1.) as f32
                });
                if millis >= END || dismissed >= 1. {
                    self.playback = Playback::Complete;
                    return None;
                }
                ctx.request_repaint();
                Some(Frame { millis, dismissed })
            }
            Playback::Complete => None,
        }
    }

    /// Draws the scene over the Applications view, which is laid out underneath and shows
    /// through the iris. The view is not scaled while it opens: a transformed view would be
    /// rasterized again on every frame of the iris, which the CPU renderer cannot keep smooth.
    pub(super) fn paint(&mut self, ctx: &Context, settings: &Settings, frame: Frame) {
        self.drawn = true;
        let screen = ctx.content_rect();
        let scene = Scene::new(frame, screen, settings.theme);
        let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("launch-scene")));
        let pixels_per_point = ctx.pixels_per_point();
        // The room and the halo hold still for most of the intro. Each has a clip rect of its
        // own, so it stays a separate primitive that the CPU rasterizer keeps between frames and
        // only the moving mark is drawn again.
        for (room, grow) in [(true, 2.), (false, 1.)] {
            let mut brush = Brush::new(pixels_per_point);
            if room {
                scene.room(&mut brush);
            } else {
                scene.halo(&mut brush);
            }
            let mut still = painter.clone();
            still.set_clip_rect(screen.expand(grow));
            still.add(Shape::mesh(brush.finish()));
        }
        let mut brush = Brush::new(pixels_per_point);
        scene.mark(&mut brush);
        painter.add(Shape::mesh(brush.finish()));
        scene.words(&painter, settings.language, pixels_per_point);
        // The scene takes every click, so nothing underneath reacts while the iris opens.
        egui::Area::new(Id::new("launch-scene-input"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .constrain(false)
            .fade_in(false)
            .sense(Sense::click())
            .show(ctx, |ui| ui.set_min_size(screen.size()));
    }
}

#[derive(Clone, Copy)]
struct Curve(f32, f32, f32, f32);

const STANDARD: Curve = Curve(0.4, 0., 0.2, 1.);
const DECELERATE: Curve = Curve(0., 0., 0.2, 1.);
const ACCELERATE: Curve = Curve(0.4, 0., 1., 1.);
const SPRING: Curve = Curve(0.22, 1.18, 0.36, 1.);

impl Curve {
    fn at(self, x: f32) -> f32 {
        if x <= 0. || x >= 1. {
            return x.clamp(0., 1.);
        }
        let value = |t: f32, p: f32, q: f32| {
            let u = 1. - t;
            3. * u * u * t * p + 3. * u * t * t * q + t * t * t
        };
        let (mut low, mut high) = (0., 1.);
        for _ in 0..18 {
            let middle = (low + high) * 0.5;
            if value(middle, self.0, self.2) < x {
                low = middle;
            } else {
                high = middle;
            }
        }
        value((low + high) * 0.5, self.1, self.3)
    }

    /// The input at which a rising curve reaches `y`.
    fn inverse(self, y: f32) -> f32 {
        let (mut low, mut high) = (0., 1.);
        for _ in 0..18 {
            let middle = (low + high) * 0.5;
            if self.at(middle) < y {
                low = middle;
            } else {
                high = middle;
            }
        }
        (low + high) * 0.5
    }
}

fn span(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0., 1.)
}

fn ease(t: f32, from: f32, to: f32) -> f32 {
    STANDARD.at(span(t, from, to))
}

fn charge(t: f32) -> f32 {
    ease(t, 740., 860.) * (1. - ease(t, 940., 1120.))
}

/// A repeatable pseudo-random value in 0..1, so every frame of the dust is the same each run.
fn noise(index: u32, salt: u32) -> f32 {
    let mut x = index.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b) ^ 0x2545_f491;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 / (1 << 24) as f32
}

fn mix(from: Color32, to: Color32, fraction: f32) -> Color32 {
    let fraction = fraction.clamp(0., 1.);
    let [a, b] = [from.to_array(), to.to_array()];
    let channel = |index: usize| {
        (f32::from(a[index]) + (f32::from(b[index]) - f32::from(a[index])) * fraction).round() as u8
    };
    Color32::from_rgb(channel(0), channel(1), channel(2))
}

/// Multiplies a colour by the accent: the steel keeps its bevels and takes the accent's hue.
fn charged(color: Color32, accent: Color32) -> Color32 {
    let [a, b] = [color.to_array(), accent.to_array()];
    let channel = |index: usize| (u16::from(a[index]) * u16::from(b[index]) / 255) as u8;
    Color32::from_rgb(channel(0), channel(1), channel(2))
}

/// A three-point steel ramp: level 0 is the deepest shadow and 1 the brightest edge.
#[derive(Clone, Copy)]
struct Metal {
    dark: Color32,
    body: Color32,
    light: Color32,
}

impl Metal {
    fn tone(self, level: f32) -> Color32 {
        if level < 0.5 {
            mix(self.dark, self.body, level * 2.)
        } else {
            mix(self.body, self.light, (level - 0.5) * 2.)
        }
    }
}

struct Colors {
    window: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    /// The light of the dust and of the cut: near white on the dark theme, the accent on the
    /// light one.
    spark: Color32,
    /// The selected app's picture when it lights up.
    lit: Color32,
    /// The colour that the charge multiplies into the steel.
    tint: Color32,
    /// The strength of the charge's bloom.
    bloom: f32,
    metal: Metal,
    shadow: f32,
    socket: (Color32, Color32),
}

impl Colors {
    fn new(theme: Theme) -> Self {
        let p = crate::design::palette(theme);
        if theme == Theme::Light {
            let accent = p.accent;
            Self {
                window: p.background,
                text: p.text,
                muted: p.muted,
                accent,
                spark: mix(accent, WHITE, 0.15),
                lit: WHITE,
                tint: mix(accent, WHITE, 0.45),
                bloom: 0.30,
                metal: Metal {
                    dark: mix(p.text, accent, 0.25),
                    body: mix(p.muted, accent, 0.30),
                    light: mix(accent, p.background, 0.48),
                },
                shadow: 0.22,
                socket: (
                    mix(p.background, p.text, 0.16),
                    mix(p.background, p.text, 0.05),
                ),
            }
        } else {
            let accent = p.accent_text;
            let steel = mix(p.muted, p.border, 0.30);
            Self {
                window: p.background,
                text: p.text,
                muted: p.muted,
                accent,
                spark: mix(WHITE, accent, 0.25),
                lit: mix(WHITE, accent, 0.25),
                tint: accent,
                bloom: 0.42,
                metal: Metal {
                    dark: mix(mix(steel, p.background, 0.78), accent, 0.12),
                    body: mix(steel, p.background, 0.32),
                    light: mix(steel, WHITE, 0.86),
                },
                shadow: 0.65,
                socket: (
                    mix(p.background, BLACK, 0.45),
                    mix(p.background, steel, 0.12),
                ),
            }
        }
    }
}

/// Where the scene sits in a window of any size: centred, the mark above the name.
struct Layout {
    screen: Rect,
    /// The centre of the grid: the vacated slot, where the charge, the rings and the iris start.
    focal: Pos2,
    /// Points per mark unit.
    unit: f32,
    title_top: f32,
    rule_y: f32,
    caption_top: f32,
}

impl Layout {
    fn new(screen: Rect) -> Self {
        // The grid fills about 28 % of the window height, like the family's other marks.
        let mark = (screen.height() * 0.28)
            .min(screen.width() * 0.2)
            .clamp(60., 260.);
        let block = mark + 26. + TITLE_HEIGHT + 14. + 12. + CAPTION_HEIGHT;
        let top = screen.top() + ((screen.height() - block) * 0.5).max(0.);
        let title_top = top + mark + 26.;
        let rule_y = title_top + TITLE_HEIGHT + 14.;
        Self {
            screen,
            focal: pos2(screen.center().x, top + mark * 0.5),
            unit: mark / MARK,
            title_top,
            rule_y,
            caption_top: rule_y + 12.,
        }
    }
}

/// Mark units to points: the mark scales around the vacated slot as it flies past the viewer.
#[derive(Clone, Copy)]
struct Place {
    origin: Pos2,
    scale: f32,
}

impl Place {
    fn at(self, local: Vec2) -> Pos2 {
        self.origin + local * self.scale
    }
}

#[derive(Clone, Copy)]
enum Part {
    Disc(f32, f32, f32),
    Bar(f32, f32, f32, f32),
    Ring(f32, f32, f32, f32),
    Polygon(&'static [(f32, f32)]),
}

/// The engraved pictures of the nine apps in reading order; the chosen app is in the middle.
const GLYPHS: [&[Part]; 9] = [
    &[Part::Ring(0., 0., 6.6, 2.6)],
    &[Part::Polygon(&[(-4.6, -7.2), (7.6, 0.), (-4.6, 7.2)])],
    &[
        Part::Bar(0., -5., 7.2, 1.35),
        Part::Bar(0., 0., 7.2, 1.35),
        Part::Bar(-2.2, 5., 5., 1.35),
    ],
    &[
        Part::Bar(-5.2, 2.2, 1.7, 5.),
        Part::Bar(0., -1., 1.7, 8.2),
        Part::Bar(5.2, 3.2, 1.7, 4.),
    ],
    &[
        Part::Bar(-3.7, -3.7, 2.9, 2.9),
        Part::Bar(3.7, -3.7, 2.9, 2.9),
        Part::Bar(-3.7, 3.7, 2.9, 2.9),
        Part::Bar(3.7, 3.7, 2.9, 2.9),
    ],
    &[
        Part::Bar(0., 0., 7.4, 1.7),
        Part::Bar(0., -4.75, 1.7, 3.05),
        Part::Bar(0., 4.75, 1.7, 3.05),
    ],
    &[Part::Polygon(&[
        (0., -7.8),
        (7.8, 0.),
        (0., 7.8),
        (-7.8, 0.),
    ])],
    &[Part::Polygon(&[
        (0., -7.6),
        (6.6, -3.8),
        (6.6, 3.8),
        (0., 7.6),
        (-6.6, 3.8),
        (-6.6, -3.8),
    ])],
    &[Part::Disc(-3.9, 0., 3.5), Part::Disc(4.1, 0., 3.5)],
];

/// One tile as it is drawn in one frame.
struct Tile {
    /// Mark units from the vacated slot.
    center: Vec2,
    scale: f32,
    opacity: f32,
    charge: f32,
    glyph: &'static [Part],
    selected: f32,
    clip: Option<HalfPlane>,
}

struct Scene {
    t: f32,
    open: f32,
    leave: f32,
    out: f32,
    reveal: f32,
    layout: Layout,
    colors: Colors,
}

impl Scene {
    fn new(frame: Frame, screen: Rect, theme: Theme) -> Self {
        let leave = frame.leave();
        Self {
            t: frame.millis,
            open: frame.open(),
            leave,
            out: 1. - STANDARD.at(leave),
            reveal: ease(frame.millis, 0., 300.),
            layout: Layout::new(screen),
            colors: Colors::new(theme),
        }
    }

    fn place(&self) -> Place {
        Place {
            origin: self.layout.focal,
            scale: self.layout.unit * (1. + FLIGHT * ACCELERATE.at(self.leave)),
        }
    }

    /// The window colour lit by the corner lights, and the iris that opens in it. It is one
    /// opaque web of rings around the vacated slot whose points carry the lit colour, so the
    /// rasterizer fills the window once instead of blending wide glows over it.
    fn room(&self, brush: &mut Brush) {
        let open = STANDARD.at(self.open);
        if open >= 1. {
            return;
        }
        let screen = self.layout.screen;
        let focal = self.layout.focal;
        let reach = [
            screen.left_top(),
            screen.right_top(),
            screen.left_bottom(),
            screen.right_bottom(),
        ]
        .into_iter()
        .map(|corner| corner.distance(focal))
        .fold(1., f32::max)
            * 1.02;
        // The lights go out with the name, so the iris opens in a plain room: a single colour is
        // the rasterizer's fast path while the view underneath is drawn again every frame.
        let lights = if self.open > 0. {
            0.
        } else {
            1. - ease(self.t, TEXT_GONE_START, OPEN_START)
        };
        let lit = |point: Pos2| Ink::new(self.lit(point, lights), 1.);
        const WEB: usize = 8;
        let mut radii = [0.; WEB + 2];
        if open <= 0. {
            for (index, radius) in radii.iter_mut().enumerate().take(WEB + 1) {
                *radius = reach * (index as f32 / WEB as f32).powf(0.8);
            }
            brush.web(focal, &radii[..=WEB], 64, |_, point| lit(point));
        } else {
            let solid = (reach * open / IRIS_CLEAR).max(1.);
            radii[0] = solid * IRIS_CLEAR;
            for (index, radius) in radii.iter_mut().enumerate().skip(1) {
                let share = (index - 1) as f32 / WEB as f32;
                *radius = solid + (reach.max(solid) * 1.02 - solid) * share;
            }
            let segments = brush.segments(solid, 48, 128);
            brush.web(focal, &radii, segments, |ring, point| {
                if ring == 0 { Ink::CLEAR } else { lit(point) }
            });
        }
    }

    /// The window colour at `point` under the cool and the warm corner light.
    fn lit(&self, point: Pos2, lights: f32) -> Color32 {
        let c = &self.colors;
        let screen = self.layout.screen;
        let edge = screen.width().min(screen.height()).max(1.);
        let mut color = c.window;
        for (x, y, reach, near, middle, light) in [
            (0.94, 0.06, 1.1, 0.09, 0.025, c.accent),
            (0.03, 0.98, 0.85, 0.035, 0.0175, WARM),
        ] {
            let center = screen.min + vec2(screen.width() * x, screen.height() * y);
            let distance = point.distance(center) / (edge * reach);
            let strength = if distance < 0.5 {
                near + (middle - near) * distance * 2.
            } else {
                middle * (1. - (distance - 0.5) * 2.).max(0.)
            };
            color = mix(color, light, strength * lights);
        }
        color
    }

    /// The soft halo behind the mark and its ground shadow.
    fn halo(&self, brush: &mut Brush) {
        if self.out > 0. && self.t > 0. {
            let place = self.place();
            self.glow(brush, place);
            self.ground(brush, place);
        }
    }

    /// Everything that moves: the tiles, the dust, the charge and the rings.
    fn mark(&self, brush: &mut Brush) {
        if self.out <= 0. || self.t <= 0. {
            return;
        }
        let place = self.place();
        self.charge_glow(brush, place);
        self.socket(brush, place);
        for row in 0..3 {
            for column in 0..3 {
                if (row, column) != (1, 1) {
                    self.neighbour(brush, place, row, column);
                }
            }
        }
        self.chosen(brush, place);
        self.pulses(brush, place);
        self.dust(brush, place);
    }

    /// The soft halo behind the mark.
    fn glow(&self, brush: &mut Brush, place: Place) {
        let c = &self.colors;
        let opacity = self.reveal * self.out;
        brush.glow(
            place.origin,
            Vec2::splat(MARK * 1.25 * place.scale),
            &[
                (0., Ink::new(mix(c.window, c.accent, 0.30), opacity)),
                (0.5, Ink::new(mix(c.window, c.accent, 0.13), 0.64 * opacity)),
                (1., Ink::CLEAR),
            ],
        );
    }

    /// The accent bloom of the charge in the vacated slot.
    fn charge_glow(&self, brush: &mut Brush, place: Place) {
        let c = &self.colors;
        let charge = charge(self.t) * self.out;
        if charge > 0. {
            brush.glow(
                place.origin,
                Vec2::splat(MARK * 1.25 * 0.9 * place.scale),
                &[
                    (0., Ink::new(c.accent, c.bloom * charge)),
                    (0.45, Ink::new(c.accent, 0.31 * c.bloom * charge)),
                    (1., Ink::CLEAR),
                ],
            );
        }
    }

    fn ground(&self, brush: &mut Brush, place: Place) {
        let opacity = self.reveal * self.out * self.colors.shadow * 0.8;
        brush.glow(
            place.at(vec2(0., MARK * 0.5 + 7.)),
            vec2(MARK * 0.46, MARK * 0.05) * place.scale,
            &[(0., Ink::new(BLACK, opacity)), (1., Ink::CLEAR)],
        );
    }

    /// Two rings in the shape of a tile that leave the vacated slot and fade.
    fn pulses(&self, brush: &mut Brush, place: Place) {
        for (begin, brightness) in PULSES {
            let pulse = span(self.t, begin, begin + PULSE_LENGTH);
            if pulse <= 0. || pulse >= 1. {
                continue;
            }
            let grow = MARK * (0.04 + 0.80 * STANDARD.at(pulse));
            let radius = (ROUND + grow * 0.5) * place.scale;
            let outline = rounded_rect(
                place.origin,
                Vec2::splat((HALF + grow) * place.scale),
                radius,
                brush.corner(radius),
            );
            let ink = Ink::new(
                self.colors.accent,
                0.5 * (1. - pulse).powi(2) * brightness * self.out,
            );
            brush.stroke(&outline, true, 1.5, |_| ink);
        }
    }

    /// The empty slot that the chosen tile leaves behind; the neighbours close over it.
    fn socket(&self, brush: &mut Brush, place: Place) {
        let c = &self.colors;
        let opacity = ease(self.t, LIFT_START, LIFT_END)
            * (1. - ease(self.t, CLOSE_START, CLOSE_END))
            * self.out;
        if opacity <= 0. {
            return;
        }
        let half = HALF * place.scale;
        let radius = ROUND * place.scale;
        let outline = rounded_rect(
            place.origin,
            Vec2::splat(half),
            radius,
            brush.corner(radius),
        );
        let (deep, near) = c.socket;
        brush.fill(
            &outline,
            &Fill::Linear {
                from: place.origin - vec2(0., half),
                to: place.origin + vec2(0., half),
                stops: &[(0., Ink::new(deep, opacity)), (1., Ink::new(near, opacity))],
            },
            None,
        );
        let glow = charge(self.t) * opacity;
        if glow > 0. {
            brush.fill(
                &outline,
                &Fill::Solid(Ink::new(c.accent, 0.55 * glow)),
                None,
            );
        }
        let top = place.origin.y - half;
        let lip = c.metal.tone(0.9);
        brush.stroke(
            &outline,
            true,
            (0.7 * place.scale).max(brush.pixel),
            |point| {
                Ink::new(
                    lip,
                    0.45 * opacity * ((point.y - top) / (2. * half)).clamp(0., 1.),
                )
            },
        );
    }

    fn wave(&self, row: usize, column: usize) -> (f32, f32) {
        let delay = (row + column) as f32 * WAVE_STAGGER;
        (
            ease(self.t, delay, delay + TILE_VISIBLE),
            SPRING.at(span(self.t, delay, delay + TILE_SETTLE)),
        )
    }

    fn neighbour(&self, brush: &mut Brush, place: Place, row: usize, column: usize) {
        let (appear, settle) = self.wave(row, column);
        if appear <= 0. {
            return;
        }
        let (x, y) = (column as f32 - 1., row as f32 - 1.);
        let mut center = vec2(x * PITCH, y * PITCH + 9. * (1. - settle));
        if row == 1 {
            center.x -= x * PITCH * 0.5 * SPRING.at(span(self.t, CLOSE_START, CLOSE_END));
        }
        let tile = Tile {
            center,
            scale: 0.6 + 0.4 * settle,
            opacity: appear * self.out,
            charge: charge(self.t - 35. * x.hypot(y)),
            glyph: GLYPHS[row * 3 + column],
            selected: 0.,
            clip: None,
        };
        self.shadow(brush, place, &tile, 0.);
        self.tile(brush, place, &tile);
    }

    /// The chosen tile's centre and size at intro time `t`: it settles, then lifts.
    fn chosen_at(&self, t: f32) -> (Vec2, f32) {
        let settle = SPRING.at(span(t, 2. * WAVE_STAGGER, 2. * WAVE_STAGGER + TILE_SETTLE));
        let lift = SPRING.at(span(t, LIFT_START, LIFT_END));
        (
            vec2(0., 9. * (1. - settle) - 9. * lift),
            (0.6 + 0.4 * settle) * (1. + 0.14 * lift),
        )
    }

    /// The reach of the dissolving sweep across a tile of `scale`, in mark units.
    fn sweep_reach(scale: f32) -> f32 {
        HALF * scale * (SWEEP.x.abs() + SWEEP.y.abs()) + 1.
    }

    fn chosen(&self, brush: &mut Brush, place: Place) {
        let (appear, _) = self.wave(1, 1);
        let dissolve = ease(self.t, DISSOLVE_START, DISSOLVE_END);
        if appear <= 0. || dissolve >= 1. {
            return;
        }
        let c = &self.colors;
        let (center, scale) = self.chosen_at(self.t);
        let lift = ease(self.t, LIFT_START, LIFT_END);
        let selected = ease(self.t, SELECT_START, SELECT_FULL);
        let opacity = appear * self.out;
        let reach = Self::sweep_reach(scale);
        let clip = (dissolve > 0.).then(|| HalfPlane {
            origin: place.at(center + SWEEP * (-reach + 2. * reach * dissolve)),
            normal: SWEEP,
        });
        let tile = Tile {
            center,
            scale,
            opacity,
            charge: 0.,
            glyph: GLYPHS[4],
            selected,
            clip,
        };
        // The selection lights the slot from below as the tile rises out of it.
        let remaining = 1. - dissolve;
        let halo = selected * opacity * remaining;
        if halo > 0. {
            brush.glow(
                place.at(center),
                Vec2::splat(HALF * 2.1 * scale * place.scale),
                &[
                    (0., Ink::new(c.accent, 0.30 * halo)),
                    (0.5, Ink::new(c.accent, 0.10 * halo)),
                    (1., Ink::CLEAR),
                ],
            );
        }
        self.shadow(brush, place, &tile, lift * remaining);
        self.tile(brush, place, &tile);

        let s = scale * place.scale;
        let ring = (HALF + 4.5) * s;
        let radius = (ROUND + 4.5) * s;
        let selection = rounded_rect(
            place.at(center),
            Vec2::splat(ring),
            radius,
            brush.corner(radius),
        );
        let ink = Ink::new(
            c.accent,
            0.9 * selected
                * opacity
                * (1. - ease(self.t, DISSOLVE_START - 60., DISSOLVE_START + 80.)),
        );
        if ink.visible() {
            brush.stroke(&selection, true, 1.6, |_| ink);
        }

        // The cut glows where the tile turns to dust.
        if let Some(plane) = clip {
            let outline = rounded_rect(
                place.at(center),
                Vec2::splat(HALF * s),
                ROUND * s,
                brush.corner(ROUND * s),
            );
            if let Some((from, to)) = brush::chord(&outline, plane) {
                let burn = opacity * remaining.sqrt();
                brush.stroke(&[from, to], false, 4.5, |_| Ink::new(c.accent, 0.35 * burn));
                brush.stroke(&[from, to], false, 1.4, |_| Ink::new(c.spark, 0.95 * burn));
            }
        }
    }

    /// A soft shadow on the grid under a tile; it spreads and drops as the tile rises.
    fn shadow(&self, brush: &mut Brush, place: Place, tile: &Tile, lift: f32) {
        let s = place.scale;
        let base = if lift > 0. {
            // The lifted tile's shadow stays on the grid while the tile rises.
            vec2(tile.center.x, 0.)
        } else {
            tile.center
        };
        let strength = tile.opacity * self.colors.shadow * (0.62 - 0.22 * lift);
        let half = HALF
            * (if lift > 0. {
                1. + 0.06 * lift
            } else {
                tile.scale
            });
        brush.soft_rect(
            place.at(base + vec2(0., 2.5 + 8. * lift)),
            Vec2::splat(half * s),
            ROUND * s,
            (6. + 14. * lift) * s,
            Ink::new(BLACK, strength),
        );
    }

    fn tone(&self, level: f32, tint: bool) -> Color32 {
        let color = self.colors.metal.tone(level);
        if tint {
            charged(color, self.colors.tint)
        } else {
            color
        }
    }

    fn tile(&self, brush: &mut Brush, place: Place, tile: &Tile) {
        let s = tile.scale * place.scale;
        let center = place.at(tile.center);
        let half = HALF * s;
        let radius = ROUND * s;
        let rim = RIM * s;
        let corner = brush.corner(radius);
        let outline = rounded_rect(center, Vec2::splat(half), radius, corner);
        let face = rounded_rect(center, Vec2::splat(half - rim), radius - rim, corner);
        let corner_offset = Vec2::splat(half);
        for (strength, tint) in [
            (tile.opacity, false),
            (tile.opacity * tile.charge * CHARGE_DEPTH, true),
        ] {
            if strength <= 0.002 {
                continue;
            }
            let tone = |level: f32| Ink::new(self.tone(level, tint), strength);
            brush.fill(
                &outline,
                &Fill::Linear {
                    from: center - corner_offset,
                    to: center + corner_offset,
                    stops: &[
                        (0., tone(1.)),
                        (0.32, tone(0.82)),
                        (0.66, tone(0.30)),
                        (1., tone(0.58)),
                    ],
                },
                tile.clip,
            );
            brush.fill(
                &face,
                &Fill::Linear {
                    from: center - vec2(half * 0.35, half),
                    to: center + vec2(half * 0.35, half),
                    stops: &[
                        (0., tone(0.84)),
                        (0.44, tone(0.62)),
                        (0.56, tone(0.48)),
                        (1., tone(0.70)),
                    ],
                },
                tile.clip,
            );
        }
        self.glyph(brush, center, s, tile);

        let top = center.y - half;
        let edge = self.colors.metal.tone(0.98);
        brush.stroke(&outline, true, (0.55 * s).max(brush.pixel * 0.8), |point| {
            let kept = tile
                .clip
                .is_none_or(|plane| (point - plane.origin).dot(plane.normal) >= 0.);
            let fall = 1.15 - (point.y - top) / (2. * half);
            Ink::new(
                edge,
                if kept {
                    0.55 * tile.opacity * fall.clamp(0., 1.)
                } else {
                    0.
                },
            )
        });

        if (GLINT_START..=GLINT_END).contains(&self.t) {
            let x = -MARK - 10. + (2. * MARK - 10.) * span(self.t, GLINT_START, GLINT_END);
            let shine = Ink::new(
                mix(WHITE, self.colors.accent, 0.10),
                (0.66 - 0.30 * tile.charge) * tile.opacity,
            );
            if shine.visible() {
                brush.fill(
                    &outline,
                    &Fill::Linear {
                        from: place.at(vec2(x, 0.)),
                        to: place.at(vec2(x + 30., -17.)),
                        stops: &[(0., Ink::CLEAR), (0.5, shine), (1., Ink::CLEAR)],
                    },
                    tile.clip,
                );
            }
        }
    }

    /// The app's picture, engraved in the face: a bright lip under a dark recess. The chosen
    /// app's picture lights up when it is selected.
    fn glyph(&self, brush: &mut Brush, center: Pos2, scale: f32, tile: &Tile) {
        let lip = Ink::new(self.colors.metal.tone(0.98), 0.42 * tile.opacity);
        let recess = Ink::new(self.colors.metal.tone(0.08), 0.84 * tile.opacity);
        let light = Ink::new(self.colors.lit, tile.selected * tile.opacity);
        let shift = vec2(0.55, 0.75) * scale;
        for (offset, ink) in [(shift, lip), (Vec2::ZERO, recess), (Vec2::ZERO, light)] {
            if !ink.visible() {
                continue;
            }
            for part in tile.glyph {
                self.part(brush, center + offset, scale, *part, ink, tile.clip);
            }
        }
    }

    fn part(
        &self,
        brush: &mut Brush,
        center: Pos2,
        scale: f32,
        part: Part,
        ink: Ink,
        clip: Option<HalfPlane>,
    ) {
        let at = |x: f32, y: f32| center + vec2(x, y) * scale;
        match part {
            Part::Disc(x, y, r) => {
                let outline = brush::ellipse(
                    at(x, y),
                    Vec2::splat(r * scale),
                    brush.segments(r * scale, 12, 40),
                );
                brush.fill(&outline, &Fill::Solid(ink), clip);
            }
            Part::Bar(x, y, w, h) => {
                let r = w.min(h) * 0.45 * scale;
                let outline = rounded_rect(at(x, y), vec2(w, h) * scale, r, brush.corner(r));
                brush.fill(&outline, &Fill::Solid(ink), clip);
            }
            Part::Ring(x, y, r, width) => {
                let outline = brush::ellipse(
                    at(x, y),
                    Vec2::splat(r * scale),
                    brush.segments(r * scale, 16, 48),
                );
                brush.stroke(&outline, true, width * scale, |_| ink);
            }
            Part::Polygon(points) => {
                let outline: Vec<Pos2> = points.iter().map(|&(x, y)| at(x, y)).collect();
                brush.fill(&outline, &Fill::Solid(ink), clip);
            }
        }
    }

    /// The chosen tile turns to dust where the sweep crosses it: steel flakes and accent sparks
    /// that blow away along the sweep and fade.
    fn dust(&self, brush: &mut Brush, place: Place) {
        if self.t < DISSOLVE_START {
            return;
        }
        let c = &self.colors;
        for index in 0..SPARKS {
            let random = |salt: u32| noise(index, salt);
            let local = vec2(random(1) * 2. - 1., random(2) * 2. - 1.) * (HALF - 1.5);
            let reach = Self::sweep_reach(1.);
            let share = ((local.dot(SWEEP) + reach) / (2. * reach)).clamp(0., 1.);
            let born = DISSOLVE_START + STANDARD.inverse(share) * (DISSOLVE_END - DISSOLVE_START);
            let life = 320. + 300. * random(3);
            let age = (self.t - born) / life;
            if age <= 0. || age >= 1. {
                continue;
            }
            let (center, scale) = self.chosen_at(born);
            let origin = center + local * scale;
            let heading = SWEEP * (0.55 + 0.9 * random(4))
                + local / HALF * 0.55
                + vec2(random(5) - 0.5, random(6) - 0.75) * 0.7;
            let travel = (20. + 64. * random(7)) * DECELERATE.at(age);
            let position = place.at(origin + heading * travel);
            let fade = (1. - age).powf(1.6) * self.out;
            let size = (0.8 + 1.5 * random(8)) * (1. - 0.5 * age) * place.scale;
            let flake = random(11) < 0.32;
            let color = if flake {
                c.metal.tone(0.55 + 0.45 * random(12))
            } else {
                mix(c.accent, c.spark, random(12))
            };
            if !flake && random(13) > 0.55 {
                brush.glow(
                    position,
                    Vec2::splat(size * 4.),
                    &[(0., Ink::new(c.accent, 0.30 * fade)), (1., Ink::CLEAR)],
                );
            }
            let spin = std::f32::consts::TAU * random(9) + age * (random(10) - 0.5) * 7.;
            let (sin, cos) = spin.sin_cos();
            let corners = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
                .map(|(x, y)| position + vec2(x * cos - y * sin, x * sin + y * cos) * size);
            brush.fill(&corners, &Fill::Solid(Ink::new(color, fade)), None);
        }
    }

    /// The name, the clean-up scan and the tagline.
    fn words(&self, painter: &Painter, language: Language, pixels_per_point: f32) {
        let c = &self.colors;
        let t = self.t;
        let x = self.layout.focal.x;
        let charge = charge(t);
        let shown = (1. - ease(t, TEXT_GONE_START, OPEN_START)) * self.out;
        if shown <= 0. {
            return;
        }
        let title = ease(t, TITLE_START, TITLE_VISIBLE);
        if title > 0. {
            painter.text(
                pos2(x, self.layout.title_top + 6. * (1. - title)),
                Align2::CENTER_TOP,
                TITLE,
                FontId::new(24., FontFamily::Name(TITLE_FAMILY.into())),
                Ink::new(mix(c.text, c.accent, charge * 0.85), title * shown).color(),
            );
        }
        let mut brush = Brush::new(pixels_per_point);
        self.rule(&mut brush, charge, shown);
        painter.add(Shape::mesh(brush.finish()));
        let caption = ease(t, CAPTION_START, CAPTION_VISIBLE);
        if caption > 0. {
            let text = language.text("A careful way to remove apps.");
            painter.text(
                pos2(x, self.layout.caption_top + 6. * (1. - caption)),
                Align2::CENTER_TOP,
                text.trim_end_matches('.'),
                FontId::proportional(14.),
                Ink::new(c.muted, caption * shown).color(),
            );
        }
    }

    /// A clean-up scan: the rule draws out from the centre with leftover ticks on it, and a scan
    /// head sweeps across, clearing the ticks and leaving a bright, clean line behind it.
    fn rule(&self, brush: &mut Brush, charge: f32, shown: f32) {
        let t = self.t;
        let drawn = ease(t, RULE_START, RULE_DRAWN);
        if drawn <= 0. {
            return;
        }
        let c = &self.colors;
        let x = self.layout.focal.x;
        let y = self.layout.rule_y;
        let left = x - RULE_HALF;
        let scan = STANDARD.at(span(t, SCAN_START, SCAN_END));
        let head = left + 2. * RULE_HALF * scan;
        let line = |brush: &mut Brush, from: f32, to: f32, ink: Ink| {
            if to - from > 0.1 {
                brush.fill(
                    &[
                        pos2(from, y - 1.),
                        pos2(to, y - 1.),
                        pos2(to, y + 1.),
                        pos2(from, y + 1.),
                    ],
                    &Fill::Linear {
                        from: pos2(left, y),
                        to: pos2(x + RULE_HALF, y),
                        stops: &[(0., Ink::CLEAR), (0.5, ink), (1., Ink::CLEAR)],
                    },
                    None,
                );
            }
        };
        let (from, to) = (x - RULE_HALF * drawn, x + RULE_HALF * drawn);
        line(brush, from, to, Ink::new(c.accent, 0.32 * shown));
        line(
            brush,
            from,
            head.min(to),
            Ink::new(c.accent, (0.62 + 0.38 * charge) * shown),
        );

        for index in 0..LEFTOVERS {
            let random = |salt: u32| noise(index, salt + 40);
            let share =
                0.07 + 0.86 * (index as f32 + 0.5 + (random(0) - 0.5) * 0.7) / LEFTOVERS as f32;
            let tick = left + 2. * RULE_HALF * share;
            let appear = ((drawn - (tick - x).abs() / RULE_HALF) * 6.).clamp(0., 1.);
            let passed = SCAN_START + STANDARD.inverse(share) * (SCAN_END - SCAN_START);
            let swept = span(t, passed, passed + 150.);
            let height = (3. + 6. * random(1)) * (1. - STANDARD.at(swept));
            let opacity = appear * (1. - swept) * (0.42 + 0.25 * random(2)) * shown;
            if opacity > 0.002 && height > 0.2 {
                brush.fill(
                    &[
                        pos2(tick - 0.8, y - 2.5 - height),
                        pos2(tick + 0.8, y - 2.5 - height),
                        pos2(tick + 0.8, y - 2.5),
                        pos2(tick - 0.8, y - 2.5),
                    ],
                    &Fill::Solid(Ink::new(c.muted, opacity)),
                    None,
                );
            }
            if swept > 0. && swept < 1. {
                let travel = DECELERATE.at(swept);
                brush.glow(
                    pos2(tick + 5. * travel, y - 4. - 9. * travel),
                    Vec2::splat(2.6),
                    &[
                        (0., Ink::new(c.spark, 0.9 * (1. - swept).powi(2) * shown)),
                        (1., Ink::CLEAR),
                    ],
                );
            }
        }

        let visible = ease(t, SCAN_START - 40., SCAN_START + 120.)
            * (1. - ease(t, SCAN_END - 20., SCAN_GONE))
            * shown;
        if visible > 0. {
            brush.glow(
                pos2(head, y - 3.),
                Vec2::splat(16.),
                &[
                    (
                        0.,
                        Ink::new(c.accent, 0.45 * (0.45 + 0.55 * charge) * visible),
                    ),
                    (1., Ink::CLEAR),
                ],
            );
            let r = 1.;
            let bar = rounded_rect(pos2(head, y - 3.5), vec2(1., 8.5), r, 3);
            brush.fill(
                &bar,
                &Fill::Solid(Ink::new(
                    mix(c.spark, c.accent, 0.3 + 0.4 * charge),
                    visible,
                )),
                None,
            );
        }
    }
}

#[cfg(windows)]
pub(super) fn windows_reduces_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };

    let mut enabled = 0i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes a Win32 BOOL to the supplied pointer.
    let success = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        )
    };
    success == 0 || enabled == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_at(
        ctx: &Context,
        time: f64,
        events: Vec<egui::Event>,
        splash: &mut Splash,
    ) -> Option<Frame> {
        let settings = Settings::default();
        let mut frame = None;
        let _ = ctx.run(
            egui::RawInput {
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| frame = splash.begin_frame(ctx, &settings, false),
        );
        frame
    }

    #[test]
    fn opening_clock_waits_for_presentation_and_honors_motion_preferences() {
        let ctx = Context::default();
        let settings = Settings::default();
        let mut splash = Splash::default();
        splash.start();
        assert_eq!(run_at(&ctx, 5., vec![], &mut splash).unwrap().millis, 0.);
        assert_eq!(run_at(&ctx, 7., vec![], &mut splash).unwrap().millis, 0.);
        splash.presented(&ctx, Duration::from_millis(100));
        let frame = run_at(&ctx, 7.6, vec![], &mut splash).unwrap();
        assert!((frame.millis - 500.).abs() < 1. && !frame.reveals_desktop());
        assert!(
            run_at(&ctx, 8.7, vec![], &mut splash)
                .unwrap()
                .reveals_desktop()
        );
        assert!(run_at(&ctx, 9.1, vec![], &mut splash).is_none());
        splash.start();
        let hidden = Settings {
            show_splash_on_launch: false,
            ..settings.clone()
        };
        assert!(splash.begin_frame(&ctx, &hidden, false).is_none());
        splash.start();
        assert!(splash.begin_frame(&ctx, &settings, true).is_none());
    }

    #[test]
    fn the_iris_opens_from_the_vacated_slot_in_any_window() {
        for millis in [0., 120., 600., 900., 1200., OPEN_START] {
            assert!(!Frame::at(millis).reveals_desktop());
        }
        assert!(Frame::at(1550.).reveals_desktop());
        for size in [vec2(900., 620.), vec2(1120., 760.), vec2(2400., 1800.)] {
            let layout = Layout::new(Rect::from_min_size(Pos2::ZERO, size));
            let mark = MARK * layout.unit;
            assert_eq!(layout.focal.x, size.x * 0.5);
            assert!((0.2..0.3).contains(&(mark / size.y)) || mark >= 260.);
            assert!(layout.focal.y - mark * 0.5 > 0.);
            assert!(layout.caption_top + CAPTION_HEIGHT < size.y);
        }
    }

    #[test]
    fn the_opaque_room_covers_the_window_until_the_iris_opens() {
        for size in [vec2(900., 620.), vec2(1120., 760.), vec2(2400., 1800.)] {
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            for millis in [0., 300., 900., 1300., OPEN_START] {
                let scene = Scene::new(Frame::at(millis), screen, Theme::Dark);
                let mut brush = Brush::new(1.25);
                scene.room(&mut brush);
                let mesh = brush.finish();
                assert!(mesh.vertices.iter().all(|vertex| vertex.color.a() == 255));
                let focal = scene.layout.focal;
                let cover = mesh
                    .vertices
                    .iter()
                    .map(|vertex| vertex.pos.distance(focal))
                    .fold(0., f32::max)
                    * (std::f32::consts::PI / 64.).cos();
                for corner in [
                    Pos2::ZERO,
                    pos2(size.x, 0.),
                    pos2(0., size.y),
                    size.to_pos2(),
                ] {
                    assert!(cover > corner.distance(focal), "{size:?} at {millis} ms");
                }
            }
            let scene = Scene::new(Frame::at(1500.), screen, Theme::Dark);
            let mut brush = Brush::new(1.25);
            scene.room(&mut brush);
            assert!(
                brush
                    .finish()
                    .vertices
                    .iter()
                    .any(|vertex| vertex.color.a() == 0)
            );
        }
    }

    #[test]
    fn a_late_paint_skips_ahead_instead_of_stretching_the_intro() {
        let ctx = Context::default();
        let mut splash = Splash::default();
        splash.start();
        run_at(&ctx, 1., vec![], &mut splash);
        splash.presented(&ctx, Duration::ZERO);
        assert_eq!(
            run_at(&ctx, 1.25, vec![], &mut splash).unwrap().millis,
            250.
        );
        // One stalled paint lands where the wall clock is, not one frame later.
        let late = run_at(&ctx, 2.2, vec![], &mut splash).unwrap();
        assert!((late.millis - 1200.).abs() < 1.);
        assert!(run_at(&ctx, 1. + f64::from(END) / 1000., vec![], &mut splash).is_none());
    }

    #[test]
    fn a_click_or_escape_runs_the_ending_at_once() {
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let click = egui::Event::PointerButton {
            pos: pos2(40., 40.),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        for event in [escape, click] {
            let ctx = Context::default();
            let mut splash = Splash::default();
            splash.start();
            run_at(&ctx, 0., vec![], &mut splash);
            splash.presented(&ctx, Duration::ZERO);
            assert!(
                !run_at(&ctx, 0.3, vec![], &mut splash)
                    .unwrap()
                    .reveals_desktop()
            );
            let ending = run_at(&ctx, 0.4, vec![event], &mut splash).unwrap();
            assert_eq!(ending.millis, 400.);
            let halfway = run_at(&ctx, 0.4 + f64::from(DISMISS) / 2000., vec![], &mut splash);
            let halfway = halfway.unwrap();
            assert!(halfway.reveals_desktop() && halfway.leave() > 0.4);
            assert!(run_at(&ctx, 0.41 + f64::from(DISMISS) / 1000., vec![], &mut splash).is_none());
        }
    }

    #[test]
    fn every_stage_builds_valid_geometry_in_both_themes() {
        for theme in [Theme::Dark, Theme::Light] {
            for millis in [0., 120., 300., 700., 800., 1000., 1300., 1500., END] {
                let screen = Rect::from_min_size(Pos2::ZERO, vec2(900., 620.));
                let scene = Scene::new(Frame::at(millis), screen, theme);
                let mut brush = Brush::new(1.5);
                scene.room(&mut brush);
                scene.halo(&mut brush);
                scene.mark(&mut brush);
                scene.rule(&mut brush, charge(millis), 1.);
                let mesh = brush.finish();
                assert!(mesh.is_valid(), "{theme:?} at {millis} ms");
                assert!(
                    mesh.vertices
                        .iter()
                        .all(|vertex| vertex.pos.x.is_finite() && vertex.pos.y.is_finite())
                );
            }
        }
    }
}
