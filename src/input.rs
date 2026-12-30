//! GameCoob's input layer: the keyboard and USB gamepads through binding
//! tables. A binding sends a physical input either to an emulated
//! GameCube controller, which BS2's own pad code ([`crate::bs2::pad`])
//! then reads exactly as the IPL does, or straight to the app as an
//! [`AppAction`] (the system dialog, the reset switch, ...), which no
//! controller has.
//!
//! UEFI reports key presses but never releases. A key bound to a button
//! holds it for [`HOLD`] seconds after each press; the keyboard's own
//! repeat keeps it held while the key is down, so holding A spins the
//! cube and holding an arrow gets the IPL's d-pad repeat. Two presses of
//! the same key closer than [`HOLD`] read as one.
//!
//! Gamepads ([`crate::gamepad`]) report whole states, so they need no
//! holds. A GameCube controller on an adapter keeps its port and goes
//! through [`DEFAULT_GC`] (each button as itself until remapped); any
//! other pad goes through [`DEFAULT_PAD`], by button position. Every
//! pad's sticks go through its calibration, if it has one, and the dead
//! zone ([`shape_sticks`]).

use crate::bs2::pad::*;
use crate::gamepad::report::{DevKey, GamepadState, Pad, Polled, btn};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// How long a key press holds its button, in seconds.
pub const HOLD: f32 = 0.15;

/// A key, independent of the firmware's key codes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyCode {
    /// A printable key as typed, so case matters ('\r' is Enter, '\u{8}'
    /// Backspace).
    Char(char),
    Up,
    Down,
    Left,
    Right,
    Esc,
    /// F1..F12.
    F(u8),
}

/// What the app does itself, outside the emulated controllers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppAction {
    /// The system dialog (firmware setup, restart, power off).
    System,
    /// Open or close the stand-in disc drive's tray.
    Eject,
    /// Pull, break or re-insert the stand-in memory card in slot 0 or 1.
    Slot(u8),
    /// The console's reset switch.
    Reset,
    /// Skip the intro to the menu.
    SkipIntro,
    /// Show the frame timings.
    Stats,
}

/// Where a binding sends its input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    /// Hold `button` (`PAD_BUTTON_*` / `PAD_TRIGGER_*` bits) on each
    /// controller in `pads` (bit 0 is controller 1; in a gamepad binding,
    /// the gamepad's own controller).
    Button { pads: u8, button: u16 },
    Action(AppAction),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Binding {
    pub key: KeyCode,
    pub target: Target,
}

const fn pad1(key: KeyCode, button: u16) -> Binding {
    Binding { key, target: Target::Button { pads: 1, button } }
}

const fn act(key: KeyCode, a: AppAction) -> Binding {
    Binding { key, target: Target::Action(a) }
}

use KeyCode::*;

/// The built-in keyboard bindings. A key may have several.
pub const DEFAULT_KEYS: &[Binding] = &[
    pad1(Up, PAD_BUTTON_UP),
    pad1(Down, PAD_BUTTON_DOWN),
    pad1(Left, PAD_BUTTON_LEFT),
    pad1(Right, PAD_BUTTON_RIGHT),
    pad1(Char('\r'), PAD_BUTTON_A),
    pad1(Char('a'), PAD_BUTTON_A),
    pad1(Char('A'), PAD_BUTTON_A),
    pad1(Char('\u{8}'), PAD_BUTTON_B),
    pad1(Esc, PAD_BUTTON_B),
    act(Esc, AppAction::SkipIntro),
    pad1(Char(' '), PAD_BUTTON_START),
    pad1(Char('s'), PAD_BUTTON_START),
    pad1(Char('S'), PAD_BUTTON_START),
    pad1(Char('x'), PAD_BUTTON_X),
    pad1(Char('y'), PAD_BUTTON_Y),
    pad1(Char('q'), PAD_TRIGGER_L),
    pad1(Char('e'), PAD_TRIGGER_R),
    // z is Z on controller 1, shift-Z on all four (the boot easter eggs).
    pad1(Char('z'), PAD_TRIGGER_Z),
    Binding { key: Char('Z'), target: Target::Button { pads: 0xF, button: PAD_TRIGGER_Z } },
    act(F(10), AppAction::System),
    act(Char('d'), AppAction::Eject),
    act(Char('D'), AppAction::Eject),
    act(Char('1'), AppAction::Slot(0)),
    act(Char('2'), AppAction::Slot(1)),
    act(Char('r'), AppAction::Reset),
    act(Char('R'), AppAction::Reset),
    act(F(3), AppAction::Stats),
];

/// One binding's hold.
#[derive(Clone, Copy, Default)]
struct Hold {
    /// Held until this time.
    until: f32,
    /// Pressed since the last frame, so it counts even if the frame comes
    /// after `until`.
    fresh: bool,
    /// Held until [`Keyboard::unlatch`].
    latched: bool,
}

/// The keyboard as four controllers plus app actions.
pub struct Keyboard {
    bindings: Vec<Binding>,
    holds: Vec<Hold>,
    actions: Vec<AppAction>,
}

impl Keyboard {
    pub fn new(bindings: &[Binding]) -> Keyboard {
        Keyboard { bindings: bindings.to_vec(), holds: alloc::vec![Hold::default(); bindings.len()], actions: Vec::new() }
    }

    /// A key press at time `now` (seconds).
    pub fn press(&mut self, key: KeyCode, now: f32) {
        for (b, h) in self.bindings.iter().zip(self.holds.iter_mut()) {
            if b.key != key {
                continue;
            }
            match b.target {
                Target::Button { .. } => {
                    h.until = now + HOLD;
                    h.fresh = true;
                }
                Target::Action(a) => self.actions.push(a),
            }
        }
    }

    /// Keep `key`'s buttons held until [`Keyboard::unlatch`] (the boot
    /// easter eggs want Z held until the jingle).
    pub fn latch(&mut self, key: KeyCode) {
        for (b, h) in self.bindings.iter().zip(self.holds.iter_mut()) {
            if b.key == key {
                h.latched = true;
            }
        }
    }

    /// Whether `key` holds `button` (on any controller).
    pub fn binds(&self, key: KeyCode, button: u16) -> bool {
        self.bindings.iter().any(|b| b.key == key && matches!(b.target, Target::Button { button: x, .. } if x & button != 0))
    }

    pub fn unlatch(&mut self) {
        self.holds.iter_mut().for_each(|h| h.latched = false);
    }

    /// The four controllers for one logic frame at time `now`. All four
    /// read as plugged in.
    pub fn pads(&mut self, now: f32) -> [PadStatus; 4] {
        let mut pads = [PadStatus::IDLE; 4];
        for (b, h) in self.bindings.iter().zip(self.holds.iter_mut()) {
            if let Target::Button { pads: mask, button } = b.target {
                if h.fresh || h.latched || now < h.until {
                    for (i, p) in pads.iter_mut().enumerate() {
                        if mask & (1 << i) != 0 {
                            p.button |= button;
                        }
                    }
                }
                h.fresh = false;
            }
        }
        pads
    }

    /// The actions pressed since the last call.
    pub fn take_actions(&mut self) -> Vec<AppAction> {
        core::mem::take(&mut self.actions)
    }
}

/// A gamepad binding: a [`btn`] bit and what it does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PadBinding {
    pub button: u32,
    pub target: Target,
}

const fn gp(button: u32, b: u16) -> PadBinding {
    PadBinding { button, target: Target::Button { pads: 1, button: b } }
}

/// The built-in gamepad bindings, for pads that are not GameCube
/// controllers. By position: the bottom face button is A and the right
/// one B (Xbox A / B, PlayStation cross / circle), the left one X and the
/// top one Y; the triggers are L and R and either shoulder is Z. The Xbox /
/// PS / Home button opens the system dialog.
pub const DEFAULT_PAD: &[PadBinding] = &[
    gp(btn::SOUTH, PAD_BUTTON_A),
    gp(btn::EAST, PAD_BUTTON_B),
    gp(btn::WEST, PAD_BUTTON_X),
    gp(btn::NORTH, PAD_BUTTON_Y),
    gp(btn::L2, PAD_TRIGGER_L),
    gp(btn::R2, PAD_TRIGGER_R),
    gp(btn::L1, PAD_TRIGGER_Z),
    gp(btn::R1, PAD_TRIGGER_Z),
    gp(btn::START, PAD_BUTTON_START),
    gp(btn::UP, PAD_BUTTON_UP),
    gp(btn::DOWN, PAD_BUTTON_DOWN),
    gp(btn::LEFT, PAD_BUTTON_LEFT),
    gp(btn::RIGHT, PAD_BUTTON_RIGHT),
    PadBinding { button: btn::GUIDE, target: Target::Action(AppAction::System) },
];

/// Add controller `s` into `p` (both plugged in, buttons merged, the
/// stick tilted furthest wins).
pub fn merge(p: &mut PadStatus, s: &PadStatus) {
    p.button |= s.button;
    let far = |x: i8, y: i8| (x as i32).pow(2) + (y as i32).pow(2);
    if far(s.stick_x, s.stick_y) > far(p.stick_x, p.stick_y) {
        (p.stick_x, p.stick_y) = (s.stick_x, s.stick_y);
    }
    if far(s.substick_x, s.substick_y) > far(p.substick_x, p.substick_y) {
        (p.substick_x, p.substick_y) = (s.substick_x, s.substick_y);
    }
    p.trigger_left = p.trigger_left.max(s.trigger_left);
    p.trigger_right = p.trigger_right.max(s.trigger_right);
    p.err = PAD_ERR_NONE;
}

/// A GameCube controller's button binding: a `PAD_BUTTON_*` /
/// `PAD_TRIGGER_*` bit and what it does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GcBinding {
    pub button: u16,
    pub target: Target,
}

const fn gc(b: u16) -> GcBinding {
    GcBinding { button: b, target: Target::Button { pads: 1, button: b } }
}

/// The built-in bindings for GameCube controllers on an adapter: each
/// button is itself.
pub const DEFAULT_GC: &[GcBinding] = &[
    gc(PAD_BUTTON_A),
    gc(PAD_BUTTON_B),
    gc(PAD_BUTTON_X),
    gc(PAD_BUTTON_Y),
    gc(PAD_TRIGGER_Z),
    gc(PAD_TRIGGER_L),
    gc(PAD_TRIGGER_R),
    gc(PAD_BUTTON_START),
    gc(PAD_BUTTON_UP),
    gc(PAD_BUTTON_DOWN),
    gc(PAD_BUTTON_LEFT),
    gc(PAD_BUTTON_RIGHT),
];

/// A pad's stick calibration, from the Controls page: per axis (left x,
/// left y, right x, right y) the raw middle and the raw values at full
/// tilt each way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StickCal {
    pub dev: DevKey,
    pub centre: [i16; 4],
    pub min: [i16; 4],
    pub max: [i16; 4],
}

/// The GameCube's full tilt, on the scale the sticks come out at.
const FULL: f32 = 100.0;

/// Raw sticks (-32768..32767 at the uncalibrated full tilt) on the
/// GameCube's scale: through `cal` if the pad has one, then the dead zone
/// `dz` (percent of full tilt), round, so a stick inside it reads centred
/// and the rest of its travel still reaches full tilt.
pub fn shape_sticks(raw: [i16; 4], cal: Option<&StickCal>, dz: u8) -> [i8; 4] {
    let mut v = [0f32; 4];
    for (i, o) in v.iter_mut().enumerate() {
        let r = raw[i] as f32;
        *o = match cal {
            Some(c) => {
                let d = r - c.centre[i] as f32;
                let reach = if d >= 0.0 { c.max[i] as f32 - c.centre[i] as f32 } else { c.centre[i] as f32 - c.min[i] as f32 };
                d * FULL / reach.max(1.0)
            }
            None => r * FULL / 32767.0,
        };
    }
    let dz = (dz as f32).clamp(0.0, 90.0);
    let mut out = [0i8; 4];
    for s in 0..2 {
        let (x, y) = (v[2 * s], v[2 * s + 1]);
        let mag = libm::sqrtf(x * x + y * y);
        let k = if mag <= dz || mag == 0.0 { 0.0 } else { (mag - dz) / (FULL - dz) * FULL / mag };
        out[2 * s] = libm::roundf(x * k).clamp(-127.0, 127.0) as i8;
        out[2 * s + 1] = libm::roundf(y * k).clamp(-127.0, 127.0) as i8;
    }
    out
}

/// A native pad's sticks on the raw scale (the adapter already centres
/// them where they were when plugged in; full tilt is about 100).
fn native_raw(s: &PadStatus) -> [i16; 4] {
    let f = |v: i8| (v as i32 * 32767 / 100).clamp(-32768, 32767) as i16;
    [f(s.stick_x), f(s.stick_y), f(s.substick_x), f(s.substick_y)]
}

/// A pad's raw sticks, for calibrating.
pub fn raw_sticks(pad: &Pad) -> [i16; 4] {
    match pad {
        Pad::Native(s) => native_raw(s),
        Pad::Mapped(g) => [g.lx, g.ly, g.rx, g.ry],
    }
}

/// Send `target` from controller `port`: GameCube buttons onto `own` (that
/// controller) or the others its mask names, actions on the press only.
fn send(pads: &mut [PadStatus; 4], own: &mut PadStatus, actions: &mut Vec<AppAction>, port: usize, target: Target, pressed: bool) {
    match target {
        Target::Button { pads: mask, button } => {
            for i in 0..4 {
                if mask & (1 << i) != 0 {
                    let to = (port + i) & 3;
                    if to == port {
                        own.button |= button;
                    } else {
                        pads[to].button |= button;
                        pads[to].err = PAD_ERR_NONE;
                    }
                }
            }
        }
        Target::Action(a) if pressed => actions.push(a),
        Target::Action(_) => {}
    }
}

/// One pad as its controller would see it on its own: buttons through
/// `b`'s bindings, sticks calibrated and dead-zoned. Buttons it sends to
/// other controllers go into `pads`, actions into `actions`.
fn own_status(pads: &mut [PadStatus; 4], actions: &mut Vec<AppAction>, b: &Bindings, p: &Polled) -> PadStatus {
    let port = p.port & 3;
    let cal = b.cal.iter().find(|c| c.dev == p.dev);
    let raw = raw_sticks(&p.pad);
    let [sx, sy, cx, cy] = shape_sticks(raw, cal, b.dead_zone);
    let mut own = PadStatus { stick_x: sx, stick_y: sy, substick_x: cx, substick_y: cy, ..PadStatus::IDLE };
    match &p.pad {
        Pad::Native(s) => {
            own.trigger_left = s.trigger_left;
            own.trigger_right = s.trigger_right;
            for g in b.gc.iter().filter(|g| s.button & g.button != 0) {
                send(pads, &mut own, actions, port, g.target, p.prev & g.button as u32 == 0);
            }
        }
        Pad::Mapped(g) => {
            own.trigger_left = g.lt;
            own.trigger_right = g.rt;
            for m in b.pad.iter().filter(|m| g.buttons & m.button != 0) {
                send(pads, &mut own, actions, port, m.target, p.prev & m.button == 0);
            }
        }
    }
    own
}

/// One gamepad on the four controllers, through the bindings `b`.
pub fn add_pad(pads: &mut [PadStatus; 4], actions: &mut Vec<AppAction>, b: &Bindings, p: &Polled) {
    let own = own_status(pads, actions, b, p);
    merge(&mut pads[p.port & 3], &own);
}

/// The buttons of a pad, for [`Polled::prev`] next frame: GameCube bits
/// for a native pad, [`btn`] bits for the rest.
pub fn pad_buttons(pad: &Pad) -> u32 {
    match pad {
        Pad::Mapped(GamepadState { buttons, .. }) => *buttons,
        Pad::Native(s) => s.button as u32,
    }
}

/// One pad's sticks for the Controls page's calibration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StickSample {
    pub dev: DevKey,
    pub raw: [i16; 4],
    /// It pressed A (as bound) this frame.
    pub a: bool,
}

/// [`StickSample`] of pad `p`.
pub fn stick_sample(b: &Bindings, p: &Polled) -> StickSample {
    let mut scratch = [PadStatus::IDLE; 4];
    let now = own_status(&mut scratch, &mut Vec::new(), b, p).button;
    let before = Polled { pad: prev_pad(p), ..*p };
    let was = own_status(&mut scratch, &mut Vec::new(), b, &before).button;
    StickSample { dev: p.dev, raw: raw_sticks(&p.pad), a: now & !was & PAD_BUTTON_A != 0 }
}

/// Pad `p` with last frame's buttons.
fn prev_pad(p: &Polled) -> Pad {
    match p.pad {
        Pad::Native(s) => Pad::Native(PadStatus { button: p.prev as u16, ..s }),
        Pad::Mapped(g) => Pad::Mapped(GamepadState { buttons: p.prev, ..g }),
    }
}

// ---------------------------------------------------------------------
// The Controls page's bindings
// ---------------------------------------------------------------------

/// One row of the Controls page: a GameCube button or an app action.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Control {
    /// A `PAD_BUTTON_*` / `PAD_TRIGGER_*` bit.
    Button(u16),
    Action(AppAction),
}

impl Control {
    fn of(t: Target) -> Control {
        match t {
            Target::Button { button, .. } => Control::Button(button),
            Target::Action(a) => Control::Action(a),
        }
    }

    /// Whether one key can't be both `self` and `t`. Skip Intro is the
    /// exception: it only works in the intro, so it shares its key with a
    /// button (Escape is B and skips the intro).
    fn clashes(self, t: Target) -> bool {
        let skip = Control::Action(AppAction::SkipIntro);
        let other = Control::of(t);
        let button = |c: Control| matches!(c, Control::Button(_));
        !((self == skip && button(other)) || (other == skip && button(self)))
    }

    fn target(self) -> Target {
        match self {
            Control::Button(b) => Target::Button { pads: 1, button: b },
            Control::Action(a) => Target::Action(a),
        }
    }
}

/// The Controls page's rows, in order, with their names.
pub const CONTROLS: &[(Control, &str)] = &[
    (Control::Button(PAD_BUTTON_A), "A"),
    (Control::Button(PAD_BUTTON_B), "B"),
    (Control::Button(PAD_BUTTON_X), "X"),
    (Control::Button(PAD_BUTTON_Y), "Y"),
    (Control::Button(PAD_TRIGGER_Z), "Z"),
    (Control::Button(PAD_TRIGGER_L), "L"),
    (Control::Button(PAD_TRIGGER_R), "R"),
    (Control::Button(PAD_BUTTON_START), "START"),
    (Control::Button(PAD_BUTTON_UP), "D-Pad Up"),
    (Control::Button(PAD_BUTTON_DOWN), "D-Pad Down"),
    (Control::Button(PAD_BUTTON_LEFT), "D-Pad Left"),
    (Control::Button(PAD_BUTTON_RIGHT), "D-Pad Right"),
    (Control::Action(AppAction::System), "System Menu"),
    (Control::Action(AppAction::Eject), "Disc Tray"),
    (Control::Action(AppAction::Slot(0)), "Slot A Card"),
    (Control::Action(AppAction::Slot(1)), "Slot B Card"),
    (Control::Action(AppAction::Reset), "Reset"),
    (Control::Action(AppAction::SkipIntro), "Skip Intro"),
    (Control::Action(AppAction::Stats), "Frame Times"),
];

/// The controls that always get a key back if a remap took their last
/// one, so the menu can still be driven from the keyboard.
const ESSENTIAL: [u16; 7] = [PAD_BUTTON_A, PAD_BUTTON_B, PAD_BUTTON_START, PAD_BUTTON_UP, PAD_BUTTON_DOWN, PAD_BUTTON_LEFT, PAD_BUTTON_RIGHT];

/// A letter as its lower case (both cases are one key on the page).
fn fold(k: KeyCode) -> KeyCode {
    match k {
        Char(c) => Char(c.to_ascii_lowercase()),
        k => k,
    }
}

/// A key's name on the Controls page.
pub fn key_name(k: KeyCode) -> String {
    match k {
        Char('\r') => "Enter".into(),
        Char('\u{8}') => "Backspace".into(),
        Char('\t') => "Tab".into(),
        Char(' ') => "Space".into(),
        Char(c) => c.to_ascii_uppercase().to_string(),
        Up => "Up".into(),
        Down => "Down".into(),
        Left => "Left".into(),
        Right => "Right".into(),
        Esc => "Esc".into(),
        F(n) => alloc::format!("F{n}"),
    }
}

/// A gamepad button's name on the Controls page: by position, with the
/// Xbox and PlayStation names of the shoulders.
pub fn pad_button_name(b: u32) -> &'static str {
    match b {
        btn::SOUTH => "Bottom",
        btn::EAST => "Right",
        btn::WEST => "Left",
        btn::NORTH => "Top",
        btn::L1 => "LB/L1",
        btn::R1 => "RB/R1",
        btn::L2 => "LT/L2",
        btn::R2 => "RT/R2",
        btn::SELECT => "Back",
        btn::START => "Start",
        btn::GUIDE => "Home",
        btn::L3 => "L-Stick",
        btn::R3 => "R-Stick",
        btn::UP => "D-Up",
        btn::DOWN => "D-Down",
        btn::LEFT => "D-Left",
        btn::RIGHT => "D-Right",
        _ => "?",
    }
}

/// A GameCube controller button's name on the Controls page.
pub fn gc_button_name(b: u16) -> &'static str {
    match b {
        PAD_BUTTON_A => "A",
        PAD_BUTTON_B => "B",
        PAD_BUTTON_X => "X",
        PAD_BUTTON_Y => "Y",
        PAD_TRIGGER_Z => "Z",
        PAD_TRIGGER_L => "L",
        PAD_TRIGGER_R => "R",
        PAD_BUTTON_START => "START",
        PAD_BUTTON_UP => "D-Up",
        PAD_BUTTON_DOWN => "D-Down",
        PAD_BUTTON_LEFT => "D-Left",
        PAD_BUTTON_RIGHT => "D-Right",
        _ => "?",
    }
}

/// The dead zone a new setup starts with, in percent of full tilt (about
/// what the pads had before it could be set).
pub const DEFAULT_DEAD_ZONE: u8 = 12;
/// The largest dead zone the Controls page offers.
pub const MAX_DEAD_ZONE: u8 = 40;

/// How hard pads rumble: off, weak or strong.
pub const RUMBLE_NAMES: [&str; 3] = ["Off", "Weak", "Strong"];
pub const DEFAULT_RUMBLE: u8 = 1;

/// A rumble setting (index into [`RUMBLE_NAMES`]) as a motor strength.
pub fn rumble_strength(level: u8) -> u8 {
    match level {
        0 => 0,
        1 => 0x60,
        _ => 0xFF,
    }
}

/// The keyboard's and the gamepads' bindings and the pads' settings, as
/// the Controls page edits them and `GameCoobControls` keeps them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Bindings {
    pub keys: Vec<Binding>,
    pub pad: Vec<PadBinding>,
    /// GameCube controllers on an adapter.
    pub gc: Vec<GcBinding>,
    /// The sticks' dead zone, percent of full tilt.
    pub dead_zone: u8,
    /// [`RUMBLE_NAMES`] index.
    pub rumble: u8,
    /// Calibrated pads.
    pub cal: Vec<StickCal>,
}

impl Default for Bindings {
    fn default() -> Bindings {
        Bindings {
            keys: DEFAULT_KEYS.to_vec(),
            pad: DEFAULT_PAD.to_vec(),
            gc: DEFAULT_GC.to_vec(),
            dead_zone: DEFAULT_DEAD_ZONE,
            rumble: DEFAULT_RUMBLE,
            cal: Vec::new(),
        }
    }
}

/// The most calibrated pads kept (the oldest goes first).
const MAX_CAL: usize = 8;

impl Bindings {
    /// The keys bound to `c`, each once (a letter's two cases are one).
    pub fn keys_for(&self, c: Control) -> Vec<KeyCode> {
        let mut v: Vec<KeyCode> = Vec::new();
        for b in self.keys.iter().filter(|b| Control::of(b.target) == c) {
            let k = fold(b.key);
            if !v.contains(&k) {
                v.push(k);
            }
        }
        v
    }

    /// The gamepad buttons bound to `c`, in [`btn`] order.
    pub fn pad_for(&self, c: Control) -> Vec<u32> {
        let mask = self.pad.iter().filter(|b| Control::of(b.target) == c).fold(0u32, |m, b| m | b.button);
        (0..32).map(|i| 1u32 << i).filter(|b| mask & b != 0).collect()
    }

    /// The GameCube controller buttons bound to `c`, in bit order.
    pub fn gc_for(&self, c: Control) -> Vec<u16> {
        let mask = self.gc.iter().filter(|b| Control::of(b.target) == c).fold(0u16, |m, b| m | b.button);
        (0..16).map(|i| 1u16 << i).filter(|b| mask & b != 0).collect()
    }

    /// Make GameCube controller button `b` the only one of `c`; it leaves
    /// whatever it had.
    pub fn bind_gc(&mut self, c: Control, b: u16) {
        self.gc.retain(|p| Control::of(p.target) != c && !(c.clashes(p.target) && p.button == b));
        self.gc.push(GcBinding { button: b, target: c.target() });
        self.sanitize();
    }

    /// Keep calibration `c` for its pad (replacing an older one).
    pub fn set_cal(&mut self, c: StickCal) {
        self.cal.retain(|x| x.dev != c.dev);
        if self.cal.len() >= MAX_CAL {
            self.cal.remove(0);
        }
        self.cal.push(c);
    }

    /// Make `k` the only key of `c`. The key leaves whatever button or
    /// action it had (but Skip Intro keeps it); a letter binds both its cases, and shift-letter on
    /// Z is Z on all four controllers (the boot easter egg).
    pub fn bind_key(&mut self, c: Control, k: KeyCode) {
        let k = fold(k);
        self.keys.retain(|b| Control::of(b.target) != c && !(c.clashes(b.target) && fold(b.key) == k));
        let t = c.target();
        self.keys.push(Binding { key: k, target: t });
        if let Char(l) = k {
            if l.is_ascii_lowercase() {
                let up = match t {
                    Target::Button { button: PAD_TRIGGER_Z, .. } => Target::Button { pads: 0xF, button: PAD_TRIGGER_Z },
                    t => t,
                };
                self.keys.push(Binding { key: Char(l.to_ascii_uppercase()), target: up });
            }
        }
        self.sanitize();
    }

    /// Make gamepad button `b` (a [`btn`] bit) the only one of `c`; it
    /// leaves whatever it had.
    pub fn bind_pad(&mut self, c: Control, b: u32) {
        self.pad.retain(|p| Control::of(p.target) != c && !(c.clashes(p.target) && p.button == b));
        self.pad.push(PadBinding { button: b, target: c.target() });
        self.sanitize();
    }

    /// Give the menu's buttons (A, B, START, the d-pad) back their default
    /// keys and gamepad buttons if a remap took the last one, where those
    /// are free.
    fn sanitize(&mut self) {
        for e in ESSENTIAL {
            let c = Control::Button(e);
            if self.keys_for(c).is_empty() {
                for d in DEFAULT_KEYS.iter().filter(|d| Control::of(d.target) == c) {
                    let taken = self.keys.iter().any(|b| c.clashes(b.target) && fold(b.key) == fold(d.key));
                    if !taken {
                        self.keys.push(*d);
                    }
                }
            }
            if self.pad_for(c).is_empty() {
                for d in DEFAULT_PAD.iter().filter(|d| Control::of(d.target) == c) {
                    let taken = self.pad.iter().any(|b| c.clashes(b.target) && b.button == d.button);
                    if !taken {
                        self.pad.push(*d);
                    }
                }
            }
            if self.gc_for(c).is_empty() {
                for d in DEFAULT_GC.iter().filter(|d| Control::of(d.target) == c) {
                    let taken = self.gc.iter().any(|b| c.clashes(b.target) && b.button == d.button);
                    if !taken {
                        self.gc.push(*d);
                    }
                }
            }
        }
    }

    /// The bytes saved in `GameCoobControls`: "GCB1", then the key count
    /// (u16) and 9 bytes a key binding (key tag, u32 value, target), then
    /// the gamepad count (u16) and 8 bytes a binding (u32 button, target).
    /// A target is 4 bytes: 0, controller mask, u16 button; or 1, action,
    /// action argument, 0. "GCB2" adds, after those: the GameCube
    /// controller count (u16) and 6 bytes a binding (u16 button, target),
    /// the dead zone and rumble bytes, and the calibration count (u8) and
    /// 29 bytes a pad (u16 vendor, u16 product, u8 index, then 4 centres,
    /// 4 minimums and 4 maximums as i16). "GCB1" (no such part) still
    /// reads, with those at their defaults.
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::from(*MAGIC);
        let target = |v: &mut Vec<u8>, t: Target| match t {
            Target::Button { pads, button } => {
                v.extend([0, pads]);
                v.extend(button.to_le_bytes());
            }
            Target::Action(a) => {
                let (code, arg) = match a {
                    AppAction::System => (0, 0),
                    AppAction::Eject => (1, 0),
                    AppAction::Slot(s) => (2, s),
                    AppAction::Reset => (3, 0),
                    AppAction::SkipIntro => (4, 0),
                    AppAction::Stats => (5, 0),
                };
                v.extend([1, code, arg, 0]);
            }
        };
        v.extend((self.keys.len() as u16).to_le_bytes());
        for b in &self.keys {
            let (tag, val) = match b.key {
                Char(c) => (0u8, c as u32),
                Up => (1, 0),
                Down => (2, 0),
                Left => (3, 0),
                Right => (4, 0),
                Esc => (5, 0),
                F(n) => (6, n as u32),
            };
            v.push(tag);
            v.extend(val.to_le_bytes());
            target(&mut v, b.target);
        }
        v.extend((self.pad.len() as u16).to_le_bytes());
        for b in &self.pad {
            v.extend(b.button.to_le_bytes());
            target(&mut v, b.target);
        }
        v.extend((self.gc.len() as u16).to_le_bytes());
        for b in &self.gc {
            v.extend(b.button.to_le_bytes());
            target(&mut v, b.target);
        }
        v.extend([self.dead_zone, self.rumble, self.cal.len() as u8]);
        for c in &self.cal {
            v.extend(c.dev.vendor.to_le_bytes());
            v.extend(c.dev.product.to_le_bytes());
            v.push(c.dev.index);
            for x in c.centre.iter().chain(&c.min).chain(&c.max) {
                v.extend(x.to_le_bytes());
            }
        }
        v
    }

    /// [`Bindings::encode`]'s bytes back, or None if they are not that.
    pub fn decode(b: &[u8]) -> Option<Bindings> {
        let (mut r, v2) = match b.strip_prefix(MAGIC) {
            Some(r) => (r, true),
            None => (b.strip_prefix(MAGIC_V1)?, false),
        };
        fn take<'a>(r: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
            let (h, t) = r.split_at_checked(n)?;
            *r = t;
            Some(h)
        }
        fn u16le(r: &mut &[u8]) -> Option<u16> {
            take(r, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
        }
        fn u32le(r: &mut &[u8]) -> Option<u32> {
            take(r, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }
        fn target(r: &mut &[u8]) -> Option<Target> {
            let t = take(r, 4)?;
            Some(match t[0] {
                0 => Target::Button { pads: t[1], button: u16::from_le_bytes([t[2], t[3]]) },
                1 => Target::Action(match t[1] {
                    0 => AppAction::System,
                    1 => AppAction::Eject,
                    2 => AppAction::Slot(t[2] & 1),
                    3 => AppAction::Reset,
                    4 => AppAction::SkipIntro,
                    5 => AppAction::Stats,
                    _ => return None,
                }),
                _ => return None,
            })
        }
        let mut out = Bindings { keys: Vec::new(), pad: Vec::new(), ..Bindings::default() };
        for _ in 0..u16le(&mut r)? {
            let tag = take(&mut r, 1)?[0];
            let val = u32le(&mut r)?;
            let key = match tag {
                0 => Char(char::from_u32(val)?),
                1 => Up,
                2 => Down,
                3 => Left,
                4 => Right,
                5 => Esc,
                6 => F(val as u8),
                _ => return None,
            };
            out.keys.push(Binding { key, target: target(&mut r)? });
        }
        for _ in 0..u16le(&mut r)? {
            let button = u32le(&mut r)?;
            out.pad.push(PadBinding { button, target: target(&mut r)? });
        }
        if v2 {
            out.gc.clear();
            for _ in 0..u16le(&mut r)? {
                let button = u16le(&mut r)?;
                out.gc.push(GcBinding { button, target: target(&mut r)? });
            }
            let s = take(&mut r, 3)?;
            out.dead_zone = s[0].min(MAX_DEAD_ZONE);
            out.rumble = s[1].min(RUMBLE_NAMES.len() as u8 - 1);
            for _ in 0..s[2] {
                let dev = DevKey { vendor: u16le(&mut r)?, product: u16le(&mut r)?, index: take(&mut r, 1)?[0] };
                let mut x = [0i16; 12];
                for v in &mut x {
                    *v = u16le(&mut r)? as i16;
                }
                let four = |k: usize| [x[k], x[k + 1], x[k + 2], x[k + 3]];
                out.cal.push(StickCal { dev, centre: four(0), min: four(4), max: four(8) });
            }
        }
        r.is_empty().then_some(out)
    }
}

const MAGIC: &[u8; 4] = b"GCB2";
const MAGIC_V1: &[u8; 4] = b"GCB1";

#[cfg(test)]
mod tests {
    use super::*;

    /// The defaults with no dead zone, so sticks pass straight through.
    fn no_dz() -> Bindings {
        Bindings { dead_zone: 0, ..Bindings::default() }
    }

    fn polled(port: usize, pad: Pad, prev: u32) -> Polled {
        Polled { port, dev: DevKey { vendor: 1, product: 2, index: 0 }, pad, prev }
    }

    /// A raw axis at `v` percent of full tilt.
    fn pct(v: i32) -> i16 {
        (v * 32767 / 100) as i16
    }

    #[test]
    fn mapped_pad() {
        let mut pads = [PadStatus::IDLE; 4];
        let mut acts = Vec::new();
        let g = GamepadState { buttons: btn::SOUTH | btn::R1 | btn::GUIDE, lx: pct(50), ly: pct(-60), rt: 200, ..GamepadState::default() };
        let b = no_dz();
        add_pad(&mut pads, &mut acts, &b, &polled(1, Pad::Mapped(g), 0));
        assert_eq!(pads[1].button, PAD_BUTTON_A | PAD_TRIGGER_Z);
        assert_eq!((pads[1].stick_x, pads[1].stick_y, pads[1].trigger_right), (50, -60, 200));
        assert_eq!(pads[0], PadStatus::IDLE);
        assert_eq!(acts, [AppAction::System]);
        // Still held: no second action.
        acts.clear();
        add_pad(&mut pads, &mut acts, &b, &polled(1, Pad::Mapped(g), g.buttons));
        assert!(acts.is_empty());
    }

    #[test]
    fn native_pad_merges() {
        let mut pads = [PadStatus::IDLE; 4];
        pads[0].button = PAD_BUTTON_B;
        let s = PadStatus { button: PAD_BUTTON_A, stick_x: -80, ..PadStatus::IDLE };
        add_pad(&mut pads, &mut Vec::new(), &no_dz(), &polled(0, Pad::Native(s), 0));
        assert_eq!(pads[0].button, PAD_BUTTON_A | PAD_BUTTON_B);
        assert_eq!(pads[0].stick_x, -80);
    }

    #[test]
    fn native_pad_remaps() {
        let mut b = no_dz();
        // GameCube Y presses A, Z opens the system menu.
        b.bind_gc(Control::Button(PAD_BUTTON_A), PAD_BUTTON_Y);
        b.bind_gc(Control::Action(AppAction::System), PAD_TRIGGER_Z);
        assert_eq!(b.gc_for(Control::Button(PAD_BUTTON_A)), [PAD_BUTTON_Y]);
        assert!(b.gc_for(Control::Button(PAD_BUTTON_Y)).is_empty());
        assert!(b.gc_for(Control::Button(PAD_TRIGGER_Z)).is_empty());
        let mut pads = [PadStatus::NONE; 4];
        let mut acts = Vec::new();
        let s = PadStatus { button: PAD_BUTTON_Y | PAD_TRIGGER_Z | PAD_BUTTON_A, ..PadStatus::IDLE };
        add_pad(&mut pads, &mut acts, &b, &polled(2, Pad::Native(s), 0));
        // Old A does nothing now (A is a menu button, but it still had Y).
        assert_eq!(pads[2].button, PAD_BUTTON_A);
        assert_eq!(acts, [AppAction::System]);
        acts.clear();
        add_pad(&mut pads, &mut acts, &b, &polled(2, Pad::Native(s), s.button as u32));
        assert!(acts.is_empty());
    }

    #[test]
    fn dead_zone_and_calibration() {
        // Inside a 20% dead zone: centred. Just past it: barely tilted.
        // Full tilt stays full.
        assert_eq!(shape_sticks([pct(15), pct(-10), 0, 0], None, 20), [0, 0, 0, 0]);
        assert_eq!(shape_sticks([pct(40), 0, 0, 0], None, 20), [25, 0, 0, 0]);
        assert_eq!(shape_sticks([pct(100), 0, 0, pct(-100)], None, 20), [100, 0, 0, -100]);
        // A worn stick: rests at +2000, reaches only 20000 right and
        // -15000 left. Calibrated, its rest is centred and both ends full.
        let c = StickCal { dev: DevKey::default(), centre: [2000, 0, 0, 0], min: [-15000, -32767, -32767, -32767], max: [20000, 32767, 32767, 32767] };
        assert_eq!(shape_sticks([2000, 0, 0, 0], Some(&c), 0), [0, 0, 0, 0]);
        assert_eq!(shape_sticks([20000, 0, 0, 0], Some(&c), 0), [100, 0, 0, 0]);
        assert_eq!(shape_sticks([-15000, 0, 0, 0], Some(&c), 0), [-100, 0, 0, 0]);
        // The calibration goes with its pad only.
        let mut b = no_dz();
        let dev = DevKey { vendor: 1, product: 2, index: 0 };
        b.set_cal(StickCal { dev, ..c });
        let g = GamepadState { lx: 2000, ..GamepadState::default() };
        let mut pads = [PadStatus::NONE; 4];
        add_pad(&mut pads, &mut Vec::new(), &b, &polled(0, Pad::Mapped(g), 0));
        assert_eq!(pads[0].stick_x, 0);
        let other = Polled { dev: DevKey { index: 1, ..dev }, ..polled(1, Pad::Mapped(g), 0) };
        add_pad(&mut pads, &mut Vec::new(), &b, &other);
        assert_eq!(pads[1].stick_x, 6);
    }

    #[test]
    fn sample_sees_a_press() {
        let b = Bindings::default();
        let g = GamepadState { buttons: btn::SOUTH, lx: 1234, ..GamepadState::default() };
        let s = stick_sample(&b, &polled(0, Pad::Mapped(g), 0));
        assert!(s.a && s.raw[0] == 1234);
        assert!(!stick_sample(&b, &polled(0, Pad::Mapped(g), btn::SOUTH)).a);
        let n = PadStatus { button: PAD_BUTTON_A, ..PadStatus::IDLE };
        assert!(stick_sample(&b, &polled(0, Pad::Native(n), 0)).a);
    }

    #[test]
    fn remap_key_steals_and_round_trips() {
        let mut b = Bindings::default();
        let x = Control::Button(PAD_BUTTON_X);
        // 'y' was Y: it becomes X's only key (both cases), Y loses it.
        b.bind_key(x, Char('Y'));
        assert_eq!(b.keys_for(x), [Char('y')]);
        assert!(b.keys_for(Control::Button(PAD_BUTTON_Y)).is_empty());
        let k = Keyboard::new(&b.keys);
        assert!(k.binds(Char('Y'), PAD_BUTTON_X) && k.binds(Char('y'), PAD_BUTTON_X));
        // R on Y stops being the reset switch.
        b.bind_key(Control::Button(PAD_BUTTON_Y), Char('r'));
        assert!(b.keys_for(Control::Action(AppAction::Reset)).is_empty());
        // Esc on START leaves B but still skips the intro.
        b.bind_key(Control::Button(PAD_BUTTON_START), Esc);
        assert_eq!(b.keys_for(Control::Button(PAD_BUTTON_B)), [Char('\u{8}')]);
        assert_eq!(b.keys_for(Control::Action(AppAction::SkipIntro)), [Esc]);
        // Shift on a new Z key is still Z on all four controllers.
        b.bind_key(Control::Button(PAD_TRIGGER_Z), Char('k'));
        assert!(b.keys.contains(&Binding { key: Char('K'), target: Target::Button { pads: 0xF, button: PAD_TRIGGER_Z } }));
        b.bind_pad(Control::Action(AppAction::Reset), btn::SELECT);
        b.bind_pad(Control::Button(PAD_BUTTON_A), btn::EAST);
        assert_eq!(b.pad_for(Control::Button(PAD_BUTTON_A)), [btn::EAST]);
        assert_eq!(Bindings::decode(&b.encode()), Some(b.clone()));
        assert_eq!(Bindings::decode(b"GCB1\x01\x00"), None);
        assert_eq!(Bindings::decode(&Bindings::default().encode()), Some(Bindings::default()));
        // Settings, GameCube remaps and calibrations round trip too.
        b.dead_zone = 25;
        b.rumble = 2;
        b.bind_gc(Control::Action(AppAction::Reset), PAD_BUTTON_X);
        b.set_cal(StickCal { dev: DevKey { vendor: 0x57E, product: 0x2009, index: 0 }, centre: [1, -2, 3, -4], min: [-30000; 4], max: [31000; 4] });
        assert_eq!(Bindings::decode(&b.encode()), Some(b.clone()));
        // An old "GCB1" setup keeps its keys and buttons, the rest defaults.
        let mut v1 = Vec::from(*b"GCB1");
        let body = &b.encode()[4..];
        let gc_at = 4 + 2 + b.keys.len() * 9 + 2 + b.pad.len() * 8 - 4;
        v1.extend(&body[..gc_at]);
        let old = Bindings::decode(&v1).unwrap();
        assert_eq!((old.keys, old.pad), (b.keys.clone(), b.pad.clone()));
        assert_eq!((old.gc, old.dead_zone, old.rumble), (DEFAULT_GC.to_vec(), DEFAULT_DEAD_ZONE, DEFAULT_RUMBLE));
    }

    #[test]
    fn menu_buttons_keep_a_key() {
        let mut b = Bindings::default();
        let a = Control::Button(PAD_BUTTON_A);
        // Take all of A's keys: Enter goes to B, then 'a' to START.
        b.bind_key(Control::Button(PAD_BUTTON_B), Char('\r'));
        b.bind_key(Control::Button(PAD_BUTTON_START), Char('a'));
        // Nothing of A's defaults is free, so it stays empty...
        assert!(b.keys_for(a).is_empty());
        // A new key for A works as usual.
        b.bind_key(a, Char('j'));
        assert_eq!(b.keys_for(a), [Char('j')]);
        // B keeps just Enter (it had keys left, so no defaults came back).
        assert_eq!(b.keys_for(Control::Button(PAD_BUTTON_B)), [Char('\r')]);
        // Taking B's last gamepad button: its default (the right face
        // button) is now X's, so B has none; moving X away frees it again.
        b.bind_pad(Control::Button(PAD_BUTTON_X), btn::EAST);
        assert!(b.pad_for(Control::Button(PAD_BUTTON_B)).is_empty());
        b.bind_pad(Control::Button(PAD_BUTTON_X), btn::WEST);
        assert_eq!(b.pad_for(Control::Button(PAD_BUTTON_B)), [btn::EAST]);
    }
}
