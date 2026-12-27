//! A logic solver. It powers hints and builds boards that need no guessing.

use crate::board::{counts, Board, Grid, REVEALED};
use crate::plat;
use std::time::Duration;

const UNK: u8 = 0; // nothing known
const REV: u8 = 1; // open, number known
const MINE: u8 = 2; // proven mine
const SAFE: u8 = 3; // proven safe, number not known

pub struct Solver<'a> {
    g: &'a Grid,
    st: Vec<u8>,
    num: Vec<u8>,
    /// Unknown neighbours of each cell.
    unk: Vec<u8>,
    /// Proven mine neighbours of each cell.
    mk: Vec<u8>,
    /// With the true counts at hand, proven safe cells open at once.
    truth: Option<Vec<u8>>,
    queue: Vec<u32>,
    inq: Vec<bool>,
    dirty: Vec<u32>,
    isdirty: Vec<bool>,
    stamp: Vec<u32>,
    cur: u32,
    mines_total: usize,
    mines_known: usize,
    unknown: usize,
    pub opened: usize,
    pub bad: bool,
}

impl<'a> Solver<'a> {
    pub fn new(g: &'a Grid, mines_total: usize, truth: Option<Vec<u8>>) -> Self {
        let n = g.n;
        Solver {
            g,
            st: vec![UNK; n],
            num: vec![0; n],
            unk: (0..n).map(|i| g.nbrs(i).len() as u8).collect(),
            mk: vec![0; n],
            truth,
            queue: Vec::new(),
            inq: vec![false; n],
            dirty: Vec::new(),
            isdirty: vec![false; n],
            stamp: vec![0; n],
            cur: 0,
            mines_total,
            mines_known: 0,
            unknown: n,
            opened: 0,
            bad: false,
        }
    }

    fn touch(&mut self, c: usize) {
        if !self.inq[c] {
            self.inq[c] = true;
            self.queue.push(c as u32);
        }
        if !self.isdirty[c] {
            self.isdirty[c] = true;
            self.dirty.push(c as u32);
        }
    }

    fn set(&mut self, i: usize, new: u8) {
        if self.st[i] != UNK {
            return;
        }
        self.st[i] = new;
        self.unknown -= 1;
        if new == MINE {
            self.mines_known += 1;
        }
        let g = self.g;
        for &j in g.nbrs(i) {
            let j = j as usize;
            self.unk[j] -= 1;
            if new == MINE {
                self.mk[j] += 1;
            }
            if self.st[j] == REV {
                self.touch(j);
            }
        }
        if new == REV {
            self.opened += 1;
            self.touch(i);
        }
    }

    pub fn open(&mut self, i: usize, num: u8) {
        self.num[i] = num;
        self.set(i, REV);
    }

    fn safe(&mut self, i: usize) {
        match &self.truth {
            Some(t) => {
                let num = t[i];
                self.open(i, num)
            }
            None => self.set(i, SAFE),
        }
    }

    /// Mines still to find around an open cell, or None if the numbers clash.
    fn rem(&mut self, c: usize) -> Option<i32> {
        let r = self.num[c] as i32 - self.mk[c] as i32;
        if r < 0 || r > self.unk[c] as i32 {
            self.bad = true;
            return None;
        }
        Some(r)
    }

    /// One number on its own: all mines found, or all hidden cells are mines.
    fn single(&mut self, c: usize) {
        if self.st[c] != REV {
            return;
        }
        let Some(r) = self.rem(c) else { return };
        if self.unk[c] == 0 {
            return;
        }
        let g = self.g;
        if r == 0 {
            for &j in g.nbrs(c) {
                if self.st[j as usize] == UNK {
                    self.safe(j as usize);
                }
            }
        } else if r == self.unk[c] as i32 {
            for &j in g.nbrs(c) {
                self.set(j as usize, MINE);
            }
        }
    }

    /// Two numbers that share hidden cells. Returns true on progress.
    fn pair(&mut self, c: usize) -> bool {
        if self.st[c] != REV || self.unk[c] == 0 {
            return false;
        }
        let g = self.g;
        self.cur += 2;
        let (sc, sd) = (self.cur, self.cur + 1);
        for &j in g.nbrs(c) {
            if self.st[j as usize] == UNK {
                self.stamp[j as usize] = sc;
            }
        }
        let Some(rc) = self.rem(c) else { return false };
        let p = g.coords(c);
        let lo = p.map(|v| v.saturating_sub(2));
        let hi = [0, 1, 2, 3].map(|k| (p[k] + 2).min(g.dims[k] - 1));
        let uc = self.unk[c] as i32;
        // Two cells `k` apart on an axis share at most 3 - k places on it.
        let share = |a: usize, b: usize| 3 - a.abs_diff(b) as i32;
        for w in lo[3]..=hi[3] {
            let cap_w = share(w, p[3]);
            for z in lo[2]..=hi[2] {
                let cap_z = cap_w * share(z, p[2]);
                for y in lo[1]..=hi[1] {
                    let cap_y = cap_z * share(y, p[1]);
                    let row = g.index([0, y, z, w]);
                    for x in lo[0]..=hi[0] {
                        let d = row + x;
                        if d == c || self.st[d] != REV || self.unk[d] == 0 {
                            continue;
                        }
                        let Some(rd) = self.rem(d) else { return false };
                        // The rule fires only for one exact size of the shared set.
                        // Skip the count when that size is out of reach.
                        let ud = self.unk[d] as i32;
                        let most = uc.min(ud).min(cap_y * share(x, p[0]));
                        let want = if rc >= rd { uc - (rc - rd) } else { ud - (rd - rc) };
                        let fits = |v: i32| v >= 1 && v <= most;
                        if !(fits(want) || rc == rd && fits(ud)) {
                            continue;
                        }
                        let mut inter = 0i32;
                        for &j in g.nbrs(d) {
                            inter += (self.stamp[j as usize] == sc) as i32;
                        }
                        if inter == 0 {
                            continue;
                        }
                        let only_c = self.unk[c] as i32 - inter;
                        let only_d = self.unk[d] as i32 - inter;
                        if only_c + only_d == 0 {
                            continue;
                        }
                        // (mines only in c) - (mines only in d) = rc - rd.
                        let c_mines = rc - rd == only_c;
                        let d_mines = rd - rc == only_d;
                        if !c_mines && !d_mines {
                            continue;
                        }
                        for &j in g.nbrs(d) {
                            let j = j as usize;
                            if self.st[j] == UNK {
                                if self.stamp[j] == sc {
                                    self.stamp[j] = sd;
                                } else if d_mines {
                                    self.set(j, MINE);
                                } else {
                                    self.safe(j);
                                }
                            }
                        }
                        for &j in g.nbrs(c) {
                            let j = j as usize;
                            if self.st[j] == UNK && self.stamp[j] == sc {
                                if c_mines {
                                    self.set(j, MINE);
                                } else {
                                    self.safe(j);
                                }
                            }
                        }
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The whole board: the mine total settles what is left.
    fn global(&mut self) -> bool {
        if self.mines_known > self.mines_total || self.mines_total - self.mines_known > self.unknown {
            self.bad = true;
            return false;
        }
        if self.unknown == 0 {
            return false;
        }
        let left = self.mines_total - self.mines_known;
        if left != 0 && left != self.unknown {
            return false;
        }
        for i in 0..self.g.n {
            if self.st[i] == UNK {
                if left == 0 {
                    self.safe(i);
                } else {
                    self.set(i, MINE);
                }
            }
        }
        true
    }

    /// Board building only. Takes the hidden mines around one stuck number and
    /// puts them on cells the player knows nothing about, so that number opens
    /// all its neighbours. Every cell opened so far stays safe and every mine
    /// found so far stays a mine, but the proof may no longer hold: play the
    /// board from the start again before calling it fair.
    fn unblock(&mut self, mine: &mut [bool], rng: &mut Rng) -> bool {
        let g = self.g;
        // The stuck number with the fewest mines to move. Ties: pick at random.
        let mut pick = None;
        let (mut low, mut ties) = (u8::MAX, 0);
        for c in 0..g.n {
            if self.st[c] != REV || self.unk[c] == 0 || self.num[c] <= self.mk[c] {
                continue;
            }
            let r = self.num[c] - self.mk[c];
            if r < low {
                (low, ties) = (r, 0);
            }
            if r == low {
                ties += 1;
                if rng.below(ties) == 0 {
                    pick = Some(c);
                }
            }
        }
        let Some(c) = pick else { return false };
        self.cur += 2;
        let near = self.cur;
        self.stamp[c] = near;
        for &j in g.nbrs(c) {
            self.stamp[j as usize] = near;
        }
        let from: Vec<u32> = g.nbrs(c).iter().copied().filter(|&j| self.st[j as usize] == UNK && mine[j as usize]).collect();
        let mut to: Vec<u32> = Vec::with_capacity(from.len());
        // Best: cells that touch no open cell, so no shown number changes.
        let free = |s: &Self, mine: &[bool], i: usize| s.st[i] == UNK && !mine[i] && s.stamp[i] != near;
        for _ in 0..from.len() * 40 {
            if to.len() == from.len() {
                break;
            }
            let i = rng.below(g.n);
            if free(self, mine, i) && g.nbrs(i).iter().all(|&j| self.st[j as usize] != REV) {
                self.stamp[i] = near;
                to.push(i as u32);
            }
        }
        if to.len() < from.len() {
            let mut rest: Vec<u32> = (0..g.n as u32).filter(|&i| free(self, mine, i as usize)).collect();
            while to.len() < from.len() && !rest.is_empty() {
                to.push(rest.swap_remove(rng.below(rest.len())));
            }
        }
        if to.len() < from.len() {
            return false;
        }
        for (&a, &b) in from.iter().zip(&to) {
            for (cell, add) in [(a as usize, false), (b as usize, true)] {
                mine[cell] = add;
                for &j in g.nbrs(cell) {
                    let j = j as usize;
                    let t = self.truth.as_mut().expect("unblock needs the true counts");
                    t[j] = if add { t[j] + 1 } else { t[j] - 1 };
                    if self.st[j] == REV {
                        self.num[j] = t[j];
                        self.touch(j);
                    }
                }
            }
        }
        true
    }

    /// Deduce until nothing more follows.
    pub fn run(&mut self) {
        loop {
            while let Some(c) = self.queue.pop() {
                self.inq[c as usize] = false;
                self.single(c as usize);
            }
            if self.bad {
                return;
            }
            if let Some(c) = self.dirty.pop() {
                self.isdirty[c as usize] = false;
                if self.pair(c as usize) {
                    self.touch(c as usize);
                }
                continue;
            }
            if !self.global() {
                return;
            }
        }
    }
}

pub struct Deductions {
    pub safe: Vec<u32>,
    pub mines: Vec<u32>,
    /// Hidden cell least likely to be a mine, by a rough estimate.
    pub guess: Option<u32>,
}

/// Everything that follows from the open numbers. Player flags are not trusted.
pub fn deduce(b: &Board) -> Deductions {
    let g = &*b.grid;
    let mut s = Solver::new(g, b.mines, None);
    for i in 0..g.n {
        if b.state[i] == REVEALED {
            s.open(i, b.count[i]);
        }
    }
    s.run();
    let mut d = Deductions { safe: vec![], mines: vec![], guess: None };
    if s.bad {
        return d;
    }
    for i in 0..g.n {
        match s.st[i] {
            SAFE => d.safe.push(i as u32),
            MINE => d.mines.push(i as u32),
            _ => {}
        }
    }
    if d.safe.is_empty() && s.unknown > 0 {
        let base = (s.mines_total - s.mines_known) as f32 / s.unknown as f32;
        let mut best = (f32::MAX, None);
        for i in 0..g.n {
            if s.st[i] != UNK {
                continue;
            }
            let mut p = -1f32;
            for &c in g.nbrs(i) {
                let c = c as usize;
                if s.st[c] == REV {
                    p = p.max((s.num[c] - s.mk[c]) as f32 / s.unk[c] as f32);
                }
            }
            if p < 0.0 {
                p = base;
            }
            if p < best.0 {
                best = (p, Some(i as u32));
            }
        }
        d.guess = best.1;
    }
    d
}

/// Plays the board from `first` by logic alone, as far as it goes.
fn play_out<'a>(g: &'a Grid, mines: usize, count: Vec<u8>, first: usize) -> Solver<'a> {
    let num = count[first];
    let mut s = Solver::new(g, mines, Some(count));
    s.open(first, num);
    s.run();
    s
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        ((self.next() as u128 * n as u128) >> 64) as usize
    }
}

/// Random mines, keeping the first click and (if room allows) its neighbours clear.
pub fn random_mines(g: &Grid, mines: usize, first: usize, rng: &mut Rng) -> Vec<bool> {
    let mut banned = vec![false; g.n];
    banned[first] = true;
    if g.n - 1 - g.nbrs(first).len() >= mines {
        for &j in g.nbrs(first) {
            banned[j as usize] = true;
        }
    }
    let mut pool: Vec<u32> = (0..g.n as u32).filter(|&i| !banned[i as usize]).collect();
    let mut mine = vec![false; g.n];
    for k in 0..mines.min(pool.len()) {
        let r = k + rng.below(pool.len() - k);
        pool.swap(k, r);
        mine[pool[k] as usize] = true;
    }
    mine
}

pub struct Generated {
    pub mine: Vec<bool>,
    /// True if logic alone clears the board from the first click.
    pub fair: bool,
    /// Tries made. Only the tests read this.
    #[allow(dead_code)]
    pub attempts: u32,
}

/// Fresh random layouts to try before repairing one.
const PLAIN_TRIES: u32 = 2;

/// Builds a board. With `no_guess`, tries until logic can clear it or time runs out,
/// then falls back to the try that got furthest. The first tries are plain random
/// layouts. After that, a layout that gets stuck is repaired: the mines around a
/// stuck number move to cells the player knows nothing about.
/// The seed fixes the result only when no try runs into the time limit.
pub fn generate(g: &Grid, mines: usize, first: usize, seed: u64, no_guess: bool, budget: Duration) -> Generated {
    let mut rng = Rng(seed);
    let (start, budget) = (plat::clock(), budget.as_secs_f64());
    let mut best: Option<(usize, Vec<bool>)> = None;
    let mut attempts = 0;
    loop {
        attempts += 1;
        let mut mine = random_mines(g, mines, first, &mut rng);
        if !no_guess {
            return Generated { mine, fair: false, attempts };
        }
        let placed = mine.iter().filter(|&&m| m).count();
        let goal = g.n - placed;
        // The first number sees every other cell and tells nothing: no layout can be fair.
        if g.nbrs(first).len() == g.n - 1 && placed > 0 && goal > 1 {
            return Generated { mine, fair: false, attempts };
        }
        let mut s = play_out(g, placed, counts(g, &mine), first);
        // `proven` is true while `s` holds a start-to-here proof for `mine` as it is now.
        let mut proven = true;
        loop {
            if s.opened >= goal {
                if proven {
                    return Generated { mine, fair: true, attempts };
                }
                // Repairs changed numbers that earlier steps leaned on. Check from the start.
                let count = s.truth.take().unwrap();
                s = play_out(g, placed, count, first);
                proven = true;
                continue;
            }
            if proven && best.as_ref().map_or(true, |b| s.opened > b.0) {
                best = Some((s.opened, mine.clone()));
            }
            if plat::clock() - start > budget {
                return Generated { mine: best.unwrap().1, fair: false, attempts };
            }
            if attempts <= PLAIN_TRIES || !s.unblock(&mut mine, &mut rng) {
                break;
            }
            proven = false;
            s.run();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Status;
    use std::sync::Arc;

    #[test]
    fn neighbours() {
        let g = Grid::new([4, 4, 4, 4]);
        assert_eq!(g.nbrs(0).len(), 15);
        assert_eq!(g.nbrs(g.index([1, 1, 1, 1])).len(), 80);
        for i in 0..g.n {
            assert_eq!(g.index(g.coords(i)), i);
            for &j in g.nbrs(i) {
                assert!(g.nbrs(j as usize).contains(&(i as u32)));
            }
        }
        assert_eq!(Grid::new([5, 3, 1, 1]).nbrs(7).len(), 8);
    }

    #[test]
    fn first_click_is_clear() {
        let g = Grid::new([5, 5, 5, 5]);
        for seed in 0..50 {
            let first = (seed * 37) as usize % g.n;
            let mine = random_mines(&g, 30, first, &mut Rng(seed));
            assert_eq!(mine.iter().filter(|&&m| m).count(), 30);
            assert!(!mine[first]);
            assert!(g.nbrs(first).iter().all(|&j| !mine[j as usize]));
        }
    }

    /// Fair boards must be won by following the hint solver alone.
    #[test]
    fn fair_boards_are_solvable_by_hints() {
        let g = Arc::new(Grid::new([5, 5, 4, 4]));
        let mut fair = 0;
        for seed in 0..20 {
            let first = g.index([2, 2, 2, 2]);
            let gen = generate(&g, 14, first, seed, true, Duration::from_secs(5));
            if !gen.fair {
                continue;
            }
            fair += 1;
            let mut b = Board::new(g.clone(), 14);
            b.place(gen.mine);
            let mut out = vec![];
            b.reveal(first, &mut out);
            while b.status == Status::Playing {
                let d = deduce(&b);
                assert!(!d.safe.is_empty(), "stuck on a fair board, seed {seed}");
                for m in d.mines {
                    assert!(b.mine[m as usize]);
                }
                for s in d.safe {
                    assert!(!b.mine[s as usize]);
                    b.reveal(s as usize, &mut out);
                }
            }
            assert_eq!(b.status, Status::Won);
        }
        assert!(fair > 10);
    }

    /// Deductions must hold on boards that are not fair, too.
    #[test]
    fn deductions_are_sound() {
        let g = Arc::new(Grid::new([6, 5, 4, 3]));
        for seed in 0..40 {
            let mut rng = Rng(seed);
            let first = rng.below(g.n);
            let mut b = Board::new(g.clone(), 40);
            b.place(random_mines(&g, 40, first, &mut rng));
            let mut out = vec![];
            b.reveal(first, &mut out);
            loop {
                let d = deduce(&b);
                assert!(d.mines.iter().all(|&m| b.mine[m as usize]));
                assert!(d.safe.iter().all(|&s| !b.mine[s as usize]));
                if d.safe.is_empty() || b.status != Status::Playing {
                    break;
                }
                for s in d.safe {
                    b.reveal(s as usize, &mut out);
                }
            }
        }
    }

    #[test]
    fn chord_flag_and_undo() {
        let g = Arc::new(Grid::new([3, 3, 1, 1]));
        let mut b = Board::new(g.clone(), 1);
        let mut mine = vec![false; 9];
        mine[0] = true;
        b.place(mine);
        let mut out = vec![];
        assert!(b.reveal(4, &mut out));
        assert_eq!(b.count[4], 1);
        assert_eq!(out.len(), 1);
        let snap = b.snapshot();
        assert!(!b.chord(4, &mut out));
        assert!(b.toggle_flag(0));
        assert_eq!(b.flag_adj[4], 1);
        assert!(b.chord(4, &mut out));
        assert_eq!(b.status, Status::Won);
        b.restore(snap);
        assert_eq!((b.status, b.flags, b.revealed), (Status::Playing, 0, 1));
        // A wrong flag makes the chord hit the mine.
        b.toggle_flag(1);
        assert!(b.chord(4, &mut out));
        assert_eq!((b.status, b.exploded), (Status::Lost, Some(0)));
    }

    #[test]
    fn safe_beyond() {
        // Cells 0 1 2 above 3 4 5. With 3 and 4 open, 3 touches 0 1 and 4 touches 0 1 2 5.
        let g = Arc::new(Grid::new([3, 2, 1, 1]));
        let mut b = Board::new(g.clone(), 1);
        b.place(vec![true, false, false, false, false, false]);
        let mut out = vec![];
        b.reveal(3, &mut out);
        b.reveal(4, &mut out);
        assert_eq!((b.count[3], b.count[4], b.revealed), (1, 1, 2));
        assert_eq!(b.safe_beyond(3, 4), [2, 5]);
        assert!(b.safe_beyond(4, 3).is_empty());
        assert!(b.safe_beyond(3, 0).is_empty());
        assert!(b.open_all(&[2, 5], &mut out));
        assert_eq!(b.status, Status::Won);
        // Numbers that need different counts prove nothing.
        let mut b = Board::new(g.clone(), 2);
        b.place(vec![true, false, true, false, false, false]);
        b.reveal(3, &mut out);
        b.reveal(4, &mut out);
        assert_eq!((b.count[3], b.count[4]), (1, 2));
        assert!(b.safe_beyond(3, 4).is_empty());
        // A wrong flag evens the counts, and the cell they then clear is a mine.
        b.toggle_flag(5);
        assert_eq!(b.safe_beyond(3, 4), [2]);
        assert!(b.open_all(&[2], &mut out));
        assert_eq!((b.status, b.exploded), (Status::Lost, Some(2)));
    }

    #[test]
    fn flag_chord() {
        let g = Arc::new(Grid::new([3, 1, 1, 1]));
        let mut b = Board::new(g.clone(), 1);
        b.place(vec![true, false, false]);
        let mut out = vec![];
        b.reveal(2, &mut out);
        assert_eq!(b.status, Status::Won);
        let mut b = Board::new(g, 2);
        b.place(vec![true, false, true]);
        b.reveal(1, &mut out);
        assert_eq!(b.status, Status::Won);
        assert_eq!(b.flags, 2);
    }
}

#[cfg(test)]
mod checks {
    use super::*;
    use crate::board::{Board, Status, FLAGGED, HIDDEN};
    use std::sync::Arc;

    /// Tries every layout of `mines` mines that fits the open numbers.
    /// Returns, per cell, (a mine in some layout, safe in some layout).
    fn truth_table(g: &Grid, b: &Board, mines: usize) -> Option<(Vec<bool>, Vec<bool>)> {
        let n = g.n;
        assert!(n <= 40 && mines <= n);
        let open: Vec<usize> = (0..n).filter(|&i| b.state[i] == REVEALED).collect();
        let nb: Vec<u64> = (0..n).map(|i| g.nbrs(i).iter().fold(0, |a, &j| a | 1u64 << j)).collect();
        let open_mask = open.iter().fold(0, |a, &i| a | 1u64 << i);
        let fits = |m: u64| m & open_mask == 0 && open.iter().all(|&c| (m & nb[c]).count_ones() == b.count[c] as u32);
        let (mut any, mut all, mut found) = (0u64, !0u64, false);
        let lim = 1u64 << n;
        // All n-bit words with `mines` bits set, in rising order.
        let mut m = (1u64 << mines) - 1;
        while m < lim {
            if fits(m) {
                found = true;
                any |= m;
                all &= m;
            }
            if m == 0 {
                break;
            }
            let low = m & m.wrapping_neg();
            let up = m + low;
            m = (((up ^ m) >> 2) / low) | up;
        }
        found.then(|| ((0..n).map(|i| any >> i & 1 == 1).collect(), (0..n).map(|i| all >> i & 1 == 0).collect()))
    }

    /// Checks one position. Returns (cells brute force settles, cells of those the solver missed).
    fn check(b: &Board) -> (usize, usize) {
        let g = &*b.grid;
        let (can_mine, can_safe) = truth_table(g, b, b.mines).expect("a real board fits its own numbers");
        let d = deduce(b);
        let mut found = vec![false; g.n];
        for &s in &d.safe {
            assert!(!can_mine[s as usize], "cell {s} called safe: {:?} mines {:?} state {:?}", g.dims, b.mine, b.state);
            found[s as usize] = true;
        }
        for &m in &d.mines {
            assert!(!can_safe[m as usize], "cell {m} called a mine: {:?} mines {:?} state {:?}", g.dims, b.mine, b.state);
            found[m as usize] = true;
        }
        if let Some(c) = d.guess {
            assert!(d.safe.is_empty() && b.state[c as usize] != REVEALED && !found[c as usize]);
        }
        let settled = (0..g.n).filter(|&i| b.state[i] != REVEALED && !(can_mine[i] && can_safe[i]));
        let (mut all, mut missed) = (0, 0);
        for i in settled {
            all += 1;
            missed += !found[i] as usize;
        }
        (all, missed)
    }

    /// Every deduction must hold in every mine layout that fits the open numbers.
    /// Run with --nocapture to see how many forced cells the solver does not find.
    #[test]
    fn deductions_hold_in_every_layout() {
        let shapes: &[([usize; 4], &[usize])] = &[
            ([3, 3, 2, 2], &[2, 4]),
            ([4, 3, 1, 1], &[1, 3]),
            ([5, 4, 1, 1], &[4]),
            ([3, 3, 2, 1], &[3]),
            ([2, 2, 2, 2], &[3]),
            ([7, 1, 1, 1], &[2]),
        ];
        let mut rng = Rng(12345);
        for &(dims, list) in shapes {
            let g = Arc::new(Grid::new(dims));
            for &mines in list {
                let (mut positions, mut with_miss, mut cells, mut missed) = (0, 0, 0, 0);
                let mut tally = |r: (usize, usize)| {
                    positions += 1;
                    with_miss += (r.1 > 0) as usize;
                    cells += r.0;
                    missed += r.1;
                };
                for _ in 0..40 {
                    // Real play: follow the solver, open a random safe cell when it is stuck.
                    let first = rng.below(g.n);
                    let mut b = Board::new(g.clone(), mines);
                    b.place(random_mines(&g, mines, first, &mut rng));
                    let mut out = vec![];
                    b.reveal(first, &mut out);
                    while b.status == Status::Playing {
                        tally(check(&b));
                        let next = match deduce(&b).safe.first() {
                            Some(&s) => s as usize,
                            None => {
                                let safe: Vec<usize> = (0..g.n).filter(|&i| b.state[i] == HIDDEN && !b.mine[i]).collect();
                                safe[rng.below(safe.len())]
                            }
                        };
                        b.reveal(next, &mut out);
                    }
                    // Odd positions no flood would give: any set of safe cells open.
                    let mut b = Board::new(g.clone(), mines);
                    b.place(random_mines(&g, mines, first, &mut rng));
                    let share = 1 + rng.below(9);
                    for i in 0..g.n {
                        if !b.mine[i] && rng.below(10) < share {
                            b.state[i] = REVEALED;
                            b.revealed += 1;
                        }
                    }
                    tally(check(&b));
                }
                println!("{dims:?} {mines} mines: {positions} positions, {with_miss} with a miss, {missed} of {cells} forced cells missed");
            }
        }
    }

    /// The board builder's solver must never open a mine, and its counters must stay right.
    #[test]
    fn build_solver_is_sound() {
        let mut rng = Rng(99);
        for dims in [[3, 3, 2, 2], [4, 3, 1, 1], [5, 5, 3, 1], [7, 1, 1, 1], [4, 4, 4, 4], [1, 1, 1, 1], [2, 1, 1, 1], [9, 9, 1, 1]] {
            let g = Grid::new(dims);
            for round in 0..200 {
                let mines = rng.below(g.n / 2 + 1);
                let first = rng.below(g.n);
                let mut mine = random_mines(&g, mines, first, &mut rng);
                let placed = mine.iter().filter(|&&m| m).count();
                let mut s = play_out(&g, placed, counts(&g, &mine), first);
                // Half the rounds: repair until done, to test the state after mine moves.
                while round % 2 == 0 && s.opened < g.n - placed && s.unblock(&mut mine, &mut rng) {
                    s.run();
                }
                assert!(!s.bad);
                assert_eq!(mine.iter().filter(|&&m| m).count(), placed);
                assert_eq!(s.truth.as_deref(), Some(&counts(&g, &mine)[..]));
                for i in 0..g.n {
                    match s.st[i] {
                        REV => assert!(!mine[i] && s.num[i] == s.truth.as_ref().unwrap()[i]),
                        MINE => assert!(mine[i]),
                        SAFE => panic!("the build solver opens safe cells at once"),
                        _ => {}
                    }
                    let unk = g.nbrs(i).iter().filter(|&&j| s.st[j as usize] == UNK).count();
                    let mk = g.nbrs(i).iter().filter(|&&j| s.st[j as usize] == MINE).count();
                    assert_eq!((unk, mk), (s.unk[i] as usize, s.mk[i] as usize));
                }
                assert_eq!(s.opened, (0..g.n).filter(|&i| s.st[i] == REV).count());
                assert_eq!(s.unknown, (0..g.n).filter(|&i| s.st[i] == UNK).count());
            }
        }
    }

    /// Numbers that fit no layout must not panic or wrap. Needs a debug build to mean much.
    #[test]
    fn nonsense_numbers_do_not_panic() {
        let mut rng = Rng(7);
        for dims in [[3, 3, 2, 2], [4, 3, 1, 1], [5, 5, 3, 1], [7, 1, 1, 1], [1, 1, 1, 1]] {
            let g = Arc::new(Grid::new(dims));
            for _ in 0..2000 {
                let mut b = Board::new(g.clone(), rng.below(g.n + 3));
                b.placed = true;
                let top = if rng.below(2) == 0 { 3 } else { 90 };
                for i in 0..g.n {
                    b.count[i] = rng.below(top) as u8;
                    if rng.below(3) == 0 {
                        b.state[i] = REVEALED;
                    }
                }
                deduce(&b);
            }
        }
    }

    #[test]
    fn hints_on_odd_boards() {
        let g = Arc::new(Grid::new([5, 5, 3, 2]));
        let first = g.index([2, 2, 1, 1]);
        let mut rng = Rng(5);
        let mut b = Board::new(g.clone(), 20);
        // Nothing open, before and after the mines go down.
        let d = deduce(&b);
        assert!(d.safe.is_empty() && d.mines.is_empty() && d.guess.is_some());
        b.place(random_mines(&g, 20, first, &mut rng));
        let d = deduce(&b);
        assert!(d.safe.is_empty() && d.mines.is_empty() && d.guess.is_some());
        let mut out = vec![];
        b.reveal(first, &mut out);
        assert_eq!(b.status, Status::Playing);
        // Flags, right or wrong, change nothing.
        let plain = deduce(&b);
        for i in 0..g.n {
            if b.state[i] == HIDDEN && rng.below(3) == 0 {
                b.toggle_flag(i);
            }
        }
        let flagged = deduce(&b);
        assert!(b.flags > 0 && (0..g.n).any(|i| b.state[i] == FLAGGED && !b.mine[i]));
        assert_eq!((&plain.safe, &plain.mines, plain.guess), (&flagged.safe, &flagged.mines, flagged.guess));
        // A lost board still gives true answers.
        let snap = b.snapshot();
        let m = (0..g.n).find(|&i| b.mine[i] && b.state[i] == HIDDEN).unwrap();
        b.reveal(m, &mut out);
        assert_eq!(b.status, Status::Lost);
        let lost = deduce(&b);
        assert_eq!((&plain.safe, &plain.mines), (&lost.safe, &lost.mines));
        // A won board: every mine known, nothing to open, no guess.
        b.restore(snap);
        for i in 0..g.n {
            if b.state[i] == FLAGGED {
                b.toggle_flag(i);
            }
            if !b.mine[i] {
                b.reveal(i, &mut out);
            }
        }
        assert_eq!(b.status, Status::Won);
        let won = deduce(&b);
        assert!(won.safe.is_empty() && won.guess.is_none());
        assert_eq!(won.mines.len(), 20);
    }

    /// Dense boards need the repair step. They must still be won by hints alone.
    #[test]
    fn dense_boards_come_out_fair() {
        for (dims, mines) in [([6, 6, 6, 6], 300), ([5, 5, 5, 5], 100), ([16, 16, 1, 1], 85), ([30, 16, 1, 1], 99), ([8, 8, 8, 8], 400), ([6, 5, 4, 1], 40)] {
            let g = Arc::new(Grid::new(dims));
            for seed in 0..4 {
                let first = Rng(seed + 50).below(g.n);
                let gen = generate(&g, mines, first, seed, true, Duration::from_secs(20));
                assert!(gen.fair, "{dims:?} {mines} seed {seed}");
                assert_eq!(gen.mine.iter().filter(|&&m| m).count(), mines);
                assert!(!gen.mine[first]);
                if g.n - 1 - g.nbrs(first).len() >= mines {
                    assert!(g.nbrs(first).iter().all(|&j| !gen.mine[j as usize]));
                }
                // Same seed, same board, as long as time does not run out.
                assert!(gen.mine == generate(&g, mines, first, seed, true, Duration::from_secs(20)).mine);
                let mut b = Board::new(g.clone(), mines);
                b.place(gen.mine);
                let mut out = vec![];
                b.reveal(first, &mut out);
                while b.status == Status::Playing {
                    let d = deduce(&b);
                    assert!(!d.safe.is_empty(), "stuck on a fair board: {dims:?} {mines} seed {seed}");
                    for s in d.safe {
                        b.reveal(s as usize, &mut out);
                    }
                }
                assert_eq!(b.status, Status::Won);
            }
        }
    }

    #[test]
    fn edge_shapes_generate() {
        // One cell, two cells, a line, more mines than room.
        for (dims, mines) in [([1, 1, 1, 1], 1), ([2, 1, 1, 1], 1), ([1, 1, 3, 1], 1), ([3, 3, 1, 1], 8), ([3, 3, 1, 1], 99), ([1, 9, 1, 1], 3)] {
            let g = Arc::new(Grid::new(dims));
            for first in 0..g.n {
                for fair in [false, true] {
                    let gen = generate(&g, mines, first, first as u64, fair, Duration::from_millis(20));
                    assert!(!gen.mine[first]);
                    assert_eq!(gen.mine.iter().filter(|&&m| m).count(), mines.min(g.n - 1));
                    let mut b = Board::new(g.clone(), mines);
                    b.place(gen.mine);
                    let mut out = vec![];
                    assert!(b.reveal(first, &mut out));
                    assert!(b.status == Status::Playing || b.status == Status::Won);
                    deduce(&b);
                }
            }
        }
        // A first click that sees the whole board can never be fair: say so at once.
        let g = Grid::new([2, 2, 2, 2]);
        let t = std::time::Instant::now();
        let gen = generate(&g, 5, 3, 1, true, Duration::from_secs(30));
        assert!(!gen.fair && gen.attempts == 1 && t.elapsed() < Duration::from_secs(5));
    }
}
