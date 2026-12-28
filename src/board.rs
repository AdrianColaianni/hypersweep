//! Game rules for minesweeper on a 4D grid. No drawing code lives here.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

/// Board shape plus a ready-made neighbour table.
pub struct Grid {
    pub dims: [usize; 4],
    pub n: usize,
    start: Vec<u32>,
    list: Vec<u32>,
}

impl Grid {
    pub fn new(dims: [usize; 4]) -> Grid {
        let n: usize = dims.iter().product();
        let mut start = Vec::with_capacity(n + 1);
        // Each axis of size d has 3d - 2 ordered pairs at most one step apart.
        let links = dims.iter().map(|&d| (3 * d).saturating_sub(2)).product::<usize>() - n;
        let mut list = Vec::with_capacity(links);
        let [dx, dy, dz, dw] = dims.map(|d| d as isize);
        for w in 0..dw {
            for z in 0..dz {
                for y in 0..dy {
                    for x in 0..dx {
                        start.push(list.len() as u32);
                        for ow in -1..=1isize {
                            let nw = w + ow;
                            if nw < 0 || nw >= dw {
                                continue;
                            }
                            for oz in -1..=1isize {
                                let nz = z + oz;
                                if nz < 0 || nz >= dz {
                                    continue;
                                }
                                for oy in -1..=1isize {
                                    let ny = y + oy;
                                    if ny < 0 || ny >= dy {
                                        continue;
                                    }
                                    for ox in -1..=1isize {
                                        let nx = x + ox;
                                        if nx < 0 || nx >= dx || (ox | oy | oz | ow) == 0 {
                                            continue;
                                        }
                                        list.push((nx + dx * (ny + dy * (nz + dz * nw))) as u32);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        start.push(list.len() as u32);
        debug_assert_eq!(list.len(), links);
        Grid { dims, n, start, list }
    }

    #[inline]
    pub fn nbrs(&self, i: usize) -> &[u32] {
        &self.list[self.start[i] as usize..self.start[i + 1] as usize]
    }

    #[inline]
    pub fn coords(&self, i: usize) -> [usize; 4] {
        let [dx, dy, dz, _] = self.dims;
        [i % dx, i / dx % dy, i / (dx * dy) % dz, i / (dx * dy * dz)]
    }

    #[inline]
    pub fn index(&self, c: [usize; 4]) -> usize {
        let [dx, dy, dz, _] = self.dims;
        c[0] + dx * (c[1] + dy * (c[2] + dz * c[3]))
    }
}

pub const HIDDEN: u8 = 0;
pub const REVEALED: u8 = 1;
pub const FLAGGED: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Ready,
    Playing,
    Won,
    Lost,
}

/// What undo needs to put a board back.
#[derive(Clone)]
pub struct Snapshot {
    state: Vec<u8>,
    flag_adj: Vec<u8>,
    status: Status,
    revealed: usize,
    flags: usize,
    exploded: Option<usize>,
    placed: bool,
}

pub struct Board {
    pub grid: Arc<Grid>,
    pub mines: usize,
    pub mine: Vec<bool>,
    pub count: Vec<u8>,
    pub state: Vec<u8>,
    /// Flags next to each cell.
    pub flag_adj: Vec<u8>,
    /// Hidden, unflagged cells next to each cell.
    pub hid_adj: Vec<u8>,
    pub status: Status,
    pub placed: bool,
    pub revealed: usize,
    pub flags: usize,
    pub exploded: Option<usize>,
    /// A number with all its mines flagged opens its other neighbours, as a blank cell does, when
    /// it opens or when a cell beside it does.
    pub cascade: bool,
    /// A number that no other board has had. It changes each time a cell or the status does, so that
    /// the picture of the board needs drawing anew only then.
    pub edition: u64,
}

fn new_edition() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Relaxed) + 1
}

pub fn counts(grid: &Grid, mine: &[bool]) -> Vec<u8> {
    (0..grid.n)
        .map(|i| grid.nbrs(i).iter().filter(|&&j| mine[j as usize]).count() as u8)
        .collect()
}

impl Board {
    pub fn new(grid: Arc<Grid>, mines: usize) -> Board {
        let n = grid.n;
        Board {
            hid_adj: (0..n).map(|i| grid.nbrs(i).len() as u8).collect(),
            grid,
            mines,
            mine: vec![false; n],
            count: vec![0; n],
            state: vec![HIDDEN; n],
            flag_adj: vec![0; n],
            status: Status::Ready,
            placed: false,
            revealed: 0,
            flags: 0,
            exploded: None,
            cascade: false,
            edition: new_edition(),
        }
    }

    /// Rebuilds a game in progress from its mines and cell states.
    pub fn load(grid: Arc<Grid>, mine: Vec<bool>, state: Vec<u8>) -> Board {
        let mut b = Board::new(grid.clone(), 0);
        b.place(mine);
        b.revealed = state.iter().filter(|&&c| c == REVEALED).count();
        b.flags = state.iter().filter(|&&c| c == FLAGGED).count();
        for i in 0..grid.n {
            b.flag_adj[i] = grid.nbrs(i).iter().filter(|&&j| state[j as usize] == FLAGGED).count() as u8;
        }
        b.state = state;
        b.edition = new_edition();
        b.recount_hidden();
        if b.revealed > 0 {
            b.status = Status::Playing;
        }
        b
    }

    pub fn place(&mut self, mine: Vec<bool>) {
        self.count = counts(&self.grid, &mine);
        self.mines = mine.iter().filter(|&&m| m).count();
        self.mine = mine;
        self.placed = true;
        self.edition = new_edition();
    }

    /// Hide every cell again but keep the mines.
    pub fn restart(&mut self) {
        self.state.fill(HIDDEN);
        self.flag_adj.fill(0);
        self.recount_hidden();
        self.edition = new_edition();
        self.status = Status::Ready;
        self.revealed = 0;
        self.flags = 0;
        self.exploded = None;
    }

    pub fn over(&self) -> bool {
        matches!(self.status, Status::Won | Status::Lost)
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            state: self.state.clone(),
            flag_adj: self.flag_adj.clone(),
            status: self.status,
            revealed: self.revealed,
            flags: self.flags,
            exploded: self.exploded,
            placed: self.placed,
        }
    }

    /// A snapshot taken before the mines were placed takes the mines off again,
    /// so the next first click gets a fresh, safe start.
    pub fn restore(&mut self, s: Snapshot) {
        if self.placed && !s.placed {
            self.placed = false;
            self.mine.fill(false);
            self.count.fill(0);
        }
        self.edition = new_edition();
        self.state = s.state;
        self.flag_adj = s.flag_adj;
        self.status = s.status;
        self.revealed = s.revealed;
        self.flags = s.flags;
        self.exploded = s.exploded;
        self.recount_hidden();
    }

    fn recount_hidden(&mut self) {
        for i in 0..self.grid.n {
            self.hid_adj[i] = self.grid.nbrs(i).iter().filter(|&&j| self.state[j as usize] == HIDDEN).count() as u8;
        }
    }

    fn set_flag(&mut self, i: usize, on: bool) {
        self.edition = new_edition();
        let grid = self.grid.clone();
        if on && self.state[i] == HIDDEN {
            self.state[i] = FLAGGED;
            self.flags += 1;
            for &j in grid.nbrs(i) {
                self.flag_adj[j as usize] += 1;
                self.hid_adj[j as usize] -= 1;
            }
        } else if !on && self.state[i] == FLAGGED {
            self.state[i] = HIDDEN;
            self.flags -= 1;
            for &j in grid.nbrs(i) {
                self.flag_adj[j as usize] -= 1;
                self.hid_adj[j as usize] += 1;
            }
        }
    }

    pub fn toggle_flag(&mut self, i: usize) -> bool {
        if self.over() || self.state[i] == REVEALED {
            return false;
        }
        self.set_flag(i, self.state[i] == HIDDEN);
        true
    }

    /// Hidden, unflagged cells around `i`.
    pub fn hidden_adj(&self, i: usize) -> usize {
        self.hid_adj[i] as usize
    }

    /// One step of the flood in `reveal`: opens the hidden cells around `c` and queues them.
    fn spread(&mut self, grid: &Grid, c: usize, d: u16, queue: &mut VecDeque<(u32, u16)>) {
        // A wrong flag by a number leaves a mine among the cells to open: the flood stops on it.
        if let Some(&m) = grid.nbrs(c).iter().find(|&&j| self.state[j as usize] == HIDDEN && self.mine[j as usize]) {
            self.exploded = Some(m as usize);
            self.status = Status::Lost;
            return;
        }
        for &j in grid.nbrs(c) {
            if self.state[j as usize] == HIDDEN {
                self.state[j as usize] = REVEALED;
                queue.push_back((j, d.saturating_add(1)));
            }
        }
    }

    /// Opens `i`. Cells opened go to `out` with their flood depth.
    pub fn reveal(&mut self, i: usize, out: &mut Vec<(u32, u16)>) -> bool {
        if self.over() || !self.placed || self.state[i] != HIDDEN {
            return false;
        }
        self.edition = new_edition();
        self.status = Status::Playing;
        if self.mine[i] {
            self.exploded = Some(i);
            self.status = Status::Lost;
            return true;
        }
        let grid = self.grid.clone();
        let mut queue = VecDeque::new();
        self.state[i] = REVEALED;
        queue.push_back((i as u32, 0u16));
        while let Some((c, d)) = queue.pop_front() {
            self.revealed += 1;
            out.push((c, d));
            for &j in grid.nbrs(c as usize) {
                self.hid_adj[j as usize] -= 1;
            }
            if self.exploded.is_some() {
                continue;
            }
            let c = c as usize;
            if self.count[c] == 0 || self.cascade && self.flag_adj[c] == self.count[c] {
                self.spread(&grid, c, d, &mut queue);
            }
            if self.cascade {
                // Numbers that were open before this move and wait for a click.
                for &j in grid.nbrs(c) {
                    if self.exploded.is_none() && self.can_chord(j as usize) {
                        self.spread(&grid, j as usize, d, &mut queue);
                    }
                }
            }
        }
        if self.revealed == grid.n - self.mines {
            self.status = Status::Won;
            for j in 0..grid.n {
                if self.mine[j] {
                    self.set_flag(j, true);
                }
            }
        }
        true
    }

    /// Can a click on this open number open its neighbours?
    pub fn can_chord(&self, i: usize) -> bool {
        self.state[i] == REVEALED
            && self.count[i] > 0
            && self.flag_adj[i] == self.count[i]
            && self.hidden_adj(i) > 0
    }

    /// Opens all unflagged neighbours of a number whose flags match it.
    pub fn chord(&mut self, i: usize, out: &mut Vec<(u32, u16)>) -> bool {
        if self.over() || !self.can_chord(i) {
            return false;
        }
        let grid = self.grid.clone();
        self.open_all(grid.nbrs(i), out)
    }

    /// Opens the hidden cells among `cells`.
    pub fn open_all(&mut self, cells: &[u32], out: &mut Vec<(u32, u16)>) -> bool {
        // A wrong flag means a mine sits among the cells to open: hit it first.
        if let Some(&m) = cells.iter().find(|&&j| self.state[j as usize] == HIDDEN && self.mine[j as usize]) {
            return self.reveal(m as usize, out);
        }
        let mut changed = false;
        for &j in cells {
            changed |= self.reveal(j as usize, out);
        }
        changed
    }

    /// The hidden cells that only `b` touches, if `a` proves them safe: both numbers need as many
    /// mines, and every hidden cell of `a` is one of `b`'s, so all the mines of `b` lie in those.
    pub fn safe_beyond(&self, a: usize, b: usize) -> Vec<u32> {
        let num = |c: usize| self.state[c] == REVEALED && self.count[c] > 0;
        let need = |c: usize| self.count[c] as i32 - self.flag_adj[c] as i32;
        let hid = |j: &&u32| self.state[**j as usize] == HIDDEN;
        let (na, nb) = (self.grid.nbrs(a), self.grid.nbrs(b));
        if !num(a) || !num(b) || need(a) != need(b) || self.hid_adj[a] == 0 || !na.iter().filter(hid).all(|j| nb.contains(j)) {
            return vec![];
        }
        nb.iter().filter(hid).filter(|j| !na.contains(j)).copied().collect()
    }

    /// Can a flag click on this number flag all its hidden neighbours?
    pub fn can_flag_chord(&self, i: usize) -> bool {
        let h = self.hidden_adj(i);
        self.state[i] == REVEALED
            && h > 0
            && self.count[i] >= self.flag_adj[i]
            && h == (self.count[i] - self.flag_adj[i]) as usize
    }

    pub fn flag_chord(&mut self, i: usize) -> bool {
        if self.over() || !self.can_flag_chord(i) {
            return false;
        }
        let grid = self.grid.clone();
        for &j in grid.nbrs(i) {
            self.set_flag(j as usize, true);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::{random_mines, Rng};

    /// Recompute every derived field from scratch and compare.
    fn audit(b: &Board, tag: &str) {
        let g = &*b.grid;
        let mut revealed = 0;
        let mut flags = 0;
        for i in 0..g.n {
            let h = g.nbrs(i).iter().filter(|&&j| b.state[j as usize] == HIDDEN).count();
            let f = g.nbrs(i).iter().filter(|&&j| b.state[j as usize] == FLAGGED).count();
            assert_eq!(b.hid_adj[i] as usize, h, "{tag}: hid_adj at {i}");
            assert_eq!(b.flag_adj[i] as usize, f, "{tag}: flag_adj at {i}");
            match b.state[i] {
                REVEALED => {
                    revealed += 1;
                    assert!(!b.mine[i], "{tag}: open mine at {i}");
                }
                FLAGGED => flags += 1,
                _ => {}
            }
        }
        assert_eq!(b.revealed, revealed, "{tag}: revealed");
        assert_eq!(b.flags, flags, "{tag}: flags");
        if b.placed {
            assert_eq!(b.mines, b.mine.iter().filter(|&&m| m).count());
            assert_eq!(b.count, counts(g, &b.mine));
            let all_open = revealed == g.n - b.mines;
            match b.status {
                Status::Won => {
                    assert!(all_open, "{tag}: won early");
                    assert!((0..g.n).all(|i| b.mine[i] == (b.state[i] == FLAGGED)), "{tag}: win flags");
                    assert!(b.exploded.is_none());
                }
                Status::Lost => {
                    let e = b.exploded.expect("lost without exploded");
                    assert!(b.mine[e] && b.state[e] == HIDDEN);
                    assert!(!all_open);
                }
                Status::Playing | Status::Ready => {
                    assert!(!all_open || revealed == 0 && b.status == Status::Ready, "{tag}: missed win");
                    assert!(b.exploded.is_none());
                }
            }
            if b.status == Status::Ready {
                assert_eq!(revealed, 0);
            }
        }
    }

    #[test]
    fn fuzz_actions_and_undo() {
        let shapes = [
            [1, 1, 1, 1], [2, 1, 1, 1], [1, 1, 1, 2], [3, 1, 1, 1], [7, 1, 1, 1], [1, 5, 1, 1], [4, 4, 1, 1],
            [3, 3, 3, 1], [1, 3, 3, 3], [2, 2, 2, 2], [3, 3, 2, 2], [4, 3, 3, 3], [5, 5, 4, 3], [16, 16, 1, 1],
            [3, 3, 3, 3],
        ];
        let mut rng = Rng(2024);
        for dims in shapes {
            let g = Arc::new(Grid::new(dims));
            for round in 0..60 {
                // Any mine count, well past what the menu allows.
                let mines = match round % 4 {
                    0 => rng.below(g.n + 2),
                    1 => g.n.saturating_sub(1 + rng.below(2)),
                    _ => rng.below(g.n / 3 + 1),
                };
                let mut b = Board::new(g.clone(), mines);
                b.cascade = round / 4 % 2 == 1;
                let mut undo: Vec<Snapshot> = vec![];
                let mut out = vec![];
                // Flags before the first click.
                for _ in 0..rng.below(3).min(g.n - 1) {
                    b.toggle_flag(rng.below(g.n));
                }
                if b.flags == g.n {
                    b.toggle_flag(0);
                }
                audit_pre(&b);
                let mut first = rng.below(g.n);
                while b.state[first] != HIDDEN {
                    first = rng.below(g.n);
                }
                b.place(random_mines(&g, mines, first, &mut rng));
                assert!(!b.mine[first]);
                b.reveal(first, &mut out);
                audit(&b, "first");
                for step in 0..300 {
                    let i = rng.below(g.n);
                    let tag = format!("{dims:?} mines {mines} step {step}");
                    let before = b.snapshot();
                    let act = rng.below(100);
                    out.clear();
                    let rev0 = b.revealed;
                    let changed = match act {
                        0..=29 => {
                            // Mostly open safe cells so games run long.
                            let j = if b.mine[i] && rng.below(8) != 0 { first } else { i };
                            b.reveal(j, &mut out)
                        }
                        30..=49 => b.toggle_flag(i),
                        50..=64 => b.chord(i, &mut out),
                        65..=79 => b.flag_chord(i),
                        80..=84 => {
                            // Flag every mine around an open number, then chord it.
                            let f0 = b.flags;
                            if b.state[i] == REVEALED && !b.over() {
                                for &j in g.nbrs(i) {
                                    if b.mine[j as usize] && b.state[j as usize] == HIDDEN {
                                        b.toggle_flag(j as usize);
                                    }
                                }
                            }
                            b.chord(i, &mut out) || b.flags != f0
                        }
                        85..=96 => {
                            if let Some(s) = undo.pop() {
                                b.restore(s);
                            }
                            audit(&b, &tag);
                            continue;
                        }
                        _ => {
                            b.restart();
                            undo.clear();
                            audit(&b, &tag);
                            assert_eq!((b.status, b.revealed, b.flags), (Status::Ready, 0, 0));
                            continue;
                        }
                    };
                    audit(&b, &tag);
                    assert_eq!(out.len(), b.revealed - rev0, "{tag}: out list");
                    if changed {
                        undo.push(before);
                    } else {
                        let after = b.snapshot();
                        assert!(
                            after.state == before.state && after.status == before.status,
                            "{tag}: no-op changed board: act {act} cell {i} mines {:?} {:?}/{:?} -> {:?}/{:?}",
                            b.mine, before.state, before.status, after.state, after.status
                        );
                    }
                }
            }
        }
    }

    /// With the cascade on, a number opened with all its mines flagged opens its other neighbours.
    #[test]
    fn cascade_opens_past_flagged_numbers() {
        let g = Arc::new(Grid::new([7, 1, 1, 1]));
        let line = |cascade: bool, flag: usize| {
            let mut b = Board::new(g.clone(), 1);
            b.cascade = cascade;
            b.place((0..7).map(|i| i == 3).collect());
            b.toggle_flag(flag);
            b
        };
        let mut out = vec![];
        // Off: the number opens alone.
        let mut b = line(false, 3);
        assert!(b.reveal(2, &mut out));
        assert_eq!((b.revealed, b.status), (1, Status::Playing));
        // On: the flood runs on through the number, and stops at the flag.
        let mut b = line(true, 3);
        out.clear();
        assert!(b.reveal(2, &mut out));
        assert_eq!(out, [(2, 0), (1, 1), (0, 2)]);
        assert_eq!(b.status, Status::Playing);
        audit(&b, "left side");
        assert!(b.reveal(4, &mut out));
        assert_eq!((b.revealed, b.status), (6, Status::Won));
        audit(&b, "right side");
        // A wrong flag: the flood finds the mine.
        let mut b = line(true, 1);
        out.clear();
        assert!(b.reveal(2, &mut out));
        assert_eq!((b.revealed, b.status, b.exploded), (1, Status::Lost, Some(3)));
        assert_eq!(out, [(2, 0)]);
        audit(&b, "wrong flag");
    }

    /// The cascade also runs through a number that was open before its last flag went down.
    #[test]
    fn cascade_opens_past_older_numbers() {
        // 5x3 cells, mines at 0 and 8. Cell 6 touches only the first, cell 7 only the second.
        let g = Arc::new(Grid::new([5, 3, 1, 1]));
        for (cascade, flag, open, status) in [(false, 0, 2, Status::Playing), (true, 0, 8, Status::Playing), (true, 10, 2, Status::Lost)] {
            let mut b = Board::new(g.clone(), 2);
            b.cascade = cascade;
            b.place((0..15).map(|i| i == 0 || i == 8).collect());
            let mut out = vec![];
            assert!(b.reveal(6, &mut out));
            b.toggle_flag(flag);
            assert!(b.reveal(7, &mut out));
            assert_eq!((b.revealed, b.status), (open, status));
            audit(&b, "older number");
        }
    }

    /// Undo back past the first click must not leave the old mines in place:
    /// the next first click would not be safe.
    #[test]
    fn undo_past_first_click_takes_mines_off() {
        let g = Arc::new(Grid::new([4, 4, 1, 1]));
        let mut b = Board::new(g.clone(), 3);
        b.toggle_flag(5);
        let before_place = b.snapshot();
        let mut mine = vec![false; 16];
        for i in [0, 1, 2] {
            mine[i] = true;
        }
        b.place(mine);
        let after_place = b.snapshot();
        let mut out = vec![];
        assert!(b.reveal(15, &mut out));
        b.restore(after_place);
        assert!(b.placed && b.mine[0] && b.revealed == 0);
        b.restore(before_place);
        assert!(!b.placed && b.status == Status::Ready && b.flags == 1);
        assert!(b.mine.iter().all(|&m| !m) && b.count.iter().all(|&c| c == 0));
        // No mines yet, so no click can lose.
        assert!(!b.reveal(0, &mut out));
        assert_eq!(b.status, Status::Ready);
        audit_pre(&b);
    }

    fn audit_pre(b: &Board) {
        let g = &*b.grid;
        for i in 0..g.n {
            let h = g.nbrs(i).iter().filter(|&&j| b.state[j as usize] == HIDDEN).count();
            let f = g.nbrs(i).iter().filter(|&&j| b.state[j as usize] == FLAGGED).count();
            assert_eq!((b.hid_adj[i] as usize, b.flag_adj[i] as usize), (h, f));
        }
    }
}
