//! GameCoob's Boot page (Game Play cube, left): the firmware's boot
//! entries, the way a BIOS boot menu shows them. Not in BS2.
//!
//! Up and down pick an entry; START boots it once (BootNext). A opens a
//! short list for that entry:
//!
//! * Boot it now: BootNext, then restart.
//! * Make it first: move it to the top of BootOrder, so the firmware
//!   starts it by default.
//! * Move it: up and down carry it through the list, A or B puts it down
//!   and saves the new BootOrder.
//! * Turn it off / on: LOAD_OPTION_ACTIVE, so the firmware skips it (it
//!   stays in the list here, greyed, to turn back on).
//!
//! The last row is Auto boot: Off, or the seconds the main menu waits
//! before it boots the first entry that is on (other than GameCoob's
//! own); any button stops it. A steps through [`AUTO_STEPS`].
//!
//! The entry GameCoob itself was started from (BootCurrent) can't be
//! turned off, and neither can the last entry that is on, so the PC
//! always has something to boot. Every change is written straight away;
//! the caller then reads the list back from the firmware.

use super::page_fx::row_in;
use super::{fit, with_a, BootRow, MenuAssets, Pad, SHADOW, WHITE};
use super::super::sound::{self, se};
use super::super::ui::{cp1252, Rgba, Ui};
use alloc::format;
use alloc::string::String;

/// Rows on screen at once.
const VISIBLE: usize = 8;

/// Auto boot's settings, seconds (0 = off).
pub const AUTO_STEPS: [u8; 6] = [0, 3, 5, 10, 30, 60];

/// The next Auto boot setting after `s`.
pub fn next_auto(s: u8) -> u8 {
    let i = AUTO_STEPS.iter().position(|&x| x == s).unwrap_or(0);
    AUTO_STEPS[(i + 1) % AUTO_STEPS.len()]
}

/// The entry's list, in order.
const OPS: [Op; 4] = [Op::BootNow, Op::First, Op::Move, Op::Toggle];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    BootNow,
    First,
    Move,
    Toggle,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    List,
    /// The entry's list is open on this op.
    Ops(usize),
    /// Carrying the selected entry; true once it has moved.
    Move(bool),
}

/// What a frame of the page did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Upd {
    Stay,
    /// B: back to the cube's side.
    Back,
    /// Boot this entry once (BootNext).
    Boot(u16),
    /// The order of the rows changed: save it as BootOrder.
    Order,
    /// Turn this entry on (true) or off.
    Active(u16, bool),
    /// Save this Auto boot setting (seconds, 0 = off).
    AutoBoot(u8),
}

pub struct BootPage {
    sel: usize,
    top: usize,
    mode: Mode,
}

impl BootPage {
    pub fn new() -> BootPage {
        BootPage { sel: 0, top: 0, mode: Mode::List }
    }

    /// Opening the page: the top entry, nothing open.
    pub fn enter(&mut self) {
        *self = BootPage::new();
    }

    /// `n` is the number of rows, the Auto boot row included.
    fn scroll(&mut self, n: usize) {
        self.sel = self.sel.min(n.saturating_sub(1));
        if self.sel < self.top {
            self.top = self.sel;
        }
        if self.sel >= self.top + VISIBLE {
            self.top = self.sel + 1 - VISIBLE;
        }
        self.top = self.top.min(n.saturating_sub(VISIBLE));
    }

    /// One frame. `rows` is the list as shown; a move reorders it in
    /// place (the caller saves it on [`Upd::Order`]). `current` is
    /// BootCurrent, `auto` the Auto boot setting.
    pub fn update(&mut self, p: &Pad, rows: &mut [BootRow], current: Option<u16>, auto: u8, note: &mut Option<String>) -> Upd {
        let n = rows.len();
        // the entries, then Auto boot
        let all = n + 1;
        self.scroll(all);
        match self.mode {
            Mode::List => {
                if p.b {
                    return Upd::Back;
                }
                if p.up && self.sel > 0 {
                    self.sel -= 1;
                    sound::play(se::CURSOR);
                }
                if p.down && self.sel + 1 < all {
                    self.sel += 1;
                    sound::play(se::CURSOR);
                }
                self.scroll(all);
                if self.sel == n {
                    if p.a {
                        let s = next_auto(auto);
                        sound::play(se::CHANGE);
                        *note = Some(match s {
                            0 => String::from("Auto boot off."),
                            s => format!("The menu boots the first entry after {s} s."),
                        });
                        return Upd::AutoBoot(s);
                    }
                    return Upd::Stay;
                }
                if p.start {
                    return self.boot(&rows[self.sel], note);
                }
                if p.a {
                    sound::play(se::DECIDE);
                    self.mode = Mode::Ops(0);
                }
                Upd::Stay
            }
            Mode::Ops(i) => {
                if p.b {
                    sound::play(se::CANCEL);
                    self.mode = Mode::List;
                    return Upd::Stay;
                }
                if p.up && i > 0 {
                    self.mode = Mode::Ops(i - 1);
                    sound::play(se::CURSOR);
                }
                if p.down && i + 1 < OPS.len() {
                    self.mode = Mode::Ops(i + 1);
                    sound::play(se::CURSOR);
                }
                if !p.a {
                    return Upd::Stay;
                }
                let row = &rows[self.sel];
                match OPS[i] {
                    Op::BootNow => {
                        self.mode = Mode::List;
                        self.boot(row, note)
                    }
                    Op::First => {
                        self.mode = Mode::List;
                        if self.sel == 0 {
                            *note = Some(String::from("Already first."));
                            sound::play(se::BUZZER);
                            return Upd::Stay;
                        }
                        rows[..=self.sel].rotate_right(1);
                        *note = Some(format!("{} boots first now.", rows[0].desc));
                        self.sel = 0;
                        self.scroll(all);
                        sound::play(se::CONFIRM);
                        Upd::Order
                    }
                    Op::Move => {
                        sound::play(se::DECIDE);
                        self.mode = Mode::Move(false);
                        Upd::Stay
                    }
                    Op::Toggle => {
                        let on = !row.active;
                        if !on && Some(row.num) == current {
                            *note = Some(String::from("GameCoob starts from this one: it stays on."));
                            sound::play(se::BUZZER);
                            return Upd::Stay;
                        }
                        if !on && rows.iter().filter(|r| r.active).count() <= 1 {
                            *note = Some(String::from("Keep at least one entry on."));
                            sound::play(se::BUZZER);
                            return Upd::Stay;
                        }
                        self.mode = Mode::List;
                        sound::play(se::CONFIRM);
                        let num = row.num;
                        let state = if on { "on" } else { "off" };
                        *note = Some(format!("{} turned {state}.", row.desc));
                        Upd::Active(num, on)
                    }
                }
            }
            Mode::Move(moved) => {
                let mut moved = moved;
                if p.up && self.sel > 0 {
                    rows.swap(self.sel, self.sel - 1);
                    self.sel -= 1;
                    moved = true;
                    sound::play(se::CURSOR);
                }
                if p.down && self.sel + 1 < n {
                    rows.swap(self.sel, self.sel + 1);
                    self.sel += 1;
                    moved = true;
                    sound::play(se::CURSOR);
                }
                self.scroll(all);
                self.mode = Mode::Move(moved);
                if p.a || p.b || p.start {
                    self.mode = Mode::List;
                    if moved {
                        sound::play(se::CONFIRM);
                        *note = Some(String::from("Boot order saved."));
                        return Upd::Order;
                    }
                    sound::play(se::CANCEL);
                }
                Upd::Stay
            }
        }
    }

    fn boot(&self, row: &BootRow, note: &mut Option<String>) -> Upd {
        if !row.active {
            *note = Some(String::from("This entry is off: turn it on first."));
            sound::play(se::BUZZER);
            return Upd::Stay;
        }
        sound::play(se::GAME_START);
        Upd::Boot(row.num)
    }

    pub fn draw<'a>(&self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, rows: &[BootRow], current: Option<u16>, auto: u8, age: i32, a: f32) {
        let white = with_a(WHITE, a);
        let dim = with_a([0.75, 0.8, 0.9, 1.0], a);
        let off = with_a([0.55, 0.58, 0.65, 1.0], a);
        let gold = with_a([1.0, 0.93, 0.6, 1.0], a);
        const SIZE: f32 = 18.0;
        let text = |ui: &mut Ui<'a, '_>, x: f32, y: f32, w: f32, s: &str, c: Rgba, align| {
            let s = fit(&ma.font, &cp1252(s), w, SIZE);
            ui.label(&ma.font, x + 2.0, y + 2.0, SIZE, &s, with_a(SHADOW, c[3]), align);
            ui.label(&ma.font, x, y, SIZE, &s, c, align);
        };
        const X: f32 = 78.0;
        let y0 = 104.0;
        text(ui, X, y0, 300.0, if rows.is_empty() { "No firmware boot entries." } else { "Boot order" }, dim, 2);
        let step = 28.0;
        let ops_open = matches!(self.mode, Mode::Ops(_));
        // Narrower names while the entry's list sits on the right.
        let name_w = if ops_open { 250.0 } else { 290.0 };
        for (vis, i) in (self.top..(rows.len() + 1).min(self.top + VISIBLE)).enumerate() {
            let y = y0 + 32.0 + vis as f32 * step;
            // each row slides in after the one above, as the page opens
            let (dx, k) = row_in(age, vis);
            let text = |ui: &mut Ui<'a, '_>, x: f32, y: f32, w: f32, s: &str, c: Rgba, align| text(ui, x + dx, y, w, s, with_a(c, c[3] * k), align);
            let Some(r) = rows.get(i) else {
                // the Auto boot row, after a gap
                let on = i == self.sel;
                let c = if on { gold } else { white };
                if on {
                    text(ui, X - 18.0, y + 6.0, 20.0, ">", c, 2);
                }
                let v = if auto == 0 { String::from("Off") } else { format!("{auto} s") };
                text(ui, X, y + 6.0, 300.0, &format!("Auto boot: {v}"), c, 2);
                continue;
            };
            let on = i == self.sel;
            let moving = on && matches!(self.mode, Mode::Move(_));
            let base = if r.active { white } else { off };
            let c = if on { gold } else { base };
            if on {
                text(ui, X - 18.0, y, 20.0, if moving { "=" } else { ">" }, c, 2);
            }
            text(ui, X, y, 30.0, &format!("{}", i + 1), if on { gold } else { dim }, 2);
            text(ui, X + 30.0, y, name_w, &r.desc, c, 2);
            if !ops_open {
                let tag = match (Some(r.num) == current, r.active) {
                    (true, _) => "GameCoob",
                    (false, false) => "off",
                    _ => "",
                };
                text(ui, 530.0, y, 120.0, tag, if r.active { dim } else { off }, 1);
            }
        }
        if self.top > 0 {
            text(ui, X - 18.0, y0 + 32.0 - 14.0, 20.0, "^", dim, 2);
        }
        if self.top + VISIBLE < rows.len() + 1 {
            text(ui, X - 18.0, y0 + 32.0 + (VISIBLE as f32 - 0.4) * step, 20.0, "v", dim, 2);
        }
        // The selected entry's list, beside it.
        if let Mode::Ops(k) = self.mode {
            let r = &rows[self.sel.min(rows.len() - 1)];
            let vis = self.sel.saturating_sub(self.top) as f32;
            let bx = 360.0;
            let by = (y0 + 32.0 + vis * step - 10.0).min(448.0 - 60.0 - OPS.len() as f32 * step);
            ui.fill(bx - 14.0, by - 8.0, 200.0, OPS.len() as f32 * step + 12.0, with_a([0.05, 0.05, 0.12, 0.75], a));
            for (j, op) in OPS.iter().enumerate() {
                let label = match op {
                    Op::BootNow => "Boot it now",
                    Op::First => "Make it first",
                    Op::Move => "Move it",
                    Op::Toggle if r.active => "Turn it off",
                    Op::Toggle => "Turn it on",
                };
                let y = by + j as f32 * step;
                let c = if j == k { gold } else { white };
                if j == k {
                    text(ui, bx - 12.0, y, 20.0, ">", c, 2);
                }
                text(ui, bx + 4.0, y, 170.0, label, c, 2);
            }
        }
        let hint = match self.mode {
            Mode::List if self.sel >= rows.len() => "A: change   B: back",
            Mode::List => "A: options   START: boot once   B: back",
            Mode::Ops(_) => "A: choose   B: close",
            Mode::Move(_) => "Up / Down: move   A: put it here",
        };
        text(ui, 292.0, 346.0, 500.0, hint, dim, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> alloc::vec::Vec<BootRow> {
        [(1, "Windows", true), (3, "Linux", true), (0, "Shell", false)]
            .into_iter()
            .map(|(num, d, active)| BootRow { num, desc: d.into(), active })
            .collect()
    }

    fn press(f: impl Fn(&mut Pad)) -> Pad {
        let mut p = Pad::default();
        f(&mut p);
        p
    }

    fn nums(r: &[BootRow]) -> alloc::vec::Vec<u16> {
        r.iter().map(|r| r.num).collect()
    }

    #[test]
    fn make_first_moves_to_top() {
        let (mut b, mut r, mut n) = (BootPage::new(), rows(), None);
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.a = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        assert_eq!(b.update(&press(|p| p.a = true), &mut r, None, 0, &mut n), Upd::Order);
        assert_eq!(nums(&r), [3, 1, 0]);
    }

    #[test]
    fn move_carries_and_saves_once_moved() {
        let (mut b, mut r, mut n) = (BootPage::new(), rows(), None);
        b.update(&press(|p| p.a = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.a = true), &mut r, None, 0, &mut n);
        // put down where it was: nothing to save
        assert_eq!(b.update(&press(|p| p.a = true), &mut r, None, 0, &mut n), Upd::Stay);
        b.update(&press(|p| p.a = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.a = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        assert_eq!(b.update(&press(|p| p.a = true), &mut r, None, 0, &mut n), Upd::Order);
        assert_eq!(nums(&r), [3, 0, 1]);
    }

    fn toggle(b: &mut BootPage, r: &mut [BootRow], row: usize, current: Option<u16>) -> Upd {
        let mut n = None;
        b.enter();
        for _ in 0..row {
            b.update(&press(|p| p.down = true), r, current, 0, &mut n);
        }
        b.update(&press(|p| p.a = true), r, current, 0, &mut n);
        for _ in 0..3 {
            b.update(&press(|p| p.down = true), r, current, 0, &mut n);
        }
        b.update(&press(|p| p.a = true), r, current, 0, &mut n)
    }

    #[test]
    fn keeps_gamecoob_and_one_entry_on() {
        let (mut b, mut r) = (BootPage::new(), rows());
        // BootCurrent stays on
        assert_eq!(toggle(&mut b, &mut r, 0, Some(1)), Upd::Stay);
        assert_eq!(toggle(&mut b, &mut r, 1, Some(1)), Upd::Active(3, false));
        r[1].active = false;
        // the last one on stays on
        assert_eq!(toggle(&mut b, &mut r, 0, None), Upd::Stay);
        assert_eq!(toggle(&mut b, &mut r, 2, None), Upd::Active(0, true));
    }

    #[test]
    fn auto_boot_row_steps() {
        let (mut b, mut r, mut n) = (BootPage::new(), rows(), None);
        for _ in 0..5 {
            b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        }
        assert_eq!(b.update(&press(|p| p.a = true), &mut r, None, 0, &mut n), Upd::AutoBoot(3));
        assert_eq!(b.update(&press(|p| p.a = true), &mut r, None, 60, &mut n), Upd::AutoBoot(0));
        assert_eq!(b.update(&press(|p| p.start = true), &mut r, None, 0, &mut n), Upd::Stay);
    }

    #[test]
    fn off_entries_do_not_boot() {
        let (mut b, mut r, mut n) = (BootPage::new(), rows(), None);
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        assert_eq!(b.update(&press(|p| p.start = true), &mut r, None, 0, &mut n), Upd::Boot(3));
        b.update(&press(|p| p.down = true), &mut r, None, 0, &mut n);
        assert_eq!(b.update(&press(|p| p.start = true), &mut r, None, 0, &mut n), Upd::Stay);
    }
}
