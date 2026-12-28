//! The Christmas theme's sky, snow, snow caps and lights.
//!
//! All of it is worked out from a clock: nothing is kept from frame to frame, so a resize, a zoom or a
//! long sleep cannot upset it.

use crate::gfx::{add_sprite, draw_ellipse, draw_quad, draw_rectangle, draw_sprite};
use crate::theme::rgb;
use macroquad::prelude::{screen_height, screen_width, vec2, Color, Rect, WHITE};
use std::f32::consts::TAU;

/// Height of the string of lights under the top bar, in dp.
pub const LIGHTS_H: f32 = 14.0;
/// Room kept clear over the bottom bar for the snow that lies on it, in dp.
pub const DRIFT_H: f32 = 6.0;

const SNOW: Color = rgb(0xf1effc);
const SHADE: Color = rgb(0xb7b3dc);
const WIRE: Color = rgb(0x56526e);
const SOCKET: Color = rgb(0x6e6a86);
const BULBS: [Color; 5] = [rgb(0xeb6f92), rgb(0xf6c177), rgb(0x8fd3a8), rgb(0x9ccfd8), rgb(0xc4a7e7)];
const SKY_TOP: Color = rgb(0x14121d);
const SKY_LOW: Color = rgb(0x27213b);

/// A flake nearer than this falls in front of the board.
const NEAR: f32 = 0.66;

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn fade(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

fn blend(a: Color, b: Color, t: f32) -> Color {
    Color::new(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, a.a + (b.a - a.a) * t)
}

/// A number from 0 up to 1 that depends only on `a` and `b`.
fn hash(a: u32, b: u32) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ 0x1B87_3593;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.0
}

/// How solid a snow crystal with arms `len` long is at a point measured from its middle.
fn crystal(x: f32, y: f32, len: f32) -> f32 {
    let d = (x * x + y * y).sqrt();
    // Six arms, each the same on both sides: fold the plane into one twelfth, with the arm along x.
    let sixth = TAU / 6.0;
    let a = y.atan2(x).rem_euclid(sixth);
    let a = a.min(sixth - a);
    let (px, py) = (d * a.cos(), d * a.sin());
    let seg = |ax: f32, ay: f32, bx: f32, by: f32| {
        let (vx, vy) = (bx - ax, by - ay);
        let t = (((px - ax) * vx + (py - ay) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
        ((px - ax - vx * t).powi(2) + (py - ay - vy * t).powi(2)).sqrt()
    };
    let mut dist = seg(0.0, 0.0, len, 0.0).min(d - len * 0.11);
    // Two barbs, 60 degrees off the arm.
    for (at, l) in [(0.42, 0.30), (0.68, 0.19)] {
        dist = dist.min(seg(at * len, 0.0, (at + 0.5 * l) * len, 0.866 * l * len));
    }
    len / 15.0 - dist + 0.5
}

/// Columns of points, each column top to bottom, joined to the column before it.
/// A point with no alpha at the top or bottom of a column gives the shape a soft edge.
struct Strip<const N: usize> {
    last: Option<(f32, [(f32, Color); N])>,
}

impl<const N: usize> Strip<N> {
    fn new() -> Strip<N> {
        Strip { last: None }
    }

    fn col(&mut self, x: f32, pts: [(f32, Color); N]) {
        if let Some((x0, old)) = self.last.replace((x, pts)) {
            for k in 0..N - 1 {
                let ((a, ca), (b, cb), (c, cc), (d, cd)) = (old[k], pts[k], pts[k + 1], old[k + 1]);
                draw_quad([vec2(x0, a), vec2(x, b), vec2(x, c), vec2(x0, d)], [ca, cb, cc, cd]);
            }
        }
    }
}

pub struct Decor {
    /// A soft ball, and a snow crystal in two sizes, so that neither is shrunk far when drawn.
    glow: Rect,
    flake_s: Rect,
    flake_l: Rect,
}

impl Decor {
    /// Paints the sprites.
    pub fn new() -> Decor {
        let paint = |w: usize, f: &dyn Fn(f32, f32) -> f32| {
            let mid = |k: usize| k as f32 + 0.5 - w as f32 / 2.0;
            let px: Vec<u8> = (0..w * w).map(|k| (f(mid(k % w), mid(k / w)).clamp(0.0, 1.0) * 255.0).round() as u8).collect();
            add_sprite(w, w, &px)
        };
        Decor {
            glow: paint(32, &|x, y| 1.0 - smooth(0.2, 1.0, (x * x + y * y).sqrt() / 15.0)),
            flake_s: paint(32, &|x, y| crystal(x, y, 14.0)),
            flake_l: paint(64, &|x, y| crystal(x, y, 30.0)),
        }
    }

    /// The night sky, a shade lighter towards the ground.
    pub fn sky(&self) {
        let (w, h) = (screen_width(), screen_height());
        draw_quad([vec2(0.0, 0.0), vec2(w, 0.0), vec2(w, h), vec2(0.0, h)], [SKY_TOP, SKY_TOP, SKY_LOW, SKY_LOW]);
    }

    /// Falling snow at time `t`. The far flakes go behind the board and the near ones in front.
    /// A near flake goes faint while it crosses `board`, so the numbers under it can be read.
    pub fn snow(&self, front: bool, t: f64, s: f32, board: Rect) {
        let (w, h) = (screen_width(), screen_height());
        let n = (w * h / (s * s) / 2900.0).clamp(60.0, 520.0) as u32;
        // The wind leans every flake the same way, the near ones more.
        let wind = ((t * 0.13).sin() * 26.0 + (t * 0.071 + 1.3).sin() * 18.0) as f32 * s;
        let edge = 16.0 * s;
        let (span_x, span_y) = (w + 2.0 * edge, (h + 2.0 * edge) as f64);
        for i in 0..n {
            let depth = hash(i, 0).powi(2);
            if (depth > NEAR) != front {
                continue;
            }
            let speed = (15.0 + 42.0 * depth) * (0.8 + 0.4 * hash(i, 1)) * s;
            let fallen = hash(i, 2) as f64 * span_y + speed as f64 * t;
            let lap = (fallen / span_y).floor();
            let y = (fallen - lap * span_y) as f32 - edge;
            // Each fall starts from a new place, so the snow never repeats.
            let start = hash(i, 100 + lap as u32) * span_x;
            let sway = (t * (0.5 + 0.9 * hash(i, 3)) as f64 + (hash(i, 4) * TAU) as f64).sin() as f32 * (5.0 + 12.0 * depth) * s;
            let x = (start + sway + wind * (0.4 + depth)).rem_euclid(span_x) - edge;
            // A flake turns as it falls and catches the light.
            let glint = 0.85 + 0.15 * (t * 1.7 + (hash(i, 6) * TAU) as f64).sin() as f32;
            if !front {
                let size = (2.4 + 6.0 * depth) * s;
                draw_sprite(self.glow, x, y, size, size, 0.0, fade(SNOW, (0.3 + 0.9 * depth).min(0.85) * glint));
                continue;
            }
            let inside = (x - board.x).min(board.x + board.w - x).min(y - board.y).min(board.y + board.h - y);
            let a = glint * (0.85 - 0.5 * smooth(-8.0 * s, 8.0 * s, inside));
            if hash(i, 7) < 0.5 {
                let size = (12.0 + 9.0 * depth) * s;
                let spin = if hash(i, 8) < 0.5 { -1.0 } else { 1.0 } * (0.2 + 0.5 * hash(i, 9));
                let turn = (t * spin as f64).rem_euclid(TAU as f64) as f32 + hash(i, 10) * TAU;
                self.flake(x, y, size, turn, a);
            } else {
                let size = (4.0 + 5.0 * depth) * s;
                draw_sprite(self.glow, x, y, size, size, 0.0, fade(SNOW, a));
            }
        }
    }

    /// One large snow crystal, `size` across and turned by `turn`.
    pub fn flake(&self, cx: f32, cy: f32, size: f32, turn: f32, a: f32) {
        draw_sprite(if size > 40.0 { self.flake_l } else { self.flake_s }, cx, cy, size, size, turn, fade(SNOW, a));
    }

    /// Snow that lies on a ledge from `x0` to `x1` at height `y`, in lumps up to `high` tall.
    pub fn cap(&self, x0: f32, x1: f32, y: f32, high: f32, s: f32, seed: u32) {
        let w = x1 - x0;
        if w < 4.0 || high < 1.2 {
            return;
        }
        let (p1, p2) = (hash(seed, 1) * TAU, hash(seed, 2) * TAU);
        let end = (high * 1.6).min(w * 0.3);
        let step = (1.5 * s).clamp(2.0, 4.0);
        let cols = (w / step).ceil().max(2.0);
        let mut strip = Strip::new();
        for k in 0..=cols as usize {
            let x = w * k as f32 / cols;
            // The ends are rounded off.
            let e = 1.0 - (x.min(w - x) / end).clamp(0.0, 1.0);
            let u = x / s;
            let lump = 0.5 + 0.3 * (u * 0.21 + p1).sin() + 0.2 * (u * 0.47 + p2).sin();
            let top = y - high * (1.0 - e * e).sqrt() * (0.45 + 0.55 * lump);
            strip.col(x0 + x, [(top - 1.0, fade(SNOW, 0.0)), (top, SNOW), (y, blend(SNOW, SHADE, 0.6))]);
        }
    }

    /// Snow drifted along the top edge of the bottom bar, deepest in the corners.
    pub fn drift(&self, x0: f32, x1: f32, y: f32, s: f32) {
        let step = (1.5 * s).clamp(2.0, 4.0);
        let cols = ((x1 - x0) / step).ceil().max(2.0);
        let mut strip = Strip::new();
        for k in 0..=cols as usize {
            let x = (x1 - x0) * k as f32 / cols;
            let u = x / s;
            let corner = (-u / 38.0).exp() + (-((x1 - x0) / s - u) / 38.0).exp();
            let high = 4.2 + 2.2 * (u * 0.023 + 1.0).sin() + 1.6 * (u * 0.057 + 2.2).sin() + 1.0 * (u * 0.13 + 4.0).sin() + 7.0 * corner;
            let top = y - high.max(1.2) * s;
            strip.col(x0 + x, [(top - 1.0, fade(SNOW, 0.0)), (top, SNOW), (y, SHADE)]);
        }
    }

    /// Where the bulbs of the string from `x0` to `x1` hang, and how many loops it makes.
    fn string(x0: f32, x1: f32, y: f32, s: f32) -> (usize, impl Fn(f32) -> f32, impl Fn(usize) -> f32) {
        const PER: usize = 4;
        let loops = ((x1 - x0) / (116.0 * s)).round().max(1.0);
        let span = (x1 - x0) / loops;
        let wire_y = move |x: f32| {
            let u = ((x - x0) / span).fract();
            y + 1.0 * s + 4.5 * s * 4.0 * u * (1.0 - u)
        };
        let bulb_x = move |i: usize| x0 + ((i / PER) as f32 + ((i % PER) as f32 + 0.5) / PER as f32) * span;
        (loops as usize * PER, wire_y, bulb_x)
    }

    /// The wire of a string of lights that hangs in loops from `y`, and the sockets on it.
    pub fn wire(&self, x0: f32, x1: f32, y: f32, s: f32) {
        let (bulbs, wire_y, bulb_x) = Self::string(x0, x1, y, s);
        let half = (0.55 * s).max(0.5);
        let step = (2.0 * s).clamp(2.0, 5.0);
        let cols = ((x1 - x0) / step).ceil().max(2.0);
        let mut strip = Strip::new();
        let clear = fade(WIRE, 0.0);
        for k in 0..=cols as usize {
            let x = x0 + (x1 - x0) * k as f32 / cols;
            let wy = wire_y(x);
            strip.col(x, [(wy - half - 1.0, clear), (wy - half, WIRE), (wy + half, WIRE), (wy + half + 1.0, clear)]);
        }
        for i in 0..bulbs {
            let x = bulb_x(i);
            draw_rectangle(x.round() - 1.2 * s, wire_y(x) - 0.3 * s, 2.4 * s, 2.6 * s, SOCKET);
        }
    }

    /// The bulbs on the wire, each glowing and fading in its own time.
    pub fn bulbs(&self, x0: f32, x1: f32, y: f32, s: f32, t: f64, behind: Color) {
        let (bulbs, wire_y, bulb_x) = Self::string(x0, x1, y, s);
        for i in 0..bulbs {
            let (x, wy) = (bulb_x(i).round(), wire_y(bulb_x(i)));
            let c = BULBS[i % BULBS.len()];
            let (rate, phase) = (0.7 + 0.9 * hash(i as u32, 11), hash(i as u32, 12) * TAU);
            let lit = smooth(0.0, 1.0, 0.5 + 0.5 * (t * rate as f64 + phase as f64).sin() as f32);
            let cy = wy + 5.6 * s;
            let glow = (20.0 + 16.0 * lit) * s;
            draw_sprite(self.glow, x, cy, glow, glow, 0.0, fade(c, 0.07 + 0.32 * lit));
            draw_ellipse(x, cy, 2.4 * s, 3.2 * s, blend(blend(c, behind, 0.55), blend(c, WHITE, 0.3), lit));
            draw_ellipse(x - 1.0 * s, cy - 1.5 * s, 0.65 * s, 0.85 * s, fade(WHITE, 0.2 + 0.5 * lit));
        }
    }
}
