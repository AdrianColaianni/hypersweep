//! Colours. Two palettes: Rosé Pine, and a Christmas one built on it.

use macroquad::prelude::Color;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub const fn rgb(h: u32) -> Color {
    Color {
        r: ((h >> 16) & 255) as f32 / 255.0,
        g: ((h >> 8) & 255) as f32 / 255.0,
        b: (h & 255) as f32 / 255.0,
        a: 1.0,
    }
}

pub struct Pal {
    pub bg: Color,
    pub bar: Color,
    pub frame: Color,
    pub frame_hl: Color,
    pub hid: Color,
    pub hid_hl: Color,
    pub rev: Color,
    pub rev_hl: Color,
    pub hid_pin: Color,
    pub hid_both: Color,
    pub rev_pin: Color,
    pub rev_both: Color,
    pub block: Color,
    pub pin: Color,
    pub pin2: Color,
    pub hid_pin2: Color,
    pub rev_pin2: Color,
    pub dot: Color,
    pub pressed: Color,
    pub text: Color,
    pub dim: Color,
    pub gold: Color,
    pub red: Color,
    pub green: Color,
    pub btn: Color,
    pub btn_hot: Color,
    /// A button that is switched on, and the board that is picked in the menu.
    pub on: Color,
    /// The cell under a mine that did not go off.
    pub mine_cell: Color,
    /// The body of a mine and the glint on it.
    pub mine: Color,
    pub glint: Color,
    pub num: [Color; 8],
    /// Menu, New, Hint, Undo, Fit, Help.
    pub tints: [Color; 6],
}

static PINE: Pal = Pal {
    bg: rgb(0x191724),
    bar: rgb(0x1f1d2e),
    frame: rgb(0x26233a),
    frame_hl: rgb(0x524f67),
    hid: rgb(0x524f67),
    hid_hl: rgb(0x7c7896),
    rev: rgb(0x1f1d2e),
    rev_hl: rgb(0x393552),
    hid_pin: rgb(0xa58a6c),
    hid_both: rgb(0x9b86bd),
    rev_pin: rgb(0x40362f),
    rev_both: rgb(0x3d3358),
    block: rgb(0x9ccfd8),
    pin: rgb(0xebbcba),
    pin2: rgb(0x9ccfd8),
    hid_pin2: rgb(0x73899a),
    rev_pin2: rgb(0x323847),
    dot: rgb(0x3e8fb0),
    pressed: rgb(0x2a273f),
    text: rgb(0xe0def4),
    dim: rgb(0x908caa),
    gold: rgb(0xf6c177),
    red: rgb(0xeb6f92),
    green: rgb(0x9ccfd8),
    btn: rgb(0x26233a),
    btn_hot: rgb(0x403d52),
    on: rgb(0x31748f),
    mine_cell: rgb(0x7a4358),
    mine: rgb(0x191724),
    glint: rgb(0xe0def4),
    num: [
        rgb(0x9ccfd8),
        rgb(0x3e8fb0),
        rgb(0xeb6f92),
        rgb(0xc4a7e7),
        rgb(0xf6c177),
        rgb(0xebbcba),
        rgb(0xea9a97),
        rgb(0x908caa),
    ],
    tints: [rgb(0xc4a7e7), rgb(0x9ccfd8), rgb(0xf6c177), rgb(0xeb6f92), rgb(0x3e8fb0), rgb(0xea9a97)],
};

/// Rosé Pine at Christmas: the same night, with fir green cells, berry red frames and flags, and gold.
static XMAS: Pal = Pal {
    bg: rgb(0x191724),
    bar: rgb(0x1f1d2e),
    frame: rgb(0x3b2136),
    frame_hl: rgb(0x524f67),
    hid: rgb(0x38655a),
    hid_hl: rgb(0x5d9c86),
    rev: rgb(0x1f1d2e),
    rev_hl: rgb(0x393552),
    hid_pin: rgb(0xb59a62),
    hid_both: rgb(0x9b86bd),
    rev_pin: rgb(0x40362f),
    rev_both: rgb(0x3d3358),
    block: rgb(0xe0def4),
    pin: rgb(0xf6c177),
    pin2: rgb(0x9ccfd8),
    hid_pin2: rgb(0x7f97c9),
    rev_pin2: rgb(0x2f3550),
    dot: rgb(0xf6c177),
    pressed: rgb(0x2a273f),
    text: rgb(0xe0def4),
    dim: rgb(0x908caa),
    gold: rgb(0xf6c177),
    red: rgb(0xeb6f92),
    green: rgb(0x9ccfd8),
    btn: rgb(0x26233a),
    btn_hot: rgb(0x403d52),
    on: rgb(0x3b7a66),
    mine_cell: rgb(0x7a4358),
    mine: rgb(0x191724),
    glint: rgb(0xe0def4),
    num: [
        rgb(0x9ccfd8),
        rgb(0x7fc99b),
        rgb(0xeb6f92),
        rgb(0xc4a7e7),
        rgb(0xf6c177),
        rgb(0xebbcba),
        rgb(0xea9a97),
        rgb(0x908caa),
    ],
    tints: [rgb(0xc4a7e7), rgb(0x8fd3a8), rgb(0xf6c177), rgb(0xeb6f92), rgb(0x9ccfd8), rgb(0xebbcba)],
};

static FESTIVE: AtomicBool = AtomicBool::new(false);

pub fn set_xmas(on: bool) {
    FESTIVE.store(on, Relaxed);
}

pub fn xmas() -> bool {
    FESTIVE.load(Relaxed)
}

/// The palette in use.
pub fn pal() -> &'static Pal {
    if xmas() {
        &XMAS
    } else {
        &PINE
    }
}

/// True in December, by the clock in UTC. The Christmas theme starts switched on then.
pub fn december() -> bool {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    month((secs / 86400) as i64) == 12
}

/// The month, 1 to 12, of a day counted from 1970-01-01.
fn month(days: i64) -> u32 {
    // Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    (if mp < 10 { mp + 3 } else { mp - 9 }) as u32
}

#[cfg(test)]
mod tests {
    use super::month;

    #[test]
    fn months() {
        assert_eq!(month(0), 1); // 1970-01-01
        assert_eq!(month(58), 2); // 1970-02-28
        assert_eq!(month(59), 3); // 1970-03-01
        assert_eq!(month(20_800), 12); // 2026-12-13
        assert_eq!(month(20_819), 1); // 2027-01-01
        assert_eq!(month(19_782), 2); // 2024-02-29
        assert_eq!(month(19_783), 3); // 2024-03-01
    }
}
