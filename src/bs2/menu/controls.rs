//! GameCoob's Controls page (Settings, down): which key and which gamepad
//! button press each GameCube button and each of the app's own actions.
//! Not in BS2.
//!
//! Pick a row and press A, then press the key or button it should be: a
//! key changes the keyboard column, a USB pad's button the Pad column, a
//! GameCube controller's button (on an adapter) the GC Pad column. The new
//! key or button leaves whatever it did before (Skip Intro, which only
//! works in the intro, keeps sharing its key with a button). Nothing
//! pressed for a few seconds leaves the row as it was.
//!
//! Below the buttons: the sticks' dead zone and the rumble strength (left
//! and right change them; a new strength buzzes the pads), stick
//! calibration for the pad that confirms it, and a row that puts
//! everything back to the defaults.

use super::page_fx::row_in;
use super::{fit, with_a, MenuAssets, Pad, SHADOW, WHITE};
use super::super::sound::{self, se};
use super::super::ui::{cp1252, Rgba, Ui};
use crate::bs2::pad::{PAD_BUTTON_A, PAD_BUTTON_B};
use crate::gamepad::report::DevKey;
use crate::input::{
    gc_button_name, key_name, pad_button_name, Bindings, Control, KeyCode, StickCal, CONTROLS, MAX_DEAD_ZONE, RUMBLE_NAMES,
};
use alloc::string::String;
use alloc::vec::Vec;

/// Rows on screen at once.
const VISIBLE: usize = 9;
/// Frames a capture waits for a key or button (5 s at 50 Hz).
const CAPTURE: u32 = 250;
/// Frames after A before a capture listens, so the A that started it (and
/// its key repeat) is not taken as the new binding.
const GRACE: u32 = 20;

/// What a frame of the page did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Upd {
    Stay,
    /// B: back to the cube's side.
    Back,
    /// The bindings changed: save them and use them.
    Changed,
}

/// Stick calibration, step by step.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Cal {
    /// Waiting for a pad, sticks let go, to press A: that pad's rest.
    Centre,
    /// Rolling `dev`'s sticks around their edges until it presses A;
    /// `gone` counts frames without it.
    Range { dev: DevKey, centre: [i16; 4], min: [i16; 4], max: [i16; 4], gone: u32 },
}

pub struct Controls {
    sel: usize,
    top: usize,
    /// Frames left of a capture on `sel`, if one is on.
    capture: Option<u32>,
    grace: u32,
    cal: Option<Cal>,
}

/// The rows after the controls.
const DEAD_ZONE: usize = CONTROLS.len();
const RUMBLE: usize = DEAD_ZONE + 1;
const CALIBRATE: usize = RUMBLE + 1;
const RESET: usize = CALIBRATE + 1;

/// Rows: the controls, the settings, then "Reset to defaults".
fn rows() -> usize {
    RESET + 1
}

/// The least reach (of full tilt, each way) a calibrated stick must show.
const MIN_REACH: i32 = 32767 * 30 / 100;
/// Under this the stick was not moved at all (it keeps the default).
const UNMOVED: i32 = 32767 * 10 / 100;

/// Calibration `centre` / `min` / `max` as a [`StickCal`], or why not. A
/// stick that never moved keeps the default reach; one that moved too
/// little in some direction fails.
fn finish_cal(dev: DevKey, centre: [i16; 4], min: [i16; 4], max: [i16; 4]) -> Result<StickCal, &'static str> {
    let mut c = StickCal { dev, centre, min, max };
    let mut any = false;
    for s in [0, 2] {
        let reach = |i: usize| ((c.max[i] as i32 - c.centre[i] as i32), (c.centre[i] as i32 - c.min[i] as i32));
        let (r0, r1) = (reach(s), reach(s + 1));
        let most = r0.0.max(r0.1).max(r1.0).max(r1.1);
        if most < UNMOVED {
            for i in s..s + 2 {
                c.min[i] = (c.centre[i] as i32 - 32767).max(-32768) as i16;
                c.max[i] = (c.centre[i] as i32 + 32767).min(32767) as i16;
            }
            continue;
        }
        if r0.0.min(r0.1).min(r1.0).min(r1.1) < MIN_REACH {
            return Err(if s == 0 { "Left stick: roll it all the way round." } else { "Right stick: roll it all the way round." });
        }
        any = true;
    }
    if any { Ok(c) } else { Err("The sticks did not move: nothing saved.") }
}

impl Controls {
    pub fn new() -> Controls {
        Controls { sel: 0, top: 0, capture: None, grace: 0, cal: None }
    }

    /// Opening the page: the top row, no capture.
    pub fn enter(&mut self) {
        *self = Controls::new();
    }

    /// Waiting for a key or button, or calibrating: the app keeps its own
    /// keys (reset, the system dialog, ...) to itself until then.
    pub fn capturing(&self) -> bool {
        self.capture.is_some() || self.cal.is_some()
    }

    /// One frame of calibrating.
    fn calibrate(&mut self, p: &Pad, b: &mut Bindings, note: &mut Option<String>) -> Upd {
        if p.b {
            self.cal = None;
            sound::play(se::FACE_BACK);
            *note = Some(String::from("Calibration cancelled."));
            return Upd::Stay;
        }
        if self.grace > 0 {
            self.grace -= 1;
            return Upd::Stay;
        }
        match self.cal {
            Some(Cal::Centre) => {
                if let Some(s) = p.sticks.iter().flatten().find(|s| s.a) {
                    self.cal = Some(Cal::Range { dev: s.dev, centre: s.raw, min: s.raw, max: s.raw, gone: 0 });
                    self.grace = GRACE;
                    sound::play(se::ENTER);
                }
                Upd::Stay
            }
            Some(Cal::Range { dev, centre, mut min, mut max, gone }) => {
                let Some(s) = p.sticks.iter().flatten().find(|s| s.dev == dev) else {
                    // Unplugged (a second without it).
                    if gone >= 50 {
                        self.cal = None;
                        sound::play(se::FACE_BACK);
                        *note = Some(String::from("The controller went away: nothing saved."));
                    } else {
                        self.cal = Some(Cal::Range { dev, centre, min, max, gone: gone + 1 });
                    }
                    return Upd::Stay;
                };
                for i in 0..4 {
                    min[i] = min[i].min(s.raw[i]);
                    max[i] = max[i].max(s.raw[i]);
                }
                self.cal = Some(Cal::Range { dev, centre, min, max, gone: 0 });
                if !s.a {
                    return Upd::Stay;
                }
                self.cal = None;
                match finish_cal(dev, centre, min, max) {
                    Ok(c) => {
                        b.set_cal(c);
                        sound::play(se::ENTER);
                        *note = Some(String::from("Sticks calibrated for this controller."));
                        Upd::Changed
                    }
                    Err(e) => {
                        sound::play(se::FACE_BACK);
                        *note = Some(String::from(e));
                        Upd::Stay
                    }
                }
            }
            None => Upd::Stay,
        }
    }

    /// One frame. `p` is the menu's pad; its `key` and `pad_press` are the
    /// raw key and gamepad buttons pressed this frame.
    pub fn update(&mut self, p: &Pad, b: &mut Bindings, note: &mut Option<String>) -> Upd {
        if self.cal.is_some() {
            return self.calibrate(p, b, note);
        }
        if let Some(left) = self.capture {
            if self.grace > 0 {
                self.grace -= 1;
                return Upd::Stay;
            }
            let (c, name) = CONTROLS[self.sel];
            if let Some(k) = p.key {
                b.bind_key(c, k);
                self.capture = None;
                sound::play(se::ENTER);
                *note = Some(alloc::format!("{name}: {} on the keyboard.", key_name(k)));
                return Upd::Changed;
            }
            if p.pad_press != 0 {
                let bit = 1u32 << p.pad_press.trailing_zeros();
                b.bind_pad(c, bit);
                self.capture = None;
                sound::play(se::ENTER);
                *note = Some(alloc::format!("{name}: {} on USB pads.", pad_button_name(bit)));
                return Upd::Changed;
            }
            if p.gc_press != 0 {
                let bit = 1u16 << p.gc_press.trailing_zeros();
                b.bind_gc(c, bit);
                self.capture = None;
                sound::play(se::ENTER);
                *note = Some(alloc::format!("{name}: {} on GameCube controllers.", gc_button_name(bit)));
                return Upd::Changed;
            }
            if left == 0 {
                self.capture = None;
                sound::play(se::FACE_BACK);
                *note = Some(String::from("Nothing pressed: no change."));
            } else {
                self.capture = Some(left - 1);
            }
            return Upd::Stay;
        }
        // Enter and Escape always work here as A and B if a remap left
        // those with no key at all.
        let a = p.a || (p.key == Some(KeyCode::Char('\r')) && b.keys_for(Control::Button(PAD_BUTTON_A)).is_empty());
        let back = p.b || (p.key == Some(KeyCode::Esc) && b.keys_for(Control::Button(PAD_BUTTON_B)).is_empty());
        if back {
            return Upd::Back;
        }
        let n = rows();
        if p.up && self.sel > 0 {
            self.sel -= 1;
            sound::play(se::CURSOR);
        }
        if p.down && self.sel + 1 < n {
            self.sel += 1;
            sound::play(se::CURSOR);
        }
        if self.sel < self.top {
            self.top = self.sel;
        }
        if self.sel >= self.top + VISIBLE {
            self.top = self.sel + 1 - VISIBLE;
        }
        // Left / right step the settings rows.
        let step = (p.right as i32) - (p.left as i32);
        match self.sel {
            DEAD_ZONE if step != 0 => {
                let dz = (b.dead_zone as i32 + step * 2).clamp(0, MAX_DEAD_ZONE as i32) as u8;
                if dz != b.dead_zone {
                    b.dead_zone = dz;
                    sound::play(se::CURSOR);
                    return Upd::Changed;
                }
                return Upd::Stay;
            }
            RUMBLE if step != 0 || a => {
                let n = RUMBLE_NAMES.len() as i32;
                let to = if a { (b.rumble as i32 + 1) % n } else { (b.rumble as i32 + step).clamp(0, n - 1) };
                if to as u8 != b.rumble {
                    b.rumble = to as u8;
                    sound::play(se::CURSOR);
                    return Upd::Changed;
                }
                return Upd::Stay;
            }
            _ => {}
        }
        if a {
            match self.sel {
                DEAD_ZONE => {}
                CALIBRATE => {
                    sound::play(se::ENTER);
                    self.cal = Some(Cal::Centre);
                    self.grace = GRACE;
                }
                RESET => {
                    if *b == Bindings::default() {
                        *note = Some(String::from("Already the defaults."));
                        return Upd::Stay;
                    }
                    *b = Bindings::default();
                    sound::play(se::ENTER);
                    *note = Some(String::from("All controls back to the defaults."));
                    return Upd::Changed;
                }
                _ => {
                    sound::play(se::ENTER);
                    self.capture = Some(CAPTURE);
                    self.grace = GRACE;
                }
            }
        }
        Upd::Stay
    }

    /// The page over the backdrop (584 x 448 units), at alpha `a`.
    pub fn draw<'a>(&self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, b: &Bindings, age: i32, a: f32) {
        let white = with_a(WHITE, a);
        let dim = with_a([0.75, 0.8, 0.9, 1.0], a);
        let gold = with_a([1.0, 0.93, 0.6, 1.0], a);
        const SIZE: f32 = 18.0;
        const COLS: [f32; 4] = [64.0, 206.0, 336.0, 450.0];
        const WIDTHS: [f32; 4] = [138.0, 126.0, 110.0, 96.0];
        let text = |ui: &mut Ui<'a, '_>, x: f32, y: f32, w: f32, s: &str, c: Rgba| {
            let s = fit(&ma.font, &cp1252(s), w, SIZE);
            ui.label(&ma.font, x + 2.0, y + 2.0, SIZE, &s, with_a(SHADOW, c[3]), 2);
            ui.label(&ma.font, x, y, SIZE, &s, c, 2);
        };
        let y0 = 104.0;
        if let Some(cal) = self.cal {
            // The calibration steps in place of the table.
            text(ui, COLS[0], y0, 460.0, "Calibrate Sticks", gold);
            let lines: Vec<String> = match cal {
                Cal::Centre => alloc::vec![
                    String::from("Let go of both sticks on the controller"),
                    String::from("to calibrate, then press its A."),
                ],
                Cal::Range { centre, min, max, .. } => {
                    // How far each stick has gone, the least of its four
                    // directions, as a share of full tilt.
                    let reach = |s: usize| {
                        (s..s + 2)
                            .map(|i| (max[i] as i32 - centre[i] as i32).min(centre[i] as i32 - min[i] as i32))
                            .min()
                            .unwrap_or(0)
                            .max(0)
                            * 100
                            / 32767
                    };
                    alloc::vec![
                        String::from("Roll both sticks slowly around their edges,"),
                        String::from("a few times, then press A."),
                        String::new(),
                        alloc::format!("Left stick: {}%    Right stick: {}%", reach(0), reach(2)),
                    ]
                }
            };
            for (i, l) in lines.iter().enumerate() {
                text(ui, COLS[0], y0 + 40.0 + i as f32 * 26.0, 460.0, l, white);
            }
            text(ui, COLS[0], y0 + 40.0 + 6.0 * 26.0, 460.0, "B: cancel", dim);
            return;
        }
        for (i, h) in ["Button", "Keyboard", "Pad", "GC Pad"].into_iter().enumerate() {
            text(ui, COLS[i], y0, WIDTHS[i], h, dim);
        }
        let step = 26.0;
        for (vis, row) in (self.top..rows().min(self.top + VISIBLE)).enumerate() {
            let y = y0 + 32.0 + vis as f32 * step;
            // each row slides in after the one above, as the page opens
            let (dx, k) = row_in(age, vis);
            let text = |ui: &mut Ui<'a, '_>, x: f32, y: f32, w: f32, s: &str, c: Rgba| text(ui, x + dx, y, w, s, with_a(c, c[3] * k));
            let (white, gold, dim) = (with_a(white, a * k), with_a(gold, a * k), with_a(dim, a * k));
            let on = row == self.sel;
            let c = if on { gold } else { white };
            if on {
                ui.label(&ma.font, COLS[0] - 18.0 + dx, y, SIZE, b">", c, 2);
            }
            let setting = |ui: &mut Ui<'a, '_>, name: &str, value: String| {
                text(ui, COLS[0], y, WIDTHS[0], name, c);
                let v = if on { alloc::format!("<  {value}  >") } else { value };
                text(ui, COLS[1], y, 300.0, &v, c);
            };
            match row {
                DEAD_ZONE => {
                    setting(ui, "Dead Zone", alloc::format!("{}%", b.dead_zone));
                    continue;
                }
                RUMBLE => {
                    setting(ui, "Rumble", String::from(RUMBLE_NAMES[b.rumble as usize % RUMBLE_NAMES.len()]));
                    continue;
                }
                CALIBRATE => {
                    let n = b.cal.len();
                    text(ui, COLS[0], y, WIDTHS[0], "Calibrate", c);
                    let s = match n {
                        0 => String::from("No pads calibrated"),
                        1 => String::from("1 pad calibrated"),
                        n => alloc::format!("{n} pads calibrated"),
                    };
                    text(ui, COLS[1], y, 300.0, &s, if on { c } else { dim });
                    continue;
                }
                RESET => {
                    text(ui, COLS[0], y, 400.0, "Reset all to defaults", c);
                    continue;
                }
                _ => {}
            }
            let (ctl, name) = CONTROLS[row];
            text(ui, COLS[0], y, WIDTHS[0], name, c);
            if on && self.capture.is_some() {
                let secs = self.capture.unwrap_or(0).div_ceil(50).max(1);
                let s = alloc::format!("Press a key or button... {secs}");
                text(ui, COLS[1], y, WIDTHS[1] + WIDTHS[2] + WIDTHS[3], &s, gold);
                continue;
            }
            let join = |v: Vec<String>| if v.is_empty() { String::from("-") } else { v.join(", ") };
            let keys = join(b.keys_for(ctl).into_iter().map(key_name).collect());
            let pads = join(b.pad_for(ctl).into_iter().map(|x| String::from(pad_button_name(x))).collect());
            let gcs = join(b.gc_for(ctl).into_iter().map(|x| String::from(gc_button_name(x))).collect());
            for (i, v) in [keys, pads, gcs].iter().enumerate() {
                text(ui, COLS[i + 1], y, WIDTHS[i + 1], v, c);
            }
        }
        // More rows above or below.
        if self.top > 0 {
            text(ui, COLS[0] - 18.0, y0 + 32.0 - 14.0, 20.0, "^", dim);
        }
        if self.top + VISIBLE < rows() {
            text(ui, COLS[0] - 18.0, y0 + 32.0 + (VISIBLE as f32 - 0.4) * step, 20.0, "v", dim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_checks_reach() {
        let dev = DevKey::default();
        let c = [100, -50, 0, 0];
        // Left stick round its edges, right stick untouched: saved, the
        // right stick keeps the full default reach.
        let cal = finish_cal(dev, c, [-25000, -27000, 0, 0], [26000, 24000, 0, 0]).unwrap();
        assert_eq!((cal.min[0], cal.max[1]), (-25000, 24000));
        assert_eq!((cal.min[2], cal.max[3]), (-32767, 32767));
        // Only pushed right: fails.
        assert!(finish_cal(dev, c, [0, -50, 0, 0], [26000, -50, 0, 0]).is_err());
        // Nothing moved: fails.
        assert!(finish_cal(dev, c, c, c).is_err());
    }
}
