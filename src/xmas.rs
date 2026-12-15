//! The Christmas theme's sky, snow, snow caps and lights.
//!
//! All of it is worked out from the clock: nothing is kept from frame to frame, so a resize, a
//! zoom or a long sleep cannot upset it.

use crate::theme::rgb;
use macroquad::prelude::*;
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

// Where each picture sits in the sprite sheet.
const GLOW: Rect = Rect { x: 0.0, y: 0.0, w: 32.0, h: 32.0 };
const FLAKE_S: Rect = Rect { x: 32.0, y: 0.0, w: 32.0, h: 32.0 };
const DISC_S: Rect = Rect { x: 0.0, y: 32.0, w: 16.0, h: 16.0 };
const DISC_L: Rect = Rect { x: 64.0, y: 0.0, w: 64.0, h: 64.0 };
const FLAKE_L: Rect = Rect { x: 128.0, y: 0.0, w: 64.0, h: 64.0 };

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
struct Strip {
    mesh: Mesh,
    per: usize,
}

impl Strip {
    fn new(per: usize) -> Strip {
        Strip { mesh: Mesh { vertices: Vec::with_capacity(512), indices: Vec::with_capacity(1536), texture: None }, per }
    }

    fn col(&mut self, x: f32, pts: &[(f32, Color)]) {
        let per = self.per;
        // macroquad draws at most 5000 indices in one go.
        if self.mesh.indices.len() + 6 * per > 4500 {
            // Draw what there is, and carry its last column over so the shape goes on unbroken.
            let last = self.mesh.vertices[self.mesh.vertices.len() - per..].to_vec();
            self.end();
            self.mesh.vertices = last;
        }
        let base = self.mesh.vertices.len();
        for &(y, c) in &pts[..per] {
            self.mesh.vertices.push(Vertex::new(x, y, 0.0, 0.0, 0.0, c));
        }
        if base >= per {
            for k in 0..per - 1 {
                let (a, b) = ((base - per + k) as u16, (base + k) as u16);
                self.mesh.indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }

    /// Draws what has been added and starts a new shape.
    fn end(&mut self) {
        if !self.mesh.indices.is_empty() {
            draw_mesh(&self.mesh);
        }
        self.mesh.vertices.clear();
        self.mesh.indices.clear();
    }
}

pub struct Decor {
    tex: Texture2D,
}

impl Decor {
    /// Paints the sprite sheet: a soft ball, a disc with a clean edge and a snow crystal.
    /// The disc and the crystal come in two sizes, so that neither is shrunk far when drawn.
    pub fn new() -> Decor {
        const W: usize = 256;
        const H: usize = 64;
        // White all over. Only the alpha differs, so the edges of a sprite never go dark.
        let mut px = vec![255u8; W * H * 4];
        for p in px.chunks_exact_mut(4) {
            p[3] = 0;
        }
        let mut paint = |r: Rect, f: &dyn Fn(f32, f32) -> f32| {
            for y in 0..r.h as usize {
                for x in 0..r.w as usize {
                    let a = f(x as f32 + 0.5 - r.w / 2.0, y as f32 + 0.5 - r.h / 2.0);
                    px[((r.y as usize + y) * W + r.x as usize + x) * 4 + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
        };
        paint(GLOW, &|x, y| 1.0 - smooth(0.2, 1.0, (x * x + y * y).sqrt() / 15.0));
        for r in [DISC_S, DISC_L] {
            paint(r, &|x, y| r.w / 2.0 - 1.5 - (x * x + y * y).sqrt() + 0.5);
        }
        for r in [FLAKE_S, FLAKE_L] {
            paint(r, &|x, y| crystal(x, y, r.w / 2.0 - 2.0));
        }
        let tex = Texture2D::from_rgba8(W as u16, H as u16, &px);
        tex.set_filter(FilterMode::Linear);
        Decor { tex }
    }

    /// One sprite, centred on a point.
    fn put(&self, src: Rect, cx: f32, cy: f32, w: f32, h: f32, turn: f32, c: Color) {
        let params = DrawTextureParams { dest_size: Some(vec2(w, h)), source: Some(src), rotation: turn, ..Default::default() };
        draw_texture_ex(&self.tex, cx - w / 2.0, cy - h / 2.0, c, params);
    }

    /// The night sky, a shade lighter towards the ground.
    pub fn sky(&self) {
        let (w, h) = (screen_width(), screen_height());
        let v = |x, y, c| Vertex::new(x, y, 0.0, 0.0, 0.0, c);
        draw_mesh(&Mesh {
            vertices: vec![v(0.0, 0.0, SKY_TOP), v(w, 0.0, SKY_TOP), v(w, h, SKY_LOW), v(0.0, h, SKY_LOW)],
            indices: vec![0, 1, 2, 0, 2, 3],
            texture: None,
        });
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
                self.put(GLOW, x, y, size, size, 0.0, fade(SNOW, (0.3 + 0.9 * depth).min(0.85) * glint));
                continue;
            }
            let inside = (x - board.x).min(board.x + board.w - x).min(y - board.y).min(board.y + board.h - y);
            let a = glint * (0.85 - 0.5 * smooth(-8.0 * s, 8.0 * s, inside));
            if hash(i, 7) < 0.5 {
                let size = (12.0 + 9.0 * depth) * s;
                let spin = if hash(i, 8) < 0.5 { -1.0 } else { 1.0 } * (0.2 + 0.5 * hash(i, 9));
                let turn = (t * spin as f64).rem_euclid(TAU as f64) as f32 + hash(i, 10) * TAU;
                self.put(if size > 40.0 { FLAKE_L } else { FLAKE_S }, x, y, size, size, turn, fade(SNOW, a));
            } else {
                let size = (4.0 + 5.0 * depth) * s;
                self.put(GLOW, x, y, size, size, 0.0, fade(SNOW, a));
            }
        }
    }

    /// One large snow crystal, `size` across and turned by `turn`.
    pub fn flake(&self, cx: f32, cy: f32, size: f32, turn: f32, a: f32) {
        self.put(if size > 40.0 { FLAKE_L } else { FLAKE_S }, cx, cy, size, size, turn, fade(SNOW, a));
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
        let mut strip = Strip::new(3);
        for k in 0..=cols as usize {
            let x = w * k as f32 / cols;
            // The ends are rounded off.
            let e = 1.0 - (x.min(w - x) / end).clamp(0.0, 1.0);
            let u = x / s;
            let lump = 0.5 + 0.3 * (u * 0.21 + p1).sin() + 0.2 * (u * 0.47 + p2).sin();
            let top = y - high * (1.0 - e * e).sqrt() * (0.45 + 0.55 * lump);
            strip.col(x0 + x, &[(top - 1.0, fade(SNOW, 0.0)), (top, SNOW), (y, blend(SNOW, SHADE, 0.6))]);
        }
        strip.end();
    }

    /// Snow drifted along the top edge of the bottom bar, deepest in the corners.
    pub fn drift(&self, x0: f32, x1: f32, y: f32, s: f32) {
        let step = (1.5 * s).clamp(2.0, 4.0);
        let cols = ((x1 - x0) / step).ceil().max(2.0);
        let mut strip = Strip::new(3);
        for k in 0..=cols as usize {
            let x = (x1 - x0) * k as f32 / cols;
            let u = x / s;
            let corner = (-u / 38.0).exp() + (-((x1 - x0) / s - u) / 38.0).exp();
            let high = 4.2 + 2.2 * (u * 0.023 + 1.0).sin() + 1.6 * (u * 0.057 + 2.2).sin() + 1.0 * (u * 0.13 + 4.0).sin() + 7.0 * corner;
            let top = y - high.max(1.2) * s;
            strip.col(x0 + x, &[(top - 1.0, fade(SNOW, 0.0)), (top, SNOW), (y, SHADE)]);
        }
        strip.end();
    }

    /// A string of lights that hangs in loops from `y`, each bulb glowing and fading in its own time.
    pub fn lights(&self, x0: f32, x1: f32, y: f32, s: f32, t: f64, behind: Color) {
        const PER: usize = 4;
        let loops = ((x1 - x0) / (116.0 * s)).round().max(1.0);
        let span = (x1 - x0) / loops;
        let wire_y = |x: f32| {
            let u = ((x - x0) / span).fract();
            y + 1.0 * s + 4.5 * s * 4.0 * u * (1.0 - u)
        };
        let half = (0.55 * s).max(0.5);
        let step = (2.0 * s).clamp(2.0, 5.0);
        let cols = ((x1 - x0) / step).ceil().max(2.0);
        let mut strip = Strip::new(4);
        let clear = fade(WIRE, 0.0);
        for k in 0..=cols as usize {
            let x = x0 + (x1 - x0) * k as f32 / cols;
            let wy = wire_y(x);
            strip.col(x, &[(wy - half - 1.0, clear), (wy - half, WIRE), (wy + half, WIRE), (wy + half + 1.0, clear)]);
        }
        strip.end();
        let bulbs = loops as usize * PER;
        let at = |i: usize| {
            let x = x0 + ((i / PER) as f32 + ((i % PER) as f32 + 0.5) / PER as f32) * span;
            (x.round(), wire_y(x))
        };
        for i in 0..bulbs {
            let (x, wy) = at(i);
            draw_rectangle(x - 1.2 * s, wy - 0.3 * s, 2.4 * s, 2.6 * s, SOCKET);
        }
        for i in 0..bulbs {
            let (x, wy) = at(i);
            let c = BULBS[i % BULBS.len()];
            let (rate, phase) = (0.7 + 0.9 * hash(i as u32, 11), hash(i as u32, 12) * TAU);
            let lit = smooth(0.0, 1.0, 0.5 + 0.5 * (t * rate as f64 + phase as f64).sin() as f32);
            let cy = wy + 5.6 * s;
            let glow = (20.0 + 16.0 * lit) * s;
            self.put(GLOW, x, cy, glow, glow, 0.0, fade(c, 0.07 + 0.32 * lit));
            let (bw, bh) = (5.4 * s, 7.2 * s);
            let body = blend(blend(c, behind, 0.55), blend(c, WHITE, 0.3), lit);
            self.put(if bh > 24.0 { DISC_L } else { DISC_S }, x, cy, bw, bh, 0.0, body);
            self.put(DISC_S, x - 1.0 * s, cy - 1.5 * s, 1.5 * s, 2.0 * s, 0.0, fade(WHITE, 0.2 + 0.5 * lit));
        }
    }
}
