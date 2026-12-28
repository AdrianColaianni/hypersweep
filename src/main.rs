mod board;
mod plat;
mod solver;
mod theme;
mod xmas;

use board::*;
use macroquad::prelude::*;
use solver::{deduce, generate, Generated};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use theme::{pal, rgb};

fn alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::new(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, 1.0)
}

/// Colour of a number. Past 8 the colours would repeat, so those go white.
fn num_col(v: i32) -> Color {
    if v > 8 {
        pal().text
    } else {
        pal().num[(v as usize - 1) % 8]
    }
}

/// Space between slices, in cells.
const GAP: f32 = 0.6;
const MAX_CELLS: usize = 50_000;
const MAX_SIDE: usize = 30;
/// A whole number of pulses plus a half, so the pulse ends at its peak.
const HINT_PULSE: f32 = 8.5 * std::f32::consts::TAU / 6.0;

struct Preset {
    name: &'static str,
    dims: [usize; 4],
    mines: usize,
}

const PRESETS: [Preset; 9] = [
    Preset { name: "Intro", dims: [4, 4, 4, 4], mines: 6 },
    Preset { name: "Easy", dims: [6, 6, 4, 4], mines: 17 },
    Preset { name: "Medium", dims: [6, 6, 6, 4], mines: 35 },
    Preset { name: "Hard", dims: [6, 6, 6, 6], mines: 65 },
    Preset { name: "Expert", dims: [7, 7, 7, 7], mines: 144 },
    Preset { name: "Huge", dims: [10, 10, 10, 6], mines: 360 },
    Preset { name: "2D Easy", dims: [9, 9, 1, 1], mines: 10 },
    Preset { name: "2D Medium", dims: [16, 16, 1, 1], mines: 40 },
    Preset { name: "2D Hard", dims: [30, 16, 1, 1], mines: 99 },
];

/// The keys that start the presets from the menu, and how the menu names them.
const PRESET_KEYS: [(KeyCode, &str); PRESETS.len()] = [
    (KeyCode::Key1, "1"),
    (KeyCode::Key2, "2"),
    (KeyCode::Key3, "3"),
    (KeyCode::Key4, "4"),
    (KeyCode::Key5, "5"),
    (KeyCode::Key6, "6"),
    (KeyCode::Key7, "7"),
    (KeyCode::Key8, "8"),
    (KeyCode::Key9, "9"),
];

/// The keys that start progressive mode from the menu, 4D then 2D, and how the menu names them.
const LEVEL_KEYS: [(KeyCode, &str); 2] = [(KeyCode::Key0, "0"), (KeyCode::Minus, "-")];

/// A 2D board: one slice and nothing else.
fn is_flat(dims: [usize; 4]) -> bool {
    dims[2] == 1 && dims[3] == 1
}

/// Progressive mode: the most mines a board of `n` cells holds before the board must grow.
/// It follows a line through the presets of the same kind, so the levels pass through them.
fn level_room(flat: bool, n: usize) -> usize {
    let mut pts = PRESETS.iter().filter(|p| is_flat(p.dims) == flat).map(|p| (p.dims.iter().product::<usize>(), p.mines));
    let mut a = pts.next().unwrap();
    for b in pts {
        if n <= b.0 {
            return a.1 + n.saturating_sub(a.0) * (b.1 - a.1) / (b.0 - a.0);
        }
        a = b;
    }
    // Past the largest preset the share of mines stays as it is there.
    n * a.1 / a.0
}

/// Progressive mode: the next larger board, if there is one.
fn level_grow(flat: bool, mut d: [usize; 4]) -> Option<[usize; 4]> {
    if flat {
        // Up to 16x16 with the sides in step, then wider to 30x16 as the presets go, then taller.
        let k = if d[1] < d[0] && d[1] < 16 {
            1
        } else if d[0] < MAX_SIDE {
            0
        } else {
            1
        };
        d[k] += 1;
    } else {
        // The first of the shortest sides grows, so the board stays near a hypercube.
        let k = (0..4).min_by_key(|&k| d[k]).unwrap();
        d[k] += 1;
    }
    (d.iter().all(|&x| x <= MAX_SIDE) && d.iter().product::<usize>() <= MAX_CELLS).then_some(d)
}

/// Progressive mode: the board of a level. Level 0 is the easiest preset and each level has one
/// mine more than the last. The board is the smallest that has room for the mines.
fn level_board(flat: bool, level: usize) -> ([usize; 4], usize) {
    let first = PRESETS.iter().find(|p| is_flat(p.dims) == flat).unwrap();
    let (mut dims, mines) = (first.dims, first.mines + level);
    while mines > level_room(flat, dims.iter().product()) {
        match level_grow(flat, dims) {
            Some(d) => dims = d,
            None => break,
        }
    }
    (dims, clamp_mines(dims, mines))
}

/// The board's size and mines in words. A 2D board gives two sides only.
fn size_text(d: [usize; 4], mines: usize) -> String {
    if is_flat(d) {
        format!("{}x{}, {mines} mines", d[0], d[1])
    } else {
        format!("{}x{}x{}x{}, {mines} mines", d[0], d[1], d[2], d[3])
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Game,
    Menu,
    Help,
}

#[derive(Clone, Copy, PartialEq)]
enum HintKind {
    Safe,
    Mine,
    WrongFlag,
    Guess,
}

struct Press {
    pos: Vec2,
    cell: Option<usize>,
    button: MouseButton,
    drag: bool,
}

/// One finger on the screen.
struct Touch {
    id: u64,
    start: Vec2,
    pos: Vec2,
    t0: f64,
    /// When the finger last moved.
    moved_at: f64,
    /// The cell under the finger when it came down.
    cell: Option<usize>,
    /// It came down on the board, not on a bar or a panel.
    board: bool,
    drag: bool,
    /// The hold time ran out, so lifting the finger does nothing more.
    fired: bool,
}

/// Two fingers on the board.
struct Pinch {
    ids: (u64, u64),
    zoom: f32,
    dist: f32,
    /// The board point, in cells, that sat between the fingers at the start.
    anchor: Vec2,
}

/// A short zoom that keeps one board point under one screen point.
struct Glide {
    at: Vec2,
    anchor: Vec2,
    from: f32,
    to: f32,
    t0: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Hold {
    Open,
    Pin,
}

/// Cells smaller than this many dp are too small for a finger: a tap zooms in first.
const MIN_TAP: f32 = 18.0;
/// The cell size a tap on a small board zooms to, in dp.
const TAP_ZOOM: f32 = 30.0;
/// The largest cell size, in dp.
const MAX_ZOOM: f32 = 128.0;
/// The font size of a number, as a share of its cell.
const NUM_SIZE: f32 = 0.6;
/// Width of the rail that a phone on its side has in place of bars, in dp.
const RAIL_W: f32 = 86.0;
/// The buttons of the bars.
const BUTTONS: [&str; 6] = ["Menu", "New", "Hint", "Undo", "Fit", "Help"];

struct Settings {
    dims: [usize; 4],
    mines: usize,
    fair: bool,
    delta: bool,
    /// A reveal runs on through numbers that have all their mines flagged.
    cascade: bool,
    anim: bool,
    /// The Christmas theme, if the player has picked against the season. None follows the calendar:
    /// on in December and off for the rest of the year.
    xmas: Option<bool>,
    scale: f32,
    /// Seconds a finger must rest on a cell to open it.
    hold: f32,
    /// A phone on its side has its rail at the left, not the right.
    rail_left: bool,
    best: HashMap<String, f32>,
    /// Progressive mode: New starts the board of the level reached, not the last board again.
    prog: bool,
    /// The level reached in progressive mode, on 4D boards and on 2D boards. The first level is 0.
    level: [usize; 2],
    /// Test runs must not touch the player's files.
    readonly: bool,
    first_run: bool,
}

impl Settings {
    fn load() -> Settings {
        let mut s = Settings {
            dims: PRESETS[0].dims,
            mines: PRESETS[0].mines,
            fair: true,
            delta: true,
            cascade: true,
            anim: true,
            xmas: None,
            scale: 1.0,
            hold: 0.35,
            rail_left: true,
            best: HashMap::new(),
            prog: false,
            level: [0; 2],
            readonly: std::env::args().any(|a| ["--shot", "--preset", "--level", "--dims", "--bench", "--secs", "--touches", "--theme", "--away"].contains(&a.as_str())),
            first_run: false,
        };
        let Some(text) = plat::read("config") else {
            s.first_run = true;
            return s;
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k {
                "dims" => {
                    let d: Vec<usize> = v.split('x').filter_map(|p| p.parse().ok()).collect();
                    if d.len() == 4 && d.iter().all(|&x| (1..=MAX_SIDE).contains(&x)) && d.iter().product::<usize>() <= MAX_CELLS {
                        s.dims = [d[0], d[1], d[2], d[3]];
                    }
                }
                "mines" => s.mines = v.parse().unwrap_or(s.mines),
                "fair" => s.fair = v == "1",
                "delta" => s.delta = v == "1",
                "cascade" => s.cascade = v == "1",
                "anim" => s.anim = v == "1",
                "xmas" => s.xmas = Some(v == "1"),
                "rail_left" => s.rail_left = v == "1",
                "prog" => s.prog = v == "1",
                "level4" => s.level[0] = v.parse().unwrap_or(0),
                "level2" => s.level[1] = v.parse().unwrap_or(0),
                "scale" => s.scale = v.parse::<f32>().ok().filter(|x| x.is_finite()).unwrap_or(1.0).clamp(0.5, 3.0),
                "hold" => s.hold = v.parse::<f32>().ok().filter(|x| x.is_finite()).unwrap_or(0.35).clamp(0.15, 0.8),
                _ => {
                    let t = v.parse::<f32>().ok().filter(|t| t.is_finite() && *t >= 0.0);
                    if let (Some(key), Some(t)) = (k.strip_prefix("best."), t) {
                        s.best.insert(key.to_string(), t);
                    }
                }
            }
        }
        s.mines = clamp_mines(s.dims, s.mines);
        if s.prog {
            // A game that ended moved the level, and the next board is that level's.
            let flat = is_flat(s.dims);
            (s.dims, s.mines) = level_board(flat, s.level[flat as usize]);
        }
        s
    }

    fn save(&self) {
        if self.readonly {
            return;
        }
        let d = self.dims;
        let mut out = format!(
            "dims={}x{}x{}x{}\nmines={}\nfair={}\ndelta={}\ncascade={}\nanim={}\nscale={}\nhold={}\nrail_left={}\nprog={}\nlevel4={}\nlevel2={}\n",
            d[0], d[1], d[2], d[3], self.mines, self.fair as u8, self.delta as u8, self.cascade as u8, self.anim as u8, self.scale, self.hold, self.rail_left as u8,
            self.prog as u8, self.level[0], self.level[1]
        );
        if let Some(on) = self.xmas {
            out += &format!("xmas={}\n", on as u8);
        }
        let mut keys: Vec<_> = self.best.iter().collect();
        keys.sort_by(|a, b| a.0.cmp(b.0));
        for (k, v) in keys {
            out += &format!("best.{k}={v}\n");
        }
        plat::write("config", &out);
    }
}

fn clamp_mines(dims: [usize; 4], mines: usize) -> usize {
    let n: usize = dims.iter().product();
    mines.clamp(1, (n / 3).max(1).min(n.saturating_sub(1)).max(1))
}

fn best_key(dims: [usize; 4], mines: usize, fair: bool) -> String {
    format!("{}x{}x{}x{}.{}.{}", dims[0], dims[1], dims[2], dims[3], mines, fair as u8)
}

fn fmt_time(t: f64) -> String {
    let s = t as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The font of the numbers on the board, in a fixed set of sizes.
///
/// macroquad keeps each glyph it draws, at each size, in one texture that only grows, and each new
/// glyph sends the whole texture to the GPU again. A zoom passes through hundreds of sizes, so with
/// a glyph for each the frames would stall, and more the longer the game runs. So every glyph here
/// is made ahead of time, and a size in between is drawn from the next one up, scaled down.
struct Digits {
    font: Font,
    /// Font sizes that are ready, smallest first.
    sizes: Vec<u16>,
    /// The screen scale and the largest size `sizes` was made for.
    made_for: (f32, f32),
}

impl Digits {
    /// Glyphs up to this many pixels have every size, for scaling blurs small text.
    const EXACT: f32 = 40.0;
    /// The largest glyph in pixels. Bigger numbers are scaled up, so the texture fits any GPU.
    const MOST: f32 = 256.0;

    fn new(font: Font) -> Digits {
        Digits { font, sizes: vec![], made_for: (0.0, 0.0) }
    }

    /// The sizes for numbers up to `top`, on a screen with `dpi` pixels to the unit.
    fn ladder(dpi: f32, top: f32) -> Vec<u16> {
        let top = top.min(Self::MOST / dpi);
        let mut sizes = vec![1u16];
        while let Some(&k) = sizes.last().filter(|&&k| (k as f32) < top) {
            let next = if k as f32 * dpi < Self::EXACT { k + 1 } else { (k as f32 * 1.1).ceil() as u16 };
            sizes.push(next);
        }
        sizes
    }

    /// Makes the glyphs for numbers up to `top`. Cheap once they are there. Call it before the
    /// frame draws any number, since it may replace the texture.
    fn prepare(&mut self, top: f32) {
        let dpi = screen_dpi_scale();
        if self.made_for.0 == dpi && self.made_for.1 >= top {
            return;
        }
        self.made_for = (dpi, top);
        self.sizes = Self::ladder(dpi, top);
        // Largest first: the texture then reaches its full size with little in it to move.
        for &k in self.sizes.iter().rev() {
            // The same rounding as macroquad's own.
            self.font.populate_font_cache(&['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '-'], (k as f32 * dpi).ceil() as u16);
        }
    }

    /// The size to draw from, and the scale that brings it to `size`.
    fn pick(sizes: &[u16], size: f32) -> (u16, f32) {
        let size = size.round().max(1.0);
        let k = sizes[sizes.partition_point(|&k| (k as f32) < size).min(sizes.len() - 1)];
        (k, size / k as f32)
    }

    fn width(&self, t: &str, size: f32) -> f32 {
        let (k, scale) = Self::pick(&self.sizes, size);
        measure_text(t, Some(&self.font), k, scale).width
    }

    fn draw(&self, t: &str, x: f32, y: f32, size: f32, color: Color) {
        let (font_size, font_scale) = Self::pick(&self.sizes, size);
        draw_text_ex(t, x.round(), y.round(), TextParams { font: Some(&self.font), font_size, font_scale, color, ..Default::default() });
    }
}

struct App {
    font: Font,
    digits: Digits,
    /// What the Christmas theme draws: snow, snow caps and lights.
    decor: xmas::Decor,
    /// True if the last frame drew a dot that moves: see `idle_frame`.
    dots_live: bool,
    /// Desktop: what tells whether the window has the keyboard focus.
    focus_watch: FocusWatch,
    /// Desktop: the focus is elsewhere and a game is in progress, so its clock is stopped and its board is hidden.
    paused: bool,
    /// The mouse and keys do nothing: the game is paused, or has just come back. The click that
    /// brings the focus back must not open a cell.
    mute: bool,
    /// When the game was last seen paused.
    paused_at: f64,
    /// A test run shows the game as if the focus were elsewhere.
    force_away: bool,
    /// Seconds added to the clock that moves the snow. Tests set it to look at another moment.
    clock: f64,
    set: Settings,
    board: Board,
    seed: u64,
    gen: Option<(mpsc::Receiver<Generated>, usize)>,
    /// None until mines are placed; then whether logic alone can clear the board.
    fair: Option<bool>,
    undo: Vec<Snapshot>,
    assisted: bool,
    /// Progressive mode: this board has moved the level, and cannot move it again.
    scored: bool,
    elapsed: f64,
    last_frame: f64,
    new_best: bool,

    zoom: f32,
    off: Vec2,
    auto_fit: bool,
    last_size: Vec2,
    /// The middle of the room the board had last frame.
    mid: Vec2,
    s: f32,

    focus: Option<usize>,
    last_mouse: Vec2,
    press: Option<Press>,
    repeat: HashMap<KeyCode, f64>,
    anim: Vec<f32>,
    /// When the last opening animation ends.
    anim_until: f32,
    hl: Vec<bool>,
    hl_for: Option<usize>,
    /// Hinted cell, what it is, and a number that proves it alone, if one does.
    hint: Option<(usize, HintKind, Option<usize>)>,
    hint_at: f32,
    /// The first cell opened, kept so a replay starts from the same safe opening.
    first: Option<usize>,
    /// True while the mouse, not the keyboard, steers the cursor.
    mouse_focus: bool,
    /// A cell pinned for comparing its neighbours with those of the cell in focus.
    pin: Option<usize>,
    /// A second pinned cell. Only its neighbours that the first pin does not touch light up.
    pin2: Option<usize>,
    /// Per cell: 1 if the first pin touches it, 2 if only the second does.
    pin_hl: Vec<u8>,
    pin_for: (Option<usize>, Option<usize>),
    /// A second "new game" before this time drops a game in progress.
    confirm_new: f64,
    msg: String,
    msg_until: f64,
    screen: Screen,
    custom: ([usize; 4], usize),
    nums: Vec<String>,
    quit: bool,
    frame_ms: f32,
    show_perf: bool,

    /// Phone controls and layout: tap to flag, hold to open.
    touch: bool,
    /// Screen pixels per dp, before the player's own scale.
    density: f32,
    /// Pixels at the left, top, right and bottom that system bars or a camera hole cover.
    inset: [f32; 4],
    /// A click or a finished tap this frame, for the buttons.
    tap: Option<Vec2>,
    /// Where the mouse is, or where a finger rests.
    hover: Option<Vec2>,
    /// Buttons outside this box do not react. Set while a panel that scrolls is drawn.
    clip: Option<Rect>,
    finger: Option<Touch>,
    pinch: Option<Pinch>,
    glide: Option<Glide>,
    /// Speed the view or a panel keeps after a flick, in pixels a second.
    fling: Vec2,
    vel: Vec2,
    scroll: f32,
    scroll_max: f32,
    shown: Screen,
    /// The app was in the background last frame.
    away: bool,
    /// Slices run down the screen along z and across along w, not the other way.
    /// A 2D board has one slice, so there x and y trade places instead: see `turned`.
    flip: bool,
    /// Density and insets come from the command line, not the system.
    fixed: bool,
    /// Test fingers: time, 'd' down or move or 'u' up, id, place.
    script: Vec<(f64, char, u64, Vec2)>,
    script_t0: Option<f64>,
    script_down: Vec<(u64, Vec2)>,
    /// The fingers on a phone's screen now: id and place.
    fingers: Vec<(u64, Vec2)>,
}

impl App {
    fn new(font: Font, digits: Font) -> App {
        let set = Settings::load();
        theme::set_xmas(set.xmas.unwrap_or_else(theme::december));
        let grid = Arc::new(Grid::new(set.dims));
        let n = grid.n;
        let custom = (set.dims, set.mines);
        let mut app = App {
            font,
            digits: Digits::new(digits),
            board: Board::new(grid, set.mines),
            set,
            seed: 0,
            decor: xmas::Decor::new(),
            dots_live: false,
            focus_watch: FocusWatch::new(),
            paused: false,
            mute: false,
            paused_at: 0.0,
            force_away: false,
            clock: 0.0,
            gen: None,
            fair: None,
            undo: vec![],
            assisted: false,
            scored: false,
            elapsed: 0.0,
            last_frame: 0.0,
            new_best: false,
            zoom: 32.0,
            off: Vec2::ZERO,
            auto_fit: true,
            last_size: Vec2::ZERO,
            mid: Vec2::ZERO,
            s: 1.0,
            focus: None,
            last_mouse: Vec2::ZERO,
            press: None,
            repeat: HashMap::new(),
            anim: vec![0.0; n],
            anim_until: 0.0,
            hl: vec![false; n],
            hl_for: None,
            hint: None,
            hint_at: 0.0,
            first: None,
            mouse_focus: true,
            pin: None,
            pin2: None,
            pin_hl: vec![0; n],
            pin_for: (None, None),
            confirm_new: 0.0,
            msg: String::new(),
            msg_until: 0.0,
            screen: Screen::Game,
            custom,
            nums: (0..=80).map(|i| i.to_string()).collect(),
            quit: false,
            frame_ms: 0.0,
            show_perf: false,
            touch: plat::fingers() || std::env::args().any(|a| a == "--touch") || std::env::var_os("HYPERSWEEP_TOUCH").is_some(),
            density: 1.0,
            inset: [0.0; 4],
            tap: None,
            hover: None,
            clip: None,
            finger: None,
            pinch: None,
            glide: None,
            fling: Vec2::ZERO,
            vel: Vec2::ZERO,
            scroll: 0.0,
            scroll_max: 0.0,
            shown: Screen::Game,
            away: false,
            flip: false,
            fixed: false,
            script: vec![],
            script_t0: None,
            script_down: vec![],
            fingers: vec![],
        };
        if app.load_game().is_some() {
            app.msg += if app.touch { " New starts a new game." } else { " N starts a new game." };
        }
        if app.set.first_run {
            app.msg = if app.touch {
                "Tap any cell to start. Then tap to flag and hold to open. Help lists every control."
            } else {
                "Hover over a cell to highlight its neighbours. F1 lists every control."
            }
            .to_string();
            app.msg_until = get_time() + 20.0;
        }
        app
    }

    // ---------- saved game ----------

    /// Writes the game in progress, or removes the file when there is none.
    fn save_game(&self) {
        if self.set.readonly {
            return;
        }
        let b = &self.board;
        if !b.placed || b.over() || b.revealed == 0 {
            plat::remove("save");
            return;
        }
        let d = b.grid.dims;
        let mut out = format!(
            "1 {} {} {} {} {} {} {} {} {}\n",
            d[0],
            d[1],
            d[2],
            d[3],
            self.elapsed,
            self.assisted as u8,
            (self.fair == Some(true)) as u8,
            self.first.map_or(-1, |f| f as i64),
            self.scored as u8
        );
        out.extend(b.mine.iter().map(|&m| if m { '1' } else { '0' }));
        out.push('\n');
        out.extend(b.state.iter().map(|&c| (b'0' + c) as char));
        out.push('\n');
        plat::write("save", &out);
    }

    /// Picks up the game left open last time. A file that does not add up is ignored.
    fn load_game(&mut self) -> Option<()> {
        if self.set.readonly {
            return None;
        }
        let text = plat::read("save")?;
        let mut lines = text.lines();
        let head: Vec<&str> = lines.next()?.split(' ').collect();
        // The last field came with progressive mode. A file from before has nine.
        if !(9..=10).contains(&head.len()) || head[0] != "1" {
            return None;
        }
        let mut dims = [0usize; 4];
        for k in 0..4 {
            dims[k] = head[k + 1].parse().ok().filter(|d| (1..=MAX_SIDE).contains(d))?;
        }
        let n: usize = dims.iter().product();
        let elapsed = head[5].parse::<f64>().ok().filter(|t| t.is_finite() && *t >= 0.0)?;
        let mine: Vec<bool> = lines.next()?.bytes().map(|c| c == b'1').collect();
        let state: Vec<u8> = lines.next()?.bytes().map(|c| c.wrapping_sub(b'0')).collect();
        let sound = n <= MAX_CELLS
            && mine.len() == n
            && state.len() == n
            && state.iter().all(|&c| c <= FLAGGED)
            && (0..n).all(|i| !(mine[i] && state[i] == REVEALED))
            && state.contains(&REVEALED)
            && (0..n).any(|i| !mine[i] && state[i] != REVEALED);
        if !sound {
            return None;
        }
        self.board = Board::load(Arc::new(Grid::new(dims)), mine, state);
        self.set.dims = dims;
        self.set.mines = self.board.mines;
        self.custom = (dims, self.board.mines);
        self.anim = vec![0.0; n];
        self.hl = vec![false; n];
        self.pin_hl = vec![0; n];
        self.elapsed = elapsed;
        self.assisted = head[6] == "1";
        self.fair = Some(head[7] == "1");
        self.first = head[8].parse::<usize>().ok().filter(|&f| f < n);
        self.scored = head.get(9) == Some(&"1");
        self.msg = "Resumed the saved game.".to_string();
        self.msg_until = get_time() + 6.0;
        Some(())
    }

    // ---------- game flow ----------

    /// A board the player picked by size. It ends progressive mode.
    fn pick(&mut self, dims: [usize; 4], mines: usize) {
        self.new_game(dims, mines, false);
    }

    /// Progressive mode: the board of the level reached, 2D or 4D.
    fn play_level(&mut self, flat: bool) {
        let (dims, mines) = level_board(flat, self.set.level[flat as usize]);
        self.new_game(dims, mines, true);
    }

    fn new_game(&mut self, dims: [usize; 4], mines: usize, prog: bool) {
        let mines = clamp_mines(dims, mines);
        if dims != self.board.grid.dims {
            self.board = Board::new(Arc::new(Grid::new(dims)), mines);
            self.auto_fit = true;
            self.focus = None;
        } else {
            self.board = Board::new(self.board.grid.clone(), mines);
        }
        let n = self.board.grid.n;
        self.anim = vec![0.0; n];
        self.hl = vec![false; n];
        self.hl_for = None;
        self.pin = None;
        self.pin2 = None;
        self.pin_hl = vec![0; n];
        self.pin_for = (None, None);
        self.first = None;
        self.confirm_new = 0.0;
        self.gen = None;
        self.fair = None;
        self.undo.clear();
        self.assisted = false;
        self.scored = false;
        self.elapsed = 0.0;
        self.new_best = false;
        self.hint = None;
        self.press = None;
        self.finger = None;
        self.pinch = None;
        self.glide = None;
        self.fling = Vec2::ZERO;
        if self.touch {
            // No pointer rests on a phone, so nothing should stay lit.
            self.focus = None;
        }
        self.msg_until = 0.0;
        self.screen = Screen::Game;
        if (dims, mines, prog) != (self.set.dims, self.set.mines, self.set.prog) {
            self.set.dims = dims;
            self.set.mines = mines;
            self.set.prog = prog;
            self.set.save();
        }
        self.custom = (dims, mines);
        self.save_game();
    }

    /// New game with the same settings. A game in progress needs a second ask.
    fn ask_new(&mut self) {
        let busy = self.board.status == Status::Playing && self.board.revealed > 0;
        if busy && get_time() > self.confirm_new {
            self.say(if self.touch {
                "Tap New again to discard this game."
            } else {
                "Press N again to discard this game."
            });
            self.confirm_new = get_time() + 4.0;
        } else if self.set.prog {
            self.play_level(is_flat(self.set.dims));
        } else {
            self.pick(self.set.dims, self.set.mines);
        }
    }

    fn restart(&mut self) {
        if !self.board.placed {
            return;
        }
        self.board.restart();
        // Start from the same opening, so the first click stays safe.
        if let Some(f) = self.first {
            self.board.reveal(f, &mut vec![]);
        }
        self.anim.fill(0.0);
        self.undo.clear();
        self.assisted = true;
        self.elapsed = 0.0;
        self.new_best = false;
        self.hint = None;
        self.say("Board restarted. A restarted game sets no best time.");
        self.save_game();
    }

    /// Switches the Christmas theme on or off.
    /// A choice that matches the season is not kept, so the theme goes on following the calendar.
    fn set_xmas(&mut self, on: bool) {
        self.set.xmas = Some(on).filter(|&on| on != theme::december());
        theme::set_xmas(on);
    }

    fn say(&mut self, m: &str) {
        self.msg = m.to_string();
        self.msg_until = get_time() + 5.0;
    }

    fn push_undo(&mut self) {
        if self.undo.len() >= 200 {
            self.undo.remove(0);
        }
        self.undo.push(self.board.snapshot());
    }

    fn after_move(&mut self, out: &[(u32, u16)]) {
        self.hint = None;
        if self.set.anim && out.len() > 1 {
            let now = get_time() as f32;
            for &(c, d) in out {
                self.anim[c as usize] = now + d.min(40) as f32 * 0.018;
                self.anim_until = self.anim_until.max(self.anim[c as usize] + 0.12);
            }
        }
        if self.board.status == Status::Won && !self.assisted {
            let key = best_key(self.set.dims, self.set.mines, self.fair == Some(true));
            let t = self.elapsed as f32;
            if self.set.best.get(&key).map_or(true, |&b| t < b) {
                self.set.best.insert(key, t);
                self.set.save();
                self.new_best = true;
            }
        }
        if self.set.prog && !self.scored && self.board.over() {
            // A win adds a mine to the next board and a hit mine takes one away. A board counts once,
            // so a win after an undone mine leaves the level where the mine put it.
            self.scored = true;
            let flat = is_flat(self.set.dims);
            let level = &mut self.set.level[flat as usize];
            if self.board.status == Status::Lost {
                *level = level.saturating_sub(1);
            } else if level_board(flat, *level + 1) != level_board(flat, *level) {
                *level += 1;
            }
            self.set.save();
        }
        if let (Some(e), false) = (self.board.exploded, self.auto_fit) {
            self.ensure_visible(e);
        }
        self.save_game();
    }

    /// Left click: open a hidden cell, or open or flag around a number when its count allows.
    fn act_reveal(&mut self, i: usize) {
        if self.board.over() || self.gen.is_some() {
            return;
        }
        if !self.board.placed {
            if self.board.state[i] != HIDDEN {
                return;
            }
            let (tx, rx) = mpsc::channel();
            let grid = self.board.grid.clone();
            let (mines, fair) = (self.board.mines, self.set.fair);
            // The time of day in nanoseconds. A browser's clock steps a millisecond at a time.
            self.seed = (miniquad::date::now() * 1e9) as u64;
            let seed = self.seed;
            plat::spawn(move || {
                let _ = tx.send(generate(&grid, mines, i, seed, fair, Duration::from_millis(1200)));
            });
            self.gen = Some((rx, i));
            return;
        }
        // A number that cannot open anything flags its hidden cells, if all must be mines.
        if self.board.state[i] == REVEALED && !self.board.can_chord(i) && self.board.can_flag_chord(i) {
            self.act_flag(i);
            return;
        }
        self.push_undo();
        self.board.cascade = self.set.cascade;
        let mut out = vec![];
        let was_open = self.board.state[i] == REVEALED;
        let changed = if was_open {
            self.board.chord(i, &mut out)
        } else {
            self.board.reveal(i, &mut out)
        };
        if changed {
            // A mine the click did not touch: the cascade ran into it past a wrong flag.
            let direct = |e: usize| if was_open { self.board.grid.nbrs(i).contains(&(e as u32)) } else { e == i };
            if self.board.exploded.is_some_and(|e| !direct(e)) {
                self.say("A wrong flag set off a mine.");
            }
            self.after_move(&out);
        } else {
            self.undo.pop();
        }
    }

    /// Right click: flag a hidden cell, or flag around a number when all hidden cells must be mines.
    fn act_flag(&mut self, i: usize) {
        if self.board.over() || self.gen.is_some() {
            return;
        }
        self.push_undo();
        let changed = if self.board.state[i] == REVEALED {
            self.board.flag_chord(i)
        } else {
            self.board.toggle_flag(i)
        };
        if changed {
            self.hint = None;
            self.save_game();
        } else {
            self.undo.pop();
        }
    }

    fn poll_gen(&mut self) {
        let Some((rx, first)) = &self.gen else { return };
        let first = *first;
        match rx.try_recv() {
            Ok(g) => {
                self.gen = None;
                self.fair = Some(g.fair);
                // Taken before the mines go down, so undo gives back a fresh first click.
                self.push_undo();
                self.board.place(g.mine);
                self.first = Some(first);
                // A flag set before the first click is a guess. The first click must stay safe.
                self.board.cascade = false;
                let mut out = vec![];
                self.board.reveal(first, &mut out);
                self.after_move(&out);
                if self.set.fair && !g.fair {
                    self.say("No no-guess board found. This board may need a guess.");
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => self.gen = None,
            Err(_) => {}
        }
    }

    fn undo(&mut self) {
        if self.gen.is_some() {
            return;
        }
        match self.undo.pop() {
            Some(s) => {
                let was_lost = self.board.status == Status::Lost;
                self.board.restore(s);
                self.anim.fill(0.0);
                self.hint = None;
                self.new_best = false;
                if !self.board.placed {
                    // Back before the first click: the next click builds a new board.
                    self.fair = None;
                    self.first = None;
                    self.elapsed = 0.0;
                    self.assisted = false;
                } else if was_lost {
                    self.assisted = true;
                    self.say("Mine undone. This game sets no best time.");
                }
                self.save_game();
            }
            None => self.say("Nothing to undo."),
        }
    }

    fn hint(&mut self) {
        if self.board.over() {
            return;
        }
        if !self.board.placed || self.board.revealed == 0 {
            self.say("Open any cell to start. The first cell is always safe.");
            return;
        }
        let d = deduce(&self.board);
        let b = &self.board;
        let g = b.grid.clone();
        let from = self.focus.map(|f| g.coords(f));
        let near = |list: &mut dyn Iterator<Item = u32>| -> Option<usize> {
            list.min_by_key(|&i| match from {
                Some(f) => {
                    let c = g.coords(i as usize);
                    (0..4).map(|k| c[k].abs_diff(f[k])).max().unwrap()
                }
                None => 0,
            })
            .map(|i| i as usize)
        };
        // A number that settles a cell alone, given the flags already set (and only if those are right).
        let flags_ok = |c: usize| g.nbrs(c).iter().all(|&j| b.state[j as usize] != FLAGGED || b.mine[j as usize]);
        let proof = |i: usize, mine: bool| {
            g.nbrs(i).iter().map(|&c| c as usize).find(|&c| {
                let need = if mine { b.flag_adj[c] as usize + b.hid_adj[c] as usize } else { b.flag_adj[c] as usize };
                b.state[c] == REVEALED && b.count[c] > 0 && b.count[c] as usize == need && flags_ok(c)
            })
        };
        let hidden = |i: &u32| b.state[*i as usize] == HIDDEN;
        let pick = if let Some(i) = near(&mut d.safe.iter().copied().filter(|&i| b.state[i as usize] == FLAGGED)) {
            Some((i, HintKind::WrongFlag, None, "Hint: wrong flag. This cell is safe."))
        } else if let Some(i) = near(&mut d.safe.iter().copied().filter(|&i| proof(i as usize, false).is_some())) {
            let m = "Hint: safe cell. The outlined number has all its mines flagged.";
            Some((i, HintKind::Safe, proof(i, false), m))
        } else if let Some(i) = near(&mut d.mines.iter().copied().filter(hidden).filter(|&i| proof(i as usize, true).is_some())) {
            let m = "Hint: mine. Every hidden neighbour of the outlined number is a mine.";
            Some((i, HintKind::Mine, proof(i, true), m))
        } else if let Some(i) = near(&mut d.safe.iter().copied()) {
            Some((i, HintKind::Safe, None, "Hint: safe cell. The proof combines several numbers."))
        } else if let Some(i) = near(&mut d.mines.iter().copied().filter(hidden)) {
            Some((i, HintKind::Mine, None, "Hint: mine. The proof combines several numbers."))
        } else {
            d.guess.map(|i| (i as usize, HintKind::Guess, None, "No certain move. This cell is the best guess."))
        };
        match pick {
            Some((i, kind, why, m)) => {
                self.hint = Some((i, kind, why));
                self.hint_at = get_time() as f32;
                self.assisted = true;
                self.say(m);
                self.ensure_visible(i);
                if self.touch && self.zoom < MIN_TAP * self.s {
                    // Too small to see on a phone: zoom in on the hinted cell.
                    let at = self.cell_pos(i) + Vec2::splat(self.zoom / 2.0);
                    let anchor = (at - self.off) / self.zoom;
                    let mid = vec2((self.left() + self.right()) / 2.0, (self.top_h() + screen_height() - self.bot_h()) / 2.0);
                    self.glide = Some(Glide { at: mid, anchor, from: self.zoom, to: self.snap(TAP_ZOOM * self.s), t0: get_time() });
                    self.auto_fit = false;
                }
                self.save_game();
            }
            None => self.say("No hint found."),
        }
    }

    // ---------- view ----------

    /// A phone held upright: too narrow for every button in one row.
    fn narrow(&self) -> bool {
        self.touch && screen_height() > screen_width() && screen_width() - self.inset[0] - self.inset[2] < 600.0 * self.s
    }

    /// A phone on its side: too low for a bar above the board and one below. A rail at one side
    /// holds the counters and the buttons, and the board gets nearly the full height.
    fn side(&self) -> bool {
        let [il, it, ir, ib] = self.inset;
        let (w, h) = (screen_width() - il - ir, screen_height() - it - ib);
        self.touch && w > h && h < 480.0 * self.s && w >= 560.0 * self.s
    }

    /// The left edge of the room the board has: the rail, or what the system covers.
    fn left(&self) -> f32 {
        self.inset[0] + if self.side() && self.set.rail_left { RAIL_W * self.s } else { 0.0 }
    }

    /// The right edge of that room.
    fn right(&self) -> f32 {
        screen_width() - self.inset[2] - if self.side() && !self.set.rail_left { RAIL_W * self.s } else { 0.0 }
    }

    /// The span across the screen that the rail does not cover: all of it when there is no rail.
    fn off_rail(&self) -> (f32, f32) {
        match (self.side(), self.set.rail_left) {
            (false, _) => (f32::MIN, f32::MAX),
            (true, true) => (self.left(), f32::MAX),
            (true, false) => (f32::MIN, self.right()),
        }
    }

    fn top_h(&self) -> f32 {
        if self.side() {
            self.inset[1]
        } else if self.touch {
            self.inset[1] + 52.0 * self.s
        } else {
            46.0 * self.s
        }
    }
    fn bot_h(&self) -> f32 {
        if self.side() {
            // The system's bar at the bottom edge, or as much as a line of text needs.
            self.inset[3].max(24.0 * self.s)
        } else if self.narrow() {
            // Two lines of text over a row of buttons.
            self.inset[3] + 96.0 * self.s
        } else if self.touch {
            self.inset[3] + 30.0 * self.s
        } else {
            28.0 * self.s
        }
    }

    /// Heights of the lights under the top bar and of the snow on the bottom bar. Zero with no Christmas theme.
    fn decor_h(&self) -> (f32, f32) {
        if theme::xmas() {
            (xmas::LIGHTS_H * self.s, xmas::DRIFT_H * self.s)
        } else {
            (0.0, 0.0)
        }
    }

    fn flat(&self) -> bool {
        is_flat(self.board.grid.dims)
    }

    /// A 2D board that lies on its side: x runs down the screen and y across.
    fn turned(&self) -> bool {
        self.flip && self.flat()
    }

    /// Swaps x and y if the board is turned. This maps cells to the screen and back.
    fn turn(&self, mut c: [usize; 4]) -> [usize; 4] {
        if self.turned() {
            c.swap(0, 1);
        }
        c
    }

    fn world(&self) -> Vec2 {
        let [x, y, mut z, mut w] = self.turn(self.board.grid.dims).map(|d| d as f32);
        if self.flip {
            (z, w) = (w, z);
        }
        vec2(z * x + (z - 1.0) * GAP, w * y + (w - 1.0) * GAP)
    }

    /// Left and top margins of the board at full view, and the room left for it.
    fn area(&self) -> (f32, f32, f32, f32) {
        let s = self.s;
        let (mut lm, mut tm, mut m) = (40.0 * s, 26.0 * s, 14.0 * s);
        if self.touch {
            // A label with two digits is wider.
            let d = self.board.grid.dims;
            let wide = if d[2].max(d[3]) >= 10 { 8.0 * s } else { 0.0 };
            (lm, tm, m) = (28.0 * s + wide + self.left(), 23.0 * s, 8.0 * s);
        }
        if self.flat() {
            // One slice needs no labels, so no room for them.
            (lm, tm) = (m + self.left(), m);
        }
        let (lights, drift) = self.decor_h();
        let (tm, m_low) = (tm + lights, m + drift);
        let aw = self.right() - lm - m;
        let ah = screen_height() - self.top_h() - self.bot_h() - tm - m_low;
        (lm, tm, aw, ah)
    }

    /// On an upright phone a board with more z than w fits better with z down the screen,
    /// and a wide 2D board fits better on its side.
    fn pick_flip(&mut self) {
        let [x, y, z, w] = self.board.grid.dims.map(|d| d as f32);
        let (_, _, aw, ah) = self.area();
        let fit = |a: f32, b: f32| (aw / (a * x + (a - 1.0) * GAP)).min(ah / (b * y + (b - 1.0) * GAP));
        let (as_is, other) = if self.flat() {
            ((aw / x).min(ah / y), (aw / y).min(ah / x))
        } else {
            (fit(z, w), fit(w, z))
        };
        let want = self.touch && other > as_is * 1.15;
        if want != self.flip {
            self.flip = want;
            self.auto_fit = true;
        }
    }

    fn snap(&self, z: f32) -> f32 {
        let d = screen_dpi_scale().max(1.0);
        ((z * d).floor() / d).max(1.0 / d)
    }

    fn fit(&mut self) {
        let s = self.s;
        let (lm, tm, aw, ah) = self.area();
        let wd = self.world();
        self.zoom = self.snap((aw / wd.x).min(ah / wd.y).min(110.0 * s).max(1.0));
        self.off = vec2(
            lm + (aw - wd.x * self.zoom) / 2.0,
            self.top_h() + tm + (ah - wd.y * self.zoom) / 2.0,
        )
        .round();
        self.auto_fit = true;
    }

    fn zoom_at(&mut self, p: Vec2, f: f32) {
        let d = screen_dpi_scale().max(1.0);
        let (lo, hi) = (self.zoom.min(3.0), self.snap(MAX_ZOOM * self.s));
        let mut new = self.snap((self.zoom * f).clamp(lo, hi));
        if new == self.zoom && f > 1.0 && new < hi {
            new = (new + 1.0 / d).min(hi);
        }
        if new == self.zoom {
            return;
        }
        self.off = (p - (p - self.off) * (new / self.zoom)).round();
        self.zoom = new;
        self.auto_fit = false;
    }

    fn clamp_view(&mut self) {
        let wd = self.world() * self.zoom;
        let keep = 60.0 * self.s;
        self.off.x = self.off.x.min(self.right() - keep).max(self.left() + keep - wd.x);
        self.off.y = self.off.y.min(screen_height() - self.bot_h() - keep).max(self.top_h() + keep - wd.y);
    }

    fn cell_pos(&self, i: usize) -> Vec2 {
        let d = self.turn(self.board.grid.dims);
        let c = self.turn(self.board.grid.coords(i));
        let (col, row) = if self.flip { (c[3], c[2]) } else { (c[2], c[3]) };
        self.off
            + vec2(
                col as f32 * (d[0] as f32 + GAP) + c[0] as f32,
                row as f32 * (d[1] as f32 + GAP) + c[1] as f32,
            ) * self.zoom
    }

    fn cell_at(&self, p: Vec2) -> Option<usize> {
        let d = self.turn(self.board.grid.dims);
        let u = (p - self.off) / self.zoom;
        if u.x < 0.0 || u.y < 0.0 {
            return None;
        }
        let (sx, sy) = (d[0] as f32 + GAP, d[1] as f32 + GAP);
        let (z, w) = ((u.x / sx).floor(), (u.y / sy).floor());
        let (x, y) = ((u.x - z * sx).floor() as usize, (u.y - w * sy).floor() as usize);
        let (z, w) = if self.flip { (w as usize, z as usize) } else { (z as usize, w as usize) };
        (x < d[0] && y < d[1] && z < d[2] && w < d[3]).then(|| self.board.grid.index(self.turn([x, y, z, w])))
    }

    fn ensure_visible(&mut self, i: usize) {
        if self.auto_fit {
            // The whole board is in view.
            return;
        }
        let p = self.cell_pos(i);
        let m = self.zoom * 0.5;
        let (l, r) = (self.left() + m, self.right() - m - self.zoom);
        let (t, b) = (self.top_h() + m, screen_height() - self.bot_h() - m - self.zoom);
        let mut d = Vec2::ZERO;
        if p.x < l {
            d.x = l - p.x;
        } else if p.x > r {
            d.x = r - p.x;
        }
        if p.y < t {
            d.y = t - p.y;
        } else if p.y > b {
            d.y = b - p.y;
        }
        if d != Vec2::ZERO {
            self.off += d.round();
            self.auto_fit = false;
        }
    }

    // ---------- input ----------

    fn key_rep(&mut self, k: KeyCode) -> bool {
        let now = get_time();
        if is_key_pressed(k) {
            self.repeat.insert(k, now + 0.28);
            return true;
        }
        if is_key_down(k) {
            if let Some(t) = self.repeat.get_mut(&k) {
                if now >= *t {
                    *t = now + 0.045;
                    return true;
                }
            }
        }
        false
    }

    fn move_focus(&mut self, axis: usize, dir: isize) {
        let g = self.board.grid.clone();
        let mut c = match self.focus {
            Some(f) => g.coords(f),
            None => {
                self.mouse_focus = false;
                self.focus = Some(g.index(g.dims.map(|d| d / 2)));
                self.ensure_visible(self.focus.unwrap());
                return;
            }
        };
        let v = c[axis] as isize + dir;
        if v >= 0 && (v as usize) < g.dims[axis] {
            c[axis] = v as usize;
            self.mouse_focus = false;
            self.focus = Some(g.index(c));
            self.ensure_visible(g.index(c));
        }
    }

    /// Reads the mouse or the fingers into `tap` and `hover`, and runs the touch gestures.
    fn pointers(&mut self) {
        self.tap = None;
        let m = Vec2::from(mouse_position());
        if !self.touch {
            self.hover = Some(m);
            if is_mouse_button_pressed(MouseButton::Left) {
                self.tap = Some(m);
            }
            return;
        }
        // macroquad ends every touch when the app leaves the screen. That must not count as a tap.
        let here = plat::foreground();
        if !here || self.away {
            self.away = !here;
            self.finger = None;
            self.pinch = None;
            self.fingers.clear();
            plat::take_touches();
            return;
        }
        let (mut down, mut ended) = (vec![], vec![]);
        if !self.script.is_empty() || !self.script_down.is_empty() {
            let now = self.script_t0.map_or(-1.0, |t| get_time() - t);
            while self.script.first().map_or(false, |e| e.0 <= now) {
                let (_, kind, id, pos) = self.script.remove(0);
                self.script_down.retain(|d| d.0 != id);
                if kind == 'u' {
                    ended.push((id, pos));
                } else {
                    self.script_down.push((id, pos));
                }
            }
            down = self.script_down.clone();
        } else if plat::ANDROID {
            for (kind, id, x, y) in plat::take_touches() {
                let pos = vec2(x, y);
                self.fingers.retain(|f| f.0 != id && kind != 3);
                match kind {
                    0 | 1 => self.fingers.push((id, pos)),
                    2 => ended.push((id, pos)),
                    // The system took the fingers away. That is no tap.
                    _ => {}
                }
            }
            down = self.fingers.clone();
        } else {
            // macroquad scales the mouse to the window's own units, but not the fingers.
            let dpi = screen_dpi_scale();
            for t in touches() {
                match t.phase {
                    TouchPhase::Ended => ended.push((t.id, t.position / dpi)),
                    TouchPhase::Cancelled => {}
                    _ => down.push((t.id, t.position / dpi)),
                }
            }
            // On a desktop the left mouse button stands in for one finger.
            if !plat::ANDROID && down.is_empty() && ended.is_empty() {
                if is_mouse_button_down(MouseButton::Left) {
                    down.push((0, m));
                } else if is_mouse_button_released(MouseButton::Left) {
                    ended.push((0, m));
                }
            }
        }
        down.sort_by_key(|d| d.0);
        self.gestures(&down, &ended);
        self.hover = self.finger.as_ref().filter(|f| !f.drag && !f.board).map(|f| f.pos);
    }

    /// What a held finger does to a cell, if anything.
    fn hold_kind(&self, c: usize) -> Option<Hold> {
        let b = &self.board;
        if self.zoom < MIN_TAP * self.s || self.gen.is_some() {
            return None;
        }
        match b.state[c] {
            HIDDEN if !b.over() => Some(Hold::Open),
            REVEALED if b.count[c] > 0 => Some(Hold::Pin),
            _ => None,
        }
    }

    /// A tap on the board. It flags a hidden cell, works a number, and lights what an open cell touches.
    fn board_tap(&mut self, cell: Option<usize>, at: Vec2) {
        if self.zoom < MIN_TAP * self.s {
            // Too small to hit the right cell: zoom in on the spot.
            self.glide = Some(Glide {
                at,
                anchor: (at - self.off) / self.zoom,
                from: self.zoom,
                to: self.snap(TAP_ZOOM * self.s),
                t0: get_time(),
            });
            self.auto_fit = false;
            return;
        }
        let Some(c) = cell else {
            self.focus = None;
            return;
        };
        let before = (self.board.revealed, self.board.flags, self.gen.is_some());
        match self.board.state[c] {
            REVEALED => {
                if self.board.count[c] > 0 {
                    self.act_reveal(c);
                }
                let acted = before != (self.board.revealed, self.board.flags, self.gen.is_some());
                // A second tap that does nothing puts the light out.
                self.focus = if self.focus == Some(c) && !acted { None } else { Some(c) };
            }
            // Nothing to flag yet, so the first tap opens.
            _ if !self.board.placed => self.act_reveal(c),
            _ => self.act_flag(c),
        }
    }

    /// One finger taps, holds or drags. Two fingers zoom and move the board.
    fn gestures(&mut self, down: &[(u64, Vec2)], ended: &[(u64, Vec2)]) {
        let now = get_time();
        let s = self.s;
        let game = self.screen == Screen::Game;
        let (top, bot, (x0, x1)) = (self.top_h(), screen_height() - self.bot_h(), self.off_rail());
        let on_board = |p: Vec2| game && p.y > top && p.y < bot && p.x > x0 && p.x < x1;
        if down.len() >= 2 {
            let ((ia, a), (ib, b)) = (down[0], down[1]);
            let (mid, dist) = ((a + b) / 2.0, (a - b).length().max(1.0));
            self.finger = None;
            self.fling = Vec2::ZERO;
            self.glide = None;
            match &self.pinch {
                Some(p) if p.ids == (ia, ib) => {
                    if p.dist > 0.0 {
                        let hi = self.snap(MAX_ZOOM * s);
                        // No smaller than the whole board in view.
                        let (_, _, aw, ah) = self.area();
                        let wd = self.world();
                        let lo = self.snap((aw / wd.x).min(ah / wd.y).max(1.0)).min(p.zoom).min(hi);
                        let z = self.snap((p.zoom * dist / p.dist).clamp(lo, hi));
                        self.off = (mid - p.anchor * z).round();
                        self.zoom = z;
                        self.auto_fit = false;
                    }
                }
                _ => {
                    // A distance of zero marks a pinch that began off the board and does nothing.
                    let dist = if on_board(a) && on_board(b) { dist } else { 0.0 };
                    self.pinch = Some(Pinch { ids: (ia, ib), zoom: self.zoom, dist, anchor: (mid - self.off) / self.zoom });
                }
            }
            return;
        }
        if let Some(p) = self.pinch.take() {
            // The finger left on the screen goes on moving the board.
            if let Some(&(id, pos)) = down.first() {
                self.vel = Vec2::ZERO;
                self.finger = Some(Touch { id, start: pos, pos, t0: now, moved_at: now, cell: None, board: p.dist > 0.0, drag: true, fired: true });
            }
            return;
        }
        let Some(mut f) = self.finger.take() else {
            if let Some(&(id, pos)) = down.first() {
                let board = on_board(pos);
                self.fling = Vec2::ZERO;
                self.vel = Vec2::ZERO;
                self.glide = None;
                let cell = if board { self.cell_at(pos) } else { None };
                self.finger = Some(Touch { id, start: pos, pos, t0: now, moved_at: now, cell, board, drag: false, fired: false });
            } else if let Some(&(_, pos)) = ended.first() {
                // Down and up between two frames.
                self.tap = Some(pos);
                if on_board(pos) {
                    self.board_tap(self.cell_at(pos), pos);
                }
            }
            return;
        };
        let Some(&(_, pos)) = down.iter().find(|d| d.0 == f.id) else {
            // The finger is gone. With no "ended" the system took the touch away, and nothing happens.
            if ended.iter().any(|e| e.0 == f.id) {
                if f.drag {
                    if now - f.moved_at < 0.1 && self.vel.length() > 200.0 * s {
                        if f.board {
                            self.fling = self.vel;
                        } else if !game {
                            self.fling = vec2(0.0, self.vel.y);
                        }
                    }
                } else if !f.fired {
                    self.tap = Some(f.start);
                    // A finger that rested past the hold time with nothing to open is no tap,
                    // but it still zooms a small board.
                    let quick = now - f.t0 < self.set.hold as f64 || self.zoom < MIN_TAP * s;
                    if f.board && game && quick {
                        self.board_tap(f.cell, f.start);
                    }
                }
            }
            return;
        };
        let d = pos - f.pos;
        // Big cells give a held finger more room to shake.
        let slop = if f.board { (12.0 * s).max((0.3 * self.zoom).min(22.0 * s)) } else { 10.0 * s };
        if !f.drag && !f.fired && (pos - f.start).length() > slop {
            f.drag = true;
        }
        if f.drag {
            if f.board {
                self.off += d;
                self.auto_fit = false;
            } else if !game {
                self.scroll -= d.y;
            }
            let dt = (now - self.last_frame) as f32;
            if d != Vec2::ZERO && dt > 0.0 {
                self.vel = self.vel.lerp(d / dt.max(0.004), 0.6);
                f.moved_at = now;
            }
        } else if !f.fired && f.board && game && now - f.t0 >= self.set.hold as f64 && now - f.t0 < self.set.hold as f64 + 0.25 {
            // With nothing to do the finger stays live, so it can still drag.
            if let Some((c, kind)) = f.cell.and_then(|c| self.hold_kind(c).map(|k| (c, k))) {
                f.fired = true;
                if kind == Hold::Open {
                    self.act_reveal(c);
                } else {
                    self.act_pin(c);
                    self.focus = Some(c);
                }
                plat::haptic();
            }
        }
        f.pos = pos;
        self.finger = Some(f);
    }

    fn input(&mut self) {
        let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
        // A browser has its own F11, and the game fills the page.
        if is_key_pressed(KeyCode::F11) && !plat::ANDROID && !plat::WEB {
            // Not tracked across frames by macroquad, so keep our own flag in `repeat`.
            let on = self.repeat.remove(&KeyCode::F11).is_none();
            if on {
                self.repeat.insert(KeyCode::F11, 0.0);
            }
            set_fullscreen(on);
        }
        if is_key_pressed(KeyCode::F3) {
            self.show_perf = !self.show_perf;
        }
        if ctrl && is_key_pressed(KeyCode::Q) {
            self.quit = true;
        }
        if ctrl && (is_key_pressed(KeyCode::Equal) || is_key_pressed(KeyCode::Minus)) {
            let up = is_key_pressed(KeyCode::Equal);
            self.set.scale = (self.set.scale + if up { 0.1 } else { -0.1 }).clamp(0.5, 3.0);
            self.set.save();
            return;
        }
        // Back on a phone works as Esc does.
        if is_key_pressed(KeyCode::Escape) || is_key_pressed(KeyCode::Back) {
            self.screen = if self.screen == Screen::Game { Screen::Menu } else { Screen::Game };
            self.press = None;
            return;
        }
        if is_key_pressed(KeyCode::F1) || is_key_pressed(KeyCode::Slash) {
            self.screen = if self.screen == Screen::Help { Screen::Game } else { Screen::Help };
            self.press = None;
            return;
        }
        if is_key_pressed(KeyCode::N) || is_key_pressed(KeyCode::F2) {
            self.ask_new();
            return;
        }
        if self.screen == Screen::Menu {
            for ((k, _), p) in PRESET_KEYS.iter().zip(PRESETS.iter()) {
                if is_key_pressed(*k) {
                    self.pick(p.dims, p.mines);
                }
            }
            for (flat, (k, _)) in LEVEL_KEYS.iter().enumerate() {
                if is_key_pressed(*k) {
                    self.play_level(flat == 1);
                }
            }
        }
        if self.screen != Screen::Game {
            // The wheel scrolls a panel too tall for the window.
            let wheel = mouse_wheel().1;
            if wheel != 0.0 {
                self.scroll -= wheel.signum() * 60.0 * self.s;
            }
            return;
        }

        if is_key_pressed(KeyCode::H) {
            self.hint();
        }
        if is_key_pressed(KeyCode::U) || (ctrl && is_key_pressed(KeyCode::Z)) {
            self.undo();
        } else if is_key_pressed(KeyCode::Z) || is_key_pressed(KeyCode::Home) {
            self.fit();
        }
        if is_key_pressed(KeyCode::R) {
            self.restart();
        }
        if is_key_pressed(KeyCode::C) {
            self.set.delta = !self.set.delta;
            self.set.save();
            self.say(if self.set.delta {
                "Numbers show mines left to flag."
            } else {
                "Numbers show all adjacent mines."
            });
        }
        let centre = vec2(screen_width() / 2.0, screen_height() / 2.0);
        if is_key_pressed(KeyCode::Equal) || is_key_pressed(KeyCode::KpAdd) {
            self.zoom_at(centre, 1.2);
        }
        if is_key_pressed(KeyCode::Minus) || is_key_pressed(KeyCode::KpSubtract) {
            self.zoom_at(centre, 1.0 / 1.2);
        }
        for (k, axis, dir) in [
            (KeyCode::Left, 0, -1),
            (KeyCode::Right, 0, 1),
            (KeyCode::Up, 1, -1),
            (KeyCode::Down, 1, 1),
            (KeyCode::A, 2, -1),
            (KeyCode::D, 2, 1),
            (KeyCode::W, 3, -1),
            (KeyCode::S, 3, 1),
        ] {
            if self.key_rep(k) {
                // On a turned board the keys still follow the screen.
                let axis = match (self.flat(), self.flip) {
                    // A 2D board has no z or w, so W A S D do what the arrows do.
                    (true, turned) => axis % 2 ^ turned as usize,
                    (false, true) if axis >= 2 => 5 - axis,
                    _ => axis,
                };
                self.move_focus(axis, dir);
            }
        }
        if let Some(f) = self.focus {
            if is_key_pressed(KeyCode::Space) || is_key_pressed(KeyCode::Enter) {
                self.act_reveal(f);
            }
            if is_key_pressed(KeyCode::F) {
                self.act_flag(f);
            }
            if is_key_pressed(KeyCode::P) {
                self.act_pin(f);
            }
        }

        // Mouse on the board.
        let m = Vec2::from(mouse_position());
        let (x0, x1) = self.off_rail();
        let on_board = m.y > self.top_h() && m.y < screen_height() - self.bot_h() && m.x > x0 && m.x < x1;
        let wheel = mouse_wheel().1;
        if wheel != 0.0 && on_board {
            self.zoom_at(m, if wheel > 0.0 { 1.2 } else { 1.0 / 1.2 });
        }
        if self.touch {
            // Fingers are read in `gestures`.
            return;
        }
        if m != self.last_mouse {
            self.mouse_focus = true;
        }
        // Worked out afresh each frame: the board can move under a still pointer.
        if self.mouse_focus && self.press.as_ref().map_or(true, |p| !p.drag) {
            self.focus = if on_board { self.cell_at(m) } else { None };
        }
        // A flag goes down on the press, so a fast hand never loses one to a drag.
        if is_mouse_button_pressed(MouseButton::Right) && on_board {
            if let Some(c) = self.cell_at(m) {
                self.act_flag(c);
            }
        }
        for b in [MouseButton::Left, MouseButton::Middle] {
            if is_mouse_button_pressed(b) && on_board && self.press.is_none() {
                self.press = Some(Press { pos: m, cell: self.cell_at(m), button: b, drag: false });
            }
        }
        let slack = (6.0 * self.s).max(0.6 * self.zoom);
        if let Some(p) = &mut self.press {
            if !p.drag && (m - p.pos).length() > slack {
                p.drag = true;
                self.off += self.last_mouse - p.pos;
            }
            if p.drag {
                self.off += m - self.last_mouse;
                self.auto_fit = false;
            }
            if is_mouse_button_released(p.button) {
                let p = self.press.take().unwrap();
                if let (false, Some(c)) = (p.drag, p.cell.filter(|&c| on_board && self.cell_at(m) == Some(c))) {
                    match p.button {
                        MouseButton::Left => self.act_reveal(c),
                        _ => self.act_pin(c),
                    }
                }
            } else if !is_mouse_button_down(p.button) {
                self.press = None;
            }
        }
    }

    // ---------- drawing ----------

    fn text(&self, t: &str, x: f32, y: f32, size: f32, c: Color) {
        draw_text_ex(
            t,
            x.round(),
            y.round(),
            TextParams { font: Some(&self.font), font_size: size.round().max(1.0) as u16, color: c, ..Default::default() },
        );
    }

    fn tw(&self, t: &str, size: f32) -> f32 {
        measure_text(t, Some(&self.font), size.round().max(1.0) as u16, 1.0).width
    }

    /// Text centred on a point.
    fn ctext(&self, t: &str, cx: f32, cy: f32, size: f32, c: Color) {
        self.text(t, cx - self.tw(t, size) / 2.0, cy + size * 0.36, size, c);
    }

    /// True if a click or a tap landed in the box this frame.
    fn tapped(&self, r: Rect) -> bool {
        self.tap.map_or(false, |p| r.contains(p) && self.clip.map_or(true, |c| c.contains(p)))
    }

    /// Breaks text into lines no wider than `width`.
    fn wrap(&self, t: &str, size: f32, width: f32) -> Vec<String> {
        let (mut out, mut line) = (vec![], String::new());
        for word in t.split(' ').filter(|w| !w.is_empty()) {
            let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && self.tw(&longer, size) > width {
                out.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = longer;
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
        out
    }

    fn button(&self, r: Rect, label: &str, on: bool) -> bool {
        let hot = self.hover.map_or(false, |p| r.contains(p) && self.clip.map_or(true, |c| c.contains(p)));
        let bg = if on {
            pal().on
        } else if hot {
            pal().btn_hot
        } else {
            pal().btn
        };
        draw_rectangle(r.x.round(), r.y.round(), r.w.round(), r.h.round(), bg);
        self.ctext(label, r.x + r.w / 2.0, r.y + r.h / 2.0, 15.0 * self.s, pal().text);
        self.tapped(r)
    }

    /// A button in a colour of its own, so the player can tell the bar's buttons apart at a glance.
    fn tint_button(&self, r: Rect, label: &str, tint: Color, on: bool) -> bool {
        let hot = self.hover.map_or(false, |p| r.contains(p) && self.clip.map_or(true, |c| c.contains(p)));
        let (x, y, w, h) = (r.x.round(), r.y.round(), r.w.round(), r.h.round());
        let (bg, ink) = if on {
            (tint, pal().bg)
        } else {
            (mix(pal().btn, tint, if hot { 0.38 } else { 0.2 }), mix(tint, pal().text, 0.45))
        };
        draw_rectangle(x, y, w, h, bg);
        let bar = (3.0 * self.s).round().max(1.0);
        draw_rectangle(x, y + h - bar, w, bar, tint);
        self.ctext(label, r.x + r.w / 2.0, r.y + r.h / 2.0, 15.0 * self.s, ink);
        if theme::xmas() {
            self.decor.cap(x - self.s, x + w + self.s, y + 0.5, 3.4 * self.s, self.s, x as u32 + 7);
        }
        self.tapped(r)
    }

    fn draw_flag(&self, x: f32, y: f32, z: f32, c: Color) {
        let px = x + z * 0.40;
        draw_rectangle(px, y + z * 0.22, (z * 0.07).max(1.0), z * 0.58, pal().text);
        draw_triangle(
            vec2(px, y + z * 0.20),
            vec2(px, y + z * 0.54),
            vec2(x + z * 0.76, y + z * 0.37),
            c,
        );
    }

    /// A Christmas tree with a star on top. In the Christmas theme the flags of a won game turn into these.
    fn draw_tree(&self, x: f32, y: f32, z: f32) {
        let cx = x + z / 2.0;
        let (leaf, trunk) = (rgb(0x8fd3a8), rgb(0x8a6a4f));
        draw_rectangle(cx - z * 0.05, y + z * 0.74, z * 0.1, z * 0.12, trunk);
        // Three tiers, the widest at the foot.
        for (top, low, half) in [(0.44, 0.76, 0.30), (0.30, 0.58, 0.23), (0.17, 0.42, 0.16)] {
            draw_triangle(vec2(cx, y + z * top), vec2(cx - z * half, y + z * low), vec2(cx + z * half, y + z * low), leaf);
        }
        draw_circle(cx, y + z * 0.17, (z * 0.07).max(1.0), pal().gold);
    }

    fn draw_mine(&self, x: f32, y: f32, z: f32) {
        let (cx, cy) = (x + z / 2.0, y + z / 2.0);
        if theme::xmas() {
            // A bauble: a ball that hangs from a gold cap and ring.
            let (cy, r) = (cy + z * 0.07, z * 0.27);
            draw_circle_lines(cx, cy - r - z * 0.13, z * 0.055, (z * 0.04).max(1.0), pal().gold);
            draw_rectangle(cx - z * 0.09, cy - r - z * 0.08, z * 0.18, z * 0.13, pal().gold);
            draw_circle(cx, cy, r, pal().mine);
            draw_circle(cx - z * 0.09, cy - z * 0.09, z * 0.06, pal().glint);
            return;
        }
        let c = pal().mine;
        draw_circle(cx, cy, z * 0.24, c);
        let (a, b, t) = (z * 0.34, z * 0.24, (z * 0.08).max(1.0));
        draw_line(cx - a, cy, cx + a, cy, t, c);
        draw_line(cx, cy - a, cx, cy + a, t, c);
        draw_line(cx - b, cy - b, cx + b, cy + b, t, c);
        draw_line(cx - b, cy + b, cx + b, cy - b, t, c);
        draw_circle(cx - z * 0.08, cy - z * 0.08, z * 0.06, pal().glint);
    }

    /// Middle click, P or a held number. A second pin opens the cells the pair proves safe:
    /// see `Board::safe_beyond`. Either number may come first. Any other pair stays pinned.
    fn act_pin(&mut self, c: usize) {
        let b = &self.board;
        let safe = match (self.pin, self.pin2) {
            (Some(p), None) if p != c && !b.over() => {
                let s = b.safe_beyond(p, c);
                if s.is_empty() { b.safe_beyond(c, p) } else { s }
            }
            _ => vec![],
        };
        if safe.is_empty() {
            return self.toggle_pin(c);
        }
        self.push_undo();
        self.board.cascade = self.set.cascade;
        let mut out = vec![];
        self.board.open_all(&safe, &mut out);
        self.pin = None;
        // The cells were safe by the numbers, so a mine among them means a flag lied.
        if self.board.exploded.is_some() {
            self.say("A wrong flag set off a mine.");
        }
        self.after_move(&out);
    }

    /// The first pins a cell, the second pins another to set against it.
    /// A click on the first pin clears both; a click on the second clears that one.
    /// With both set, a click on a third cell makes it the first pin.
    fn toggle_pin(&mut self, c: usize) {
        if self.pin.is_none() {
            self.pin = Some(c);
        } else if self.pin == Some(c) {
            self.pin = None;
            self.pin2 = None;
        } else if self.pin2 == Some(c) {
            self.pin2 = None;
        } else if self.pin2.is_some() {
            // A third cell starts over as the first pin.
            self.pin = Some(c);
            self.pin2 = None;
        } else {
            self.pin2 = Some(c);
        }
    }

    fn draw_board(&mut self) {
        let g = self.board.grid.clone();
        let turned = self.turned();
        // Sides as they lie on the screen.
        let [dx, dy, dz, dw] = self.turn(g.dims);
        // Refresh the neighbour highlight.
        if self.hl_for != self.focus {
            if let Some(o) = self.hl_for {
                for &j in g.nbrs(o) {
                    self.hl[j as usize] = false;
                }
            }
            if let Some(f) = self.focus {
                for &j in g.nbrs(f) {
                    self.hl[j as usize] = true;
                }
            }
            self.hl_for = self.focus;
        }
        if self.pin_for != (self.pin, self.pin2) {
            for o in [self.pin_for.0, self.pin_for.1].into_iter().flatten() {
                for &j in g.nbrs(o) {
                    self.pin_hl[j as usize] = 0;
                }
            }
            if let Some(f) = self.pin {
                for &j in g.nbrs(f) {
                    self.pin_hl[j as usize] = 1;
                }
                // The second pin lights only the cells the first has not.
                for &j in self.pin2.map_or(&[][..], |f2| g.nbrs(f2)) {
                    if self.pin_hl[j as usize] == 0 && j as usize != f {
                        self.pin_hl[j as usize] = 2;
                    }
                }
            }
            self.pin_for = (self.pin, self.pin2);
        }
        // Shift fades every cell the cursor does not touch.
        let fade_rest = self.focus.is_some() && (is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift));
        let b = &self.board;
        let zm = self.zoom;
        let s = self.s;
        let now = get_time() as f32;
        let (top, bot) = (self.top_h(), screen_height() - self.bot_h());
        let sw = screen_width();
        let pad = (zm * 0.045).clamp(0.5, 2.0 * s).min(zm * 0.2);
        let side = zm - 2.0 * pad;
        let fsize = zm * NUM_SIZE;
        let draw_nums = zm >= 9.0;
        let fc = self.focus.map(|f| self.turn(g.coords(f)));
        let lost = b.status == Status::Lost;
        let won = b.status == Status::Won;
        // A held left button shows what the click will open.
        let held = self.press.as_ref().filter(|p| p.button == MouseButton::Left && !p.drag).and_then(|p| p.cell);
        let held = held.filter(|&c| self.focus == Some(c) && !b.over());
        let mut held_num = held.filter(|&c| b.can_chord(c));
        // A finger that rests on a cell: what it will do when the hold time runs out.
        let resting = self.finger.as_ref().filter(|f| f.board && !f.drag && !f.fired);
        let resting = resting.and_then(|f| f.cell.and_then(|c| self.hold_kind(c).map(|k| (c, k, f.t0))));
        let held = if self.touch {
            held_num = None;
            resting.filter(|r| r.1 == Hold::Open).map(|r| r.0)
        } else {
            held
        };
        let label = 13.0 * s;
        // The dot on a number that is ready to open its neighbours swells and shrinks, and a ring of
        // light spreads from it each time it is at its largest. A game that is over has no such move.
        let live = self.set.anim && !b.over();
        let beat = if live { (get_time() / DOT_BEAT).fract() as f32 } else { 0.25 };
        let swell = 0.5 - 0.5 * (beat * std::f32::consts::TAU).cos();
        let dot_r = (zm * (0.13 + 0.07 * swell)).max(2.5);
        let dot_col = mix(pal().dot, pal().text, 0.3 * swell);
        let spread = (beat + 0.5).fract();
        // The ring stays inside its cell, and a small cell has no room for one.
        let ring = (live && zm >= 12.0).then(|| (zm * (0.17 + 0.25 * (1.0 - (1.0 - spread).powi(2))), alpha(pal().dot, 0.6 * (1.0 - spread).powi(2))));
        let mut dots = false;
        let festive = theme::xmas();
        // Numbers go in a second pass. Mixing them with the cell squares would switch
        // texture on every cell, and each switch costs a GPU draw call.
        let mut texts: Vec<(i32, f32, f32, f32, Color)> = vec![];

        let flip = self.flip;
        for w in 0..dw {
            for z in 0..dz {
                let (col, row) = if flip { (w, z) } else { (z, w) };
                let oy = self.off.y + row as f32 * (dy as f32 + GAP) * zm;
                if oy > bot || oy + dy as f32 * zm < top {
                    continue;
                }
                let ox = self.off.x + col as f32 * (dx as f32 + GAP) * zm;
                if ox > sw || ox + dx as f32 * zm < 0.0 {
                    continue;
                }
                let near = fc.map_or(false, |c| c[2].abs_diff(z) <= 1 && c[3].abs_diff(w) <= 1);
                let fr = (zm * 0.12).clamp(1.0, 4.0 * s);
                draw_rectangle(
                    ox - fr,
                    oy - fr,
                    dx as f32 * zm + 2.0 * fr,
                    dy as f32 * zm + 2.0 * fr,
                    pal().frame,
                );
                let x0 = ((-ox / zm).floor().max(0.0)) as usize;
                let x1 = (((sw - ox) / zm).ceil().max(0.0) as usize).min(dx);
                let y0 = (((top - oy) / zm).floor().max(0.0)) as usize;
                let y1 = (((bot - oy) / zm).ceil().max(0.0) as usize).min(dy);
                for y in y0..y1 {
                    let py = (oy + y as f32 * zm).round();
                    // The first cell of this line, and the step from each cell to the next.
                    let (row, step) = if turned { (y, dy) } else { (g.index([0, y, z, w]), 1) };
                    for x in x0..x1 {
                        let i = row + x * step;
                        let px = (ox + x as f32 * zm).round();
                        let st = b.state[i];
                        // A pin lights the cells that may still hold one of its mines. A flagged cell is settled.
                        let (hl, ph) = (self.hl[i], if st == FLAGGED { 0 } else { self.pin_hl[i] });
                        let mut open = st == REVEALED;
                        let mut fade = 1.0;
                        if open {
                            let a = self.anim[i];
                            if now < a {
                                open = false;
                            } else if now < a + 0.12 {
                                fade = (now - a) / 0.12;
                            }
                        }
                        let boom = lost && b.mine[i] && st != FLAGGED;
                        let col = if boom {
                            if b.exploded == Some(i) { pal().red } else { pal().mine_cell }
                        } else if open {
                            let c = match (hl, ph) {
                                (_, 2) => pal().rev_pin2,
                                (true, 1) => pal().rev_both,
                                (true, _) => pal().rev_hl,
                                (false, 1) => pal().rev_pin,
                                _ => pal().rev,
                            };
                            if fade < 1.0 { mix(pal().hid, c, fade) } else { c }
                        } else if st == HIDDEN && (held == Some(i) || (held_num.is_some() && hl)) {
                            pal().pressed
                        } else {
                            match (hl, ph) {
                                (_, 2) => pal().hid_pin2,
                                (true, 1) => pal().hid_both,
                                (true, _) => pal().hid_hl,
                                (false, 1) => pal().hid_pin,
                                _ => pal().hid,
                            }
                        };
                        let col = if fade_rest && !hl && self.focus != Some(i) { mix(col, pal().bg, 0.65) } else { col };
                        draw_rectangle(px + pad, py + pad, side, side, col);
                        if boom {
                            self.draw_mine(px, py, zm);
                        } else if st == FLAGGED {
                            let wrong = lost && !b.mine[i];
                            if won && festive {
                                self.draw_tree(px, py, zm);
                            } else {
                                self.draw_flag(px, py, zm, if won { pal().green } else { pal().red });
                            }
                            if wrong {
                                let t = (zm * 0.1).max(1.5);
                                draw_line(px + zm * 0.15, py + zm * 0.15, px + zm * 0.85, py + zm * 0.85, t, pal().gold);
                                draw_line(px + zm * 0.15, py + zm * 0.85, px + zm * 0.85, py + zm * 0.15, t, pal().gold);
                            }
                        } else if open && draw_nums && b.count[i] > 0 && fade > 0.4 {
                            let n = b.count[i] as i32;
                            let (cx, cy) = (px + zm / 2.0, py + zm / 2.0);
                            if b.hid_adj[i] == 0 {
                                // Nothing left to find here: fade it out.
                                texts.push((n, cx, cy, fsize, alpha(num_col(n), 0.28)));
                            } else {
                                let v = if self.set.delta { n - b.flag_adj[i] as i32 } else { n };
                                if v == 0 {
                                    // All mines flagged: a click opens the rest.
                                    if let Some((r, c)) = ring {
                                        draw_circle(cx, cy, r, c);
                                    }
                                    draw_circle(cx, cy, dot_r, dot_col);
                                    dots = true;
                                } else if v < 0 {
                                    texts.push((v, cx, cy, fsize * 0.9, pal().red));
                                } else {
                                    let c = num_col(v);
                                    let dim = !self.set.delta && b.flag_adj[i] as i32 == n;
                                    texts.push((v, cx, cy, fsize, if dim { alpha(c, 0.45) } else { c }));
                                }
                            }
                        }
                    }
                }
                if festive {
                    // Snow lies on each slice, no deeper than the gap to the slice above.
                    let high = ((GAP * zm - 2.0 * fr) * 0.62).min(5.0 * s);
                    self.decor.cap(ox - fr - s, ox + dx as f32 * zm + fr + s, oy - fr * 0.4, high, s, (w * dz + z) as u32);
                }
                // Outline the 3x3 block of this slice that the cursor touches.
                if let (true, Some(c)) = (near, fc) {
                    let (xa, xb) = (c[0].saturating_sub(1), (c[0] + 1).min(dx - 1));
                    let (ya, yb) = (c[1].saturating_sub(1), (c[1] + 1).min(dy - 1));
                    let t = (zm * 0.07).clamp(1.0, 3.0 * s);
                    draw_rectangle_lines(
                        (ox + xa as f32 * zm).round() - t / 2.0,
                        (oy + ya as f32 * zm).round() - t / 2.0,
                        (xb - xa + 1) as f32 * zm + t,
                        (yb - ya + 1) as f32 * zm + t,
                        t * 2.0,
                        pal().block,
                    );
                }
            }
        }
        self.dots_live = dots && live;
        // Axis labels. They stay beside the board, so they leave the view when it is scrolled.
        let (wpx, hpx) = (dx as f32 * zm, dy as f32 * zm);
        // Name, count and axis of the slices that run across and down.
        let (across, down) = if flip { (('w', dw, 3), ('z', dz, 2)) } else { (('z', dz, 2), ('w', dw, 3)) };
        let labels = !self.flat();
        if labels && wpx > 30.0 * s {
            let ly = self.off.y - label - if festive { 3.0 * s } else { 0.0 };
            for z in 0..across.1 {
                let cx = self.off.x + z as f32 * (dx as f32 + GAP) * zm + wpx / 2.0;
                if cx < 0.0 || cx > sw {
                    continue;
                }
                let t = format!("{}{}", across.0, z + 1);
                let near = fc.map_or(false, |c| c[across.2].abs_diff(z) <= 1);
                self.ctext(&t, cx, ly, label, if near { pal().text } else { pal().dim });
            }
        }
        if labels && hpx > 16.0 * s {
            for w in 0..down.1 {
                let cy = self.off.y + w as f32 * (dy as f32 + GAP) * zm + hpx / 2.0;
                if cy < top || cy > bot {
                    continue;
                }
                let t = format!("{}{}", down.0, w + 1);
                let tw = self.tw(&t, label);
                let lx = self.off.x - tw - 10.0 * s;
                let near = fc.map_or(false, |c| c[down.2].abs_diff(w) <= 1);
                self.text(&t, lx, cy + label * 0.36, label, if near { pal().text } else { pal().dim });
            }
        }
        // Text widths for this frame's font size, measured once per number.
        let mut wid = [f32::NAN; 81];
        for (v, cx, cy, size, c) in texts {
            if v < 0 {
                let t = v.to_string();
                self.digits.draw(&t, cx - self.digits.width(&t, size) / 2.0, cy + size * 0.36, size, c);
            } else {
                let (t, wd) = (&self.nums[v as usize], &mut wid[v as usize]);
                if wd.is_nan() {
                    *wd = self.digits.width(t, size);
                }
                self.digits.draw(t, cx - *wd / 2.0, cy + size * 0.36, size, c);
            }
        }

        let line = (2.0 * s).max(zm * 0.08) * 2.0;
        if let Some(f) = self.pin {
            let p = self.cell_pos(f).round();
            draw_rectangle_lines(p.x, p.y, zm, zm, line, pal().pin);
        }
        if let Some(f) = self.pin2 {
            let p = self.cell_pos(f).round();
            draw_rectangle_lines(p.x, p.y, zm, zm, line, pal().pin2);
        }
        if let Some(f) = self.focus {
            let p = self.cell_pos(f).round();
            draw_rectangle_lines(p.x, p.y, zm, zm, line, pal().gold);
        }
        if let Some((i, kind, why)) = self.hint {
            let p = self.cell_pos(i).round();
            let c = match kind {
                HintKind::Safe | HintKind::WrongFlag => pal().green,
                HintKind::Mine => pal().red,
                HintKind::Guess => pal().gold,
            };
            // Pulses for HINT_PULSE seconds, then rests at full size so the game can sleep.
            let pulse = 0.5 - 0.5 * ((now - self.hint_at).min(HINT_PULSE) * 6.0).cos();
            let grow = zm * (0.06 + 0.12 * pulse);
            draw_rectangle(p.x, p.y, zm, zm, alpha(c, 0.25 + 0.2 * pulse));
            draw_rectangle_lines(p.x - grow, p.y - grow, zm + 2.0 * grow, zm + 2.0 * grow, (3.0 * s).max(zm * 0.1) * 2.0, c);
            // Shape as well as colour: a mine hint carries a flag.
            if kind == HintKind::Mine {
                self.draw_flag(p.x, p.y, zm, pal().red);
            }
            if let Some(w) = why {
                let p = self.cell_pos(w).round();
                draw_rectangle_lines(p.x, p.y, zm, zm, line, pal().text);
            }
        }
        // A ring that fills as the hold time runs. It is wider than a fingertip, so it shows.
        if let Some((c, kind, t0)) = resting {
            let t = ((get_time() - t0) as f32 / self.set.hold).min(1.0);
            if t > 0.25 {
                let p = self.cell_pos(c) + Vec2::splat(zm / 2.0);
                let (r, th) = ((zm * 0.95).max(40.0 * s), 5.0 * s);
                let col = if kind == Hold::Open { pal().text } else { pal().pin };
                draw_arc(p.x, p.y, 48, r, -90.0, th, 360.0, alpha(col, 0.2));
                draw_arc(p.x, p.y, 48, r, -90.0, th, 360.0 * (t - 0.25) / 0.75, col);
            }
        }
    }

    /// What stands where the board was while the game is paused. The clock is stopped, so the
    /// player must not be able to go on thinking about the cells.
    fn draw_cover(&self, t: f64) {
        let s = self.s;
        let (top, bot) = (self.top_h() + self.decor_h().0, screen_height() - self.bot_h());
        let (cx, cy) = ((screen_width() + self.inset[0] - self.inset[2]) / 2.0, (top + bot) / 2.0);
        if theme::xmas() {
            self.decor.flake(cx, cy - 66.0 * s, 84.0 * s, (t * 0.12).rem_euclid(std::f64::consts::TAU) as f32, 0.55);
        }
        self.ctext("Paused", cx, cy, 30.0 * s, pal().text);
        self.ctext("Resumes when this window has focus", cx, cy + 32.0 * s, 14.0 * s, pal().dim);
    }

    /// The boards of the menu: progressive mode on 4D and on 2D, then the presets. Each has a name,
    /// a line about its size, its best time if it has one, and whether it is the one in play.
    fn cards(&self) -> Vec<(String, String, Option<f32>, bool)> {
        let (set, flat) = (&self.set, is_flat(self.set.dims));
        let levels = [false, true].map(|f| {
            let (dims, mines) = level_board(f, set.level[f as usize]);
            let sub = format!("Level {}: {}", set.level[f as usize] + 1, size_text(dims, mines));
            (format!("Progressive {}", if f { "2D" } else { "4D" }), sub, None, set.prog && f == flat)
        });
        let presets = PRESETS.iter().map(|p| {
            let best = set.best.get(&best_key(p.dims, p.mines, set.fair)).copied();
            (p.name.to_string(), size_text(p.dims, p.mines), best, !set.prog && (p.dims, p.mines) == (set.dims, set.mines))
        });
        levels.into_iter().chain(presets).collect()
    }

    /// Starts the board of a card. `k` counts along `cards`.
    fn play_card(&mut self, k: usize) {
        match k.checked_sub(2) {
            None => self.play_level(k == 1),
            Some(k) => self.pick(PRESETS[k].dims, PRESETS[k].mines),
        }
    }

    /// What a button of the bars does. `k` counts along `BUTTONS`.
    fn button_act(&mut self, k: usize) {
        match k {
            0 => self.screen = Screen::Menu,
            1 => self.ask_new(),
            2 => self.hint(),
            3 => self.undo(),
            4 => self.fit(),
            _ => self.screen = Screen::Help,
        }
    }

    /// How the game stands, longest form first, and the colour to say it in.
    fn status_forms(&self) -> (Vec<String>, Color) {
        let (b, touch) = (&self.board, self.touch);
        let fair = match self.fair {
            Some(true) => "  -  no guess needed",
            Some(false) => "  -  may need a guess",
            None => "",
        };
        let left = b.grid.n - b.mines.min(b.grid.n) - b.revealed;
        let size = size_text(b.grid.dims, b.mines);
        let t = fmt_time(self.elapsed);
        // Progressive mode: the level that New starts. Until this board moves it, that is this board's own.
        let level = self.set.prog.then(|| self.set.level[self.flat() as usize] + 1);
        let own = level.filter(|_| !self.scored).map_or(String::new(), |l| format!("Level {l}  -  "));
        if self.gen.is_some() {
            return (vec!["Generating board...".to_string(), "Generating...".to_string()], pal().gold);
        }
        match b.status {
            Status::Won => {
                let note = if self.new_best {
                    ", new best time"
                } else if self.assisted {
                    "  (no best time: hint, undo or restart used)"
                } else {
                    ""
                };
                let mut v = vec![format!("Solved in {t}{note}"), format!("Solved in {t}")];
                match (touch, level) {
                    (true, Some(l)) => v.insert(0, format!("Solved in {t}{note}.  New starts level {l}")),
                    (true, None) => {}
                    (false, Some(l)) => v.insert(0, format!("Solved in {t}{note}  -  N: level {l}")),
                    (false, None) => v.insert(0, format!("Solved in {t}{note}  -  N: new game")),
                }
                (v, pal().green)
            }
            Status::Lost => {
                let mut v = vec!["Game over".to_string()];
                match (touch, level) {
                    (true, Some(l)) => v.insert(0, format!("Game over.  New starts level {l}.  Undo takes back the last move")),
                    (true, None) => v.insert(0, "Game over.  Undo takes back the last move".to_string()),
                    (false, _) => {
                        let next = level.map_or("new game".to_string(), |l| format!("level {l}"));
                        v.insert(0, "Game over.  U: undo".to_string());
                        v.insert(0, format!("Game over.  U: undo   N: {next}"));
                    }
                }
                (v, pal().red)
            }
            Status::Playing if self.paused => (vec!["Paused".to_string()], pal().gold),
            Status::Playing => {
                let mut v = vec![format!("{size}  -  {left} cells to open{fair}"), format!("{left} cells to open{fair}"), format!("{left} to open")];
                if !own.is_empty() {
                    v.insert(0, format!("{own}{}", v[0]));
                }
                (v, pal().dim)
            }
            Status::Ready => {
                let verb = if touch { "tap" } else { "click" };
                let mut v = vec![format!("{own}{size}  -  {verb} any cell to start"), format!("{own}{size}"), size.clone()];
                v.dedup();
                (v, pal().dim)
            }
        }
    }

    /// The line under the board: a message, else `first` if there is one, else facts about the cell in focus.
    fn info(&self, first: Option<(String, Color)>) -> Option<(String, Color)> {
        let b = &self.board;
        if get_time() < self.msg_until {
            return Some((self.msg.clone(), pal().gold));
        }
        if first.is_some() {
            return first;
        }
        // Facts about a cell are part of the board, which a paused game hides.
        self.focus.filter(|_| !self.paused).map(|f| {
            // Turned or not, x is the place across the screen.
            let c = self.turn(b.grid.coords(f));
            let mut t = format!("x{} y{}", c[0] + 1, c[1] + 1);
            if !self.flat() {
                t += &format!(" z{} w{}", c[2] + 1, c[3] + 1);
            }
            let num = |c: usize| b.state[c] == REVEALED && b.count[c] > 0;
            let need = |c: usize| b.count[c] as i32 - b.flag_adj[c] as i32;
            // With two pins the bar sets them against each other, else the pin against the cursor.
            let (o, name) = self.pin2.map_or((f, "this"), |q| (q, "second"));
            match self.pin.filter(|&p| p != o && num(p) && num(o)) {
                // Two numbers side by side: how their hidden cells split.
                Some(p) => {
                    let hid = |j: &&u32| b.state[**j as usize] == HIDDEN;
                    let shared = b.grid.nbrs(o).iter().filter(hid).filter(|&&j| self.pin_hl[j as usize] == 1).count();
                    // A phone on its side has one short line for this, so the place of the cell gives way.
                    let lead = if self.side() { t.clear(); "" } else { "   " };
                    let what = if self.side() { "Hidden" } else { "Hidden neighbours" };
                    t += &format!(
                        "{lead}pinned needs {}, {name} needs {}.  {what}: {} pinned only, {} shared, {} {name} only",
                        need(p),
                        need(o),
                        b.hid_adj[p] as usize - shared,
                        shared,
                        b.hid_adj[o] as usize - shared
                    );
                }
                None if num(f) => {
                    t += &format!(
                        "   {} adjacent mine{}: {} flagged, {} hidden cells",
                        b.count[f],
                        if b.count[f] == 1 { "" } else { "s" },
                        b.flag_adj[f],
                        b.hid_adj[f]
                    );
                }
                None => {}
            }
            (t, pal().text)
        })
    }

    /// A phone on its side: the counters and the buttons in one column at the side, and one line
    /// of text under the board.
    fn draw_rail(&mut self) {
        let s = self.s;
        let (sw, sh, bh) = (screen_width(), screen_height(), self.bot_h());
        let [il, it, ir, ib] = self.inset;
        // The rail runs to the edge of the screen, under what the system covers there.
        let (rail, rest) = if self.set.rail_left { ((0.0, self.left()), (self.left(), sw)) } else { ((self.right(), sw), (0.0, self.right())) };
        let x0 = if self.set.rail_left { il } else { rail.0 };
        // The system draws its own bars over the top and bottom edges.
        draw_rectangle(rest.0, 0.0, rest.1 - rest.0, it, pal().bar);
        draw_rectangle(rest.0, sh - bh, rest.1 - rest.0, bh, pal().bar);
        if theme::xmas() {
            self.decor.lights(rest.0, rest.1, it, s, get_time() + self.clock, pal().bar);
            self.decor.drift(rest.0, rest.1, sh - bh + 0.5, s);
        }
        draw_rectangle(rail.0, 0.0, rail.1 - rail.0, sh, pal().bar);
        let (x, w) = (x0 + 8.0 * s, (RAIL_W - 16.0) * s);
        let (lost, won) = (self.board.status == Status::Lost, self.board.status == Status::Won);

        // Counters at the top: mines left to flag, then the time under it.
        let (big, ic) = (20.0 * s, 24.0 * s);
        let left = format!("{}", self.board.mines as i64 - self.board.flags as i64);
        let lx = x + (w - ic - self.tw(&left, big)) / 2.0;
        let mid = it + 20.0 * s;
        self.draw_flag(lx - 2.0 * s, mid - ic / 2.0, ic, pal().red);
        self.text(&left, lx + ic, mid + big * 0.36, big, pal().text);
        // A long game has a wide time, so its digits shrink to fit.
        let time = fmt_time(self.elapsed);
        let size = big.min(big * w / self.tw(&time, big));
        self.ctext(&time, x + w / 2.0, it + 46.0 * s, size, pal().text);

        // Buttons below, the ones used most at the bottom, under the thumb.
        let game = self.screen == Screen::Game;
        let (top, low, gap) = (it + 64.0 * s, sh - ib - 8.0 * s, 5.0 * s);
        let high = ((low - top - 5.0 * gap) / 6.0).min(42.0 * s);
        let mut clicked = None;
        for (j, k) in [0, 5, 1, 4, 2, 3].into_iter().enumerate() {
            let r = Rect::new(x, low - (6 - j) as f32 * (high + gap) + gap, w, high);
            let on = (k == 1 && (lost || won)) || (k == 3 && lost);
            if self.tint_button(r, BUTTONS[k], pal().tints[k], on) && game {
                clicked = Some(k);
            }
        }
        if let Some(k) = clicked {
            self.button_act(k);
        }

        // One line under the board: a message, how a game ended, or facts about a cell.
        let (forms, col) = self.status_forms();
        let first = (self.gen.is_some() || self.board.over()).then(|| (forms[0].clone(), col));
        let Some((t, c)) = self.info(first) else { return };
        let small = 13.0 * s;
        let (a, b) = (rest.0 + 12.0 * s, rest.1 - 12.0 * s);
        // The system draws a pill for gestures in its bottom bar, in the middle of the screen less
        // the camera's side. The text steps over it.
        let (centre, half) = ((sw + il - ir) / 2.0, 62.0 * self.density);
        let pill = (ib > 0.0).then(|| (centre - half, centre + half));
        let (mut at, mut end, mut line) = (a, pill.map_or(b, |p| p.0), String::new());
        let mut runs = vec![];
        for word in t.split(' ') {
            let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if line.is_empty() || at + self.tw(&longer, small) <= end {
                line = longer;
            } else if end < b {
                runs.push((at, std::mem::replace(&mut line, word.to_string())));
                (at, end) = (pill.map_or(b, |p| p.1), b);
            } else {
                line += "...";
                break;
            }
        }
        runs.push((at, line));
        for (at, run) in runs {
            self.text(&run, at, sh - bh / 2.0 + small * 0.36, small, c);
        }
    }

    fn draw_bars(&mut self) {
        if self.side() {
            return self.draw_rail();
        }
        let s = self.s;
        let (sw, sh, th, bh) = (screen_width(), screen_height(), self.top_h(), self.bot_h());
        let [il, it, ir, ib] = if self.touch { self.inset } else { [0.0; 4] };
        let (touch, narrow) = (self.touch, self.narrow());
        draw_rectangle(0.0, 0.0, sw, th, pal().bar);
        draw_rectangle(0.0, sh - bh, sw, bh, pal().bar);
        let festive = theme::xmas();
        if festive {
            let t = get_time() + self.clock;
            self.decor.lights(0.0, sw, th, s, t, pal().bar);
            self.decor.drift(0.0, sw, sh - bh + 0.5, s);
        }
        let (lost, won) = (self.board.status == Status::Lost, self.board.status == Status::Won);

        // Buttons. A narrow phone keeps the ones used most at the bottom, under the thumb.
        let game = self.screen == Screen::Game;
        let row = th - it;
        let (pad, gap) = (if touch { 4.0 * s } else { 7.0 * s }, 6.0 * s);
        let mut x = il + 8.0 * s;
        let mut clicked = None;
        // On a phone the button that gets the player out of a lost or won game stands out.
        let on = |k: usize| touch && ((k == 1 && (lost || won)) || (k == 3 && lost));
        let top: &[usize] = if narrow { &[0, 5] } else { &[0, 1, 2, 3, 4, 5] };
        for &k in top {
            let w = self.tw(BUTTONS[k], 15.0 * s) + if touch { 28.0 } else { 22.0 } * s;
            if self.tint_button(Rect::new(x, it + pad, w, row - 2.0 * pad), BUTTONS[k], pal().tints[k], on(k)) && game {
                clicked = Some(k);
            }
            x += w + gap;
        }
        if narrow {
            let w = (sw - il - ir - 16.0 * s - 3.0 * gap) / 4.0;
            for (j, k) in [3, 2, 4, 1].into_iter().enumerate() {
                let r = Rect::new(il + 8.0 * s + j as f32 * (w + gap), sh - ib - 52.0 * s, w, 46.0 * s);
                if self.tint_button(r, BUTTONS[k], pal().tints[k], on(k)) && game {
                    clicked = Some(k);
                }
            }
        }
        if let Some(k) = clicked {
            self.button_act(k);
        }

        // Counters on the right.
        let b = &self.board;
        let big = 20.0 * s;
        let mid = it + row / 2.0;
        let time = fmt_time(self.elapsed);
        let left = format!("{}", b.mines as i64 - b.flags as i64);
        let tx = sw - ir - 14.0 * s - self.tw(&time, big);
        self.text(&time, tx, mid + big * 0.36, big, pal().text);
        let lx = tx - if narrow { 18.0 } else { 26.0 } * s - self.tw(&left, big);
        self.text(&left, lx, mid + big * 0.36, big, pal().text);
        let ic = 26.0 * s;
        self.draw_flag(lx - ic - 2.0 * s, mid - ic / 2.0, ic, pal().red);

        // Status in the middle. Longest first; the first one that fits is shown.
        let (forms, col) = self.status_forms();
        let room = lx - ic - x - if narrow { 8.0 } else { 20.0 } * s;
        if let Some(status) = forms.iter().find(|f| self.tw(f, 15.0 * s) < room) {
            self.ctext(status, x + room / 2.0 + if narrow { 0.0 } else { 4.0 * s }, mid, 15.0 * s, col);
        }

        // Bottom line: a message, or facts about the cell in focus.
        let small = 13.0 * s;
        // The top bar of a narrow phone has no room for the full line.
        let info = self.info((narrow && (self.gen.is_some() || b.over())).then(|| (forms[0].clone(), col)));
        if narrow {
            // Two lines over the buttons, centred.
            let (text, c) = info.unwrap_or_else(|| {
                let tip = match b.status {
                    Status::Ready => forms[0].clone(),
                    _ => "Tap: flag.  Hold: open.  Tap a number: open its neighbours.".to_string(),
                };
                (tip, pal().dim)
            });
            let mut lines = self.wrap(&text, small, sw - il - ir - 20.0 * s);
            if lines.len() > 2 {
                lines.truncate(2);
                lines[1] += "...";
            }
            let lh = 17.0 * s;
            let mut y = sh - bh + 21.0 * s - lines.len() as f32 * lh / 2.0 + small * 0.36 + lh / 2.0;
            for l in &lines {
                self.text(l, (sw + il - ir - self.tw(l, small)) / 2.0, y, small, c);
                y += lh;
            }
            return;
        }
        let by = sh - ib - (bh - ib) / 2.0 + small * 0.36;
        let mut info_w = 0.0;
        if let Some((t, c)) = info {
            info_w = self.tw(&t, small);
            self.text(&t, il + 12.0 * s, by, small, c);
        }
        let tip = if self.show_perf {
            format!("{:.2} ms/frame  {} fps", self.frame_ms, get_fps())
        } else if touch {
            "Tap: flag   Hold: open   Pinch: zoom   Drag: move".to_string()
        } else {
            "Left: open   Right: flag   Wheel: zoom   Drag: move   F1: help".to_string()
        };
        let tipw = self.tw(&tip, small);
        if il + 12.0 * s + info_w + 24.0 * s < sw - ir - tipw - 12.0 * s {
            self.text(&tip, sw - ir - tipw - 12.0 * s, by, small, pal().dim);
        }
    }

    /// Width of a sheet. A phone on its side has little height, so there the sheet spreads out.
    fn sheet_w(&self) -> f32 {
        let s = self.s;
        (screen_width() - self.inset[0] - self.inset[2] - 12.0 * s).min(if self.side() { 860.0 } else { 560.0 } * s)
    }

    /// A panel for fingers. It fills a narrow screen and scrolls when its content is too tall.
    /// Returns its box and the y at which the content starts.
    fn sheet(&mut self, content_h: f32) -> (Rect, f32) {
        let s = self.s;
        let [il, it, ir, ib] = self.inset;
        let (sw, sh) = (screen_width(), screen_height());
        let dark = if self.board.status == Status::Playing { 0.96 } else { 0.72 };
        draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.0, 0.0, 0.0, dark));
        let head = 54.0 * s;
        let (aw, ah) = (sw - il - ir, sh - it - ib);
        let w = self.sheet_w();
        let h = (content_h + head).min(ah - 12.0 * s);
        let r = Rect::new((il + (aw - w) / 2.0).round(), (it + (ah - h) / 2.0).round(), w.round(), h.round());
        self.scroll_max = (content_h + head - r.h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.scroll_max);
        draw_rectangle(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0, pal().frame_hl);
        draw_rectangle(r.x, r.y, r.w, r.h, pal().bar);
        self.clip = Some(Rect::new(r.x, r.y + head, r.w, r.h - head));
        (r, (r.y + head - self.scroll).round())
    }

    /// Draws the head of a sheet over what scrolled under it. True when its close button is tapped.
    fn sheet_end(&mut self, r: Rect, title: &str) -> bool {
        let s = self.s;
        let (sw, sh) = (screen_width(), screen_height());
        let head = 54.0 * s;
        self.clip = None;
        if self.scroll_max > 0.0 {
            // Cover what ran past the box.
            let out = rgb(0x0b0a10);
            draw_rectangle(0.0, 0.0, sw, r.y, out);
            draw_rectangle(0.0, r.y + r.h, sw, sh - r.y - r.h, out);
            draw_rectangle(r.x - 2.0, r.y - 2.0, r.w + 4.0, 2.0, pal().frame_hl);
            draw_rectangle(r.x - 2.0, r.y + r.h, r.w + 4.0, 2.0, pal().frame_hl);
            // A thumb at the right edge shows how far the sheet has moved.
            let (track, all) = (r.h - head, r.h - head + self.scroll_max);
            let len = track * track / all;
            draw_rectangle(r.x + r.w - 4.0 * s, r.y + head + (track - len) * self.scroll / self.scroll_max, 3.0 * s, len, pal().frame_hl);
        }
        draw_rectangle(r.x, r.y, r.w, head, pal().bar);
        if self.scroll > 0.0 {
            draw_rectangle(r.x, r.y + head - 1.0, r.w, (1.0 * s).max(1.0), pal().frame_hl);
        }
        self.text(title, r.x + 16.0 * s, r.y + 36.0 * s, 24.0 * s, pal().text);
        self.button(Rect::new(r.x + r.w - 50.0 * s, r.y + 5.0 * s, 44.0 * s, 44.0 * s), "X", false)
    }

    fn draw_menu_touch(&mut self) {
        let s = self.s;
        let (bh, gap, ph) = (44.0 * s, 8.0 * s, 54.0 * s);
        let wide = screen_width() - self.inset[0] - self.inset[2] >= 500.0 * s;
        let cols = if wide { 4 } else { 2 };
        // On its side a phone shows few rows, so each row holds twice as much.
        let land = self.side();
        let per = if land { 4 } else { 2 };
        let cards = self.cards();
        let rows = (cards.len() as f32 / per as f32).ceil();
        let opts = [
            ("No-guess boards", self.set.fair),
            ("Numbers show mines left to flag", self.set.delta),
            ("Cascade past flagged numbers", self.set.cascade),
            ("Landscape buttons on the left", self.set.rail_left),
            ("Animations", self.set.anim),
            ("Christmas theme", theme::xmas()),
        ];
        // Two options share a line where each fits in half the width: a box, a gap and its name.
        let room = self.sheet_w() - 28.0 * s - gap;
        let fits = |o: &[(&str, bool)]| o.iter().all(|o| bh + 14.0 * s + self.tw(o.0, 15.0 * s) <= room / 2.0);
        let pair = [land && fits(&opts[..2]), land && fits(&opts[2..4]), fits(&opts[4..])];
        let option_lines = opts.len() - pair.iter().filter(|p| **p).count();
        let content = rows * (ph + gap)
            + 30.0 * s
            + (4 / cols) as f32 * (bh + gap)
            + if land { 1.0 } else { 2.0 } * (bh + gap)
            + 8.0 * s
            + (option_lines + if land { 1 } else { 2 }) as f32 * (bh + 6.0 * s)
            + if land { 0.0 } else { 8.0 * s + bh }
            + 14.0 * s;
        let (r, mut y) = self.sheet(content);
        let (x, w) = (r.x + 14.0 * s, r.w - 28.0 * s);
        let (f, small) = (15.0 * s, 12.0 * s);
        let mid = |y: f32| y + bh / 2.0 + f * 0.36;

        // Boards, two to a row, or four on a phone on its side.
        let pw = (w - gap * (per - 1) as f32) / per as f32;
        for (k, (name, sub, best, cur)) in cards.into_iter().enumerate() {
            let rr = Rect::new(x + (k % per) as f32 * (pw + gap), y + (k / per) as f32 * (ph + gap), pw, ph);
            let go = self.button(rr, "", cur);
            self.text(&name, rr.x + 10.0 * s, rr.y + 22.0 * s, 16.0 * s, pal().text);
            // A high level has a long line, so its letters shrink to fit.
            let fit = small.min(small * (pw - 20.0 * s) / self.tw(&sub, small));
            self.text(&sub, rr.x + 10.0 * s, rr.y + 42.0 * s, fit, if cur { pal().text } else { pal().dim });
            if let Some(t) = best {
                let t = fmt_time(t as f64);
                self.text(&t, rr.x + pw - self.tw(&t, 13.0 * s) - 10.0 * s, rr.y + 22.0 * s, 13.0 * s, pal().gold);
            }
            if go {
                self.clip = None;
                self.play_card(k);
                return;
            }
        }
        y += rows * (ph + gap);

        // Custom board.
        self.text("Custom board", x, y + 19.0 * s, 13.0 * s, pal().dim);
        y += 30.0 * s;
        let (mut dims, mut mines) = self.custom;
        let iw = (w - gap * (cols - 1) as f32) / cols as f32;
        for (k, name) in ["x", "y", "z", "w"].iter().enumerate() {
            let ix = x + (k % cols) as f32 * (iw + gap);
            let iy = y + (k / cols) as f32 * (bh + gap);
            self.text(name, ix, mid(iy), f, pal().dim);
            let (minus, plus) = (ix + 16.0 * s, ix + iw - bh);
            if self.button(Rect::new(minus, iy, bh, bh), "-", false) && dims[k] > 1 {
                dims[k] -= 1;
            }
            self.ctext(&dims[k].to_string(), (minus + bh + plus) / 2.0, iy + bh / 2.0, f, pal().text);
            if self.button(Rect::new(plus, iy, bh, bh), "+", false) && dims[k] < MAX_SIDE {
                let mut d = dims;
                d[k] += 1;
                if d.iter().product::<usize>() <= MAX_CELLS {
                    dims = d;
                }
            }
        }
        y += (4 / cols) as f32 * (bh + gap);
        self.text("mines", x, mid(y), f, pal().dim);
        let mut m = mines as i64;
        let big = 54.0 * s;
        // On its side the mines take the left half of a line, and the Play button the right half.
        let half = (w - gap) / 2.0;
        let mw = if land { half } else { w };
        let spots = [
            ("-10", -10i64, x + 50.0 * s, big),
            ("-", -1, x + 50.0 * s + big + 4.0 * s, bh),
            ("+", 1, x + mw - big - 4.0 * s - bh, bh),
            ("+10", 10, x + mw - big, big),
        ];
        for (l, d, bx, bw) in spots {
            if self.button(Rect::new(bx, y, bw, bh), l, false) {
                m += d;
            }
        }
        self.ctext(&mines.to_string(), (spots[1].2 + bh + spots[2].2) / 2.0, y + bh / 2.0, f, pal().text);
        mines = clamp_mines(dims, m.max(1) as usize);
        self.custom = (dims, mines);
        let px = if land {
            x + half + gap
        } else {
            y += bh + gap;
            x
        };
        let n: usize = dims.iter().product();
        self.text(&format!("{} cells, {:.1}% mines", n, mines as f32 * 100.0 / n as f32), px, mid(y), 13.0 * s, pal().dim);
        if self.button(Rect::new(x + w - 130.0 * s, y, 130.0 * s, bh), "Play", false) {
            self.clip = None;
            self.pick(dims, mines);
            return;
        }
        y += bh + gap + 8.0 * s;

        // Options. A tap anywhere on a line flips it.
        for (k, (l, on)) in opts.iter().enumerate() {
            // Two share a line where there is room.
            let (ox, ow) = match (pair[k / 2], k % 2) {
                (true, 0) => (x, half),
                (true, _) => (x + half + gap, half),
                _ => (x, w),
            };
            self.button(Rect::new(ox, y, bh, bh), if *on { "x" } else { "" }, *on);
            self.text(l, ox + bh + 12.0 * s, mid(y), f, pal().text);
            if self.tapped(Rect::new(ox, y, ow, bh)) {
                match k {
                    0 => self.set.fair = !on,
                    1 => self.set.delta = !on,
                    2 => self.set.cascade = !on,
                    3 => self.set.rail_left = !on,
                    4 => self.set.anim = !on,
                    _ => self.set_xmas(!on),
                }
                self.set.save();
            }
            if !(pair[k / 2] && k % 2 == 0) {
                y += bh + 6.0 * s;
            }
        }
        // Two lines of minus, value, plus, name.
        let (hold, scale) = (self.set.hold, self.set.scale);
        let lines = [
            (format!("{:.2} s", hold), "Hold delay"),
            (format!("{:.0}%", scale * 100.0), "Text size"),
        ];
        // On its side the two stand on one line, with the restart button after them.
        let lw = 2.0 * bh + 78.0 * s + self.tw("Hold delay", f).max(self.tw("Text size", f)) + 24.0 * s;
        for (k, (val, name)) in lines.iter().enumerate() {
            let mut step = 0.0;
            let x = if land { x + k as f32 * lw } else { x };
            if self.button(Rect::new(x, y, bh, bh), "-", false) {
                step = -1.0;
            }
            self.ctext(val, x + bh + 34.0 * s, y + bh / 2.0, f, pal().text);
            if self.button(Rect::new(x + bh + 68.0 * s, y, bh, bh), "+", false) {
                step = 1.0;
            }
            self.text(name, x + 2.0 * bh + 78.0 * s, mid(y), f, pal().text);
            if step != 0.0 {
                if k == 0 {
                    self.set.hold = ((hold + 0.05 * step) * 20.0).round().clamp(3.0, 16.0) / 20.0;
                } else {
                    self.set.scale = ((scale + 0.1 * step) * 10.0).round().clamp(5.0, 30.0) / 10.0;
                }
                self.set.save();
            }
            if !land || k == 1 {
                y += bh + 6.0 * s;
            }
        }
        // The X of the sheet goes back to the game, so a phone on its side needs no button for that.
        let (back, replay) = if land {
            let rw = (w - 2.0 * lw).min(220.0 * s);
            (false, self.button(Rect::new(x + w - rw, y - bh - 6.0 * s, rw, bh), "Restart this board", false))
        } else {
            y += 8.0 * s;
            (
                self.button(Rect::new(x, y, half, bh), "Back to game", false),
                self.button(Rect::new(x + half + gap, y, half, bh), "Restart this board", false),
            )
        };
        if self.sheet_end(r, "Boards and settings") || back {
            self.screen = Screen::Game;
        } else if replay {
            self.restart();
            self.screen = Screen::Game;
        }
    }

    fn draw_help_touch(&mut self, can_close: bool) {
        let s = self.s;
        const INTRO_FLAT: [&str; 2] = [
            "A number counts the mines among the 8 cells around it.",
            "Tap an open cell to highlight its neighbours.",
        ];
        const INTRO: [&str; 3] = [
            "Each square grid is one slice of the 4D board. Labels above the slices give z, labels to their left give w.",
            "A number counts the mines among its neighbours: the 3x3 block around it, in its own slice and in each of the 8 slices around that slice.",
            "Tap an open cell to highlight its neighbours.",
        ];
        const MOVES: [(&str, &str); 14] = [
            ("Tap a hidden cell", "flag or unflag it"),
            ("Hold a hidden cell", "open it"),
            ("Tap a number with a dot", "open its unflagged neighbours"),
            ("Tap any other number", "flag its neighbours that must be mines"),
            ("Hold a number", "pin it to keep its neighbours highlighted"),
            ("Hold a second number", "highlight the neighbours only it has, or open them when the pins prove them safe"),
            ("Drag", "move the board"),
            ("Pinch", "zoom"),
            ("Tap small cells", "zoom in on them"),
            ("Fit", "show the whole board"),
            ("Hint", "show a safe cell, a mine or a wrong flag"),
            ("Undo", "take back the last move, even a hit mine"),
            ("New", "start a new board of the same size"),
            ("Menu", "choose a board and change settings"),
        ];
        const END: [&str; 3] = [
            "Progressive boards add a mine after each win and drop one after each mine you hit.",
            "A dot marks a number with all its mines flagged.",
            "Games save automatically and resume at the next launch.",
        ];
        let f = 15.0 * s;
        let (lh, para) = (21.0 * s, 9.0 * s);
        let w = self.sheet_w() - 32.0 * s;
        let two = w >= 440.0 * s;
        let key_w = 180.0 * s;
        // A phone on its side lists the moves in two columns.
        let land = self.side();
        let col_w = (w - 28.0 * s) / 2.0;
        // Text, colour, indent, space above.
        let mut lines: Vec<(String, Color, f32, f32)> = vec![];
        let intro = if self.flat() { &INTRO_FLAT[..] } else { &INTRO[..] };
        for (k, p) in intro.iter().chain(END.iter()).enumerate() {
            if k == intro.len() && land {
                let cell = |(key, what): (&str, &str)| (key.to_string(), self.wrap(what, f, col_w - key_w));
                let half = MOVES.len().div_ceil(2);
                // Space owed to the taller neighbour of the last pair.
                let mut owed = 0.0;
                for j in 0..half {
                    let (a, b) = (cell(MOVES[j]), MOVES.get(j + half).map(|m| cell(*m)));
                    let b_len = b.as_ref().map_or(0, |b| b.1.len());
                    for (n, (key, what)) in [Some(a.clone()), b].into_iter().flatten().enumerate() {
                        let x = n as f32 * (col_w + 28.0 * s);
                        // The second column starts again at the top of the first.
                        let up = if n == 0 { para + owed } else { -(a.1.len() as f32) * lh };
                        lines.push((key, pal().gold, x, up));
                        for (i, l) in what.into_iter().enumerate() {
                            lines.push((l, pal().text, x + key_w, if i == 0 { -lh } else { 0.0 }));
                        }
                    }
                    owed = if b_len == 0 { 0.0 } else { a.1.len().saturating_sub(b_len) as f32 * lh };
                }
                // The last row of the second column may be the shorter one.
                if owed > 0.0 {
                    lines.push((String::new(), pal().text, 0.0, owed - lh));
                }
            } else if k == intro.len() {
                for (key, what) in MOVES {
                    if two {
                        for (j, l) in self.wrap(what, f, w - key_w).into_iter().enumerate() {
                            if j == 0 {
                                lines.push((key.to_string(), pal().gold, 0.0, para));
                                lines.push((l, pal().text, key_w, -lh));
                            } else {
                                lines.push((l, pal().text, key_w, 0.0));
                            }
                        }
                    } else {
                        lines.push((key.to_string(), pal().gold, 0.0, para));
                        for l in self.wrap(what, f, w - 12.0 * s) {
                            lines.push((l, pal().text, 12.0 * s, 0.0));
                        }
                    }
                }
            }
            for (j, l) in self.wrap(p, f, w).into_iter().enumerate() {
                lines.push((l, pal().text, 0.0, if j == 0 { para } else { 0.0 }));
            }
        }
        let content = lines.iter().map(|l| lh + l.3).sum::<f32>() + 16.0 * s;
        let (r, mut y) = self.sheet(content);
        let (top, bot) = (r.y, r.y + r.h);
        for (t, c, indent, above) in &lines {
            y += above + lh;
            if y > top && y < bot + lh {
                self.text(t, r.x + 16.0 * s + indent, y - lh * 0.3, f, *c);
            }
        }
        // A tap anywhere shuts it; a drag scrolls.
        if (self.sheet_end(r, "How to play") || self.tap.is_some()) && can_close {
            self.screen = Screen::Game;
        }
    }

    fn panel(&self, w: f32, h: f32, title: &str) -> Rect {
        let s = self.s;
        let (sw, sh) = (screen_width(), screen_height());
        // The clock stops under a panel, so a game in progress is hidden too.
        let dark = if self.board.status == Status::Playing { 0.96 } else { 0.72 };
        draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.0, 0.0, 0.0, dark));
        let r = Rect::new(((sw - w) / 2.0).max(4.0).round(), ((sh - h) / 2.0).max(4.0).round(), w, h);
        draw_rectangle(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0, pal().frame_hl);
        draw_rectangle(r.x, r.y, r.w, r.h, pal().bar);
        self.text(title, r.x + 20.0 * s, r.y + 36.0 * s, 24.0 * s, pal().text);
        r
    }

    fn draw_menu(&mut self) {
        if self.touch {
            return self.draw_menu_touch();
        }
        let s = self.s;
        // A line of options, and a line of two boards.
        let (row, card, gap) = (38.0 * s, 50.0 * s, 6.0 * s);
        let cards = self.cards();
        let card_rows = cards.len().div_ceil(2) as f32;
        let r = self.panel(600.0 * s, 20.0 * s + card * card_rows + row * 11.1, "Boards and settings");
        let (x, w) = (r.x + 20.0 * s, r.w - 40.0 * s);
        let mut y = r.y + 56.0 * s;
        let small = 13.0 * s;

        let pw = (w - gap) / 2.0;
        for (k, (name, sub, best, cur)) in cards.into_iter().enumerate() {
            let rr = Rect::new(x + (k % 2) as f32 * (pw + gap), y + (k / 2) as f32 * card, pw, card - gap);
            let go = self.button(rr, "", cur);
            let (y1, y2) = (rr.y + 18.0 * s, rr.y + 36.0 * s);
            let ink = if cur { pal().text } else { pal().dim };
            let key = k.checked_sub(2).map_or(LEVEL_KEYS[k % 2].1, |k| PRESET_KEYS[k].1);
            self.text(key, rr.x + 12.0 * s, y1, 15.0 * s, ink);
            self.text(&name, rr.x + 34.0 * s, y1, 15.0 * s, pal().text);
            self.text(&sub, rr.x + 34.0 * s, y2, small, ink);
            if let Some(t) = best {
                let t = format!("best {}", fmt_time(t as f64));
                self.text(&t, rr.x + pw - self.tw(&t, small) - 12.0 * s, y1, small, pal().gold);
            }
            if go {
                self.play_card(k);
                return;
            }
        }
        y += card_rows * card;

        // Custom board.
        y += 8.0 * s;
        self.text("Custom board", x, y + small, small, pal().dim);
        y += 22.0 * s;
        let bh = row - 8.0 * s;
        let mut cx = x;
        let (mut dims, mut mines) = self.custom;
        for (k, name) in ["x", "y", "z", "w"].iter().enumerate() {
            self.text(name, cx, y + bh / 2.0 + 5.0 * s, 15.0 * s, pal().dim);
            cx += 14.0 * s;
            if self.button(Rect::new(cx, y, bh, bh), "-", false) && dims[k] > 1 {
                dims[k] -= 1;
            }
            cx += bh;
            self.ctext(&dims[k].to_string(), cx + 16.0 * s, y + bh / 2.0, 15.0 * s, pal().text);
            cx += 32.0 * s;
            if self.button(Rect::new(cx, y, bh, bh), "+", false) && dims[k] < MAX_SIDE {
                let mut d = dims;
                d[k] += 1;
                if d.iter().product::<usize>() <= MAX_CELLS {
                    dims = d;
                }
            }
            cx += bh + 16.0 * s;
        }
        y += row;
        cx = x;
        self.text("mines", cx, y + bh / 2.0 + 5.0 * s, 15.0 * s, pal().dim);
        cx += 50.0 * s;
        let mut m = mines as i64;
        for (l, d) in [("-10", -10i64), ("-", -1)] {
            let bw = if d.abs() > 1 { bh * 1.4 } else { bh };
            if self.button(Rect::new(cx, y, bw, bh), l, false) {
                m += d;
            }
            cx += bw + 4.0 * s;
        }
        self.ctext(&mines.to_string(), cx + 24.0 * s, y + bh / 2.0, 15.0 * s, pal().text);
        cx += 52.0 * s;
        for (l, d) in [("+", 1i64), ("+10", 10)] {
            let bw = if d > 1 { bh * 1.4 } else { bh };
            if self.button(Rect::new(cx, y, bw, bh), l, false) {
                m += d;
            }
            cx += bw + 4.0 * s;
        }
        mines = clamp_mines(dims, m.max(1) as usize);
        self.custom = (dims, mines);
        let n: usize = dims.iter().product();
        self.text(
            &format!("{} cells, {:.1}% mines", n, mines as f32 * 100.0 / n as f32),
            cx + 10.0 * s,
            y + bh / 2.0 + 5.0 * s,
            small,
            pal().dim,
        );
        if self.button(Rect::new(x + w - 110.0 * s, y, 110.0 * s, bh), "Play", false) {
            self.pick(dims, mines);
            return;
        }
        y += row + 10.0 * s;

        // Options.
        let opts = [
            ("No-guess boards: always solvable by logic", self.set.fair),
            ("Numbers show mines left to flag", self.set.delta),
            ("Cascade past numbers with all mines flagged", self.set.cascade),
            ("Animations", self.set.anim),
            ("Christmas theme", theme::xmas()),
        ];
        for (k, (l, on)) in opts.iter().enumerate() {
            let rr = Rect::new(x, y, bh, bh);
            let hit = self.button(rr, if *on { "x" } else { "" }, *on);
            self.text(l, x + bh + 10.0 * s, y + bh / 2.0 + 5.0 * s, 15.0 * s, pal().text);
            if hit {
                match k {
                    0 => self.set.fair = !on,
                    1 => self.set.delta = !on,
                    2 => self.set.cascade = !on,
                    3 => self.set.anim = !on,
                    _ => self.set_xmas(!on),
                }
                self.set.save();
            }
            y += row - 4.0 * s;
        }
        self.text("Text and button size", x + 3.0 * bh + 46.0 * s, y + bh / 2.0 + 5.0 * s, 15.0 * s, pal().text);
        let mut sc = self.set.scale;
        if self.button(Rect::new(x, y, bh, bh), "-", false) {
            sc -= 0.1;
        }
        self.ctext(&format!("{:.0}%", sc * 100.0), x + bh + 30.0 * s, y + bh / 2.0, 15.0 * s, pal().text);
        if self.button(Rect::new(x + bh + 60.0 * s, y, bh, bh), "+", false) {
            sc += 0.1;
        }
        if sc != self.set.scale {
            self.set.scale = sc.clamp(0.5, 3.0);
            self.set.save();
        }
        y += row + 6.0 * s;

        // A web page has nothing to quit: the player shuts the tab.
        let across = if plat::WEB { 2.0 } else { 3.0 };
        let half = (w - (across - 1.0) * 5.0 * s) / across;
        if self.button(Rect::new(x, y, half, bh), "Back to game (Esc)", false) {
            self.screen = Screen::Game;
        }
        if self.button(Rect::new(x + half + 5.0 * s, y, half, bh), "Restart this board (R)", false) {
            self.restart();
            self.screen = Screen::Game;
        }
        if !plat::WEB && self.button(Rect::new(x + 2.0 * (half + 5.0 * s), y, half, bh), "Quit (Ctrl+Q)", false) {
            self.quit = true;
        }
    }

    fn draw_help(&mut self, can_close: bool) {
        if self.touch {
            return self.draw_help_touch(can_close);
        }
        let s = self.s;
        const INTRO: [(&str, &str); 4] = [
            ("", "Each square grid is one slice of the 4D board."),
            ("", "Labels above the slices give z, labels to their left give w."),
            ("", "A number counts the mines among its neighbours: the 3x3 block around it,"),
            ("", "in its own slice and in each of the 8 slices around that slice."),
        ];
        const INTRO_FLAT: [(&str, &str); 1] = [("", "A number counts the mines among the 8 cells around it.")];
        const LINES: [(&str, &str); 24] = [
            ("", "Hover over a cell to highlight its neighbours."),
            ("", ""),
            ("Left click", "open a cell"),
            ("Right click", "flag or unflag a cell"),
            ("Left click a number with a dot", "open its unflagged neighbours"),
            ("Left click any other number", "flag its neighbours that must be mines"),
            ("Middle click or P", "pin a number to keep its neighbours highlighted"),
            ("Pin a second number", "highlight the neighbours only it has"),
            ("When those must be safe", "the second pin opens them"),
            ("Hold Shift", "dim every cell but the cursor's neighbours"),
            ("Wheel, + and -", "zoom"),
            ("Drag", "move the board"),
            ("Z or Home", "fit the board to the window"),
            ("Arrows, W A S D", "move the cursor along x and y, along z and w"),
            ("Space, F", "open, flag the cell at the cursor"),
            ("H", "show a safe cell, a mine or a wrong flag"),
            ("U or Ctrl+Z", "take back the last move, even a hit mine"),
            ("C", "switch numbers between all mines and mines left to flag"),
            ("N, R", "new game, restart this board"),
            ("Esc", "choose a board and change settings"),
            ("F11, Ctrl + and -", "full screen, text size"),
            ("", "Progressive boards add a mine after each win and drop one after each mine you hit."),
            ("", "A dot marks a number with all its mines flagged."),
            ("", "Games save automatically and resume at the next launch."),
        ];
        let lh = 24.0 * s;
        let intro = if self.flat() { &INTRO_FLAT[..] } else { &INTRO[..] };
        let r = self.panel(680.0 * s, 70.0 * s + lh * (intro.len() + LINES.len()) as f32, "How to play");
        let mut y = r.y + 68.0 * s;
        for &(k, v) in intro.iter().chain(&LINES) {
            let v = if self.flat() && k.starts_with("Arrows") { "move the cursor" } else { v };
            if k.is_empty() {
                self.text(v, r.x + 20.0 * s, y, 15.0 * s, pal().text);
            } else {
                self.text(k, r.x + 20.0 * s, y, 15.0 * s, pal().gold);
                self.text(v, r.x + 250.0 * s, y, 15.0 * s, pal().text);
            }
            y += lh;
        }
        if can_close && self.tap.is_some() {
            self.screen = Screen::Game;
        }
    }

    fn frame(&mut self) {
        let t0 = get_time();
        let auto = if screen_dpi_scale() <= 1.0 && screen_height() > 1500.0 { 2.0 } else { 1.0 };
        // Never so big that the menu and help panels fall off the window.
        let room = (screen_width() / 700.0).min(screen_height() / 750.0);
        let mut s = (auto * self.set.scale).min(room).max(0.4);
        let size = vec2(screen_width(), screen_height());
        if self.touch {
            // Test runs fix these; a phone reports them.
            if !self.fixed {
                self.density = plat::density();
                self.inset = plat::insets();
            }
            // Never so big that the short side holds less than 320 dp.
            let short = (size.x - self.inset[0] - self.inset[2]).min(size.y - self.inset[1] - self.inset[3]);
            // The size setting stops where it would stop doing anything.
            let most = ((short / 320.0 / self.density * 10.0).floor() / 10.0).max(0.5);
            if self.set.scale > most {
                self.set.scale = most;
            }
            s = (self.density * self.set.scale).min(short / 320.0).max(0.4);
        }
        if s != self.s || size != self.last_size {
            self.s = s;
            self.last_size = size;
            if !self.auto_fit {
                self.clamp_view();
            }
        }
        self.digits.prepare(MAX_ZOOM * NUM_SIZE * self.s);
        // A phone that turns keeps the cell in the middle of the view there.
        let (lm, tm, aw, ah) = self.area();
        let mid = vec2(lm + aw / 2.0, self.top_h() + tm + ah / 2.0);
        if self.touch && !self.auto_fit && self.mid != Vec2::ZERO {
            self.off += (mid - self.mid).round();
        }
        self.mid = mid;
        self.pick_flip();
        if self.auto_fit {
            self.fit();
        }
        self.poll_gen();
        if self.screen != self.shown {
            self.shown = self.screen;
            self.scroll = 0.0;
            self.fling = Vec2::ZERO;
            // A finger still down from the old screen does nothing on the new one.
            if let Some(f) = &mut self.finger {
                (f.fired, f.drag, f.board) = (true, false, false);
            }
        }
        // Desktop: a game in progress stops when the keyboard focus goes to another window.
        let focused = self.focus_watch.focused() && !self.force_away;
        let paused = !plat::ANDROID && !focused && self.board.status == Status::Playing && self.screen == Screen::Game;
        let was_paused = std::mem::replace(&mut self.paused, paused);
        let held = [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(is_mouse_button_down);
        if paused {
            (self.mute, self.paused_at) = (true, t0);
        } else if self.mute && !held && t0 - self.paused_at > 0.2 {
            // A click made as the board comes back was aimed at the cover, so it does nothing either.
            self.mute = false;
        }
        if self.mute {
            // Nothing can be seen, so nothing may be clicked. The view stays as it was.
            (self.tap, self.hover, self.press, self.finger, self.pinch) = (None, None, None, None, None);
        } else {
            self.pointers();
            self.input();
        }
        let dt = (t0 - self.last_frame).clamp(0.0, 0.05) as f32;
        if self.fling != Vec2::ZERO {
            // A flick carries the board, or a panel, on for a moment.
            if self.screen == Screen::Game {
                self.off += self.fling * dt;
                self.auto_fit = false;
            } else {
                self.scroll -= self.fling.y * dt;
            }
            self.fling *= (-5.0 * dt).exp();
            if self.fling.length() < 30.0 * self.s {
                self.fling = Vec2::ZERO;
                self.off = self.off.round();
            }
        }
        if let Some(g) = &self.glide {
            let t = ((t0 - g.t0) / 0.18).min(1.0) as f32;
            let (at, anchor, z) = (g.at, g.anchor, g.from * (g.to / g.from).powf(1.0 - (1.0 - t).powi(3)));
            self.zoom = self.snap(z);
            self.off = (at - anchor * self.zoom).round();
            if t >= 1.0 {
                self.glide = None;
            }
        }
        self.scroll = self.scroll.clamp(0.0, self.scroll_max);
        self.clamp_view();
        self.last_mouse = Vec2::from(mouse_position());
        if self.board.status == Status::Playing && self.screen == Screen::Game && plat::foreground() && !paused && !was_paused {
            // An idle game draws about once a second, so a long gap between frames is normal.
            // `get_frame_time` lags a frame behind, which would show each new second a frame late.
            self.elapsed += (t0 - self.last_frame).min(1.5);
        }
        self.last_frame = t0;

        clear_background(pal().bg);
        let festive = theme::xmas();
        let snow_t = t0 + self.clock;
        let wd = self.world() * self.zoom;
        // With no board on show, no flake has numbers to keep clear of.
        let board = if paused { Rect::new(0.0, 0.0, 0.0, 0.0) } else { Rect::new(self.off.x, self.off.y, wd.x, wd.y) };
        if festive {
            self.decor.sky();
            self.decor.snow(false, snow_t, self.s, board);
        }
        if paused {
            self.dots_live = false;
            self.draw_cover(snow_t);
        } else {
            self.draw_board();
        }
        if festive {
            self.decor.snow(true, snow_t, self.s, board);
        }
        // A press that opens a panel this frame must not also act inside it.
        let was = self.screen;
        self.draw_bars();
        match self.screen {
            Screen::Menu if was == Screen::Menu => self.draw_menu(),
            Screen::Menu => {}
            Screen::Help => self.draw_help(was == Screen::Help),
            Screen::Game => {}
        }
        self.frame_ms = self.frame_ms * 0.95 + (get_time() - t0) as f32 * 1000.0 * 0.05;
    }

    /// Seconds from the start of one frame to the wake-up for the next while nothing moves but the
    /// snow or the dots. None when neither shows: the game then sleeps until `next_wake`.
    fn idle_frame(&self) -> Option<f64> {
        if theme::xmas() {
            Some(SNOW_FRAME)
        } else if self.dots_live && self.screen == Screen::Game {
            Some(DOT_FRAME)
        } else {
            None
        }
    }

    /// Seconds until the picture next changes with no input. Zero means it is changing now.
    fn next_wake(&self) -> f64 {
        let now = get_time();
        let moving = self.gen.is_some()
            || (now as f32) < self.anim_until
            || (self.hint.is_some() && now as f32 - self.hint_at < HINT_PULSE)
            || self.press.is_some()
            || self.finger.is_some()
            || self.pinch.is_some()
            || self.glide.is_some()
            || self.fling != Vec2::ZERO
            || !get_keys_down().is_empty();
        if moving {
            return 0.0;
        }
        // Four times a second at least: the X server does not tell us when a covered window
        // comes back into view, so this is what repaints it.
        // A phone tells us when the game comes back into view, so it can sleep longer.
        let mut t: f64 = if plat::ANDROID { 30.0 } else { 0.25 };
        if self.board.status == Status::Playing && self.screen == Screen::Game {
            t = t.min(1.0 - self.elapsed.fract());
            if !plat::ANDROID {
                // No frame is drawn for a change of focus, so look for one ten times a second:
                // the clock then stops, or starts again, within a tenth of a second.
                t = t.min(0.1);
            }
        }
        if now < self.msg_until {
            t = t.min(self.msg_until - now);
        }
        t + 0.002
    }
}

/// Tells whether the game's window has the keyboard focus. Only the desktop asks.
///
/// miniquad passes on X11's focus events, but those also come when the focus has not moved: a
/// window manager that takes a key for itself, as dwm does for each of its shortcuts, grabs the
/// keyboard, and X tells the window its focus is gone until the key is let go. The game must not
/// pause for that. So while the events say the focus is here, this asks X which window has it and
/// keeps the answer as the game's own window. Once an event says the focus is gone, it is gone only
/// if X now names some other window, for a grab leaves the focus where it was.
struct FocusWatch {
    /// The id macroquad gave for hearing miniquad's events. None on a phone.
    events: Option<usize>,
    /// What the focus events say.
    here: bool,
    /// The window X named the last time the events said the focus was here, and the game's own
    /// window: the one X named twice running. A lone answer may come just after the focus left.
    last: Option<u64>,
    own: Option<u64>,
}

impl miniquad::EventHandler for FocusWatch {
    fn update(&mut self) {}
    fn draw(&mut self) {}
    fn window_minimized_event(&mut self) {
        self.here = false;
    }
    fn window_restored_event(&mut self) {
        self.here = true;
    }
}

impl FocusWatch {
    fn new() -> FocusWatch {
        let events = (!plat::ANDROID).then(macroquad::input::utils::register_input_subscriber);
        FocusWatch { events, here: true, last: None, own: None }
    }

    /// Call once a frame, from the thread that draws.
    fn focused(&mut self) -> bool {
        let Some(id) = self.events else { return true };
        macroquad::input::utils::repeat_all_miniquad_input(self, id);
        let now = x_focus();
        if self.here {
            if now.is_some() && now == self.last {
                self.own = now;
            }
            self.last = now;
            return true;
        }
        self.last = None;
        self.own.is_some() && now == self.own
    }
}

/// The window that has the keyboard focus, as X11 numbers it. None with no X11 to ask.
#[cfg(target_os = "linux")]
fn x_focus() -> Option<u64> {
    use macroquad::miniquad::native::module::Module;
    use std::ffi::{c_int, c_ulong, c_void};
    type Dpy = *mut c_void;
    type GetFocus = unsafe extern "C" fn(Dpy, *mut c_ulong, *mut c_int) -> c_int;
    thread_local! {
        // The game's own connection to the X server, and Xlib's call. Found on the first use.
        static X: Option<(Dpy, GetFocus)> = unsafe {
            (|| {
                let x11 = Module::load("libX11.so.6").ok()?;
                let gl = Module::load("libGL.so.1").ok()?;
                let current: unsafe extern "C" fn() -> Dpy = gl.get_symbol("glXGetCurrentDisplay").ok()?;
                let get: GetFocus = x11.get_symbol("XGetInputFocus").ok()?;
                // The libraries stay loaded for the life of the game.
                std::mem::forget((x11, gl));
                let dpy = current();
                (!dpy.is_null()).then_some((dpy, get))
            })()
        };
    }
    X.with(|x| {
        let (dpy, get) = (*x)?;
        let (mut win, mut revert): (c_ulong, c_int) = (0, 0);
        unsafe { get(dpy, &mut win, &mut revert) };
        Some(win as u64)
    })
}

#[cfg(not(target_os = "linux"))]
fn x_focus() -> Option<u64> {
    None
}

/// Wakes the sleeping event loop the given number of seconds from now. A newer call replaces the wait.
type Waker = Box<dyn Fn(f64)>;

/// Frames the game loop has begun. The waker on X11 reads it to tell whether its wake-up drew one.
static FRAMES: AtomicU32 = AtomicU32::new(0);
/// How long the waker on X11 gives a wake-up to start a frame before it sends another. Less than
/// one refresh of a 280 Hz screen, so a wake-up that was lost costs no frame on most screens.
#[cfg(target_os = "linux")]
const WAKE_AGAIN: Duration = Duration::from_millis(2);

/// Starts a thread that wakes the sleeping event loop a given number of seconds after each message.
///
/// With `blocking_event_loop`, miniquad on X11 sleeps in XNextEvent until an X event comes in, and
/// macroquad draws a frame only for the input events named in `update_on`. `schedule_update` from
/// another thread does not end that sleep, and it takes a lock the main loop reads with
/// `try_lock().unwrap()`, so it could crash the game. Instead this makes a hidden window on the
/// game's own X connection, and the thread sends it a press of mouse button 6 over a second
/// connection. miniquad does not check which window an event is for and reads the press as one
/// notch of sideways wheel, which this game does not use, and macroquad then draws a frame.
///
/// One press does not always draw a frame. miniquad counts the events that wait, and when no frame
/// is due it reads that many and one more. A press that comes in while a frame is still on its way
/// to the screen waits with the rest: miniquad reads it, notes that a frame is due, and then sleeps
/// for the one more, until the mouse moves. So the thread presses again every `WAKE_AGAIN` until
/// the game loop begins a frame. miniquad draws one frame however many presses it reads.
///
/// None means there is no X11 with GLX, and the caller must ask for every frame itself.
#[cfg(target_os = "linux")]
fn spawn_waker() -> Option<Waker> {
    use macroquad::miniquad::native::{linux_x11::libx11::XEvent, module::Module};
    use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
    type Dpy = *mut c_void;
    unsafe {
        let x11 = Module::load("libX11.so.6").ok()?;
        let gl = Module::load("libGL.so.1").ok()?;
        let current: unsafe extern "C" fn() -> Dpy = gl.get_symbol("glXGetCurrentDisplay").ok()?;
        let root: unsafe extern "C" fn(Dpy) -> c_ulong = x11.get_symbol("XDefaultRootWindow").ok()?;
        let create: unsafe extern "C" fn(Dpy, c_ulong, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> c_ulong =
            x11.get_symbol("XCreateSimpleWindow").ok()?;
        let open: unsafe extern "C" fn(*const c_char) -> Dpy = x11.get_symbol("XOpenDisplay").ok()?;
        let send: unsafe extern "C" fn(Dpy, c_ulong, c_int, c_long, *mut XEvent) -> c_int =
            x11.get_symbol("XSendEvent").ok()?;
        let flush: unsafe extern "C" fn(Dpy) -> c_int = x11.get_symbol("XFlush").ok()?;
        // The libraries stay loaded for the life of the game.
        std::mem::forget((x11, gl));
        let (main, own) = (current(), open(std::ptr::null()) as usize);
        if main.is_null() || own == 0 {
            return None;
        }
        // Never mapped, so never seen. The X server sends an event with no mask to the window's maker.
        let win = create(main, root(main), 0, 0, 1, 1, 0, 0, 0);
        flush(main);
        let (tx, rx) = mpsc::channel::<f64>();
        std::thread::spawn(move || {
            let mut ev: XEvent = std::mem::zeroed();
            ev.xbutton.type_0 = 4;
            ev.xbutton.window = win;
            ev.xbutton.button = 6;
            let mut wake = move || {
                send(own as Dpy, win, 0, 0, &mut ev);
                flush(own as Dpy);
            };
            // What the thread waits for: a message, the moment to wake the loop, or the frame that
            // the wake-up is for. The last holds the count of frames from before the wake-up.
            enum Wait {
                Message,
                Timer(f64),
                Frame(u32),
            }
            let mut wait = Wait::Message;
            loop {
                wait = match wait {
                    Wait::Message => match rx.recv() {
                        Ok(s) => Wait::Timer(s),
                        Err(_) => return,
                    },
                    // A newer message replaces the wait.
                    Wait::Timer(s) => match rx.recv_timeout(Duration::from_secs_f64(s)) {
                        Ok(s) => Wait::Timer(s),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            let n = FRAMES.load(Relaxed);
                            wake();
                            Wait::Frame(n)
                        }
                        Err(_) => return,
                    },
                    // No frame yet. miniquad may have read the press and gone back to sleep, so press again.
                    Wait::Frame(n) => match rx.recv_timeout(WAKE_AGAIN) {
                        Ok(s) => Wait::Timer(s),
                        Err(mpsc::RecvTimeoutError::Timeout) if FRAMES.load(Relaxed) == n => {
                            wake();
                            Wait::Frame(n)
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => Wait::Message,
                        Err(_) => return,
                    },
                };
            }
        });
        Some(Box::new(move |s| {
            let _ = tx.send(s);
        }))
    }
}

/// On Android another thread may ask for a frame. `plat::ask_frame` does not ask while the game
/// is in the background: with no surface to draw on, the request would keep the render thread busy.
#[cfg(target_os = "android")]
fn spawn_waker() -> Option<Waker> {
    let (tx, rx) = mpsc::channel::<f64>();
    std::thread::spawn(move || {
        let mut wait = None;
        loop {
            wait = match wait {
                None => match rx.recv() {
                    Ok(s) => Some(s),
                    Err(_) => return,
                },
                Some(s) => match rx.recv_timeout(Duration::from_secs_f64(s)) {
                    Ok(s) => Some(s),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        plat::ask_frame();
                        None
                    }
                    Err(_) => return,
                },
            };
        }
    });
    Some(Box::new(move |s| {
        let _ = tx.send(s);
    }))
}

/// A web page has no thread to do the waiting: the browser's own timer asks for the frame.
#[cfg(target_arch = "wasm32")]
fn spawn_waker() -> Option<Waker> {
    Some(Box::new(plat::wake_in))
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_arch = "wasm32")))]
fn spawn_waker() -> Option<Waker> {
    None
}

/// Seconds from the start of one frame of falling snow to the wake-up for the next, so that the
/// game still sleeps most of the time.
///
/// On the desktop it is shorter than one refresh of a 60 Hz or 75 Hz screen. The frame then waits
/// for the refresh, and the snow keeps step with the screen. A faster screen gets 80 frames a second.
/// Those fall unevenly on its refreshes, by 2 ms at most, in which the fastest flake moves a tenth of
/// a pixel. A phone draws a frame as soon as it is asked, so there the gap is a sixtieth of a second.
/// A browser draws a frame it is asked for at the next refresh, and its timer is too rough to aim
/// between two of them. So a web page asks at once, and the snow moves on every refresh.
const SNOW_FRAME: f64 = if plat::ANDROID {
    1.0 / 60.0
} else if plat::WEB {
    0.0
} else {
    0.0125
};

/// The same for the dots on numbers that are ready to open their neighbours. They move slowly, so
/// 30 frames a second show them well and the game sleeps twice as long.
const DOT_FRAME: f64 = 1.0 / 30.0;
/// Seconds for a dot to swell and shrink once.
const DOT_BEAT: f64 = 1.6;

/// Sleep between frames when nothing moves. SWEEPER_NO_SLEEP=1 turns that off and redraws every frame.
fn sleeps() -> bool {
    (cfg!(target_os = "linux") || plat::ANDROID || plat::WEB) && std::env::var_os("SWEEPER_NO_SLEEP").is_none()
}

fn conf() -> macroquad::conf::Conf {
    // --size WxH, for tests.
    let args: Vec<String> = std::env::args().collect();
    let size = args.iter().position(|a| a == "--size").and_then(|i| args.get(i + 1));
    let size: Vec<i32> = size.map_or(vec![], |v| v.split('x').filter_map(|p| p.parse().ok()).collect());
    let (w, h) = if size.len() == 2 { (size[0], size[1]) } else { (1400, 900) };
    macroquad::conf::Conf {
        miniquad_conf: Conf {
            window_title: "Hypersweep".to_string(),
            window_width: w,
            window_height: h,
            high_dpi: true,
            window_resizable: true,
            platform: miniquad::conf::Platform {
                // Sleep until there is input. See `spawn_waker` and the end of the main loop.
                blocking_event_loop: sleeps(),
                ..Default::default()
            },
            ..Default::default()
        },
        // On a phone the fingers ask for frames themselves, at most one at a time: see
        // `plat::take_touches`. A request from macroquad for each touch would pile up.
        update_on: Some(macroquad::conf::UpdateTrigger {
            key_down: true,
            mouse_down: !plat::ANDROID,
            mouse_up: !plat::ANDROID,
            mouse_motion: !plat::ANDROID,
            mouse_wheel: true,
            touch: !plat::ANDROID,
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[macroquad::main(conf)]
async fn main() {
    let font = || load_ttf_font_from_bytes(include_bytes!("../assets/font.ttf")).expect("font");
    let mut app = App::new(font(), font());

    // Test hooks: --rail left|right, --preset N, --level 4d|2d[:N] (progressive mode, at level N), --boom (open a mine
    // after --autoplay), --dims AxBxCxD, --mines N, --autoplay STEPS, --open PCT, --zoom Z, --size WxH,
    // --bench zoom|drag, --cap HZ, --secs S, --screen menu|help, --shot FILE, --idle (sleep as in normal play).
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let num = |name: &str| arg(name).and_then(|v| v.parse::<f64>().ok());
    if let Some(p) = arg("--preset").and_then(|p| p.parse::<usize>().ok()) {
        let p = &PRESETS[p.clamp(1, PRESETS.len()) - 1];
        app.pick(p.dims, p.mines);
    }
    if let Some(l) = arg("--level") {
        let (kind, n) = l.split_once(':').unwrap_or((&l, "1"));
        let flat = kind == "2d";
        app.set.level[flat as usize] = n.parse::<usize>().unwrap_or(1).max(1) - 1;
        app.play_level(flat);
    }
    if let Some(d) = arg("--dims") {
        let d: Vec<usize> = d.split('x').filter_map(|p| p.parse().ok()).collect();
        if d.len() == 4 && d.iter().product::<usize>() <= MAX_CELLS {
            let t0 = std::time::Instant::now();
            app.pick([d[0], d[1], d[2], d[3]], num("--mines").unwrap_or(1.0) as usize);
            eprintln!("new_game {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    if let Some(d) = arg("--size") {
        let d: Vec<f32> = d.split('x').filter_map(|p| p.parse().ok()).collect();
        request_new_screen_size(d[0], d[1]);
    }
    // --theme pine|xmas picks the colours, and --clock S looks at the snow S seconds on.
    if let Some(t) = arg("--theme") {
        app.set_xmas(t == "xmas");
    }
    app.clock = num("--clock").unwrap_or(0.0);
    if let Some(r) = arg("--rail") {
        app.set.rail_left = r != "right";
    }
    // --away shows the game as it is with the keyboard focus elsewhere.
    app.force_away = args.iter().any(|a| a == "--away");
    // Phone tests: --touch, --density D, --insets L,T,R,B, and --touches "T d|u ID X Y; ..." for fingers
    // that go down (or move) and up T seconds after the board is ready.
    if arg("--density").is_some() || arg("--insets").is_some() {
        app.fixed = true;
        app.density = num("--density").unwrap_or(1.0) as f32;
        let v: Vec<f32> = arg("--insets").unwrap_or_default().split(',').filter_map(|p| p.parse().ok()).collect();
        if v.len() == 4 {
            app.inset = [v[0], v[1], v[2], v[3]];
        }
    }
    for e in arg("--touches").unwrap_or_default().split(';') {
        let p: Vec<&str> = e.split_whitespace().collect();
        if let [t, kind, id, x, y] = p[..] {
            if let (Ok(t), Ok(id), Ok(x), Ok(y)) = (t.parse(), id.parse(), x.parse(), y.parse()) {
                app.script.push((t, kind.chars().next().unwrap_or('d'), id, vec2(x, y)));
            }
        }
    }
    let mut autoplay = arg("--autoplay").and_then(|p| p.parse::<i32>().ok()).unwrap_or(-1);
    let shot = arg("--shot");
    let (bench, cap, secs) = (arg("--bench"), num("--cap"), num("--secs"));
    let mut ready_at = if autoplay < 0 { Some(get_time()) } else { None };
    if autoplay < 0 {
        match arg("--screen").as_deref() {
            Some("menu") => app.screen = Screen::Menu,
            Some("help") => app.screen = Screen::Help,
            _ => {}
        }
    }
    let (mut frames, mut loop_ms) = (0u32, 0.0f64);
    let (mut seen, mut sum_ms, mut max_ms, mut zoom_up, mut drag_from) = (0u32, 0.0f64, 0.0f64, true, None);
    let mut last = get_time();
    let mut spread = [0u32; 16];
    let waker = if sleeps() { spawn_waker() } else { None };
    let hooks = !args.iter().any(|a| a == "--idle") && (shot.is_some() || secs.is_some() || bench.is_some());
    let mut settled = false;

    loop {
        plat::frame_began();
        FRAMES.fetch_add(1, Relaxed);
        if autoplay >= 0 && app.gen.is_none() {
            let g = app.board.grid.clone();
            if !app.board.placed {
                app.act_reveal(g.index(g.dims.map(|d| d / 2)));
            } else if autoplay > 0 {
                autoplay -= 1;
                let d = deduce(&app.board);
                for m in d.mines.into_iter().take(autoplay as usize * 3) {
                    if app.board.state[m as usize] == HIDDEN {
                        app.act_flag(m as usize);
                    }
                }
                for c in d.safe.into_iter().take(4) {
                    app.act_reveal(c as usize);
                }
            } else {
                autoplay = -1;
                ready_at = Some(get_time());
                app.focus = Some(g.index(g.dims.map(|d| d / 2)));
                if let Some(pct) = num("--open") {
                    let mut out = vec![];
                    for i in 0..g.n {
                        if !app.board.mine[i] && (((i * 7919) % 100) as f64) < pct {
                            app.board.reveal(i, &mut out);
                        }
                    }
                }
                if let Some(z) = num("--zoom") {
                    app.zoom = z as f32;
                    app.auto_fit = false;
                }
                if args.iter().any(|a| a == "--boom") {
                    if let Some(m) = (0..g.n).find(|&i| app.board.mine[i] && app.board.state[i] == HIDDEN) {
                        app.act_reveal(m);
                    }
                }
                // --pins A,B: pin two cells by index.
                if let Some(v) = arg("--pins") {
                    for c in v.split(',').filter_map(|c| c.parse::<usize>().ok()).filter(|&c| c < g.n) {
                        app.toggle_pin(c);
                    }
                }
                match arg("--screen").as_deref() {
                    Some("menu") => app.screen = Screen::Menu,
                    Some("help") => app.screen = Screen::Help,
                    _ => {}
                }
            }
        }
        if app.script_t0.is_none() {
            app.script_t0 = ready_at;
        }
        if ready_at.is_some() {
            let centre = vec2(screen_width() / 2.0, screen_height() / 2.0);
            match bench.as_deref() {
                Some("zoom") => {
                    zoom_up = if app.zoom >= 90.0 { false } else if app.zoom <= 4.0 { true } else { zoom_up };
                    app.zoom_at(centre, if zoom_up { 1.2 } else { 1.0 / 1.2 });
                }
                Some("drag") => {
                    let (t, at) = (get_time(), *drag_from.get_or_insert(app.off));
                    app.off = at + vec2((t * 3.0).sin() as f32 * 300.0, (t * 2.0).cos() as f32 * 200.0 - 200.0).round();
                    app.auto_fit = false;
                }
                _ => {}
            }
        }
        app.frame();
        frames += 1;
        if let Some(hz) = cap {
            let left = 1.0 / hz - (get_time() - last);
            if left > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(left));
            }
        }
        let t = get_time();
        loop_ms = loop_ms * 0.98 + (t - last) * 1000.0 * 0.02;
        if ready_at.map_or(false, |r| t > r + 0.2) {
            seen += 1;
            sum_ms += (t - last) * 1000.0;
            spread[(((t - last) * 500.0) as usize).min(spread.len() - 1)] += 1;
            max_ms = max_ms.max((t - last) * 1000.0);
        }
        last = t;
        if let (true, Some(r)) = (shot.is_some() || secs.is_some(), ready_at) {
            if t > r + secs.unwrap_or(1.0) {
                if let Some(path) = &shot {
                    get_screen_data().export_png(path);
                }
                eprintln!("frames {frames}, whole loop {loop_ms:.3} ms, update+draw calls {:.3} ms", app.frame_ms);
                let b = &app.board;
                eprintln!(
                    "state: flags {} open {} lost {} focus {:?} pins {:?} {:?} off {} {} screen {} scroll {} paused {} clock {:.2} focus events {}",
                    b.flags, b.revealed, b.status == Status::Lost, app.focus, app.pin, app.pin2, app.off.x, app.off.y, app.screen as u8, app.scroll, app.paused, app.elapsed, app.focus_watch.here
                );
                eprintln!("after ready: {seen} frames, mean {:.3} ms, worst {max_ms:.3} ms, zoom {}", sum_ms / seen.max(1) as f64, app.zoom);
                // How many frames took 0 to 2 ms, 2 to 4 ms and so on. The last count is 30 ms and up.
                eprintln!("frame times in 2 ms steps: {spread:?}");
                break;
            }
        }
        // An Android app does not quit itself, and nor does a web page: a loop that ends would
        // leave a frozen screen.
        if app.quit && !plat::ANDROID && !plat::WEB {
            app.save_game();
            break;
        }
        // Sleep until input comes or the picture is due to change. Draw one more frame first, so that
        // what a click or key changed late in a frame gets shown.
        let wait = if hooks || autoplay >= 0 { 0.0 } else { app.next_wake() };
        match &waker {
            // In the background there is nothing to draw on. Coming back draws a frame by itself.
            _ if !plat::foreground() => {}
            // Nothing moves but the snow or the dots: sleep between their frames.
            Some(w) if wait > 0.0 && app.idle_frame().is_some() => {
                let left = app.idle_frame().unwrap_or(0.0) - (get_time() - app.last_frame);
                if left > 0.0005 {
                    w(left.min(wait));
                } else {
                    plat::ask_frame();
                }
            }
            Some(w) if wait > 0.0 && settled => w(wait),
            _ => plat::ask_frame(),
        }
        settled = wait > 0.0 && !settled;
        next_frame().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_add_a_mine_and_pass_the_presets() {
        for flat in [false, true] {
            let mut last = level_board(flat, 0);
            let mut met = vec![last];
            for level in 1..250 {
                let (dims, mines) = level_board(flat, level);
                assert_eq!(mines, last.1 + 1, "level {level}");
                assert!((0..4).all(|k| dims[k] >= last.0[k]), "level {level} shrank");
                // Only the largest board takes more mines than it has room for.
                assert!(mines <= level_room(flat, dims.iter().product()) || level_grow(flat, dims).is_none());
                last = (dims, mines);
                met.push(last);
            }
            for p in PRESETS.iter().filter(|p| is_flat(p.dims) == flat) {
                let cube = flat || p.dims.iter().all(|&d| d == p.dims[0]);
                assert!(!cube || met.contains(&(p.dims, p.mines)), "{} is not a level", p.name);
            }
        }
    }

    #[test]
    fn digits_have_a_size_for_every_zoom() {
        for (dpi, top) in [(1.0, 76.8), (1.0, 211.2), (2.0, 76.8), (3.0, 76.8), (1.0, 900.0)] {
            let sizes = Digits::ladder(dpi, top);
            assert!(sizes.len() < 70, "{}", sizes.len());
            assert!(sizes.windows(2).all(|w| w[0] < w[1]));
            for size in 1..=(top.min(Digits::MOST / dpi) as u16) {
                let (k, scale) = Digits::pick(&sizes, size as f32);
                assert!(k >= size && scale > 0.85, "{size} from {k}");
                assert!(size as f32 * dpi > Digits::EXACT || k == size, "{size} from {k}");
            }
        }
    }

    #[test]
    fn levels_stop_at_the_largest_board() {
        for flat in [false, true] {
            let (dims, mines) = level_board(flat, 1_000_000);
            assert!(level_grow(flat, dims).is_none());
            assert_eq!(mines, clamp_mines(dims, usize::MAX));
        }
    }
}
