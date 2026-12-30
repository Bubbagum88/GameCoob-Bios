//! GameCoob: the mosaic title of the sub-cube pages (Boot, Apps, Drives,
//! Firmware...), in the spirit of the console's Options and Calendar
//! screens: the page's name is built from the menu's small mosaic cubes
//! (the IPL's own cube model, res 104), which rush in from in front of the
//! screen along Hermite curves, spinning, and settle into the word. Once
//! settled the word sways gently and a light sweeps across it now and
//! then; leaving the page, the cubes fly back out and fade. Not in BS2,
//! whose mosaic only knows the words in its glyph tables.
//!
//! The rows under the title come in with [`row_in`]: each slides in from
//! the right a little after the one above.

use super::super::fx::{self, FxCube, FxData, Rgba};
use super::super::gbase::hermite;
use super::super::render::View;
use super::super::rnd::rand;
use crate::sdk::gx::Gx;
use alloc::vec::Vec;

/// Mosaic units between cells (x and y).
const PITCH: f32 = 8.0;
/// The mosaic cube's scale (BS2's mosaic uses 0.792 for its words).
const SCALE: f32 = 0.792;
/// Where the word's centre sits: the top of the page, where the old
/// titles were.
const CENTRE: [f32; 3] = [0.0, 153.0, 100.0];
/// Frames a cube takes to fly in, and the most it waits before it starts.
const FLY: i32 = 34;
const STAGGER: i32 = 14;
/// Frames the cubes take to fly back out.
const LEAVE: i32 = 14;
/// Frames between light sweeps once the word is up.
const SWEEP_EVERY: i32 = 150;

/// The colours of the cube a page grew out of: the main cube side's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tint {
    /// Game Play's purple (`game_color`).
    Game,
    /// Memory Card's blue.
    Memory,
    /// Options' green (`option_color`, pair 0).
    Settings,
}

impl Tint {
    fn colors(self) -> (Rgba, Rgba) {
        match self {
            // Menu_SetDefaults' gameColor and optionColor pair 0, read as
            // FxOption_SetColors reads them (light r g b, dark r g b
            // interleaved).
            Tint::Game => ([130, 50, 160, 255], [50, 20, 70, 255]),
            Tint::Settings => ([180, 255, 0, 255], [20, 100, 50, 255]),
            Tint::Memory => ([90, 150, 255, 255], [20, 40, 110, 255]),
        }
    }
}

/// A 5 x 7 dot font for page names: one byte per row, bit 4 the left
/// column.
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        _ => [0; 7],
    }
}

/// The lit cells of `word`, as (column, row) with row 0 at the top.
pub fn cells(word: &str) -> Vec<(i32, i32)> {
    let mut v = Vec::new();
    for (k, c) in word.chars().enumerate() {
        let g = glyph(c);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits & (0x10 >> col) != 0 {
                    v.push((k as i32 * 6 + col, row as i32));
                }
            }
        }
    }
    v
}

struct Cell {
    target: [f32; 3],
    start: [f32; 3],
    /// Start tangent of the flight (a swirl around the word).
    swirl: [f32; 2],
    delay: i32,
    spin: [i16; 3],
    col: i32,
}

/// One page's mosaic title.
pub struct PageFx {
    cells: Vec<Cell>,
    width: i32,
    frame: i32,
    /// Frame the leave started on.
    leaving: Option<i32>,
    light: Rgba,
    dark: Rgba,
}

fn frand(lo: f32, hi: f32) -> f32 {
    lo + (rand() % 10_000) as f32 / 10_000.0 * (hi - lo)
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

impl PageFx {
    pub fn new() -> PageFx {
        PageFx { cells: Vec::new(), width: 0, frame: 0, leaving: None, light: [0; 4], dark: [0; 4] }
    }

    /// Fly `word` in, in the colours of `tint`.
    pub fn start(&mut self, word: &str, tint: Tint) {
        let c = cells(word);
        let width = c.iter().map(|&(x, _)| x).max().unwrap_or(0) + 1;
        let (light, dark) = tint.colors();
        let cells = c
            .into_iter()
            .map(|(col, row)| {
                let target = [
                    CENTRE[0] + (col as f32 - (width - 1) as f32 / 2.0) * PITCH,
                    CENTRE[1] + (3.0 - row as f32) * PITCH,
                    CENTRE[2],
                ];
                // from in front of the screen, spread round the word
                let a = frand(0.0, core::f32::consts::TAU);
                let r = frand(120.0, 260.0);
                let start = [libm::cosf(a) * r, CENTRE[1] * 0.3 + libm::sinf(a) * r * 0.6, frand(380.0, 620.0)];
                let s = frand(1.5, 3.0) * if rand() % 2 == 0 { 1.0 } else { -1.0 };
                Cell {
                    target,
                    start,
                    swirl: [-libm::sinf(a) * r * s, libm::cosf(a) * r * s * 0.6],
                    // left to right, with some scatter
                    delay: col * STAGGER / width.max(1) + (rand() % 6) as i32,
                    spin: [(rand() % 0x10000) as i16, (rand() % 0x10000) as i16, (rand() % 0x10000) as i16],
                    col,
                }
            })
            .collect();
        *self = PageFx { cells, width, frame: 0, leaving: None, light, dark };
    }

    /// Fly the word back out (the page is closing).
    pub fn leave(&mut self) {
        if self.leaving.is_none() && !self.cells.is_empty() {
            self.leaving = Some(self.frame);
        }
    }

    /// One logic frame.
    pub fn update(&mut self) {
        if self.cells.is_empty() {
            return;
        }
        self.frame += 1;
        if self.leaving.is_some_and(|l| self.frame - l > LEAVE) {
            self.cells.clear();
        }
    }

    /// Frames since the word started flying in (0 when none is up).
    pub fn age(&self) -> i32 {
        if self.leaving.is_some() { 1000 } else { self.frame }
    }

    fn cubes(&self) -> (Vec<FxCube>, Vec<u8>, Vec<Rgba>, Vec<Rgba>) {
        let n = self.cells.len();
        let (mut cubes, mut alpha, mut light, mut dark) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
        let f = self.frame as f32;
        let out = self.leaving.map(|l| ((self.frame - l) as f32 / LEAVE as f32).clamp(0.0, 1.0));
        // the light sweep: a band moving left to right across the columns
        let since = self.frame - (FLY + STAGGER);
        let sweep = if since > 0 { (since % SWEEP_EVERY) as f32 / 30.0 * (self.width + 8) as f32 - 4.0 } else { -100.0 };
        for c in &self.cells {
            let t = ((self.frame - c.delay) as f32 / FLY as f32).clamp(0.0, 1.0);
            let mut p = [0.0; 3];
            for k in 0..3 {
                let v0 = if k < 2 { c.swirl[k] } else { 0.0 };
                p[k] = hermite(t, 0.0, c.start[k], v0, 1.0, c.target[k], 0.0);
            }
            // settled: a slow sway, column by column
            let landed = ((self.frame - c.delay - FLY) as f32 / 20.0).clamp(0.0, 1.0);
            p[2] += landed * 4.0 * libm::sinf(f * 0.05 + c.col as f32 * 0.35);
            let k = 1.0 - ease_out(t);
            let mut rot = c.spin.map(|s| (s as f32 * k) as i16);
            let mut a = (t * 4.0).min(1.0);
            if let Some(o) = out {
                // back out toward the viewer, tumbling
                let e = o * o;
                p[2] += e * 500.0;
                p[0] += (c.target[0] - CENTRE[0]) * e * 1.5;
                rot = c.spin.map(|s| (s as f32 * e * 0.5) as i16);
                a *= 1.0 - o;
            }
            let lit = (1.0 - (c.col as f32 - sweep).abs() / 3.0).max(0.0) * landed;
            let mix = |x: u8| (x as f32 + (255.0 - x as f32) * lit * 0.6) as u8;
            cubes.push(FxCube { scale: [SCALE; 3], rot, pos: p });
            alpha.push((a * 255.0) as u8);
            light.push([mix(self.light[0]), mix(self.light[1]), mix(self.light[2]), 255]);
            dark.push(self.dark);
        }
        (cubes, alpha, light, dark)
    }

    /// Draw the cubes with the mosaic camera `view`; `fade` is the page's
    /// alpha.
    pub fn draw<'a>(&self, gx: &mut Gx<'a>, data: &'a FxData, view: &View, fade: u8) {
        if self.cells.is_empty() {
            return;
        }
        let (c, a, l, d) = self.cubes();
        fx::draw::draw_cubes(gx, data, view, &c, &a, &l, &d, fade);
    }
}

/// How row `i` of a page list comes in, `frame` frames after the page
/// opened: (x offset in layout units, alpha 0..1). Each row starts two
/// frames after the one above and eases in over 14.
pub fn row_in(frame: i32, i: usize) -> (f32, f32) {
    let t = ((frame - 6 - i as i32 * 2) as f32 / 14.0).clamp(0.0, 1.0);
    let e = ease_out(t);
    ((1.0 - e) * 60.0, e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_cells() {
        // I: 5 + 1 + 5 lit cells (top bar, stem, bottom bar)
        assert_eq!(cells("I").len(), 3 + 5 + 3);
        let w = cells("AB");
        assert!(w.iter().all(|&(x, y)| (0..11).contains(&x) && (0..7).contains(&y)));
        assert!(w.iter().any(|&(x, _)| x >= 6));
        assert!(cells(" ").is_empty());
    }

    #[test]
    fn rows_slide_in_in_turn() {
        assert_eq!(row_in(0, 0), (60.0, 0.0));
        let (x0, a0) = row_in(14, 0);
        let (x1, a1) = row_in(14, 1);
        assert!(x0 < x1 && a0 > a1);
        assert_eq!(row_in(100, 5), (0.0, 1.0));
    }
}
