//! Drawing, made to cost little power.
//!
//! macroquad builds the whole picture anew each frame, 40 bytes to a corner, and sends all of it to
//! the GPU in dozens of draw calls. Most frames of this game differ from the last by a few snowflakes
//! or a dot. So here the picture is a stack of layers, and the GPU keeps each one until it changes.
//! A layer that has not changed costs one draw call, and the board can slide without being rebuilt.
//!
//! Every shape is made of quads, and one texture holds every glyph and sprite and a white patch for
//! plain shapes. So each layer is one draw call, whatever is in it, and one index buffer that never
//! changes serves them all.
//!
//! The functions have the names and the arguments of macroquad's own.

use macroquad::miniquad::*;
use macroquad::prelude::{screen_dpi_scale, screen_height, screen_width, vec2, Color, Rect, Vec2};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::TAU;

/// The layers, from the back of the picture to the front.
#[derive(Clone, Copy, PartialEq)]
pub enum Layer {
    /// The night sky of the Christmas theme.
    Sky,
    SnowFar,
    /// The cells, and all that only changes when they do. It slides: see `present`.
    Board,
    /// The dots that swell and shrink.
    Dots,
    /// Hints, the ring of a held finger, and the words of a paused game.
    Over,
    SnowNear,
    /// The plates of the bars and what lies still on them.
    Plates,
    Lights,
    /// The buttons and the text of the bars, then the menu or the help.
    Bars,
}
const LAYERS: usize = Layer::Bars as usize + 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct Vert {
    x: f32,
    y: f32,
    /// A place in the texture, in texels, so that it holds when the texture grows.
    u: u16,
    v: u16,
    c: [u8; 4],
}

/// The quads one draw call can hold with 16-bit indices.
const QUADS: usize = 16_384;
/// The GPU may still be drawing the last frame or two, so a layer that changes goes to another buffer.
const RING: usize = 3;

#[derive(Default)]
struct Stack {
    /// What was drawn since the layer last began. Once sent, it goes to `sent`.
    verts: Vec<Vert>,
    /// What the GPU has.
    sent: Vec<Vert>,
    /// The layer has begun again since it was last sent.
    new: bool,
    /// For each run of `QUADS` quads, a ring of buffers and how many vertices each has room for.
    bufs: Vec<[Option<(BufferId, usize)>; RING]>,
    at: usize,
    show: bool,
}

/// A glyph: its place in the texture and how it sits on the line, in pixels.
#[derive(Clone, Copy)]
struct Glyph {
    u: u16,
    v: u16,
    w: u16,
    h: u16,
    left: f32,
    low: f32,
    advance: f32,
}

/// The one texture. It has a fixed width and grows in height, so what is in it never moves.
struct Atlas {
    /// The alpha of each texel.
    px: Vec<u8>,
    h: usize,
    /// Where the next image goes, and the height of the row it is in.
    x: usize,
    y: usize,
    row: usize,
    tex: Option<TextureId>,
    /// The height the texture on the GPU has.
    tex_h: usize,
    /// Images added since the texture was last sent.
    fresh: Vec<[usize; 4]>,
}

const ATLAS_W: usize = 2048;

impl Atlas {
    fn add(&mut self, w: usize, h: usize, alpha: &[u8]) -> (u16, u16) {
        const GAP: usize = 2;
        if self.x + w + GAP > ATLAS_W {
            (self.x, self.y, self.row) = (0, self.y + self.row + GAP, 0);
        }
        let (x, y) = (self.x, self.y);
        while y + h > self.h {
            self.h *= 2;
        }
        self.px.resize(ATLAS_W * self.h, 0);
        for (k, line) in alpha.chunks_exact(w.max(1)).enumerate() {
            self.px[(y + k) * ATLAS_W + x..][..w].copy_from_slice(line);
        }
        self.x += w + GAP;
        self.row = self.row.max(h);
        if w * h > 0 {
            self.fresh.push([x, y, w, h]);
        }
        (x as u16, y as u16)
    }

    /// Brings the GPU's copy up to date. A new glyph sends its own few texels and no more.
    fn send(&mut self, ctx: &mut dyn RenderingBackend, one_channel: bool) -> TextureId {
        let widen = |a: Vec<u8>| if one_channel { a } else { a.iter().flat_map(|&a| [a; 4]).collect() };
        if self.tex.is_none() || self.tex_h != self.h {
            if let Some(old) = self.tex.take() {
                ctx.delete_texture(old);
            }
            let params = TextureParams {
                width: ATLAS_W as u32,
                height: self.h as u32,
                format: if one_channel { TextureFormat::Alpha } else { TextureFormat::RGBA8 },
                wrap: TextureWrap::Clamp,
                ..Default::default()
            };
            self.tex = Some(ctx.new_texture_from_data_and_format(&widen(self.px.clone()), params));
            self.tex_h = self.h;
            self.fresh.clear();
        }
        let tex = self.tex.unwrap();
        for [x, y, w, h] in self.fresh.drain(..) {
            let part = (0..h).flat_map(|k| self.px[(y + k) * ATLAS_W + x..][..w].iter().copied()).collect();
            ctx.texture_update_part(tex, x as i32, y as i32, w as i32, h as i32, &widen(part));
        }
        tex
    }
}

struct Gfx {
    stacks: [Stack; LAYERS],
    now: usize,
    atlas: Atlas,
    font: fontdue::Font,
    /// Glyphs from space to tilde for each size in pixels, and which size was asked for last.
    glyphs: Vec<(u16, [Option<Glyph>; 95])>,
    by_size: HashMap<u16, usize>,
    last_size: usize,
    /// Discs with a clean edge, by width in texels.
    discs: Vec<(f32, Rect)>,
    pipeline: Pipeline,
    index: BufferId,
    one_channel: bool,
}

thread_local! {
    // The game draws from one thread only.
    static GFX: RefCell<Option<Gfx>> = const { RefCell::new(None) };
}

fn with<T>(f: impl FnOnce(&mut Gfx) -> T) -> T {
    GFX.with(|g| f(g.borrow_mut().as_mut().expect("gfx::init comes first")))
}

fn context() -> &'static mut dyn RenderingBackend {
    unsafe { macroquad::window::get_internal_gl().quad_context }
}

const VERTEX: &str = r#"#version 100
attribute vec2 pos;
attribute vec2 texel;
attribute vec4 tint;
uniform vec4 view;
uniform vec2 sheet;
varying highp vec2 uv;
varying lowp vec4 color;
void main() {
    gl_Position = vec4(pos * view.xy + view.zw, 0.0, 1.0);
    uv = texel * sheet;
    color = tint / 255.0;
}"#;

/// Where the texture's alpha is. miniquad keeps a one-channel texture in the red channel, but
/// WebGL 1 has a real alpha one. A four-channel texture has it in all four.
const ALPHA: &str = if cfg!(target_arch = "wasm32") { "a" } else { "r" };

#[repr(C)]
struct Uniforms {
    view: [f32; 4],
    sheet: [f32; 2],
}

/// Call once, before anything is drawn or measured.
pub fn init(font: &[u8]) {
    let ctx = context();
    let info = ctx.info();
    // One-channel textures need OpenGL ES 3 on a phone. An older one takes four times the memory.
    let one_channel = !cfg!(target_os = "android") || info.gl_version_string.contains("OpenGL ES 3");
    let fragment = format!(
        r#"#version 100
#ifdef GL_FRAGMENT_PRECISION_HIGH
varying highp vec2 uv;
#else
varying mediump vec2 uv;
#endif
varying lowp vec4 color;
uniform sampler2D tex;
void main() {{
    gl_FragColor = vec4(color.rgb, color.a * texture2D(tex, uv).{ALPHA});
}}"#
    );
    let meta = ShaderMeta {
        images: vec!["tex".to_string()],
        uniforms: UniformBlockLayout {
            uniforms: vec![UniformDesc::new("view", UniformType::Float4), UniformDesc::new("sheet", UniformType::Float2)],
        },
    };
    let shader = ctx.new_shader(ShaderSource::Glsl { vertex: VERTEX, fragment: &fragment }, meta).expect("shader");
    let over = BlendState::new(Equation::Add, BlendFactor::Value(BlendValue::SourceAlpha), BlendFactor::OneMinusValue(BlendValue::SourceAlpha));
    // The picture itself stays solid, for a system that would show what is behind the window.
    let solid = BlendState::new(Equation::Add, BlendFactor::One, BlendFactor::OneMinusValue(BlendValue::SourceAlpha));
    let pipeline = ctx.new_pipeline(
        &[BufferLayout::default()],
        &[
            VertexAttribute::new("pos", VertexFormat::Float2),
            VertexAttribute::new("texel", VertexFormat::Short2),
            VertexAttribute::new("tint", VertexFormat::Byte4),
        ],
        shader,
        PipelineParams { color_blend: Some(over), alpha_blend: Some(solid), ..Default::default() },
    );
    let index: Vec<u16> = (0..QUADS).flat_map(|q| [0, 1, 2, 0, 2, 3].map(|k| (q * 4 + k) as u16)).collect();
    let index = ctx.new_buffer(BufferType::IndexBuffer, BufferUsage::Immutable, BufferSource::slice(&index));
    let mut atlas = Atlas { px: vec![], h: 256, x: 0, y: 0, row: 0, tex: None, tex_h: 0, fresh: vec![] };
    // The white patch. Plain shapes read its middle, at `WHITE`.
    atlas.add(4, 4, &[255; 16]);
    let discs = [16usize, 24, 32, 48, 64, 96, 128].map(|w| {
        let r = w as f32 / 2.0;
        let px: Vec<u8> = (0..w * w)
            .map(|k| {
                let d = vec2((k % w) as f32 + 0.5 - r, (k / w) as f32 + 0.5 - r).length();
                ((r - 1.0 - d).clamp(0.0, 1.0) * 255.0).round() as u8
            })
            .collect();
        let (x, y) = atlas.add(w, w, &px);
        (w as f32, Rect::new(x as f32, y as f32, w as f32, w as f32))
    });
    let gfx = Gfx {
        stacks: Default::default(),
        now: 0,
        atlas,
        font: fontdue::Font::from_bytes(font, fontdue::FontSettings::default()).expect("font"),
        glyphs: vec![],
        by_size: HashMap::new(),
        last_size: 0,
        discs: discs.to_vec(),
        pipeline,
        index,
        one_channel,
    };
    GFX.with(|g| *g.borrow_mut() = Some(gfx));
}

/// Starts a layer afresh. What is drawn next goes into it, until another layer begins.
pub fn begin(layer: Layer) {
    with(|g| {
        g.now = layer as usize;
        g.stacks[g.now].verts.clear();
        (g.stacks[g.now].show, g.stacks[g.now].new) = (true, true);
    })
}

/// Leaves a layer out of the picture until it begins again.
pub fn hide(layer: Layer) {
    with(|g| g.stacks[layer as usize].show = false)
}

/// Adds a picture to the texture and gives its place there. `alpha` has a byte for each texel.
pub fn add_sprite(w: usize, h: usize, alpha: &[u8]) -> Rect {
    let (x, y) = with(|g| g.atlas.add(w, h, alpha));
    Rect::new(x as f32, y as f32, w as f32, h as f32)
}

/// Puts the picture on the screen: `back`, and every layer over it, with the board moved by `slide`.
pub fn present(back: Color, slide: Vec2) {
    fn bytes(v: &[Vert]) -> &[u8] {
        unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
    }
    with(|g| {
        let ctx = context();
        let tex = g.atlas.send(ctx, g.one_channel);
        for s in g.stacks.iter_mut().filter(|s| s.show && s.new) {
            s.new = false;
            if bytes(&s.verts) == bytes(&s.sent) {
                continue;
            }
            s.at = (s.at + 1) % RING;
            for (k, part) in s.verts.chunks(QUADS * 4).enumerate() {
                if s.bufs.len() <= k {
                    s.bufs.push([None; RING]);
                }
                let slot = &mut s.bufs[k][s.at];
                if slot.map_or(true, |(_, room)| room < part.len()) {
                    if let Some((old, _)) = slot.take() {
                        ctx.delete_buffer(old);
                    }
                    let room = (part.len() * 3 / 2).max(256).min(QUADS * 4);
                    *slot = Some((ctx.new_buffer(BufferType::VertexBuffer, BufferUsage::Stream, BufferSource::empty::<Vert>(room)), room));
                }
                ctx.buffer_update(slot.unwrap().0, BufferSource::slice(part));
            }
            std::mem::swap(&mut s.verts, &mut s.sent);
        }
        let (w, h) = (screen_width(), screen_height());
        ctx.begin_default_pass(PassAction::clear_color(back.r, back.g, back.b, 1.0));
        ctx.apply_pipeline(&g.pipeline);
        for (k, s) in g.stacks.iter().enumerate().filter(|(_, s)| s.show) {
            let d = if k == Layer::Board as usize { slide } else { Vec2::ZERO };
            let u = Uniforms {
                view: [2.0 / w, -2.0 / h, 2.0 * d.x / w - 1.0, 1.0 - 2.0 * d.y / h],
                sheet: [1.0 / ATLAS_W as f32, 1.0 / g.atlas.h as f32],
            };
            for (part, ring) in s.sent.chunks(QUADS * 4).zip(&s.bufs) {
                ctx.apply_bindings_from_slice(&[ring[s.at].unwrap().0], g.index, &[tex]);
                ctx.apply_uniforms(UniformsSource::table(&u));
                ctx.draw(0, (part.len() / 4 * 6) as i32, 1);
            }
        }
        ctx.end_render_pass();
    })
}

// ---------- shapes ----------

/// The middle of the white patch.
const WHITE: (u16, u16) = (2, 2);

impl Gfx {
    #[inline]
    fn quad(&mut self, p: [Vec2; 4], uv: [(u16, u16); 4], c: [[u8; 4]; 4]) {
        let v = |k: usize| Vert { x: p[k].x, y: p[k].y, u: uv[k].0, v: uv[k].1, c: c[k] };
        self.stacks[self.now].verts.extend_from_slice(&[v(0), v(1), v(2), v(3)]);
    }

    #[inline]
    fn fill(&mut self, p: [Vec2; 4], c: [[u8; 4]; 4]) {
        self.quad(p, [WHITE; 4], c);
    }

    fn image(&mut self, src: Rect, p: [Vec2; 4], c: Color) {
        let (u0, v0, u1, v1) = (src.x as u16, src.y as u16, (src.x + src.w) as u16, (src.y + src.h) as u16);
        self.quad(p, [(u0, v0), (u1, v0), (u1, v1), (u0, v1)], [c.into(); 4]);
    }

    fn glyph(&mut self, ch: char, size: u16) -> Glyph {
        if self.glyphs.get(self.last_size).map_or(true, |g| g.0 != size) {
            let (n, glyphs) = (self.glyphs.len(), &mut self.glyphs);
            self.last_size = *self.by_size.entry(size).or_insert_with(|| {
                glyphs.push((size, [None; 95]));
                n
            });
        }
        let k = (ch as usize).wrapping_sub(32);
        let k = if k < 95 { k } else { '?' as usize - 32 };
        if let Some(g) = self.glyphs[self.last_size].1[k] {
            return g;
        }
        let (m, alpha) = self.font.rasterize((k as u8 + 32) as char, size as f32);
        let (u, v) = self.atlas.add(m.width, m.height, &alpha);
        let g = Glyph { u, v, w: m.width as u16, h: m.height as u16, left: m.xmin as f32, low: m.ymin as f32, advance: m.advance_width };
        self.glyphs[self.last_size].1[k] = Some(g);
        g
    }
}

fn box_of(x: f32, y: f32, w: f32, h: f32) -> [Vec2; 4] {
    [vec2(x, y), vec2(x + w, y), vec2(x + w, y + h), vec2(x, y + h)]
}

fn clear(c: Color) -> Color {
    Color { a: 0.0, ..c }
}

pub fn draw_rectangle(x: f32, y: f32, w: f32, h: f32, c: Color) {
    with(|g| g.fill(box_of(x, y, w, h), [c.into(); 4]))
}

/// Any four corners, in order around the shape, each with its own colour.
pub fn draw_quad(p: [Vec2; 4], c: [Color; 4]) {
    with(|g| g.fill(p, c.map(|c| c.into())))
}

/// The outline of a box, half of `thickness` wide, inside its edge.
pub fn draw_rectangle_lines(x: f32, y: f32, w: f32, h: f32, thickness: f32, c: Color) {
    let t = thickness / 2.0;
    let (a, b) = (box_of(x, y, w, h), box_of(x + t, y + t, w - 2.0 * t, h - 2.0 * t));
    with(|g| {
        for k in 0..4 {
            let n = (k + 1) % 4;
            g.fill([a[k], a[n], b[n], b[k]], [c.into(); 4]);
        }
    })
}

/// A triangle whose edges fade over one pixel, so they show no steps.
pub fn draw_triangle(a: Vec2, b: Vec2, c: Vec2, color: Color) {
    let sides = [(b - c).length(), (c - a).length(), (a - b).length()];
    let round = sides[0] + sides[1] + sides[2];
    let area = ((b - a).perp_dot(c - a) / 2.0).abs();
    if round <= 0.0 || area <= 0.0 {
        return;
    }
    // Move each edge half a pixel in and out by scaling about the middle of the circle inside.
    let (mid, r) = ((a * sides[0] + b * sides[1] + c * sides[2]) / round, 2.0 * area / round);
    let half = (0.5 / screen_dpi_scale()).min(r);
    let p = [a, b, c];
    let (low, high) = (p.map(|v| mid + (v - mid) * (1.0 - half / r)), p.map(|v| mid + (v - mid) * (1.0 + half / r)));
    let (ink, none) = (color.into(), clear(color).into());
    with(|g| {
        g.fill([low[0], low[1], low[2], low[2]], [ink; 4]);
        for k in 0..3 {
            let n = (k + 1) % 3;
            g.fill([low[k], low[n], high[n], high[k]], [ink, ink, none, none]);
        }
    })
}

/// A line whose long edges fade over one pixel, unless it runs straight across or down.
pub fn draw_line(x1: f32, y1: f32, x2: f32, y2: f32, thickness: f32, c: Color) {
    let (a, b) = (vec2(x1, y1), vec2(x2, y2));
    if a == b {
        return;
    }
    let side = (b - a).normalize().perp();
    let soft = if x1 == x2 || y1 == y2 { 0.0 } else { (0.5 / screen_dpi_scale()).min(thickness / 2.0) };
    let (low, high) = (side * (thickness / 2.0 - soft), side * (thickness / 2.0 + soft));
    let (ink, none) = (c.into(), clear(c).into());
    with(|g| {
        g.fill([a + low, b + low, b - low, a - low], [ink; 4]);
        if soft > 0.0 {
            g.fill([a + low, b + low, b + high, a + high], [ink, ink, none, none]);
            g.fill([a - low, b - low, b - high, a - high], [ink, ink, none, none]);
        }
    })
}

pub fn draw_circle(x: f32, y: f32, r: f32, c: Color) {
    draw_ellipse(x, y, r, r, c);
}

/// A disc `rx` wide and `ry` high to each side of its middle.
pub fn draw_ellipse(x: f32, y: f32, rx: f32, ry: f32, c: Color) {
    let px = 2.0 * rx.max(ry) * screen_dpi_scale();
    with(|g| {
        // The disc's edge lies 1.5 texels inside its picture.
        let (w, src) = *g.discs.iter().find(|d| d.0 - 3.0 >= px).unwrap_or(g.discs.last().unwrap());
        let k = w / (w - 3.0);
        g.image(src, box_of(x - rx * k, y - ry * k, 2.0 * rx * k, 2.0 * ry * k), c);
    })
}

/// A ring from `radius` out to `radius + thickness`.
pub fn draw_circle_lines(x: f32, y: f32, radius: f32, thickness: f32, c: Color) {
    draw_arc(x, y, 30, radius, 0.0, thickness, 360.0, c);
}

/// Part of a ring: `arc` degrees of it from `rotation` on, with `sides` sides to the full turn.
#[allow(clippy::too_many_arguments)]
pub fn draw_arc(x: f32, y: f32, sides: u8, radius: f32, rotation: f32, thickness: f32, arc: f32, c: Color) {
    let (from, part) = (rotation.to_radians(), arc.to_radians());
    let n = (sides as f32 * part / TAU).ceil().max(1.0);
    let soft = (0.5 / screen_dpi_scale()).min(thickness / 2.0);
    let (ink, none) = (c.into(), clear(c).into());
    // Out from the middle: clear, solid, solid, clear.
    let rings = [(radius - soft, none), (radius + soft, ink), (radius + thickness - soft, ink), (radius + thickness + soft, none)];
    let mid = vec2(x, y);
    with(|g| {
        let mut a = Vec2::from_angle(from);
        for k in 1..=n as usize {
            let b = Vec2::from_angle(from + part * k as f32 / n);
            for w in rings.windows(2) {
                let ((r0, c0), (r1, c1)) = (w[0], w[1]);
                g.fill([mid + a * r0, mid + b * r0, mid + b * r1, mid + a * r1], [c0, c0, c1, c1]);
            }
            a = b;
        }
    })
}

/// A sprite, `w` by `h`, centred on a point and turned about it.
pub fn draw_sprite(src: Rect, cx: f32, cy: f32, w: f32, h: f32, turn: f32, c: Color) {
    let mut p = box_of(-w / 2.0, -h / 2.0, w, h);
    if turn != 0.0 {
        let t = Vec2::from_angle(turn);
        p = p.map(|v| t.rotate(v));
    }
    with(|g| g.image(src, p.map(|v| v + vec2(cx, cy)), c))
}

// ---------- text ----------

/// Glyphs up to this many pixels have every size, for scaling blurs small text.
const EXACT: f32 = 40.0;
/// The largest glyph in pixels. Bigger numbers are scaled up, so the texture fits any GPU.
const MOST: f32 = 256.0;

/// The size to draw text from, in pixels, when any of hundreds of sizes may be asked for, as in a
/// zoom. The steps past `EXACT` keep the glyphs few, for the texture only grows.
fn rung(px: f32) -> u16 {
    let mut k = px.min(EXACT).ceil().max(1.0);
    while k < px && k < MOST {
        k = (k * 1.1).ceil().min(MOST);
    }
    k as u16
}

/// Walks the glyphs of a line: each one, and where its pen stands. Returns the width in pixels.
fn walk(g: &mut Gfx, t: &str, size: u16, mut f: impl FnMut(&mut Gfx, Glyph, f32)) -> f32 {
    let (mut pen, mut last) = (0.0, None);
    for ch in t.chars() {
        if let Some(l) = last.replace(ch) {
            pen += g.font.horizontal_kern(l, ch, size as f32).unwrap_or(0.0);
        }
        let glyph = g.glyph(ch, size);
        f(g, glyph, pen);
        pen += glyph.advance;
    }
    pen
}

fn text_from(t: &str, x: f32, y: f32, from: u16, scale: f32, c: Color) {
    let k = scale / screen_dpi_scale();
    with(|g| {
        walk(g, t, from, |g, m, pen| {
            if m.w > 0 {
                let src = Rect::new(m.u as f32, m.v as f32, m.w as f32, m.h as f32);
                g.image(src, box_of(x + (pen + m.left) * k, y - (m.h as f32 + m.low) * k, src.w * k, src.h * k), c);
            }
        });
    })
}

fn pixels(size: f32) -> f32 {
    size.round().max(1.0) * screen_dpi_scale()
}

/// Text at one of the few sizes the bars and panels use. `y` is the line it stands on.
pub fn draw_text(t: &str, x: f32, y: f32, size: f32, c: Color) {
    text_from(t, x.round(), y.round(), pixels(size).ceil() as u16, 1.0, c);
}

pub fn text_width(t: &str, size: f32) -> f32 {
    with(|g| walk(g, t, pixels(size).ceil() as u16, |_, _, _| ())) / screen_dpi_scale()
}

/// A number on the board, at any size at all.
pub fn draw_number(t: &str, x: f32, y: f32, size: f32, c: Color) {
    let from = rung(pixels(size));
    text_from(t, x.round(), y.round(), from, pixels(size) / from as f32, c);
}

pub fn number_width(t: &str, size: f32) -> f32 {
    let from = rung(pixels(size));
    with(|g| walk(g, t, from, |_, _, _| ())) * size.round().max(1.0) / from as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_a_size_for_every_zoom() {
        let mut all: Vec<u16> = vec![];
        for px in 1..=700 {
            let px = px as f32 * 0.5;
            let k = rung(px);
            let scale = px / k as f32;
            assert!(px > MOST || (k as f32 >= px && (scale > 0.85 || px < EXACT)), "{px} from {k}");
            assert!(px > EXACT || k as f32 == px.ceil(), "{px} from {k}");
            all.push(k);
        }
        all.dedup();
        assert!(all.windows(2).all(|w| w[0] < w[1]));
        assert!(all.len() < 70, "{}", all.len());
    }

    #[test]
    fn the_texture_grows_and_keeps_its_images() {
        let mut a = Atlas { px: vec![], h: 256, x: 0, y: 0, row: 0, tex: None, tex_h: 0, fresh: vec![] };
        let mut at = vec![];
        for k in 0..60usize {
            let (w, h) = (100 + k * 7, 20 + k * 3);
            at.push((a.add(w, h, &vec![k as u8 + 1; w * h]), w, h, k as u8 + 1));
        }
        assert!(a.h > 256 && a.px.len() == ATLAS_W * a.h);
        for ((x, y), w, h, v) in at {
            for (r, c) in [(0, 0), (h - 1, w - 1), (h / 2, w / 2)] {
                assert_eq!(a.px[(y as usize + r) * ATLAS_W + x as usize + c], v);
            }
        }
    }
}
