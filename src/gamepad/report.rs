//! Gamepad reports, without the firmware: which USB controllers GameCoob
//! knows, how to start them, and how to read their input reports. The
//! firmware side ([`super`]) finds the devices and hands each report here.
//!
//! Three kinds of controller:
//! - The Wii U GameCube controller adapter (057e:0337), and the third-party
//!   adapters in their "Wii U" mode, which report as the same device: four
//!   real GameCube controllers, read as they are, port for port.
//! - Xbox 360 and Xbox One wired controllers (and the many pads that speak
//!   their protocols), which are not HID devices.
//! - The Switch Pro Controller over USB (057e:2009, and the pads that
//!   copy it), which needs a handshake before it reports.
//! - Every other HID joystick or gamepad, read through its HID report
//!   descriptor. A HID device with several joysticks in it (an adapter in
//!   "PC" mode, one report ID per port) gives one pad per joystick.
//!
//! Everything but the GameCube adapter comes out as a [`GamepadState`]: the
//! buttons by position (south, east, ...), mapped onto GameCube buttons by
//! [`crate::input`]'s bindings.

use crate::bs2::pad::*;
use alloc::vec::Vec;

/// [`GamepadState::buttons`] bits, by position on an Xbox-style pad (south
/// is A on an Xbox pad, cross on a PlayStation pad).
pub mod btn {
    pub const SOUTH: u32 = 1 << 0;
    pub const EAST: u32 = 1 << 1;
    pub const WEST: u32 = 1 << 2;
    pub const NORTH: u32 = 1 << 3;
    /// The shoulder buttons.
    pub const L1: u32 = 1 << 4;
    pub const R1: u32 = 1 << 5;
    /// The triggers (an analog trigger past half way).
    pub const L2: u32 = 1 << 6;
    pub const R2: u32 = 1 << 7;
    /// Back / View / Share.
    pub const SELECT: u32 = 1 << 8;
    /// Start / Menu / Options.
    pub const START: u32 = 1 << 9;
    /// The Xbox / PS / Home button.
    pub const GUIDE: u32 = 1 << 10;
    /// The stick clicks.
    pub const L3: u32 = 1 << 11;
    pub const R3: u32 = 1 << 12;
    pub const UP: u32 = 1 << 13;
    pub const DOWN: u32 = 1 << 14;
    pub const LEFT: u32 = 1 << 15;
    pub const RIGHT: u32 = 1 << 16;
}

/// One non-GameCube pad. The sticks are raw, -32768..32767 at the
/// controller's own idea of full tilt (up and right positive), with no
/// dead zone: [`crate::input`] calibrates them and puts them on the
/// GameCube's scale. The triggers are 0 (up) .. 255 (all the way down).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct GamepadState {
    pub buttons: u32,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u8,
    pub rt: u8,
}

/// Which pad this is, for its stick calibration: the USB vendor and
/// product, and the pad's number on the device (an adapter's port).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct DevKey {
    pub vendor: u16,
    pub product: u16,
    pub index: u8,
}

/// One pad as [`super::Gamepads::poll`] gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Polled {
    /// The controller (0..3) it plays as.
    pub port: usize,
    pub dev: DevKey,
    pub pad: Pad,
    /// Its buttons last frame (GameCube bits for a native pad, [`btn`]
    /// bits for the rest), for presses.
    pub prev: u32,
}

/// What to send a pad to rumble or stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// These bytes to the interrupt OUT endpoint.
    Interrupt(Vec<u8>),
    /// A HID SET_REPORT (output report) on the control pipe, for a device
    /// without an OUT endpoint; the bytes start with the report ID.
    SetReport(Vec<u8>),
}

/// One pad of a device, as last reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pad {
    /// A real GameCube controller on an adapter.
    Native(PadStatus),
    /// Any other pad, mapped by the bindings.
    Mapped(GamepadState),
}

/// What a USB interface looks like, for [`Decoder::probe`].
#[derive(Clone, Copy, Debug)]
pub struct InterfaceInfo {
    pub vendor: u16,
    pub product: u16,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
}

/// What to send the device before it reports.
pub enum Start {
    /// Nothing.
    None,
    /// These bytes to the interrupt OUT endpoint.
    Out(&'static [u8]),
    /// Needs its HID report descriptor (then [`Decoder::hid`]).
    ReportDescriptor,
    /// These packets to the interrupt OUT endpoint in turn, each padded
    /// to [`Packet::len`] and, where it says so, followed by waiting for
    /// a reply that starts with [`Packet::reply`].
    Packets(&'static [Packet]),
}

/// One packet of a [`Start::Packets`] handshake.
pub struct Packet {
    pub data: &'static [u8],
    pub len: usize,
    pub reply: &'static [u8],
}

/// The Wii U adapter's "start polling" command.
const WIIU_START: &[u8] = &[0x13];
/// The Xbox One controller's power-on packet.
const XBOX_ONE_START: &[u8] = &[0x05, 0x20, 0x00, 0x01, 0x00];

/// A rumble strength: 0 off .. 255 full.
pub type Strength = u8;

/// A device's report reader.
pub enum Decoder {
    WiiU(WiiU),
    Xbox360(GamepadState),
    /// The state, and the next packet's sequence number.
    XboxOne(GamepadState, u8),
    Switch(Switch),
    Hid(Hid),
}

impl Decoder {
    /// The reader for a USB interface, or `None` if it is not a controller
    /// GameCoob knows. A HID interface needs its report descriptor next.
    pub fn probe(i: &InterfaceInfo) -> Option<(Option<Decoder>, Start)> {
        match (i.vendor, i.product, i.class, i.subclass, i.protocol) {
            (0x057E, 0x0337, ..) => Some((Some(Decoder::WiiU(WiiU::default())), Start::Out(WIIU_START))),
            (0x057E, 0x2009, 0x03, ..) => Some((Some(Decoder::Switch(Switch::default())), Start::Packets(SWITCH_START))),
            (_, _, 0xFF, 0x5D, 0x01) => Some((Some(Decoder::Xbox360(GamepadState::default())), Start::None)),
            (_, _, 0xFF, 0x47, 0xD0) => Some((Some(Decoder::XboxOne(GamepadState::default(), 0)), Start::Out(XBOX_ONE_START))),
            // HID, but not a boot keyboard or mouse: the firmware drives those.
            (_, _, 0x03, 0x01, 1 | 2) => None,
            (_, _, 0x03, ..) => Some((None, Start::ReportDescriptor)),
            _ => None,
        }
    }

    /// The reader for HID interface `i` with report descriptor `desc`, or
    /// `None` if it holds no joystick or gamepad.
    pub fn hid(desc: &[u8], i: &InterfaceInfo) -> Option<Decoder> {
        let mut hid = Hid::parse(desc);
        hid.rumble = match (i.vendor, i.product) {
            (0x054C, 0x05C4 | 0x09CC) => HidRumble::DualShock4,
            (0x054C, 0x0CE6 | 0x0DF2) => HidRumble::DualSense,
            _ => HidRumble::None,
        };
        (!hid.pads.is_empty()).then_some(Decoder::Hid(hid))
    }

    /// Whether GameCoob can rumble this device's pads.
    pub fn can_rumble(&self) -> bool {
        !matches!(self, Decoder::Hid(Hid { rumble: HidRumble::None, .. }))
    }

    /// What to send to set pad `pad`'s rumble to `s` (0 stops it), if the
    /// device can rumble. The Wii U adapter's motors only run with its
    /// second (power) plug in.
    pub fn rumble(&mut self, pad: usize, s: Strength) -> Option<Out> {
        match self {
            Decoder::WiiU(w) => {
                w.rumble[pad & 3] = s > 0;
                let mut v = alloc::vec![0x11];
                v.extend(w.rumble.map(u8::from));
                Some(Out::Interrupt(v))
            }
            Decoder::Xbox360(_) => Some(Out::Interrupt(alloc::vec![0x00, 0x08, 0x00, s, s, 0x00, 0x00, 0x00])),
            Decoder::XboxOne(_, seq) => {
                *seq = seq.wrapping_add(1);
                let m = s / 2;
                Some(Out::Interrupt(alloc::vec![0x09, 0x00, *seq, 0x09, 0x00, 0x0F, 0x00, 0x00, m, m, 0xFF, 0x00, 0xFF]))
            }
            Decoder::Switch(sw) => Some(Out::Interrupt(sw.rumble(s))),
            Decoder::Hid(h) => {
                let mut v = match h.rumble {
                    HidRumble::None => return None,
                    // Report 5: effects (rumble only), 2 bytes, then the
                    // right (weak) and left (strong) motors.
                    HidRumble::DualShock4 => {
                        let mut v = alloc::vec![0u8; 32];
                        v[..6].copy_from_slice(&[0x05, 0x01, 0x00, 0x00, s, s]);
                        v
                    }
                    // Report 2: rumble emulation, no audio haptics, then
                    // the right and left motors.
                    HidRumble::DualSense => {
                        let mut v = alloc::vec![0u8; 48];
                        v[..5].copy_from_slice(&[0x02, 0x03, 0x00, s, s]);
                        v
                    }
                };
                if !h.ids {
                    v.remove(0);
                }
                Some(Out::Interrupt(v))
            }
        }
    }

    /// Whether the pads keep their port: an adapter's port 2 is controller 2.
    pub fn fixed_ports(&self) -> bool {
        matches!(self, Decoder::WiiU(_))
    }

    /// Read one input report.
    pub fn feed(&mut self, r: &[u8]) {
        match self {
            Decoder::WiiU(w) => w.feed(r),
            Decoder::Xbox360(s) => xbox360(s, r),
            Decoder::XboxOne(s, _) => xbox_one(s, r),
            Decoder::Switch(s) => s.feed(r),
            Decoder::Hid(h) => h.feed(r),
        }
    }

    /// The pads as last reported, `None` for an empty adapter port.
    pub fn pads(&self) -> Vec<Option<Pad>> {
        match self {
            Decoder::WiiU(w) => w.ports.iter().map(|p| p.map(|p| Pad::Native(p.status))).collect(),
            Decoder::Xbox360(s) | Decoder::XboxOne(s, _) => alloc::vec![Some(Pad::Mapped(*s))],
            Decoder::Switch(s) => alloc::vec![Some(Pad::Mapped(s.state))],
            Decoder::Hid(h) => h.pads.iter().map(|p| Some(Pad::Mapped(p.state))).collect(),
        }
    }
}

/// Move `pads` on to the next report's `now`, keeping the buttons `pads`
/// held: a press shorter than a frame still counts.
pub fn hold_presses(pads: &mut Vec<Option<Pad>>, now: Vec<Option<Pad>>) {
    let old = core::mem::replace(pads, now);
    for (p, o) in pads.iter_mut().zip(old) {
        match (p, o) {
            (Some(Pad::Native(p)), Some(Pad::Native(o))) => p.button |= o.button,
            (Some(Pad::Mapped(p)), Some(Pad::Mapped(o))) => p.buttons |= o.buttons,
            _ => {}
        }
    }
}

/// An axis from -128..127 to the raw stick scale.
fn stick(v: i32) -> i16 {
    (v.clamp(-128, 127) * 256) as i16
}

fn bits(byte: u8, map: &[(u8, u32)]) -> u32 {
    map.iter().filter(|(b, _)| byte & (1 << b) != 0).fold(0, |a, (_, m)| a | m)
}

// ---------------------------------------------------------------------------
// Wii U GameCube adapter

/// One adapter port.
#[derive(Clone, Copy, Debug)]
pub struct WiiUPort {
    pub status: PadStatus,
    /// The stick positions when the controller was plugged in, which read
    /// as centred (a GameCube controller calibrates the same way).
    origin: [u8; 4],
}

#[derive(Default)]
pub struct WiiU {
    pub ports: [Option<WiiUPort>; 4],
    /// Each port's motor.
    rumble: [bool; 4],
}

impl WiiU {
    /// A 37-byte report: 0x21, then 9 bytes per port (type, buttons x2,
    /// stick x/y, C-stick x/y, L, R).
    fn feed(&mut self, r: &[u8]) {
        if r.len() < 37 || r[0] != 0x21 {
            return;
        }
        for (i, port) in self.ports.iter_mut().enumerate() {
            let p = &r[1 + 9 * i..10 + 9 * i];
            // Type: 1 wired, 2 wireless (WaveBird), 0 nothing plugged in.
            if (p[0] >> 4) & 3 == 0 {
                *port = None;
                continue;
            }
            let raw = [p[3], p[4], p[5], p[6]];
            let origin = port.map_or(raw, |o| o.origin);
            let axis = |n: usize| (raw[n] as i32 - origin[n] as i32).clamp(-128, 127) as i8;
            let button = bits(
                p[1],
                &[
                    (0, PAD_BUTTON_A as u32),
                    (1, PAD_BUTTON_B as u32),
                    (2, PAD_BUTTON_X as u32),
                    (3, PAD_BUTTON_Y as u32),
                    (4, PAD_BUTTON_LEFT as u32),
                    (5, PAD_BUTTON_RIGHT as u32),
                    (6, PAD_BUTTON_DOWN as u32),
                    (7, PAD_BUTTON_UP as u32),
                ],
            ) | bits(p[2], &[(0, PAD_BUTTON_START as u32), (1, PAD_TRIGGER_Z as u32), (2, PAD_TRIGGER_R as u32), (3, PAD_TRIGGER_L as u32)]);
            let status = PadStatus {
                button: button as u16,
                stick_x: axis(0),
                stick_y: axis(1),
                substick_x: axis(2),
                substick_y: axis(3),
                trigger_left: p[7],
                trigger_right: p[8],
                ..PadStatus::IDLE
            };
            *port = Some(WiiUPort { status, origin });
        }
    }
}

// ---------------------------------------------------------------------------
// Xbox

/// An Xbox 360 report: 0x00 0x14, buttons x2, triggers, then four 16-bit sticks.
fn xbox360(s: &mut GamepadState, r: &[u8]) {
    if r.len() < 14 || r[0] != 0x00 || r[1] < 0x14 {
        return;
    }
    let mut b = bits(
        r[2],
        &[(0, btn::UP), (1, btn::DOWN), (2, btn::LEFT), (3, btn::RIGHT), (4, btn::START), (5, btn::SELECT), (6, btn::L3), (7, btn::R3)],
    ) | bits(r[3], &[(0, btn::L1), (1, btn::R1), (2, btn::GUIDE), (4, btn::SOUTH), (5, btn::EAST), (6, btn::WEST), (7, btn::NORTH)]);
    if r[4] > 0x80 {
        b |= btn::L2;
    }
    if r[5] > 0x80 {
        b |= btn::R2;
    }
    let i16at = |n: usize| i16::from_le_bytes([r[n], r[n + 1]]);
    *s = GamepadState { buttons: b, lx: i16at(6), ly: i16at(8), rx: i16at(10), ry: i16at(12), lt: r[4], rt: r[5] };
}

/// An Xbox One report: 0x20 (input; buttons x2, two 10-bit triggers, four
/// 16-bit sticks) or 0x07 (the Xbox button).
fn xbox_one(s: &mut GamepadState, r: &[u8]) {
    match r.first() {
        Some(0x20) if r.len() >= 18 => {
            let guide = s.buttons & btn::GUIDE;
            let mut b = bits(r[4], &[(2, btn::START), (3, btn::SELECT), (4, btn::SOUTH), (5, btn::EAST), (6, btn::WEST), (7, btn::NORTH)])
                | bits(
                    r[5],
                    &[(0, btn::UP), (1, btn::DOWN), (2, btn::LEFT), (3, btn::RIGHT), (4, btn::L1), (5, btn::R1), (6, btn::L3), (7, btn::R3)],
                );
            let u16at = |n: usize| u16::from_le_bytes([r[n], r[n + 1]]);
            let i16at = |n: usize| i16::from_le_bytes([r[n], r[n + 1]]);
            if u16at(6) > 512 {
                b |= btn::L2;
            }
            if u16at(8) > 512 {
                b |= btn::R2;
            }
            let trig = |n: usize| (u16at(n).min(1023) >> 2) as u8;
            *s = GamepadState {
                buttons: b | guide,
                lx: i16at(10),
                ly: i16at(12),
                rx: i16at(14),
                ry: i16at(16),
                lt: trig(6),
                rt: trig(8),
            };
        }
        Some(0x07) if r.len() >= 5 => {
            s.buttons = (s.buttons & !btn::GUIDE) | if r[4] & 1 != 0 { btn::GUIDE } else { 0 };
        }
        _ => {}
    }
}


// ---------------------------------------------------------------------------
// Switch Pro Controller

/// Rumble data that stops the motors (both sides).
const SWITCH_NEUTRAL: [u8; 8] = [0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40];

/// Over USB the controller wants a handshake, a speed change and a second
/// handshake (each answered with 0x81 and the command), then "USB only"
/// (no answer). Then subcommands: vibration on, full reports (0x30),
/// player 1's light; and "USB only" again, which starts the reports.
/// Subcommands answer with report 0x21.
pub const SWITCH_START: &[Packet] = &[
    Packet { data: &[0x80, 0x02], len: 64, reply: &[0x81, 0x02] },
    Packet { data: &[0x80, 0x03], len: 64, reply: &[0x81, 0x03] },
    Packet { data: &[0x80, 0x02], len: 64, reply: &[0x81, 0x02] },
    Packet { data: &[0x80, 0x04], len: 64, reply: &[] },
    Packet { data: &[0x01, 0x00, 0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40, 0x48, 0x01], len: 64, reply: &[0x21] },
    Packet { data: &[0x01, 0x01, 0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40, 0x03, 0x30], len: 64, reply: &[0x21] },
    Packet { data: &[0x01, 0x02, 0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40, 0x30, 0x01], len: 64, reply: &[0x21] },
    Packet { data: &[0x80, 0x04], len: 64, reply: &[] },
];

/// The stick's middle and reach in its 12-bit units, used until the stick
/// is calibrated on the Controls page (GameCoob does not read the
/// controller's own calibration from its flash).
const SWITCH_CENTRE: i32 = 2048;
const SWITCH_REACH: i32 = 1450;

#[derive(Default)]
pub struct Switch {
    pub state: GamepadState,
    /// The output packet counter (0..15).
    seq: u8,
}

impl Switch {
    /// Report 0x30 (full state) or 0x21 (a subcommand's answer, which
    /// starts the same way): counter, battery, three button bytes (right,
    /// middle, left), then the two sticks as 12-bit x / y pairs.
    fn feed(&mut self, r: &[u8]) {
        if r.len() < 12 || !matches!(r[0], 0x30 | 0x31 | 0x21) {
            return;
        }
        let b = bits(r[3], &[(0, btn::WEST), (1, btn::NORTH), (2, btn::SOUTH), (3, btn::EAST), (6, btn::R1), (7, btn::R2)])
            | bits(r[4], &[(0, btn::SELECT), (1, btn::START), (2, btn::R3), (3, btn::L3), (4, btn::GUIDE)])
            | bits(r[5], &[(0, btn::DOWN), (1, btn::UP), (2, btn::RIGHT), (3, btn::LEFT), (6, btn::L1), (7, btn::L2)]);
        let stick = |p: &[u8]| {
            let x = p[0] as i32 | (p[1] as i32 & 0xF) << 8;
            let y = (p[1] as i32) >> 4 | (p[2] as i32) << 4;
            let f = |v: i32| ((v - SWITCH_CENTRE) * 32767 / SWITCH_REACH).clamp(-32768, 32767) as i16;
            (f(x), f(y))
        };
        let (lx, ly) = stick(&r[6..9]);
        let (rx, ry) = stick(&r[9..12]);
        let trig = |on: bool| if on { 255 } else { 0 };
        self.state = GamepadState { buttons: b, lx, ly, rx, ry, lt: trig(b & btn::L2 != 0), rt: trig(b & btn::R2 != 0) };
    }

    /// Output report 0x10: the counter, then rumble data for the left and
    /// right motors (high band 0x0074 / low band 0x3D, as SDL uses; the
    /// amplitude bytes from the controller's table).
    fn rumble(&mut self, s: Strength) -> Vec<u8> {
        let mut v = alloc::vec![0u8; 64];
        v[0] = 0x10;
        v[1] = self.seq;
        self.seq = (self.seq + 1) & 0xF;
        let data = if s == 0 {
            SWITCH_NEUTRAL
        } else {
            // Amplitude 0..1 as the table's even steps (0xC8 = 1.0) and
            // the low band's matching value.
            let step = (s as u32 * 100 / 255) as u8;
            let hfa = step * 2;
            let lfa: u16 = 0x40 + (step as u16 / 2) | if step & 1 != 0 { 0x8000 } else { 0 };
            let one = [0x74, hfa, 0x3D | ((lfa >> 8) as u8 & 0x80), lfa as u8];
            [one[0], one[1], one[2], one[3], one[0], one[1], one[2], one[3]]
        };
        v[2..10].copy_from_slice(&data);
        v
    }
}

// ---------------------------------------------------------------------------
// HID

/// One input field of a HID report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub report_id: u8,
    /// Bit offset after the report ID byte.
    pub bit: u32,
    pub size: u8,
    pub min: i32,
    pub max: i32,
    pub page: u16,
    pub usage: u16,
}

impl Field {
    fn read(&self, r: &[u8]) -> Option<i32> {
        if self.size == 0 || self.size > 32 {
            return None;
        }
        let mut v: u32 = 0;
        for i in 0..self.size as u32 {
            let b = self.bit + i;
            let byte = *r.get(b as usize / 8)?;
            v |= (((byte >> (b % 8)) & 1) as u32) << i;
        }
        Some(if self.min < 0 && self.size < 32 && v & (1 << (self.size - 1)) != 0 {
            (v | !((1u32 << self.size) - 1)) as i32
        } else {
            v as i32
        })
    }

    /// The value from -128 (logical minimum) to 127 (maximum).
    fn axis(&self, v: i32) -> i32 {
        let span = (self.max as i64 - self.min as i64).max(1);
        ((v as i64 - self.min as i64) * 255 / span - 128) as i32
    }
}

/// HID usages GameCoob reads.
mod usage {
    pub const DESKTOP: u16 = 0x01;
    pub const SIMULATION: u16 = 0x02;
    pub const BUTTON: u16 = 0x09;
    pub const JOYSTICK: u16 = 0x04;
    pub const GAMEPAD: u16 = 0x05;
    pub const MULTI_AXIS: u16 = 0x08;
    pub const X: u16 = 0x30;
    pub const Y: u16 = 0x31;
    pub const Z: u16 = 0x32;
    pub const RX: u16 = 0x33;
    pub const RY: u16 = 0x34;
    pub const RZ: u16 = 0x35;
    pub const HAT: u16 = 0x39;
    pub const DPAD_UP: u16 = 0x90;
    pub const DPAD_DOWN: u16 = 0x91;
    pub const DPAD_RIGHT: u16 = 0x92;
    pub const DPAD_LEFT: u16 = 0x93;
    pub const ACCELERATOR: u16 = 0xC4;
    pub const BRAKE: u16 = 0xC5;
}

/// HID buttons 1.. by position: the order most DirectInput pads use
/// (PlayStation pads, Logitech, most generic USB pads). Pads that differ
/// get remapped on the Controls page.
const HID_BUTTONS: [u32; 13] = [
    btn::WEST,
    btn::SOUTH,
    btn::EAST,
    btn::NORTH,
    btn::L1,
    btn::R1,
    btn::L2,
    btn::R2,
    btn::SELECT,
    btn::START,
    btn::L3,
    btn::R3,
    btn::GUIDE,
];

/// One joystick or gamepad collection of a HID device.
#[derive(Clone, Debug, Default)]
pub struct HidPad {
    pub fields: Vec<Field>,
    pub state: GamepadState,
}

impl HidPad {
    fn find(&self, page: u16, u: u16) -> Option<&Field> {
        self.fields.iter().find(|f| f.page == page && f.usage == u)
    }

    fn update(&mut self, id: u8, r: &[u8]) {
        if !self.fields.iter().any(|f| f.report_id == id) {
            return;
        }
        let axis = |f: Option<&Field>| f.filter(|f| f.report_id == id).and_then(|f| Some(f.axis(f.read(r)?)));
        let mut s = GamepadState::default();
        for f in self.fields.iter().filter(|f| f.report_id == id) {
            let Some(v) = f.read(r) else { continue };
            let on = v != 0;
            match (f.page, f.usage) {
                (usage::BUTTON, n @ 1..=13) if on => s.buttons |= HID_BUTTONS[n as usize - 1],
                (usage::DESKTOP, usage::DPAD_UP) if on => s.buttons |= btn::UP,
                (usage::DESKTOP, usage::DPAD_DOWN) if on => s.buttons |= btn::DOWN,
                (usage::DESKTOP, usage::DPAD_RIGHT) if on => s.buttons |= btn::RIGHT,
                (usage::DESKTOP, usage::DPAD_LEFT) if on => s.buttons |= btn::LEFT,
                (usage::DESKTOP, usage::HAT) => s.buttons |= hat(f, v),
                _ => {}
            }
        }
        let (d, sim) = (usage::DESKTOP, usage::SIMULATION);
        let lx = axis(self.find(d, usage::X)).unwrap_or(0);
        let ly = axis(self.find(d, usage::Y)).unwrap_or(0);
        // The right stick is Z / Rz (PlayStation style, the triggers then
        // on Rx / Ry) or Rx / Ry.
        let zrz = self.find(d, usage::Z).is_some() && self.find(d, usage::RZ).is_some();
        let (rx, ry, lt, rt) = if zrz {
            (axis(self.find(d, usage::Z)), axis(self.find(d, usage::RZ)), axis(self.find(d, usage::RX)), axis(self.find(d, usage::RY)))
        } else {
            (axis(self.find(d, usage::RX)), axis(self.find(d, usage::RY)), None, None)
        };
        let lt = lt.or(axis(self.find(sim, usage::BRAKE)));
        let rt = rt.or(axis(self.find(sim, usage::ACCELERATOR)));
        if lt.is_some_and(|v| v > 0) {
            s.buttons |= btn::L2;
        }
        if rt.is_some_and(|v| v > 0) {
            s.buttons |= btn::R2;
        }
        let trig = |v: Option<i32>| v.map_or(0, |v| (v + 128).clamp(0, 255) as u8);
        (s.lt, s.rt) = (trig(lt), trig(rt));
        s.lx = stick(lx);
        s.ly = stick(-ly);
        s.rx = stick(rx.unwrap_or(0));
        s.ry = stick(-ry.unwrap_or(0));
        self.state = s;
    }
}

/// A hat switch's d-pad buttons: 0 is up, then clockwise in eighths (or
/// quarters for a 4-way hat); anything else is centred.
fn hat(f: &Field, v: i32) -> u32 {
    let n = v - f.min;
    let eighths = if f.max - f.min == 3 { n * 2 } else { n };
    match eighths {
        0 => btn::UP,
        1 => btn::UP | btn::RIGHT,
        2 => btn::RIGHT,
        3 => btn::DOWN | btn::RIGHT,
        4 => btn::DOWN,
        5 => btn::DOWN | btn::LEFT,
        6 => btn::LEFT,
        7 => btn::UP | btn::LEFT,
        _ => 0,
    }
}

/// A HID device's joysticks and gamepads.
#[derive(Clone, Debug, Default)]
pub struct Hid {
    /// Reports start with a report ID byte.
    pub ids: bool,
    pub pads: Vec<HidPad>,
    /// How to rumble it, if GameCoob knows.
    pub rumble: HidRumble,
}

/// The HID pads GameCoob knows how to rumble.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HidRumble {
    #[default]
    None,
    DualShock4,
    DualSense,
}

#[derive(Clone, Copy, Default)]
struct Globals {
    page: u16,
    min: i32,
    max: i32,
    size: u32,
    count: u32,
    id: u8,
}

impl Hid {
    /// Parse a HID report descriptor, keeping the input fields of each
    /// top-level joystick, gamepad or multi-axis collection.
    pub fn parse(desc: &[u8]) -> Hid {
        let mut hid = Hid::default();
        let mut g = Globals::default();
        let mut stack: Vec<Globals> = Vec::new();
        // Local items: usages (page << 16 | usage), usage minimum / maximum.
        let mut usages: Vec<u32> = Vec::new();
        let (mut umin, mut umax): (Option<u32>, Option<u32>) = (None, None);
        // Bits used so far in each report ID's input report.
        let mut offsets: Vec<(u8, u32)> = Vec::new();
        let mut depth = 0u32;
        // The pad the current top-level collection is, if it is one.
        let mut pad: Option<usize> = None;
        let mut i = 0;
        while i < desc.len() {
            let b = desc[i];
            if b == 0xFE {
                // A long item.
                let n = *desc.get(i + 1).unwrap_or(&0) as usize;
                i += 3 + n;
                continue;
            }
            let n = [0, 1, 2, 4][(b & 3) as usize];
            let Some(data) = desc.get(i + 1..i + 1 + n) else { break };
            i += 1 + n;
            let mut u = 0u32;
            for (k, d) in data.iter().enumerate() {
                u |= (*d as u32) << (8 * k);
            }
            let s = match n {
                1 => u as u8 as i8 as i32,
                2 => u as u16 as i16 as i32,
                _ => u as i32,
            };
            let full = |u: u32| if n == 4 { u } else { (g.page as u32) << 16 | u };
            match b & 0xFC {
                // Main items.
                0x80 => {
                    // Input.
                    let at = match offsets.iter_mut().find(|(id, _)| *id == g.id) {
                        Some((_, at)) => at,
                        None => {
                            offsets.push((g.id, 0));
                            &mut offsets.last_mut().unwrap().1
                        }
                    };
                    let constant = u & 1 != 0;
                    let variable = u & 2 != 0;
                    if let (Some(p), false, true) = (pad, constant, variable) {
                        for k in 0..g.count {
                            let us = if let Some(last) = usages.last() {
                                *usages.get(k as usize).unwrap_or(last)
                            } else if let (Some(lo), Some(hi)) = (umin, umax) {
                                (lo + k).min(hi)
                            } else {
                                0
                            };
                            hid.pads[p].fields.push(Field {
                                report_id: g.id,
                                bit: *at + k * g.size,
                                size: g.size.min(32) as u8,
                                min: g.min,
                                max: g.max,
                                page: (us >> 16) as u16,
                                usage: us as u16,
                            });
                        }
                    }
                    *at += g.size * g.count;
                }
                0xA0 => {
                    // Collection: a top-level application collection is a
                    // pad if its usage is a joystick or gamepad.
                    if depth == 0 {
                        pad = None;
                        let us = usages.first().copied().unwrap_or(0);
                        let (page, us) = ((us >> 16) as u16, us as u16);
                        if page == usage::DESKTOP && matches!(us, usage::JOYSTICK | usage::GAMEPAD | usage::MULTI_AXIS) {
                            hid.pads.push(HidPad::default());
                            pad = Some(hid.pads.len() - 1);
                        }
                    }
                    depth += 1;
                }
                0xC0 => depth = depth.saturating_sub(1),
                0x90 | 0xB0 => {} // Output, Feature.
                // Global items.
                0x04 => g.page = u as u16,
                0x14 => g.min = s,
                0x24 => g.max = s,
                0x74 => g.size = u,
                0x84 => {
                    g.id = u as u8;
                    hid.ids = true;
                }
                0x94 => g.count = u,
                0xA4 => stack.push(g),
                0xB4 => g = stack.pop().unwrap_or(g),
                // Local items.
                0x08 => usages.push(full(u)),
                0x18 => umin = Some(full(u)),
                0x28 => umax = Some(full(u)),
                _ => {}
            }
            if b & 0x0C == 0 {
                // Locals last until the next main item.
                usages.clear();
                umin = None;
                umax = None;
            }
        }
        // A non-negative minimum means an unsigned maximum.
        for f in hid.pads.iter_mut().flat_map(|p| p.fields.iter_mut()) {
            if f.min >= 0 && f.max < 0 && f.size < 32 {
                f.max = (f.max as u32 & ((1u32 << f.size) - 1)) as i32;
            }
        }
        hid
    }

    fn feed(&mut self, r: &[u8]) {
        let (id, body) = if self.ids {
            match r.split_first() {
                Some((id, body)) => (*id, body),
                None => return,
            }
        } else {
            (0, r)
        };
        for p in &mut self.pads {
            p.update(id, body);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A HID device GameCoob has no special case for.
    const PLAIN: InterfaceInfo = InterfaceInfo { vendor: 0x1234, product: 0x5678, class: 3, subclass: 0, protocol: 0 };

    /// A DualShock 4's report descriptor, cut to its input report 1.
    const DS4: &[u8] = &[
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, // gamepad, report 1
        0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, // X Y Z Rz
        0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x04, 0x81, 0x02, // 4 x 8 bits
        0x09, 0x39, 0x15, 0x00, 0x25, 0x07, 0x35, 0x00, 0x46, 0x3B, 0x01, 0x65, 0x14, // hat 0..7
        0x75, 0x04, 0x95, 0x01, 0x81, 0x42, 0x65, 0x00, // 1 x 4 bits
        0x05, 0x09, 0x19, 0x01, 0x29, 0x0E, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x0E, 0x81, 0x02, // 14 buttons
        0x06, 0x00, 0xFF, 0x09, 0x20, 0x75, 0x06, 0x95, 0x01, 0x15, 0x00, 0x25, 0x7F, 0x81, 0x02, // counter
        0x05, 0x01, 0x09, 0x33, 0x09, 0x34, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02, // Rx Ry
        0xC0,
    ];

    fn ds4_report(lx: u8, ly: u8, hat: u8, buttons: u16, l2: u8) -> Vec<u8> {
        let b = (hat as u32) | (buttons as u32) << 4;
        alloc::vec![0x01, lx, ly, 0x80, 0x80, b as u8, (b >> 8) as u8, (b >> 16) as u8, l2, 0]
    }

    #[test]
    fn ds4_layout() {
        let Some(Decoder::Hid(h)) = Decoder::hid(DS4, &PLAIN) else { panic!() };
        assert!(h.ids);
        assert_eq!(h.pads.len(), 1);
        let us: Vec<_> = h.pads[0].fields.iter().map(|f| (f.page, f.usage, f.bit, f.size)).collect();
        assert_eq!(&us[..5], &[(1, 0x30, 0, 8), (1, 0x31, 8, 8), (1, 0x32, 16, 8), (1, 0x35, 24, 8), (1, 0x39, 32, 4)]);
        assert_eq!(us[5], (9, 1, 36, 1));
        assert_eq!(*us.last().unwrap(), (1, 0x34, 64, 8));
    }

    #[test]
    fn ds4_input() {
        let mut d = Decoder::hid(DS4, &PLAIN).unwrap();
        // Centred, hat released (8), nothing pressed.
        d.feed(&ds4_report(0x80, 0x80, 8, 0, 0));
        assert_eq!(d.pads(), alloc::vec![Some(Pad::Mapped(GamepadState::default()))]);
        // Stick full left and up, hat right, cross (button 2) and options
        // (button 10), L2 half down.
        d.feed(&ds4_report(0x00, 0x00, 2, 1 << 1 | 1 << 9, 0xC0));
        let Some(Pad::Mapped(s)) = d.pads()[0] else { panic!() };
        assert_eq!(s.buttons, btn::RIGHT | btn::SOUTH | btn::START | btn::L2);
        assert_eq!((s.lx, s.ly, s.lt), (-32768, 32512, 192));
        // Hat up-left, square (button 1).
        d.feed(&ds4_report(0xFF, 0xFF, 7, 1, 0));
        let Some(Pad::Mapped(s)) = d.pads()[0] else { panic!() };
        assert_eq!(s.buttons, btn::UP | btn::LEFT | btn::WEST);
        assert_eq!((s.lx, s.ly), (32512, -32512));
        // Another report ID changes nothing.
        d.feed(&[0x05, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0, 0]);
        let Some(Pad::Mapped(s2)) = d.pads()[0] else { panic!() };
        assert_eq!(s, s2);
    }

    /// Two joysticks in one device, one report ID each, as an adapter in
    /// PC mode reports its ports.
    #[test]
    fn two_joysticks() {
        let one = |id: u8| {
            alloc::vec![
                0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, 0x85, id, // joystick
                0x05, 0x09, 0x19, 0x01, 0x29, 0x08, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02,
                0x05, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x09, 0x30, 0x09, 0x31, // pointer: X Y
                0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02, 0xC0, // signed
                0xC0,
            ]
        };
        let desc: Vec<u8> = [one(1), one(2)].concat();
        let mut d = Decoder::hid(&desc, &PLAIN).unwrap();
        d.feed(&[2, 0b0000_0010, 0x81, 0x00]);
        let pads = d.pads();
        assert_eq!(pads[0], Some(Pad::Mapped(GamepadState::default())));
        assert_eq!(pads[1], Some(Pad::Mapped(GamepadState { buttons: btn::SOUTH, lx: -32768, ly: 256, ..GamepadState::default() })));
    }

    #[test]
    fn short_presses_hold() {
        let mapped = |b| Some(Pad::Mapped(GamepadState { buttons: b, ..GamepadState::default() }));
        let mut pads = alloc::vec![mapped(btn::SOUTH), None];
        hold_presses(&mut pads, alloc::vec![mapped(btn::EAST), mapped(btn::NORTH)]);
        assert_eq!(pads, [mapped(btn::SOUTH | btn::EAST), mapped(btn::NORTH)]);
        hold_presses(&mut pads, alloc::vec![None, mapped(0)]);
        assert_eq!(pads, [None, mapped(btn::NORTH)]);
    }

    #[test]
    fn keyboards_are_not_pads() {
        let kbd = [0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0xC0];
        assert!(Decoder::hid(&kbd, &PLAIN).is_none());
        let boot_kbd = InterfaceInfo { vendor: 1, product: 2, class: 3, subclass: 1, protocol: 1 };
        assert!(Decoder::probe(&boot_kbd).is_none());
    }

    #[test]
    fn wiiu_adapter() {
        let info = InterfaceInfo { vendor: 0x057E, product: 0x0337, class: 3, subclass: 0, protocol: 0 };
        let Some((Some(mut d), Start::Out(cmd))) = Decoder::probe(&info) else { panic!() };
        assert_eq!(cmd, &[0x13]);
        assert!(d.fixed_ports());
        let mut r = [0u8; 37];
        r[0] = 0x21;
        // Port 2: wired, stick resting a little off centre.
        r[10..19].copy_from_slice(&[0x10, 0, 0, 130, 125, 128, 128, 30, 30]);
        d.feed(&r);
        let p = d.pads();
        assert_eq!((p[0], p[2], p[3]), (None, None, None));
        assert_eq!(p[1], Some(Pad::Native(PadStatus { trigger_left: 30, trigger_right: 30, ..PadStatus::IDLE })));
        // A, d-pad up, START, Z; stick pushed right from its origin.
        r[10..19].copy_from_slice(&[0x10, 0x81, 0x03, 230, 125, 128, 128, 30, 30]);
        d.feed(&r);
        let Some(Pad::Native(s)) = d.pads()[1] else { panic!() };
        assert_eq!(s.button, PAD_BUTTON_A | PAD_BUTTON_UP | PAD_BUTTON_START | PAD_TRIGGER_Z);
        assert_eq!((s.stick_x, s.stick_y), (100, 0));
        // Unplugged.
        r[10] = 0;
        d.feed(&r);
        assert_eq!(d.pads()[1], None);
    }

    #[test]
    fn xbox360_pad() {
        let info = InterfaceInfo { vendor: 0x045E, product: 0x028E, class: 0xFF, subclass: 0x5D, protocol: 1 };
        let Some((Some(mut d), Start::None)) = Decoder::probe(&info) else { panic!() };
        let mut r = [0u8; 20];
        r[1] = 0x14;
        r[2] = 0x10 | 0x01; // START, up
        r[3] = 0x10 | 0x04; // A, guide
        r[5] = 0xFF; // RT
        r[6..8].copy_from_slice(&(-32768i16).to_le_bytes());
        r[8..10].copy_from_slice(&32767i16.to_le_bytes());
        d.feed(&r);
        assert_eq!(
            d.pads(),
            alloc::vec![Some(Pad::Mapped(GamepadState {
                buttons: btn::START | btn::UP | btn::SOUTH | btn::GUIDE | btn::R2,
                lx: -32768,
                ly: 32767,
                rt: 0xFF,
                ..GamepadState::default()
            }))]
        );
    }

    #[test]
    fn xbox_one_pad() {
        let info = InterfaceInfo { vendor: 0x045E, product: 0x02EA, class: 0xFF, subclass: 0x47, protocol: 0xD0 };
        let Some((Some(mut d), Start::Out(_))) = Decoder::probe(&info) else { panic!() };
        let mut r = [0u8; 18];
        r[0] = 0x20;
        r[4] = 0x20; // B
        r[5] = 0x10; // LB
        r[6..8].copy_from_slice(&1023u16.to_le_bytes());
        d.feed(&r);
        d.feed(&[0x07, 0x30, 0x01, 0x02, 0x01, 0x5B]);
        let Some(Pad::Mapped(s)) = d.pads()[0] else { panic!() };
        assert_eq!(s.buttons, btn::EAST | btn::L1 | btn::L2 | btn::GUIDE);
    }

    #[test]
    fn switch_pro() {
        let info = InterfaceInfo { vendor: 0x057E, product: 0x2009, class: 3, subclass: 0, protocol: 0 };
        let Some((Some(mut d), Start::Packets(p))) = Decoder::probe(&info) else { panic!() };
        assert_eq!(p[0].data, &[0x80, 0x02]);
        assert!(d.can_rumble());
        let mut r = [0u8; 64];
        r[0] = 0x30;
        r[3] = 0x04 | 0x80; // B (bottom), ZR
        r[4] = 0x02 | 0x10; // +, Home
        r[5] = 0x02; // up
        // Left stick centred; right stick full right and down.
        let put = |r: &mut [u8], x: u16, y: u16| {
            r[0] = x as u8;
            r[1] = (x >> 8) as u8 & 0xF | (y << 4) as u8;
            r[2] = (y >> 4) as u8;
        };
        put(&mut r[6..9], 2048, 2048);
        put(&mut r[9..12], 2048 + 1450, 2048 - 1450);
        d.feed(&r);
        let Some(Pad::Mapped(s)) = d.pads()[0] else { panic!() };
        assert_eq!(s.buttons, btn::SOUTH | btn::R2 | btn::START | btn::GUIDE | btn::UP);
        assert_eq!((s.lx, s.ly, s.rx, s.ry, s.rt), (0, 0, 32767, -32767, 255));
        // Rumble: report 0x10, counting packets; strength 0 is neutral.
        let Some(Out::Interrupt(on)) = d.rumble(0, 255) else { panic!() };
        assert_eq!((on.len(), on[0], on[1]), (64, 0x10, 0));
        assert_eq!(&on[2..6], &[0x74, 0xC8, 0x3D, 0x72]);
        let Some(Out::Interrupt(off)) = d.rumble(0, 0) else { panic!() };
        assert_eq!((off[1], &off[2..10]), (1, &SWITCH_NEUTRAL[..]));
    }

    #[test]
    fn rumble_packets() {
        let wiiu = InterfaceInfo { vendor: 0x057E, product: 0x0337, class: 3, subclass: 0, protocol: 0 };
        let Some((Some(mut d), _)) = Decoder::probe(&wiiu) else { panic!() };
        assert_eq!(d.rumble(2, 200), Some(Out::Interrupt(alloc::vec![0x11, 0, 0, 1, 0])));
        assert_eq!(d.rumble(0, 50), Some(Out::Interrupt(alloc::vec![0x11, 1, 0, 1, 0])));
        let x360 = InterfaceInfo { vendor: 0x045E, product: 0x028E, class: 0xFF, subclass: 0x5D, protocol: 1 };
        let Some((Some(mut d), _)) = Decoder::probe(&x360) else { panic!() };
        assert_eq!(d.rumble(0, 0x80), Some(Out::Interrupt(alloc::vec![0, 8, 0, 0x80, 0x80, 0, 0, 0])));
        // A DualShock 4 rumbles through report 5; an unknown HID pad can't.
        let ds4 = InterfaceInfo { vendor: 0x054C, product: 0x09CC, class: 3, subclass: 0, protocol: 0 };
        let mut d = Decoder::hid(DS4, &ds4).unwrap();
        let Some(Out::Interrupt(v)) = d.rumble(0, 0xFF) else { panic!() };
        assert_eq!((v.len(), &v[..6]), (32, &[0x05, 0x01, 0, 0, 0xFF, 0xFF][..]));
        let mut d = Decoder::hid(DS4, &PLAIN).unwrap();
        assert!(!d.can_rumble() && d.rumble(0, 0xFF).is_none());
    }
}
