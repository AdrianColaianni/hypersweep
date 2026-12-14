mod board;
mod solver;

use board::*;
use macroquad::prelude::*;
use solver::{deduce, generate, Generated};
use std::collections::HashMap;
use std::sync::{mpsc, Arc};
use std::time::Duration;

const fn rgb(h: u32) -> Color {
    Color {
        r: ((h >> 16) & 255) as f32 / 255.0,
        g: ((h >> 8) & 255) as f32 / 255.0,
        b: (h & 255) as f32 / 255.0,
        a: 1.0,
    }
}

fn alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::new(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, 1.0)
}

const BG: Color = rgb(0x191724);
const BAR: Color = rgb(0x1f1d2e);
const FRAME: Color = rgb(0x26233a);
const FRAME_HL: Color = rgb(0x524f67);
const HID: Color = rgb(0x524f67);
const HID_HL: Color = rgb(0x7c7896);
const REV: Color = rgb(0x1f1d2e);
const REV_HL: Color = rgb(0x393552);
const HID_PIN: Color = rgb(0xa58a6c);
const HID_BOTH: Color = rgb(0x9b86bd);
const REV_PIN: Color = rgb(0x40362f);
const REV_BOTH: Color = rgb(0x3d3358);
const BLOCK: Color = rgb(0x9ccfd8);
const PIN: Color = rgb(0xf6c177);
const DOT: Color = rgb(0x3e8fb0);
const PRESSED: Color = rgb(0x2a273f);
const TEXT: Color = rgb(0xe0def4);
const DIM: Color = rgb(0x908caa);
const GOLD: Color = rgb(0xf6c177);
const RED: Color = rgb(0xeb6f92);
const GREEN: Color = rgb(0x9ccfd8);
const BTN: Color = rgb(0x26233a);
const BTN_HOT: Color = rgb(0x403d52);
const NUM: [Color; 8] = [
    rgb(0x9ccfd8),
    rgb(0x3e8fb0),
    rgb(0xeb6f92),
    rgb(0xc4a7e7),
    rgb(0xf6c177),
    rgb(0xebbcba),
    rgb(0xea9a97),
    rgb(0x908caa),
];

/// Colour of a number. Past 8 the colours would repeat, so those go white.
fn num_col(v: i32) -> Color {
    if v > 8 {
        TEXT
    } else {
        NUM[(v as usize - 1) % 8]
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

const PRESETS: [Preset; 8] = [
    Preset { name: "Intro", dims: [4, 4, 4, 4], mines: 6 },
    Preset { name: "Easy", dims: [6, 6, 4, 4], mines: 17 },
    Preset { name: "Medium", dims: [6, 6, 6, 4], mines: 35 },
    Preset { name: "Hard", dims: [6, 6, 6, 6], mines: 65 },
    Preset { name: "Expert", dims: [7, 7, 7, 7], mines: 144 },
    Preset { name: "Huge", dims: [10, 10, 10, 6], mines: 360 },
    Preset { name: "3D", dims: [7, 7, 7, 1], mines: 27 },
    Preset { name: "3D Hard", dims: [10, 10, 10, 1], mines: 120 },
];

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

struct Settings {
    dims: [usize; 4],
    mines: usize,
    fair: bool,
    delta: bool,
    anim: bool,
    scale: f32,
    best: HashMap<String, f32>,
    /// Test runs must not touch the player's files.
    readonly: bool,
    first_run: bool,
}

fn config_path() -> std::path::PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("sweeper4d").join("config")
}

impl Settings {
    fn load() -> Settings {
        let mut s = Settings {
            dims: PRESETS[0].dims,
            mines: PRESETS[0].mines,
            fair: true,
            delta: true,
            anim: true,
            scale: 1.0,
            best: HashMap::new(),
            readonly: std::env::args().any(|a| ["--shot", "--preset", "--dims", "--bench", "--secs"].contains(&a.as_str())),
            first_run: false,
        };
        let Ok(text) = std::fs::read_to_string(config_path()) else {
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
                "anim" => s.anim = v == "1",
                "scale" => s.scale = v.parse::<f32>().ok().filter(|x| x.is_finite()).unwrap_or(1.0).clamp(0.5, 3.0),
                _ => {
                    let t = v.parse::<f32>().ok().filter(|t| t.is_finite() && *t >= 0.0);
                    if let (Some(key), Some(t)) = (k.strip_prefix("best."), t) {
                        s.best.insert(key.to_string(), t);
                    }
                }
            }
        }
        s.mines = clamp_mines(s.dims, s.mines);
        s
    }

    fn save(&self) {
        if self.readonly {
            return;
        }
        let d = self.dims;
        let mut out = format!(
            "dims={}x{}x{}x{}\nmines={}\nfair={}\ndelta={}\nanim={}\nscale={}\n",
            d[0], d[1], d[2], d[3], self.mines, self.fair as u8, self.delta as u8, self.anim as u8, self.scale
        );
        let mut keys: Vec<_> = self.best.iter().collect();
        keys.sort_by(|a, b| a.0.cmp(b.0));
        for (k, v) in keys {
            out += &format!("best.{k}={v}\n");
        }
        let path = config_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, out);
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

struct App {
    font: Font,
    set: Settings,
    board: Board,
    seed: u64,
    gen: Option<(mpsc::Receiver<Generated>, usize)>,
    /// None until mines are placed; then whether logic alone can clear the board.
    fair: Option<bool>,
    undo: Vec<Snapshot>,
    assisted: bool,
    elapsed: f64,
    last_frame: f64,
    new_best: bool,

    zoom: f32,
    off: Vec2,
    auto_fit: bool,
    last_size: Vec2,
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
    pin_hl: Vec<bool>,
    pin_for: Option<usize>,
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
}

impl App {
    fn new(font: Font) -> App {
        let set = Settings::load();
        let grid = Arc::new(Grid::new(set.dims));
        let n = grid.n;
        let custom = (set.dims, set.mines);
        let mut app = App {
            font,
            board: Board::new(grid, set.mines),
            set,
            seed: 0,
            gen: None,
            fair: None,
            undo: vec![],
            assisted: false,
            elapsed: 0.0,
            last_frame: 0.0,
            new_best: false,
            zoom: 32.0,
            off: Vec2::ZERO,
            auto_fit: true,
            last_size: Vec2::ZERO,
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
            pin_hl: vec![false; n],
            pin_for: None,
            confirm_new: 0.0,
            msg: String::new(),
            msg_until: 0.0,
            screen: Screen::Game,
            custom,
            nums: (0..=80).map(|i| i.to_string()).collect(),
            quit: false,
            frame_ms: 0.0,
            show_perf: false,
        };
        app.load_game();
        if app.set.first_run {
            app.msg = "Point at a cell: the cells that light up are the ones it touches. F1 shows all the rules.".to_string();
            app.msg_until = get_time() + 20.0;
        }
        app
    }

    // ---------- saved game ----------

    fn save_path() -> std::path::PathBuf {
        config_path().with_file_name("save")
    }

    /// Writes the game in progress, or removes the file when there is none.
    fn save_game(&self) {
        if self.set.readonly {
            return;
        }
        let b = &self.board;
        if !b.placed || b.over() || b.revealed == 0 {
            let _ = std::fs::remove_file(Self::save_path());
            return;
        }
        let d = b.grid.dims;
        let mut out = format!(
            "1 {} {} {} {} {} {} {} {}\n",
            d[0],
            d[1],
            d[2],
            d[3],
            self.elapsed,
            self.assisted as u8,
            (self.fair == Some(true)) as u8,
            self.first.map_or(-1, |f| f as i64)
        );
        out.extend(b.mine.iter().map(|&m| if m { '1' } else { '0' }));
        out.push('\n');
        out.extend(b.state.iter().map(|&c| (b'0' + c) as char));
        out.push('\n');
        let path = Self::save_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, out);
    }

    /// Picks up the game left open last time. A file that does not add up is ignored.
    fn load_game(&mut self) -> Option<()> {
        if self.set.readonly {
            return None;
        }
        let text = std::fs::read_to_string(Self::save_path()).ok()?;
        let mut lines = text.lines();
        let head: Vec<&str> = lines.next()?.split(' ').collect();
        if head.len() != 9 || head[0] != "1" {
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
        self.pin_hl = vec![false; n];
        self.elapsed = elapsed;
        self.assisted = head[6] == "1";
        self.fair = Some(head[7] == "1");
        self.first = head[8].parse::<usize>().ok().filter(|&f| f < n);
        self.msg = "Picked up your last game. N starts a new one.".to_string();
        self.msg_until = get_time() + 6.0;
        Some(())
    }

    // ---------- game flow ----------

    fn new_game(&mut self, dims: [usize; 4], mines: usize) {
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
        self.pin_hl = vec![false; n];
        self.pin_for = None;
        self.first = None;
        self.confirm_new = 0.0;
        self.gen = None;
        self.fair = None;
        self.undo.clear();
        self.assisted = false;
        self.elapsed = 0.0;
        self.new_best = false;
        self.hint = None;
        self.press = None;
        self.msg_until = 0.0;
        self.screen = Screen::Game;
        if (dims, mines) != (self.set.dims, self.set.mines) {
            self.set.dims = dims;
            self.set.mines = mines;
            self.set.save();
        }
        self.custom = (dims, mines);
        self.save_game();
    }

    /// New game with the same settings. A game in progress needs a second ask.
    fn ask_new(&mut self) {
        let busy = self.board.status == Status::Playing && self.board.revealed > 0;
        if busy && get_time() > self.confirm_new {
            self.say("Game in progress. Press N again to drop it and start a new one.");
            self.confirm_new = get_time() + 4.0;
        } else {
            self.new_game(self.set.dims, self.set.mines);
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
        self.say("Same board again. Best times do not count on a replay.");
        self.save_game();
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
            self.seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64);
            let seed = self.seed;
            std::thread::spawn(move || {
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
        let mut out = vec![];
        let changed = if self.board.state[i] == REVEALED {
            self.board.chord(i, &mut out)
        } else {
            self.board.reveal(i, &mut out)
        };
        if changed {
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
                let mut out = vec![];
                self.board.reveal(first, &mut out);
                self.after_move(&out);
                if self.set.fair && !g.fair {
                    self.say("No fully logical board found in time. This one may need a guess.");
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
                    self.say("Mine undone. This game no longer counts for a best time.");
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
            self.say("Open any cell to start. The first click is always safe.");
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
            Some((i, HintKind::WrongFlag, None, "Hint: this flag is wrong. The cell is safe."))
        } else if let Some(i) = near(&mut d.safe.iter().copied().filter(|&i| proof(i as usize, false).is_some())) {
            let m = "Hint: this cell is safe. The outlined number already has all its mines flagged.";
            Some((i, HintKind::Safe, proof(i, false), m))
        } else if let Some(i) = near(&mut d.mines.iter().copied().filter(hidden).filter(|&i| proof(i as usize, true).is_some())) {
            let m = "Hint: this cell is a mine. Every hidden cell around the outlined number must be one.";
            Some((i, HintKind::Mine, proof(i, true), m))
        } else if let Some(i) = near(&mut d.safe.iter().copied()) {
            Some((i, HintKind::Safe, None, "Hint: this cell is safe. It takes two numbers, or mines not yet flagged, to see why."))
        } else if let Some(i) = near(&mut d.mines.iter().copied().filter(hidden)) {
            Some((i, HintKind::Mine, None, "Hint: this cell is a mine. It takes two numbers together to see why."))
        } else {
            d.guess.map(|i| (i as usize, HintKind::Guess, None, "No sure move. This cell is the best guess."))
        };
        match pick {
            Some((i, kind, why, m)) => {
                self.hint = Some((i, kind, why));
                self.hint_at = get_time() as f32;
                self.assisted = true;
                self.say(m);
                self.ensure_visible(i);
                self.save_game();
            }
            None => self.say("No hint found."),
        }
    }

    // ---------- view ----------

    fn top_h(&self) -> f32 {
        46.0 * self.s
    }
    fn bot_h(&self) -> f32 {
        28.0 * self.s
    }

    fn world(&self) -> Vec2 {
        let [x, y, z, w] = self.board.grid.dims.map(|d| d as f32);
        vec2(z * x + (z - 1.0) * GAP, w * y + (w - 1.0) * GAP)
    }

    fn snap(&self, z: f32) -> f32 {
        let d = screen_dpi_scale().max(1.0);
        ((z * d).floor() / d).max(1.0 / d)
    }

    fn fit(&mut self) {
        let s = self.s;
        let (lm, tm, m) = (40.0 * s, 26.0 * s, 14.0 * s);
        let aw = screen_width() - lm - m;
        let ah = screen_height() - self.top_h() - self.bot_h() - tm - m;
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
        let (lo, hi) = (self.zoom.min(3.0), self.snap(128.0 * self.s));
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
        self.off.x = self.off.x.min(screen_width() - keep).max(keep - wd.x);
        self.off.y = self.off.y.min(screen_height() - self.bot_h() - keep).max(self.top_h() + keep - wd.y);
    }

    fn cell_pos(&self, i: usize) -> Vec2 {
        let d = self.board.grid.dims;
        let c = self.board.grid.coords(i);
        self.off
            + vec2(
                c[2] as f32 * (d[0] as f32 + GAP) + c[0] as f32,
                c[3] as f32 * (d[1] as f32 + GAP) + c[1] as f32,
            ) * self.zoom
    }

    fn cell_at(&self, p: Vec2) -> Option<usize> {
        let d = self.board.grid.dims;
        let u = (p - self.off) / self.zoom;
        if u.x < 0.0 || u.y < 0.0 {
            return None;
        }
        let (sx, sy) = (d[0] as f32 + GAP, d[1] as f32 + GAP);
        let (z, w) = ((u.x / sx).floor(), (u.y / sy).floor());
        let (x, y) = ((u.x - z * sx).floor() as usize, (u.y - w * sy).floor() as usize);
        let (z, w) = (z as usize, w as usize);
        (x < d[0] && y < d[1] && z < d[2] && w < d[3]).then(|| self.board.grid.index([x, y, z, w]))
    }

    fn ensure_visible(&mut self, i: usize) {
        if self.auto_fit {
            // The whole board is in view.
            return;
        }
        let p = self.cell_pos(i);
        let m = self.zoom * 0.5;
        let (l, r) = (m, screen_width() - m - self.zoom);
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

    fn input(&mut self) {
        let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
        if is_key_pressed(KeyCode::F11) {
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
        if is_key_pressed(KeyCode::Escape) {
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
            use KeyCode::*;
            const KEYS: [KeyCode; 8] = [Key1, Key2, Key3, Key4, Key5, Key6, Key7, Key8];
            for (k, p) in KEYS.iter().zip(PRESETS.iter()) {
                if is_key_pressed(*k) {
                    self.new_game(p.dims, p.mines);
                }
            }
        }
        if self.screen != Screen::Game {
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
                "Numbers show mines still to find (count minus flags)."
            } else {
                "Numbers show the full mine count."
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
                self.pin = if self.pin == Some(f) { None } else { Some(f) };
            }
        }

        // Mouse on the board.
        let m = Vec2::from(mouse_position());
        let on_board = m.y > self.top_h() && m.y < screen_height() - self.bot_h();
        let wheel = mouse_wheel().1;
        if wheel != 0.0 && on_board {
            self.zoom_at(m, if wheel > 0.0 { 1.2 } else { 1.0 / 1.2 });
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
                        _ => self.pin = if self.pin == Some(c) { None } else { Some(c) },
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

    fn button(&self, r: Rect, label: &str, on: bool) -> bool {
        let hot = r.contains(Vec2::from(mouse_position()));
        let bg = if on {
            rgb(0x31748f)
        } else if hot {
            BTN_HOT
        } else {
            BTN
        };
        draw_rectangle(r.x.round(), r.y.round(), r.w.round(), r.h.round(), bg);
        self.ctext(label, r.x + r.w / 2.0, r.y + r.h / 2.0, 15.0 * self.s, TEXT);
        hot && is_mouse_button_pressed(MouseButton::Left)
    }

    fn draw_flag(&self, x: f32, y: f32, z: f32, c: Color) {
        let px = x + z * 0.40;
        draw_rectangle(px, y + z * 0.22, (z * 0.07).max(1.0), z * 0.58, TEXT);
        draw_triangle(
            vec2(px, y + z * 0.20),
            vec2(px, y + z * 0.54),
            vec2(x + z * 0.76, y + z * 0.37),
            c,
        );
    }

    fn draw_mine(&self, x: f32, y: f32, z: f32) {
        let (cx, cy) = (x + z / 2.0, y + z / 2.0);
        let c = rgb(0x191724);
        draw_circle(cx, cy, z * 0.24, c);
        let (a, b, t) = (z * 0.34, z * 0.24, (z * 0.08).max(1.0));
        draw_line(cx - a, cy, cx + a, cy, t, c);
        draw_line(cx, cy - a, cx, cy + a, t, c);
        draw_line(cx - b, cy - b, cx + b, cy + b, t, c);
        draw_line(cx - b, cy + b, cx + b, cy - b, t, c);
        draw_circle(cx - z * 0.08, cy - z * 0.08, z * 0.06, rgb(0xe0def4));
    }

    fn draw_board(&mut self) {
        let g = self.board.grid.clone();
        let [dx, dy, dz, dw] = g.dims;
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
        if self.pin_for != self.pin {
            if let Some(o) = self.pin_for {
                for &j in g.nbrs(o) {
                    self.pin_hl[j as usize] = false;
                }
            }
            if let Some(f) = self.pin {
                for &j in g.nbrs(f) {
                    self.pin_hl[j as usize] = true;
                }
            }
            self.pin_for = self.pin;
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
        let fsize = zm * 0.6;
        let draw_nums = zm >= 9.0;
        let fc = self.focus.map(|f| g.coords(f));
        let lost = b.status == Status::Lost;
        let won = b.status == Status::Won;
        // A held left button shows what the click will open.
        let held = self.press.as_ref().filter(|p| p.button == MouseButton::Left && !p.drag).and_then(|p| p.cell);
        let held = held.filter(|&c| self.focus == Some(c) && !b.over());
        let held_num = held.filter(|&c| b.can_chord(c));
        let label = 13.0 * s;
        // Numbers go in a second pass. Mixing them with the cell squares would switch
        // texture on every cell, and each switch costs a GPU draw call.
        let mut texts: Vec<(i32, f32, f32, f32, Color)> = vec![];

        for w in 0..dw {
            let oy = self.off.y + w as f32 * (dy as f32 + GAP) * zm;
            if oy > bot || oy + dy as f32 * zm < top {
                continue;
            }
            for z in 0..dz {
                let ox = self.off.x + z as f32 * (dx as f32 + GAP) * zm;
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
                    FRAME,
                );
                let x0 = ((-ox / zm).floor().max(0.0)) as usize;
                let x1 = (((sw - ox) / zm).ceil().max(0.0) as usize).min(dx);
                let y0 = (((top - oy) / zm).floor().max(0.0)) as usize;
                let y1 = (((bot - oy) / zm).ceil().max(0.0) as usize).min(dy);
                for y in y0..y1 {
                    let py = (oy + y as f32 * zm).round();
                    let row = g.index([0, y, z, w]);
                    for x in x0..x1 {
                        let i = row + x;
                        let px = (ox + x as f32 * zm).round();
                        let st = b.state[i];
                        let (hl, ph) = (self.hl[i], self.pin_hl[i]);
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
                            if b.exploded == Some(i) { RED } else { rgb(0x7a4358) }
                        } else if open {
                            let c = match (hl, ph) {
                                (true, true) => REV_BOTH,
                                (true, false) => REV_HL,
                                (false, true) => REV_PIN,
                                _ => REV,
                            };
                            if fade < 1.0 { mix(HID, c, fade) } else { c }
                        } else if st == HIDDEN && (held == Some(i) || (held_num.is_some() && hl)) {
                            PRESSED
                        } else {
                            match (hl, ph) {
                                (true, true) => HID_BOTH,
                                (true, false) => HID_HL,
                                (false, true) => HID_PIN,
                                _ => HID,
                            }
                        };
                        let col = if fade_rest && !hl && self.focus != Some(i) { mix(col, BG, 0.65) } else { col };
                        draw_rectangle(px + pad, py + pad, side, side, col);
                        if boom {
                            self.draw_mine(px, py, zm);
                        } else if st == FLAGGED {
                            let wrong = lost && !b.mine[i];
                            self.draw_flag(px, py, zm, if won { GREEN } else { RED });
                            if wrong {
                                let t = (zm * 0.1).max(1.5);
                                draw_line(px + zm * 0.15, py + zm * 0.15, px + zm * 0.85, py + zm * 0.85, t, GOLD);
                                draw_line(px + zm * 0.15, py + zm * 0.85, px + zm * 0.85, py + zm * 0.15, t, GOLD);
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
                                    draw_circle(cx, cy, (zm * 0.09).max(1.5), DOT);
                                } else if v < 0 {
                                    texts.push((v, cx, cy, fsize * 0.9, RED));
                                } else {
                                    let c = num_col(v);
                                    let dim = !self.set.delta && b.flag_adj[i] as i32 == n;
                                    texts.push((v, cx, cy, fsize, if dim { alpha(c, 0.45) } else { c }));
                                }
                            }
                        }
                    }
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
                        BLOCK,
                    );
                }
            }
        }
        // Axis labels. They stay at the edge of the view when the board is scrolled.
        let (wpx, hpx) = (dx as f32 * zm, dy as f32 * zm);
        if wpx > 30.0 * s {
            let ly = (self.off.y - label).max(top + label);
            for z in 0..dz {
                let cx = self.off.x + z as f32 * (dx as f32 + GAP) * zm + wpx / 2.0;
                if cx < 0.0 || cx > sw {
                    continue;
                }
                let t = format!("z{}", z + 1);
                let tw = self.tw(&t, label);
                if ly > self.off.y - label {
                    draw_rectangle(cx - tw / 2.0 - 4.0 * s, ly - label * 0.75, tw + 8.0 * s, label * 1.5, alpha(BG, 0.85));
                }
                let near = fc.map_or(false, |c| c[2].abs_diff(z) <= 1);
                self.ctext(&t, cx, ly, label, if near { TEXT } else { DIM });
            }
        }
        if hpx > 16.0 * s {
            for w in 0..dw {
                let cy = self.off.y + w as f32 * (dy as f32 + GAP) * zm + hpx / 2.0;
                if cy < top || cy > bot {
                    continue;
                }
                let t = format!("w{}", w + 1);
                let tw = self.tw(&t, label);
                let lx = (self.off.x - tw - 10.0 * s).max(4.0 * s);
                if lx > self.off.x - tw - 10.0 * s {
                    draw_rectangle(lx - 3.0 * s, cy - label * 0.75, tw + 6.0 * s, label * 1.5, alpha(BG, 0.85));
                }
                let near = fc.map_or(false, |c| c[3].abs_diff(w) <= 1);
                self.text(&t, lx, cy + label * 0.36, label, if near { TEXT } else { DIM });
            }
        }
        // Text widths for this frame's font size, measured once per number.
        let mut wid = [f32::NAN; 81];
        for (v, cx, cy, size, c) in texts {
            if v < 0 {
                self.ctext(&v.to_string(), cx, cy, size, c);
            } else {
                let (t, wd) = (&self.nums[v as usize], &mut wid[v as usize]);
                if wd.is_nan() {
                    *wd = self.tw(t, size);
                }
                self.text(t, cx - *wd / 2.0, cy + size * 0.36, size, c);
            }
        }

        let line = (2.0 * s).max(zm * 0.08) * 2.0;
        if let Some(f) = self.pin {
            let p = self.cell_pos(f).round();
            draw_rectangle_lines(p.x, p.y, zm, zm, line, PIN);
        }
        if let Some(f) = self.focus {
            let p = self.cell_pos(f).round();
            draw_rectangle_lines(p.x, p.y, zm, zm, line, GOLD);
        }
        if let Some((i, kind, why)) = self.hint {
            let p = self.cell_pos(i).round();
            let c = match kind {
                HintKind::Safe | HintKind::WrongFlag => GREEN,
                HintKind::Mine => RED,
                HintKind::Guess => GOLD,
            };
            // Pulses for HINT_PULSE seconds, then rests at full size so the game can sleep.
            let pulse = 0.5 - 0.5 * ((now - self.hint_at).min(HINT_PULSE) * 6.0).cos();
            let grow = zm * (0.06 + 0.12 * pulse);
            draw_rectangle(p.x, p.y, zm, zm, alpha(c, 0.25 + 0.2 * pulse));
            draw_rectangle_lines(p.x - grow, p.y - grow, zm + 2.0 * grow, zm + 2.0 * grow, (3.0 * s).max(zm * 0.1) * 2.0, c);
            // Shape as well as colour: a mine hint carries a flag.
            if kind == HintKind::Mine {
                self.draw_flag(p.x, p.y, zm, RED);
            }
            if let Some(w) = why {
                let p = self.cell_pos(w).round();
                draw_rectangle_lines(p.x, p.y, zm, zm, line, TEXT);
            }
        }
    }

    fn draw_bars(&mut self) {
        let s = self.s;
        let (sw, sh, th, bh) = (screen_width(), screen_height(), self.top_h(), self.bot_h());
        draw_rectangle(0.0, 0.0, sw, th, BAR);
        draw_rectangle(0.0, sh - bh, sw, bh, BAR);

        // Buttons.
        let mut x = 8.0 * s;
        let bw = |me: &App, l: &str| me.tw(l, 15.0 * s) + 22.0 * s;
        let mut clicked = None;
        for (k, l) in ["Menu", "New", "Hint", "Undo", "Fit", "Help"].iter().enumerate() {
            let w = bw(self, l);
            if self.button(Rect::new(x, 7.0 * s, w, th - 14.0 * s), l, false) && self.screen == Screen::Game {
                clicked = Some(k);
            }
            x += w + 6.0 * s;
        }
        match clicked {
            Some(0) => self.screen = Screen::Menu,
            Some(1) => self.ask_new(),
            Some(2) => self.hint(),
            Some(3) => self.undo(),
            Some(4) => self.fit(),
            Some(5) => self.screen = Screen::Help,
            _ => {}
        }

        // Counters on the right.
        let b = &self.board;
        let big = 20.0 * s;
        let time = fmt_time(self.elapsed);
        let left = format!("{}", b.mines as i64 - b.flags as i64);
        let tx = sw - 14.0 * s - self.tw(&time, big);
        self.text(&time, tx, th / 2.0 + big * 0.36, big, TEXT);
        let lx = tx - 26.0 * s - self.tw(&left, big);
        self.text(&left, lx, th / 2.0 + big * 0.36, big, TEXT);
        let ic = 26.0 * s;
        self.draw_flag(lx - ic - 2.0 * s, (th - ic) / 2.0, ic, RED);

        // Status in the middle.
        let d = b.grid.dims;
        let fair = match self.fair {
            Some(true) => "  -  no guessing needed",
            Some(false) => "  -  may need a guess",
            None => "",
        };
        let left = b.grid.n - b.mines.min(b.grid.n) - b.revealed;
        let size = format!("{}x{}x{}x{}, {} mines", d[0], d[1], d[2], d[3], b.mines);
        let t = fmt_time(self.elapsed);
        // Longest first; the first one that fits is shown.
        let (forms, col) = if self.gen.is_some() {
            (vec!["Building a board...".to_string(), "Building...".to_string()], GOLD)
        } else {
            match b.status {
                Status::Won => {
                    let note = if self.new_best {
                        ", a new best!"
                    } else if self.assisted {
                        "  (no best time: hint, undo or replay used)"
                    } else {
                        ""
                    };
                    (vec![format!("Cleared in {t}{note}  -  N for a new game"), format!("Cleared in {t}{note}"), format!("Cleared in {t}")], GREEN)
                }
                Status::Lost => (
                    vec!["Boom.  U takes the move back, N starts a new game".to_string(), "Boom. U undoes".to_string(), "Boom".to_string()],
                    RED,
                ),
                Status::Playing => (
                    vec![format!("{size}  -  {left} cells to open{fair}"), format!("{left} cells to open{fair}"), format!("{left} to open")],
                    DIM,
                ),
                Status::Ready => (vec![format!("{size}  -  click any cell to start"), size.clone()], DIM),
            }
        };
        let room = lx - ic - x - 20.0 * s;
        if let Some(status) = forms.iter().find(|f| self.tw(f, 15.0 * s) < room) {
            self.ctext(status, x + room / 2.0 + 4.0 * s, th / 2.0, 15.0 * s, col);
        }

        // Bottom line: a message, or facts about the cell in focus.
        let small = 13.0 * s;
        let by = sh - bh / 2.0 + small * 0.36;
        let info = if get_time() < self.msg_until {
            Some((self.msg.clone(), GOLD))
        } else {
            self.focus.map(|f| {
                let c = b.grid.coords(f);
                let mut t = format!("x{} y{} z{} w{}", c[0] + 1, c[1] + 1, c[2] + 1, c[3] + 1);
                let num = |c: usize| b.state[c] == REVEALED && b.count[c] > 0;
                let need = |c: usize| b.count[c] as i32 - b.flag_adj[c] as i32;
                match self.pin.filter(|&p| p != f && num(p) && num(f)) {
                    // Two numbers side by side: how their hidden cells split.
                    Some(p) => {
                        let hid = |j: &&u32| b.state[**j as usize] == HIDDEN;
                        let shared = b.grid.nbrs(f).iter().filter(hid).filter(|&&j| self.pin_hl[j as usize]).count();
                        t += &format!(
                            "   pinned needs {}, this needs {}.  Hidden cells: {} only pinned, {} shared, {} only this",
                            need(p),
                            need(f),
                            b.hid_adj[p] as usize - shared,
                            shared,
                            b.hid_adj[f] as usize - shared
                        );
                    }
                    None if num(f) => {
                        t += &format!(
                            "   {} mine{} around: {} flagged, {} cells hidden",
                            b.count[f],
                            if b.count[f] == 1 { "" } else { "s" },
                            b.flag_adj[f],
                            b.hid_adj[f]
                        );
                    }
                    None => {}
                }
                (t, TEXT)
            })
        };
        let mut info_w = 0.0;
        if let Some((t, c)) = info {
            info_w = self.tw(&t, small);
            self.text(&t, 12.0 * s, by, small, c);
        }
        let tip = if self.show_perf {
            format!("{:.2} ms/frame  {} fps", self.frame_ms, get_fps())
        } else {
            "Left: open   Right: flag   Wheel: zoom   Drag: move   F1: help".to_string()
        };
        let tipw = self.tw(&tip, small);
        if 12.0 * s + info_w + 24.0 * s < sw - tipw - 12.0 * s {
            self.text(&tip, sw - tipw - 12.0 * s, by, small, DIM);
        }
    }

    fn panel(&self, w: f32, h: f32, title: &str) -> Rect {
        let s = self.s;
        let (sw, sh) = (screen_width(), screen_height());
        // The clock stops under a panel, so a game in progress is hidden too.
        let dark = if self.board.status == Status::Playing { 0.96 } else { 0.72 };
        draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.0, 0.0, 0.0, dark));
        let r = Rect::new(((sw - w) / 2.0).max(4.0).round(), ((sh - h) / 2.0).max(4.0).round(), w, h);
        draw_rectangle(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0, FRAME_HL);
        draw_rectangle(r.x, r.y, r.w, r.h, BAR);
        self.text(title, r.x + 20.0 * s, r.y + 36.0 * s, 24.0 * s, TEXT);
        r
    }

    fn draw_menu(&mut self) {
        let s = self.s;
        let row = 38.0 * s;
        let r = self.panel(600.0 * s, 20.0 * s + row * (PRESETS.len() as f32 + 9.3), "4D Minesweeper");
        let (x, w) = (r.x + 20.0 * s, r.w - 40.0 * s);
        let mut y = r.y + 56.0 * s;
        let small = 13.0 * s;

        for (k, p) in PRESETS.iter().enumerate() {
            let rr = Rect::new(x, y, w, row - 6.0 * s);
            let cur = (p.dims, p.mines) == (self.set.dims, self.set.mines);
            let go = self.button(rr, "", cur);
            let d = p.dims;
            let ty = y + (row - 6.0 * s) / 2.0 + 15.0 * s * 0.36;
            self.text(&format!("{}   {}", k + 1, p.name), x + 12.0 * s, ty, 15.0 * s, TEXT);
            self.text(
                &format!("{}x{}x{}x{},  {} mines", d[0], d[1], d[2], d[3], p.mines),
                x + 150.0 * s,
                ty,
                15.0 * s,
                TEXT,
            );
            if let Some(t) = self.set.best.get(&best_key(p.dims, p.mines, self.set.fair)) {
                let t = format!("best {}", fmt_time(*t as f64));
                self.text(&t, x + w - self.tw(&t, 15.0 * s) - 12.0 * s, ty, 15.0 * s, GOLD);
            }
            if go {
                self.new_game(p.dims, p.mines);
                return;
            }
            y += row;
        }

        // Custom board.
        y += 8.0 * s;
        self.text("Custom board", x, y + small, small, DIM);
        y += 22.0 * s;
        let bh = row - 8.0 * s;
        let mut cx = x;
        let (mut dims, mut mines) = self.custom;
        for (k, name) in ["x", "y", "z", "w"].iter().enumerate() {
            self.text(name, cx, y + bh / 2.0 + 5.0 * s, 15.0 * s, DIM);
            cx += 14.0 * s;
            if self.button(Rect::new(cx, y, bh, bh), "-", false) && dims[k] > 1 {
                dims[k] -= 1;
            }
            cx += bh;
            self.ctext(&dims[k].to_string(), cx + 16.0 * s, y + bh / 2.0, 15.0 * s, TEXT);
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
        self.text("mines", cx, y + bh / 2.0 + 5.0 * s, 15.0 * s, DIM);
        cx += 50.0 * s;
        let mut m = mines as i64;
        for (l, d) in [("-10", -10i64), ("-", -1)] {
            let bw = if d.abs() > 1 { bh * 1.4 } else { bh };
            if self.button(Rect::new(cx, y, bw, bh), l, false) {
                m += d;
            }
            cx += bw + 4.0 * s;
        }
        self.ctext(&mines.to_string(), cx + 24.0 * s, y + bh / 2.0, 15.0 * s, TEXT);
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
            DIM,
        );
        if self.button(Rect::new(x + w - 110.0 * s, y, 110.0 * s, bh), "Play custom", false) {
            self.new_game(dims, mines);
            return;
        }
        y += row + 10.0 * s;

        // Options.
        let opts = [
            ("No-guess boards: logic alone can always clear them", self.set.fair),
            ("Numbers show mines still to find (count minus flags)", self.set.delta),
            ("Opening animation", self.set.anim),
        ];
        for (k, (l, on)) in opts.iter().enumerate() {
            let rr = Rect::new(x, y, bh, bh);
            let hit = self.button(rr, if *on { "x" } else { "" }, *on);
            self.text(l, x + bh + 10.0 * s, y + bh / 2.0 + 5.0 * s, 15.0 * s, TEXT);
            if hit {
                match k {
                    0 => self.set.fair = !on,
                    1 => self.set.delta = !on,
                    _ => self.set.anim = !on,
                }
                self.set.save();
            }
            y += row - 4.0 * s;
        }
        self.text("Size of text and buttons", x + 3.0 * bh + 46.0 * s, y + bh / 2.0 + 5.0 * s, 15.0 * s, TEXT);
        let mut sc = self.set.scale;
        if self.button(Rect::new(x, y, bh, bh), "-", false) {
            sc -= 0.1;
        }
        self.ctext(&format!("{:.0}%", sc * 100.0), x + bh + 30.0 * s, y + bh / 2.0, 15.0 * s, TEXT);
        if self.button(Rect::new(x + bh + 60.0 * s, y, bh, bh), "+", false) {
            sc += 0.1;
        }
        if sc != self.set.scale {
            self.set.scale = sc.clamp(0.5, 3.0);
            self.set.save();
        }
        y += row + 6.0 * s;

        let half = (w - 10.0 * s) / 3.0;
        if self.button(Rect::new(x, y, half, bh), "Back to game (Esc)", false) {
            self.screen = Screen::Game;
        }
        if self.button(Rect::new(x + half + 5.0 * s, y, half, bh), "Replay this board (R)", false) {
            self.restart();
            self.screen = Screen::Game;
        }
        if self.button(Rect::new(x + 2.0 * (half + 5.0 * s), y, half, bh), "Quit (Ctrl+Q)", false) {
            self.quit = true;
        }
    }

    fn draw_help(&mut self, can_close: bool) {
        let s = self.s;
        const LINES: [(&str, &str); 25] = [
            ("", "The board is a 4D grid. Each small square grid is one flat slice."),
            ("", "Slices sit side by side along z, and in rows along w."),
            ("", "A cell touches up to 80 others: the 3x3 block around it in its own"),
            ("", "slice, and the same 3x3 block in each of the 8 slices around that one."),
            ("", "Point at a cell: every cell it touches lights up, one outlined block a slice."),
            ("", ""),
            ("Left click", "open a cell"),
            ("Right click", "flag a mine"),
            ("Left click a number", "open the cells around it, or flag them if all are mines"),
            ("Right click a number", "flag the cells around it, if all must be mines"),
            ("Middle click or P", "pin a number, then point at another to compare the two"),
            ("Hold Shift", "fade every cell the cursor does not touch"),
            ("Wheel, + and -", "zoom"),
            ("Drag", "move the board"),
            ("Z or Home", "fit the board to the window"),
            ("Arrows, then WASD", "move the cursor in x/y, then z/w"),
            ("Space, F", "open, flag at the cursor"),
            ("H", "hint: a safe cell, a sure mine or a wrong flag, with its proof"),
            ("U or Ctrl+Z", "undo, even after a mine"),
            ("C", "numbers show mines left to find / full counts"),
            ("N, R", "new game, replay the same board"),
            ("Esc", "menu: board size, options, best times"),
            ("F11, Ctrl + and -", "full screen, size of text"),
            ("", "A dot marks a number with all its mines flagged: click it."),
            ("", "Your game is saved as you play and comes back when you start the game again."),
        ];
        let lh = 24.0 * s;
        let r = self.panel(680.0 * s, 70.0 * s + lh * LINES.len() as f32, "How to play");
        let mut y = r.y + 68.0 * s;
        for (k, v) in LINES {
            if k.is_empty() {
                self.text(v, r.x + 20.0 * s, y, 15.0 * s, TEXT);
            } else {
                self.text(k, r.x + 20.0 * s, y, 15.0 * s, GOLD);
                self.text(v, r.x + 220.0 * s, y, 15.0 * s, TEXT);
            }
            y += lh;
        }
        if can_close && is_mouse_button_pressed(MouseButton::Left) {
            self.screen = Screen::Game;
        }
    }

    fn frame(&mut self) {
        let t0 = get_time();
        let auto = if screen_dpi_scale() <= 1.0 && screen_height() > 1500.0 { 2.0 } else { 1.0 };
        // Never so big that the menu and help panels fall off the window.
        let room = (screen_width() / 700.0).min(screen_height() / 700.0);
        let s = (auto * self.set.scale).min(room).max(0.4);
        let size = vec2(screen_width(), screen_height());
        if s != self.s || size != self.last_size {
            self.s = s;
            self.last_size = size;
            if !self.auto_fit {
                self.clamp_view();
            }
        }
        if self.auto_fit {
            self.fit();
        }
        self.poll_gen();
        self.input();
        self.clamp_view();
        self.last_mouse = Vec2::from(mouse_position());
        if self.board.status == Status::Playing && self.screen == Screen::Game {
            // An idle game draws about once a second, so a long gap between frames is normal.
            // `get_frame_time` lags a frame behind, which would show each new second a frame late.
            self.elapsed += (t0 - self.last_frame).min(1.5);
        }
        self.last_frame = t0;

        clear_background(BG);
        self.draw_board();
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

    /// Seconds until the picture next changes with no input. Zero means it is changing now.
    fn next_wake(&self) -> f64 {
        let now = get_time();
        let moving = self.gen.is_some()
            || (now as f32) < self.anim_until
            || (self.hint.is_some() && now as f32 - self.hint_at < HINT_PULSE)
            || self.press.is_some()
            || !get_keys_down().is_empty();
        if moving {
            return 0.0;
        }
        // Four times a second at least: the X server does not tell us when a covered window
        // comes back into view, so this is what repaints it.
        let mut t = 0.25f64;
        if self.board.status == Status::Playing && self.screen == Screen::Game {
            t = t.min(1.0 - self.elapsed.fract());
        }
        if now < self.msg_until {
            t = t.min(self.msg_until - now);
        }
        t + 0.002
    }
}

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
/// None means there is no X11 with GLX, and the caller must ask for every frame itself.
#[cfg(target_os = "linux")]
fn spawn_waker() -> Option<mpsc::Sender<f64>> {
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
            let mut wait = None;
            loop {
                wait = match wait {
                    None => match rx.recv() {
                        Ok(s) => Some(s),
                        Err(_) => return,
                    },
                    // A newer message replaces the wait.
                    Some(s) => match rx.recv_timeout(Duration::from_secs_f64(s)) {
                        Ok(s) => Some(s),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            send(own as Dpy, win, 0, 0, &mut ev);
                            flush(own as Dpy);
                            None
                        }
                        Err(_) => return,
                    },
                };
            }
        });
        Some(tx)
    }
}

#[cfg(not(target_os = "linux"))]
fn spawn_waker() -> Option<mpsc::Sender<f64>> {
    None
}

/// Sleep between frames when nothing moves. SWEEPER_NO_SLEEP=1 turns that off and redraws every frame.
fn sleeps() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("SWEEPER_NO_SLEEP").is_none()
}

fn conf() -> macroquad::conf::Conf {
    macroquad::conf::Conf {
        miniquad_conf: Conf {
            window_title: "4D Minesweeper".to_string(),
            window_width: 1400,
            window_height: 900,
            high_dpi: true,
            window_resizable: true,
            platform: miniquad::conf::Platform {
                // Sleep until there is input. See `spawn_waker` and the end of the main loop.
                blocking_event_loop: sleeps(),
                ..Default::default()
            },
            ..Default::default()
        },
        update_on: Some(macroquad::conf::UpdateTrigger {
            key_down: true,
            mouse_down: true,
            mouse_up: true,
            mouse_motion: true,
            mouse_wheel: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[macroquad::main(conf)]
async fn main() {
    let font = load_ttf_font_from_bytes(include_bytes!("../assets/font.ttf")).expect("font");
    let mut app = App::new(font);

    // Test hooks: --preset N, --dims AxBxCxD, --mines N, --autoplay STEPS, --open PCT, --zoom Z, --size WxH,
    // --bench zoom|drag, --cap HZ, --secs S, --screen menu|help, --shot FILE, --idle (sleep as in normal play).
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let num = |name: &str| arg(name).and_then(|v| v.parse::<f64>().ok());
    if let Some(p) = arg("--preset").and_then(|p| p.parse::<usize>().ok()) {
        let p = &PRESETS[p.clamp(1, PRESETS.len()) - 1];
        app.new_game(p.dims, p.mines);
    }
    if let Some(d) = arg("--dims") {
        let d: Vec<usize> = d.split('x').filter_map(|p| p.parse().ok()).collect();
        if d.len() == 4 && d.iter().product::<usize>() <= MAX_CELLS {
            let t0 = std::time::Instant::now();
            app.new_game([d[0], d[1], d[2], d[3]], num("--mines").unwrap_or(1.0) as usize);
            eprintln!("new_game {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    if let Some(d) = arg("--size") {
        let d: Vec<f32> = d.split('x').filter_map(|p| p.parse().ok()).collect();
        request_new_screen_size(d[0], d[1]);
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
    let waker = if sleeps() { spawn_waker() } else { None };
    let hooks = !args.iter().any(|a| a == "--idle") && (shot.is_some() || secs.is_some() || bench.is_some());
    let mut settled = false;

    loop {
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
                match arg("--screen").as_deref() {
                    Some("menu") => app.screen = Screen::Menu,
                    Some("help") => app.screen = Screen::Help,
                    _ => {}
                }
            }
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
            max_ms = max_ms.max((t - last) * 1000.0);
        }
        last = t;
        if let (true, Some(r)) = (shot.is_some() || secs.is_some(), ready_at) {
            if t > r + secs.unwrap_or(1.0) {
                if let Some(path) = &shot {
                    get_screen_data().export_png(path);
                }
                eprintln!("frames {frames}, whole loop {loop_ms:.3} ms, update+draw calls {:.3} ms", app.frame_ms);
                eprintln!("after ready: {seen} frames, mean {:.3} ms, worst {max_ms:.3} ms, zoom {}", sum_ms / seen.max(1) as f64, app.zoom);
                break;
            }
        }
        if app.quit {
            app.save_game();
            break;
        }
        // Sleep until input comes or the picture is due to change. Draw one more frame first, so that
        // what a click or key changed late in a frame gets shown.
        let wait = if hooks || autoplay >= 0 { 0.0 } else { app.next_wake() };
        match &waker {
            Some(w) if wait > 0.0 && settled => {
                let _ = w.send(wait);
            }
            _ => miniquad::window::schedule_update(),
        }
        settled = wait > 0.0 && !settled;
        next_frame().await
    }
}
