//! BS2 main loop (`bs2main.c`, 0x81300F50..0x81301190): the display
//! settings every camera and projection reads, the projection setup, and
//! one pass of the `BS2Main` loop ([`Bs2Main`]).
//!
//! The UEFI glue (`boot_intro.rs`) and tools/menu-render own the things
//! the C gets from the SDK: the pad (keys), the pacing (VI retrace, [`LOGIC_HZ`]),
//! the rasterizer cores and the present (DEMODoneRender's copy out).

use super::menu::backend::{DiscDrive, MemCards};
use super::menu::volumes::Volumes;
use super::menu::{Action, Menu, MenuAssets, Pad, SysInfo};
use super::cube::Jingle;
use super::pad::{self, PadStatus, Pads};
pub use super::sound::SoundCmd;
use super::sound;
use super::{raster, Assets, Input, Intro};
use alloc::boxed::Box;

/// Logic frames per second. BS2 runs one loop pass per VI retrace, and the
/// PAL IPL sets `BS2RenderMode` to `VI_TVMODE_PAL_INT`: 50 Hz. Every timing
/// in the intro and the menu counts these frames, and the jingles are
/// recorded to match them, so running at 60 makes the animation 20%
/// faster than its music.
pub const LOGIC_HZ: f32 = 50.0;


/// The display settings record (`DispSettings`, 0x50 bytes) with the fields
/// the ported units read.
#[derive(Clone, Copy)]
pub struct DispSettings {
    /// 0x00, 0x04: clip planes.
    pub near: f32,
    pub far: f32,
    /// 0x08: vertical field of view in degrees.
    pub fovy: f32,
    /// 0x14: camera height offset of the intro (`camYFar`).
    pub cam_y_far: f32,
    /// 0x18: camera height offset of the menu (`camYNear`).
    pub cam_y_near: f32,
    /// 0x1E: orthographic projection (the intro) instead of perspective.
    #[allow(dead_code)] // the scene passes it to `projection` itself for now
    pub ortho: bool,
    /// 0x2B: frame padding around dialog text, pixels.
    pub text_pad: u8,
    /// 0x2C: how far a line-end SJIS comma or period hangs out.
    pub punct_hang: i16,
    /// 0x2E: frames a d-pad direction is held before it repeats.
    pub repeat_delay: i16,
    /// 0x30: frames between repeats.
    pub repeat_rate: i16,
    /// 0x32, 0x34: text glow alpha range.
    pub glow_max: i16,
    pub glow_min: i16,
    /// 0x38: length of the glow pulse (`pulse` runs 0..this and back).
    pub pulse_len: i16,
}

/// `fn_81300F50`: the defaults BS2Main installs.
pub const DISP_DEFAULTS: DispSettings = DispSettings {
    near: 50.0,
    far: 10000.0,
    fovy: 20.0,
    cam_y_far: -55.0,
    cam_y_near: -10.0,
    ortho: true,
    text_pad: 8,
    punct_hang: 6,
    repeat_delay: 35,
    repeat_rate: 10,
    glow_max: 255,
    glow_min: 70,
    pulse_len: 35,
};

/// `Disp_GetSettings` (0x813010F8). The app never changes them yet.
pub fn disp_settings() -> &'static DispSettings {
    &DISP_DEFAULTS
}

/// What `fn_81301100` hands to `GXSetProjection`.
#[derive(Clone, Copy)]
pub enum Projection {
    /// `C_MTXPerspective(fovy, aspect, near, far)`
    Perspective { fovy: f32, aspect: f32 },
    /// `C_MTXOrtho(top, bottom, left, right, near, far)`
    Ortho { t: f32, b: f32, l: f32, r: f32 },
}

/// The 592-wide safe area over the 448-line EFB.
pub const ASPECT: f32 = 592.0 / 448.0;

/// `fn_81301100`: the scene projection.
pub fn projection(disp: &DispSettings, ortho: bool) -> Projection {
    if ortho {
        Projection::Ortho { t: 224.0, b: -224.0, l: -296.0, r: 292.0 }
    } else {
        Projection::Perspective { fovy: disp.fovy, aspect: ASPECT }
    }
}

/// What the controllers and GameCoob's own keys gave this frame.
#[derive(Clone, Copy)]
pub struct FrameInput {
    /// The four controllers (`PADRead`).
    pub pads: [PadStatus; 4],
    /// GameCoob's own inputs, outside the pad: the system dialog, the
    /// stand-in drive's tray and card slots.
    pub system: bool,
    pub eject: bool,
    pub slot: [bool; 2],
    /// The reset switch is down (`OSGetResetSwitchState`).
    pub reset: bool,
    /// GameCoob: the raw key pressed and the gamepad buttons newly
    /// pressed, for the Controls page.
    pub key: Option<crate::input::KeyCode>,
    pub pad_press: u32,
    /// GameCoob: GameCube controller buttons newly pressed on an adapter,
    /// and each pad's raw sticks, for the Controls page.
    pub gc_press: u16,
    pub sticks: [Option<crate::input::StickSample>; 4],
}

impl Default for FrameInput {
    /// Controller 1 plugged in, nothing pressed.
    fn default() -> FrameInput {
        let mut pads = [PadStatus::NONE; 4];
        pads[0] = PadStatus::IDLE;
        FrameInput { pads, system: false, eject: false, slot: [false; 2], reset: false, key: None, pad_press: 0, gc_press: 0, sticks: [None; 4] }
    }
}

/// The state the `BS2Main` loop runs: the scene (with the cube and the
/// menu work) and, once the intro has spun out, the menu.
///
/// GameCoob: the menu is made when the intro finishes rather than by
/// `Scene_Init`, because it reads this PC's boot entries ([`SysInfo`]).
pub struct Bs2Main {
    pub intro: Intro,
    pub menu: Option<Menu>,
    /// pad.c's state (`gMenuPad`).
    pub pads: Pads,
    /// The disc drive and memory cards while no menu holds them (the C's
    /// DVD and card threads outlive a reset).
    backends: Option<(Box<dyn DiscDrive>, Box<dyn MemCards>, Box<dyn Volumes>, Box<dyn crate::hii::Firmware>)>,
}

impl Bs2Main {
    /// `BS2Main` up to the loop: the scene with `Scene_Init(TRUE)`.
    pub fn new(a: &Assets, drive: Box<dyn DiscDrive>, cards: Box<dyn MemCards>, vols: Box<dyn Volumes>, fw: Box<dyn crate::hii::Firmware>) -> Bs2Main {
        // bs2main.c: Sound_SetOutputMode(OSGetSoundMode()); the sound mode
        // is kept in RAM and starts out stereo.
        sound::set_output_mode(1);
        Bs2Main { intro: Intro::new(a), menu: None, pads: Pads::new(), backends: Some((drive, cards, vols, fw)) }
    }

    /// The Controls page is waiting for a key or button to bind.
    pub fn capturing(&self) -> bool {
        self.menu.as_ref().is_some_and(|m| m.capturing())
    }

    /// Run the intro to its end at once (a skip).
    pub fn skip_intro(&mut self) {
        while !self.intro.finished() {
            self.intro.update(Input::default());
        }
        // Not the whooshes of a whole intro at once.
        sound::drain(|c| {
            if let SoundCmd::OutputMode(m) = c {
                sound::set_output_mode(m);
            }
        });
    }

    /// The logic of one loop pass: `DEMOPadRead`, `fn_81302DF0` and `Scene_Update` (the
    /// intro, or Menu_Update with the guide and the mosaic once the menu
    /// is up), then the reset switch (`fn_81302368`). `info` gives the
    /// menu's view of the PC when it starts. Returns what the menu asks
    /// for; the caller carries it out.
    pub fn update(&mut self, a: &Assets, ma: &MenuAssets, input: &FrameInput, info: impl FnOnce() -> SysInfo) -> Option<Action> {
        let mut action = None;
        self.pads.read(&input.pads);
        let mp = &self.pads.menu;
        match &mut self.menu {
            Some(m) => {
                // Scene_Update in state 5 runs Menu_Update.
                self.intro.update(Input::default());
                let p = Pad {
                    a: mp.button_down & pad::PAD_BUTTON_A != 0,
                    b: mp.button_down & pad::PAD_BUTTON_B != 0,
                    start: mp.button_down & pad::PAD_BUTTON_START != 0,
                    up: mp.dirs_new & pad::DIR_UP != 0,
                    down: mp.dirs_new & pad::DIR_DOWN != 0,
                    left: mp.dirs_new & pad::DIR_LEFT != 0,
                    right: mp.dirs_new & pad::DIR_RIGHT != 0,
                    repeat: self.pads.is_repeat(),
                    system: input.system,
                    eject: input.eject,
                    slot: input.slot,
                    key: input.key,
                    pad_press: input.pad_press,
                    gc_press: input.gc_press,
                    sticks: input.sticks,
                };
                action = m.update(ma, &self.intro.camera_view(), &p);
                m.tick_guide();
                m.update_fx(ma);
            }
            None => {
                // The intro reads A held and, for the jingle, the Z eggs;
                // with no Z held, GameCoob's Boot Jingle setting.
                let egg = match self.pads.easter_egg() {
                    2 => Some(Jingle::AllPadsZ),
                    1 => Some(Jingle::Pad1Z),
                    _ => Some(Jingle::setting()).filter(|&j| j != Jingle::Normal),
                };
                if let Some(j) = self.intro.update(Input { a: mp.pst.button & pad::PAD_BUTTON_A != 0, egg }) {
                    sound::play(j as u32);
                }
                if self.intro.finished() {
                    if let Some((drive, cards, vols, fw)) = self.backends.take() {
                        self.menu = Some(Menu::new(info(), ma, drive, cards, vols, fw, self.intro.menu.clone()));
                    }
                }
            }
        }
        let fatal = self.intro.scene.fatal;
        if self.intro.disc.reset_switch(input.reset, fatal) {
            if let Some(m) = self.menu.take() {
                self.backends = Some((m.drive, m.cards, m.vols, m.fw));
            }
            self.intro.restart(a);
            sound::push(SoundCmd::Reset);
        }
        action
    }

    /// The draw of one loop pass: `fn_81301100`'s projection,
    /// `Scene_Draw2D` and `fn_813022C4`'s dim, rasterized into `t`.
    pub fn render(&self, t: &mut raster::Target, a: &Assets, ma: &MenuAssets, par: &dyn Fn(&raster::Job)) {
        self.intro.render_with_menu(t, a, ma, self.menu.as_ref(), par);
    }
}
