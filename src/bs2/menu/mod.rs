//! The IPL main menu, rebuilt from the decompiled BS2 menu (PAL 1.0): the
//! big glass cube with a GLH0 layout on five faces, the frame-exact turn,
//! zoom and idle wobble, the faders and the button guide. Every number is
//! a MenuWork default or a timing from the decomp's docs/menu.md.
//!
//! The four submenus:
//!
//! | face        | console                 | here                                   |
//! |-------------|-------------------------|----------------------------------------|
//! | Game Play   | disc status, START boots | the same over a [`DiscDrive`]; START boots a PC disc, launches a GameCube disc's game in its emulator, or (stand-in disc) opens the firmware boot list |
//! | Memory Card | browse, copy, move, erase, format | the same over [`MemCards`] (fake cards in RAM for now) |
//! | Options     | sound, screen, language | boot timeout, menu language            |
//! | Calendar    | set the clock           | set the firmware clock (SetTime)       |
//!
//! Firmware Setup, Restart and Power Off are in a system dialog (F10).
//!
//! GameCoob: Game Play, Memory Card and Options don't open their screens
//! straight away. Turning to one rolls the same cube on: that side becomes
//! the front of a sub-menu ([`subcube`]) whose sides hold those screens
//! and new ones (Files, Drives, Boot, Apps, Firmware, Controls). The main cube's
//! Memory Card side is labelled "Memory".

pub mod apps;
pub mod backend;
mod boot;
pub mod drives;
pub mod card_image;
pub mod explorer;
pub mod volumes;
mod card;
mod card_blocks;
mod game;
mod calendar;
mod controls;
mod options;
pub mod icons;
mod system;
mod fwsetup;
mod label_font;
mod subcube;
mod page_fx;

pub use subcube::Level;

/// GameCoob's minimal mode: the menu as close to the console's as it gets
/// (no sub-cubes, the console's own labels). Read by the spin-out's face
/// before the menu exists, so it lives here rather than in [`Menu`].
static MINIMAL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub fn set_minimal(on: bool) {
    MINIMAL.store(on, core::sync::atomic::Ordering::Relaxed);
}

pub fn minimal() -> bool {
    MINIMAL.load(core::sync::atomic::Ordering::Relaxed)
}
use subcube::{Page, Target};

use super::sound::{self, se};
use super::backdrop;
use super::fx::{self, Fx, FxData};
use crate::bs2::{bs2main, camera};
use crate::bs2::mtx::{self, cos_s, sin_s, to_s16};
use crate::sdk::mtx::{self as psmtx, Mtx};
use super::render::{self, View};
use super::shader::FastTex;
use crate::sdk::gx::{Gx, GX_COLOR0A0, GX_PNMTX0};
use super::gmr::{self, Instance};
use super::ui::{self, cp1252, Rgba, Ui, UiFont, SHADOW, WHITE};
use super::Assets;
use alloc::boxed::Box;
use backend::{DiscDrive, DiscState, MemCards, SlotState};
use crate::ipl::glh::{self, tag, Layout, Strings};
use crate::ipl::{bti, Ipl};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// ---------------------------------------------------------------------
// Resources
// ---------------------------------------------------------------------

/// Per-language resource ids, in SRAM language order: En, De, Fr, Es, It, Nl.
mod res {
    pub const FRONT: [u16; 6] = [57, 149, 142, 163, 156, 132];
    pub const GAME_FACE: [u16; 6] = [56, 148, 141, 162, 155, 131];
    pub const CARD_FACE: [u16; 6] = [59, 151, 144, 165, 158, 134];
    pub const CLOCK_FACE: [u16; 6] = [136, 146, 139, 160, 153, 129];
    pub const OPTION_FACE: [u16; 6] = [138, 152, 145, 166, 159, 135];
    pub const GUIDE_STR: [u16; 6] = [117, 119, 118, 121, 120, 116];
    pub const GAME_STR: [u16; 6] = [23, 25, 24, 27, 26, 22];
    pub const CARD_STR: [u16; 6] = [30, 32, 31, 34, 33, 29];
    pub const DIALOG_STR: [u16; 6] = [110, 112, 111, 114, 113, 109];
    pub const CLOCK_STR: [u16; 6] = [16, 18, 17, 20, 19, 15];
    pub const OPTION_STR: [u16; 6] = [124, 126, 125, 128, 127, 123];
    pub const WEEKDAY: [u16; 6] = [49, 71, 62, 171, 80, 40];
    pub const CLOCK: u16 = 14;
    pub const GAME: u16 = 21;
    pub const CARD: u16 = 28;
    pub const CARD_BAR: u16 = 90;
    pub const CARD_EMPTY: u16 = 87;
    pub const CARD_FILE: u16 = 88;
    pub const BACKDROP: u16 = 89;
    pub const DIGITS: u16 = 91;
    pub const DIALOG: u16 = 108;
    pub const GUIDE: u16 = 115;
    pub const OPTION: u16 = 122;
    pub const TEX_BANK: u16 = 167;
}

pub const LANGS: usize = 6;

pub struct MenuAssets {
    pub bank: Vec<FastTex>,
    pub front: Vec<Layout>,
    pub game_face: Vec<Layout>,
    pub card_face: Vec<Layout>,
    pub clock_face: Vec<Layout>,
    pub option_face: Vec<Layout>,
    pub guide: Layout,
    pub guide_str: Vec<Strings>,
    pub clock_str: Vec<Strings>,
    pub option_str: Vec<Strings>,
    pub game_str: Vec<Strings>,
    pub card_str: Vec<Strings>,
    pub dialog_str: Vec<Strings>,
    pub card: Layout,
    pub card_bar: FastTex,
    pub card_models: card_blocks::Models,
    pub digits: Vec<FastTex>,
    pub weekday: Vec<Vec<FastTex>>,
    pub clock: Layout,
    pub game: Layout,
    pub option: Layout,
    pub dialog: Layout,
    pub backdrop: FastTex,
    pub font: UiFont,
    pub fx: FxData,
    pub icons: icons::IconData,
    /// GameCoob's side labels and face titles, by text.
    pub labels: Vec<(&'static str, FastTex)>,
}

impl MenuAssets {
    pub fn load(ipl: &Ipl) -> Option<MenuAssets> {
        let layout = |id: u16| Layout::parse(&ipl.resource(id).ok()?).ok();
        let strings = |id: u16| Strings::parse(&ipl.resource(id).ok()?).ok();
        let tex = |id: u16| Some(FastTex::new_ui(&bti::parse(&ipl.resource(id).ok()?).ok()?));
        let model = |id: u16| Some(render::Prepared::new(crate::ipl::j3d::Model::parse(&ipl.resource(id).ok()?).ok()?));
        let per_lang = |ids: &[u16; 6]| ids.iter().map(|&i| layout(i)).collect::<Option<Vec<_>>>();
        let per_lang_s = |ids: &[u16; 6]| ids.iter().map(|&i| strings(i)).collect::<Option<Vec<_>>>();
        let bank_tex = glh::texture_bank(&ipl.resource(res::TEX_BANK).ok()?).ok()?;
        let bank = bank_tex.iter().map(FastTex::new_ui).collect();
        let (game_face, card_face) = (per_lang(&res::GAME_FACE)?, per_lang(&res::CARD_FACE)?);
        let (clock_face, option_face) = (per_lang(&res::CLOCK_FACE)?, per_lang(&res::OPTION_FACE)?);
        // GameCoob: the new sides' labels, lettered from the English face
        // titles (language 0).
        let title = |g: &Layout| g.pic(tag(b"titl")).next().and_then(|p| bank_tex.get(p.tex as usize));
        let font = label_font::LabelFont::new([title(&option_face[0]), title(&clock_face[0]), title(&card_face[0]), title(&game_face[0])]);
        let labels = subcube::words().into_iter().filter_map(|w| Some((w, font.render(w)?))).collect();
        let mut backdrop = bti::parse(&ipl.resource(res::BACKDROP).ok()?).ok()?;
        backdrop.wrap_s = crate::ipl::gx::REPEAT;
        backdrop.wrap_t = crate::ipl::gx::REPEAT;
        // Intensity texture: a white grid with coverage alpha, tiled.
        let backdrop = FastTex::new(&backdrop).intensity_alpha();
        Some(MenuAssets {
            bank,
            front: per_lang(&res::FRONT)?,
            game_face,
            card_face,
            clock_face,
            option_face,
            guide: layout(res::GUIDE)?,
            guide_str: per_lang_s(&res::GUIDE_STR)?,
            clock_str: per_lang_s(&res::CLOCK_STR)?,
            option_str: per_lang_s(&res::OPTION_STR)?,
            game_str: per_lang_s(&res::GAME_STR)?,
            card_str: per_lang_s(&res::CARD_STR)?,
            dialog_str: per_lang_s(&res::DIALOG_STR)?,
            card: layout(res::CARD)?,
            card_bar: tex(res::CARD_BAR)?,
            card_models: card_blocks::Models::new(model(res::CARD_FILE)?, model(res::CARD_EMPTY)?),
            digits: (0..10).map(|i| tex(res::DIGITS + i)).collect::<Option<Vec<_>>>()?,
            weekday: res::WEEKDAY.iter().map(|&b| (0..7).map(|i| tex(b + i)).collect::<Option<Vec<_>>>()).collect::<Option<Vec<_>>>()?,
            clock: layout(res::CLOCK)?,
            game: layout(res::GAME)?,
            option: layout(res::OPTION)?,
            dialog: layout(res::DIALOG)?,
            backdrop,
            font: UiFont::new(glh::Font::parse_rom(ipl.rom()).ok()?),
            fx: FxData::load(ipl)?,
            icons: icons::IconData::load(ipl)?,
            labels,
        })
    }

    /// A GameCoob label set in the IPL's lettering (see [`label_font`]).
    pub fn label(&self, s: &str) -> Option<&FastTex> {
        self.labels.iter().find(|l| l.0 == s).map(|l| &l.1)
    }
}

// ---------------------------------------------------------------------
// Faders
// ---------------------------------------------------------------------

pub use super::fader::{Fade, Fader};

// ---------------------------------------------------------------------
// Cube motion
// ---------------------------------------------------------------------

const FACE_HALF: f32 = 144.0;
const FACE_SHOW: i16 = 0x2E3A;
const FACE_FADE: i32 = 5000;

/// `MenuWork` (0x1B8 bytes, `gMenuWork`): the cube's motion and the
/// menu's tunables. The mosaic's text layout and colours (`fx*`,
/// `gameColor`, ...) live with the mosaic in `fx.rs`.
#[derive(Clone)]
pub struct Work {
    pub zoom_depth: f32,
    pub wobble_frame: i16,
    pub rot_x: i16,
    pub rot_y: i16,
    pub rot_step: i16,
    pub zoom: i16,
    pub wobble_speed: [i16; 3],
    pub wobble_amp: [i16; 3],
    pub wobble_speed_tx: i16,
    pub wobble_speed_ty: i16,
    pub wobble_amp_tx: i16,
    pub wobble_amp_ty: i16,
    pub wobble_phase_ry: i16,
    pub wobble_phase_tx: i16,
    /// Debug: accept input while the cube moves.
    pub input_always: bool,
    pub zoom_in_step: i16,
    pub zoom_out_step: i16,
    pub bg_min_alpha: i16,
    pub zoom_spin: f32,
    pub light_attn: f32,
    pub light_attn_k: f32,
    pub light_pos: [f32; 3],
    pub light_cutoff: f32,
    pub guide_color_a: [i16; 3],
    pub guide_color_b: [i16; 3],
    pub sub_fade_delay: [i16; 3],
}

impl Work {
    /// `Menu_Init(TRUE)`: Menu_SetDefaults, then Menu_ResetCube.
    pub fn new() -> Work {
        let mut w = Work {
            zoom_depth: 0.0,
            wobble_frame: 0,
            rot_x: 0,
            rot_y: 0,
            rot_step: 0,
            zoom: 0,
            wobble_speed: [0; 3],
            wobble_amp: [0; 3],
            wobble_speed_tx: 0,
            wobble_speed_ty: 0,
            wobble_amp_tx: 0,
            wobble_amp_ty: 0,
            wobble_phase_ry: 0,
            wobble_phase_tx: 0,
            input_always: false,
            zoom_in_step: 0,
            zoom_out_step: 0,
            bg_min_alpha: 0,
            zoom_spin: 0.0,
            light_attn: 0.0,
            light_attn_k: 0.0,
            light_pos: [0.0; 3],
            light_cutoff: 0.0,
            guide_color_a: [0; 3],
            guide_color_b: [0; 3],
            sub_fade_delay: [0; 3],
        };
        w.set_defaults();
        w.reset_cube();
        w
    }

    /// Menu_SetDefaults (0x813113EC's caller), less the mosaic's fields.
    fn set_defaults(&mut self) {
        self.rot_step = 750;
        self.zoom_depth = -70.0;
        self.zoom_in_step = 0x730;
        self.zoom_out_step = 0x578;
        self.bg_min_alpha = 0;
        self.zoom_spin = 0.0;
        self.wobble_speed = [50, 25, 25];
        self.wobble_amp = [350, 1000, 1000];
        self.wobble_speed_tx = 25;
        self.wobble_speed_ty = 50;
        self.wobble_amp_tx = 15;
        self.wobble_amp_ty = 6;
        self.wobble_phase_ry = -15000;
        self.wobble_phase_tx = -0x4000;
        self.input_always = false;
        self.light_attn = 500.0;
        self.light_attn_k = 0.375;
        self.light_pos = [296.0, 224.0, 474.0];
        self.light_cutoff = 36.0;
        self.guide_color_a = [0, 200, 140];
        self.guide_color_b = [210, 0, 70];
        self.sub_fade_delay = [0, 20, 70];
    }

    /// Menu_ResetCube (0x81311850).
    fn reset_cube(&mut self) {
        self.wobble_frame = 0;
        self.rot_x = 0;
        self.rot_y = 0;
        self.zoom = 0;
    }

    /// The idle wobble of Menu_CalcCubeMtx at wobble frame `t`.
    pub fn wobble_mtx(&self, t: i16) -> Mtx {
        let t = t as i32;
        let ty = self.wobble_amp_ty as f32 * sin_s(self.wobble_speed_ty as i32 * t);
        let tx = self.wobble_amp_tx as f32 * sin_s(self.wobble_phase_tx as i32 + self.wobble_speed_tx as i32 * t);
        let rz = to_s16(self.wobble_amp[2] as f32 * cos_s(self.wobble_speed[2] as i32 * t));
        let ry = to_s16(self.wobble_amp[1] as f32 * cos_s(self.wobble_phase_ry as i32 + self.wobble_speed[1] as i32 * t));
        let rx = to_s16(self.wobble_amp[0] as f32 * cos_s(self.wobble_speed[0] as i32 * t));
        mtx::rot_trans(rx as i32, ry as i32, rz as i32, [tx, ty, 0.0])
    }

    /// `AT_FRONT()`: the cube sits exactly on the front face.
    fn at_front(&self) -> bool {
        (self.rot_x == 0 && self.rot_y == 0) || self.input_always
    }

    /// `AT_FACE_X(a)`.
    fn at_face_x(&self, a: i16) -> bool {
        (self.rot_x == a && self.zoom == 0) || self.input_always
    }

    /// `AT_FACE_Y(a)`.
    fn at_face_y(&self, a: i16) -> bool {
        (self.rot_y == a && self.zoom == 0) || self.input_always
    }

    /// Inside a submenu: zoomed all the way in (or input forced).
    fn zoomed_in(&self) -> bool {
        self.zoom == 0x7FFF || self.input_always
    }
}

/// `ROT_TOWARD_ZERO`: move an angle one step towards 0, snapping it onto
/// the step grid first.
fn toward_zero(a: &mut i16, step: i16) {
    if *a > 0 {
        *a = step.wrapping_mul(*a / step).wrapping_sub(step);
    }
    if *a < 0 {
        *a = step.wrapping_add(step.wrapping_mul(*a / step));
    }
}

// ---------------------------------------------------------------------
// State
// ---------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum St {
    Top,
    GameFace,
    Game,
    CardFace,
    Card,
    OptionFace,
    Option,
    ClockFace,
    Clock,
    /// GameCoob: a sub-cube page ([`Menu::page`]).
    Page,
}

impl St {
    fn on_cube(self) -> bool {
        matches!(self, St::Top | St::GameFace | St::CardFace | St::OptionFace | St::ClockFace)
    }
}

/// New presses this frame (directions include key repeat).
#[derive(Clone, Copy, Default)]
pub struct Pad {
    pub a: bool,
    pub b: bool,
    pub start: bool,
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    /// `Pad_IsRepeat`: the directions are a held repeat (no buzzer then).
    pub repeat: bool,
    /// GameCoob's own keys: the system dialog, the fake drive's tray and
    /// the fake card slots.
    pub system: bool,
    pub eject: bool,
    pub slot: [bool; 2],
    /// GameCoob: the raw key pressed this frame and the gamepad buttons
    /// ([`crate::gamepad::report::btn`] bits) newly pressed, for the
    /// Controls page to bind.
    pub key: Option<crate::input::KeyCode>,
    pub pad_press: u32,
    /// GameCube controller buttons newly pressed on an adapter, and each
    /// pad's raw sticks (for calibrating).
    pub gc_press: u16,
    pub sticks: [Option<crate::input::StickSample>; 4],
}

/// What the menu shows about this PC; the driver refreshes it.
#[derive(Clone, Default)]
pub struct SysInfo {
    /// year, month 1..12, day, hour, minute, second
    pub time: [i32; 6],
    /// (Boot#### number, description) in BootOrder order, only the
    /// entries that are on.
    pub entries: Vec<(u16, String)>,
    /// Every visible boot entry in BootOrder order, off ones included
    /// (the Boot page edits them).
    pub boot: Vec<BootRow>,
    /// BootCurrent: the entry GameCoob was started from.
    pub boot_current: Option<u16>,
    /// System information rows (label, value) for the Firmware page.
    pub system: Vec<(String, String)>,
    /// Auto boot: seconds the menu waits before it boots the first entry
    /// that is on (0 = off).
    pub auto_boot: u8,
    pub timeout: u16,
    pub vendor: String,
    pub fw_ui: bool,
    /// Games an emulator on one of the PC's OSes can start
    /// (docs/EMULATORS.md), in the helper's list order.
    pub games: Vec<GameRow>,
    /// The key and gamepad bindings (the Controls page edits them).
    pub controls: crate::input::Bindings,
}

/// One firmware boot entry (Boot####) on the Boot page.
#[derive(Clone, Default)]
pub struct BootRow {
    pub num: u16,
    pub desc: String,
    /// LOAD_OPTION_ACTIVE: the firmware tries it when booting.
    pub active: bool,
}

/// One game in Game Play's game list.
#[derive(Clone, Default)]
pub struct GameRow {
    pub title: String,
    /// The emulator and OS, e.g. "Dolphin, windows".
    pub detail: String,
}

/// Something only the firmware can do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Boot(u16),
    /// Start game n of [`SysInfo::games`] in its emulator: record it for
    /// the OS's helper, then boot that OS.
    Launch(u16),
    /// Start the disc in the drive ([`backend::DiscDrive::start`]): boot
    /// a PC disc, or launch a GameCube disc's game in its emulator.
    StartDisc,
    SetTimeout(u16),
    /// Save the order of [`SysInfo::boot`] as BootOrder.
    SetBootOrder,
    /// Turn Boot#### on (true) or off.
    SetBootActive(u16, bool),
    /// Save the Auto boot setting (seconds, 0 = off).
    SetAutoBoot(u8),
    /// Run app n of the Apps page ([`Menu::app`]) and come back.
    StartApp(u16),
    /// Save minimal mode (on or off).
    SetMinimal(bool),
    /// Save the intro logo option (true = "GAMECOOB").
    SetCoobLogo(bool),
    /// Save the black hold before the intro: seconds, or None for Auto.
    SetIntroDelay(Option<u8>),
    /// Save and use [`SysInfo::controls`] (changed on the Controls page).
    SetControls,
    /// Save the Boot Jingle option (a `Sound_Play` jingle id, 0..2).
    SetJingle(u8),
    /// Set the firmware clock: year, month 1..12, day, hour, minute, second.
    SetTime([i32; 6]),
    FirmwareSetup,
    Restart,
    PowerOff,
}

pub struct Menu {
    /// `gMenu`.
    pub w: Work,
    /// `gMenuState`.
    pub state: St,
    /// `gMenuNextState`.
    next: St,
    /// `sCubeMtx`.
    cube: Mtx,
    guide_icon: [Fader; 6],
    guide_text: [Fader; 8],
    /// [Option, Card, Clock, Game][fx, backdrop, text]
    sub: [[Fader; 3]; 4],
    disc_banner: Fader,
    disc_none: Fader,
    disc_unknown: Fader,
    pub drive: Box<dyn DiscDrive>,
    pub cards: Box<dyn MemCards>,
    game: game::Game,
    card: card::Card,
    sys: system::System,
    /// GameCoob's Card Files explorer and the drives it browses.
    pub explorer: explorer::Explorer,
    /// GameCoob: the open page's mosaic title.
    page_fx: page_fx::PageFx,
    page_fx_on: bool,
    pub vols: Box<dyn volumes::Volumes>,
    /// The firmware's setup forms and values (the Firmware page).
    pub fw: Box<dyn crate::hii::Firmware>,
    fwsetup: fwsetup::FwSetup,
    /// Card files backed up (as `.bak`) this boot before the first write.
    backed_up: Vec<String>,
    /// The image handle in each slot as last remembered (see
    /// [`volumes::Volumes::set_slot_memory`]).
    slot_seen: [Option<String>; 2],
    slot_fill: [i32; 2],
    lang_guide: [Fader; LANGS],
    guide_alpha: i16,
    guide_blink: i16,
    guide_lang: usize,
    pub lang: usize,
    slot_glow: [i16; 2],
    // Submenus.
    boot: boot::BootPage,
    apps: apps::AppsPage,
    drives: drives::DrivesPage,
    /// GameCoob's Auto boot: the entry it will boot and the frames left;
    /// any button stops it.
    auto_boot: Option<(u16, String, u32)>,
    controls: controls::Controls,
    options: options::Options,
    calendar: calendar::Calendar,
    highlight: i16,
    highlight_up: bool,
    message: Option<(String, u32)>,
    frame: u32,
    pub info: SysInfo,
    fx: Fx,
    game_icon: icons::GameIcon,
    card_icon: icons::CardIcon,
    clock_icon: icons::ClockIcon,
    option_icon: icons::OptionIcon,
    /// GameCoob: which menu level the cube shows, the open page and its
    /// fader.
    pub level: Level,
    page: Page,
    /// The Files page has opened Card Files (closing it leaves the page).
    files_open: bool,
    page_fade: [Fader; 2],
    /// GameCoob: the icon cubes of the sub-cubes' new sides.
    sub_icons: Vec<(Level, St, icons::PixelIcon)>,
}

const SUB_OPTION: usize = 0;
const SUB_CARD: usize = 1;
const SUB_CLOCK: usize = 2;
const SUB_GAME: usize = 3;

impl Menu {
    /// The rest of Menu_Init (Menu_InitRes and the icons), on the
    /// `MenuWork` the scene made at boot and the spin-out has been
    /// wobbling since.
    pub fn new(info: SysInfo, ma: &MenuAssets, drive: Box<dyn DiscDrive>, cards: Box<dyn MemCards>, vols: Box<dyn volumes::Volumes>, fw: Box<dyn crate::hii::Firmware>, w: Work) -> Menu {
        let mut cards = cards;
        let slot_seen = match cards.images() {
            Some(ic) => [0, 1].map(|s| ic.name(s).map(String::from)),
            None => [None, None],
        };
        let card = card::Card::new(ma, &*cards);
        let timeout = info.timeout;
        let delay = w.sub_fade_delay;
        let mut m = Menu {
            w,
            state: St::Top,
            next: St::Top,
            cube: psmtx::IDENTITY,
            guide_icon: [Fader::default(); 6],
            guide_text: [Fader::default(); 8],
            sub: [[0, 1, 2].map(|i| Fader::with_delay(delay[i])); 4],
            disc_banner: Fader::default(),
            disc_none: Fader::default(),
            disc_unknown: Fader::default(),
            drive,
            cards,
            game: game::Game::new(),
            card,
            sys: system::System::new(info.fw_ui),
            explorer: explorer::Explorer::new(),
            page_fx: page_fx::PageFx::new(),
            page_fx_on: false,
            vols,
            fw,
            fwsetup: fwsetup::FwSetup::new(),
            backed_up: Vec::new(),
            slot_seen,
            slot_fill: [0; 2],
            lang_guide: [Fader::default(); LANGS],
            guide_alpha: 0,
            guide_blink: 0,
            guide_lang: 0,
            lang: 0,
            slot_glow: [0; 2],
            boot: boot::BootPage::new(),
            apps: apps::AppsPage::new(),
            drives: drives::DrivesPage::new(),
            auto_boot: auto_boot_target(&info),
            controls: controls::Controls::new(),
            options: options::Options::new(&ma.option, 0, timeout),
            calendar: calendar::Calendar::new(),
            highlight: 50,
            highlight_up: true,
            message: None,
            frame: 0,
            info,
            fx: Fx::new(),
            game_icon: icons::GameIcon::new(&ma.icons),
            card_icon: icons::CardIcon::new(&ma.icons),
            clock_icon: icons::ClockIcon::new(&ma.icons),
            option_icon: icons::OptionIcon::new(&ma.icons),
            level: Level::Main,
            page: Page::Files,
            files_open: false,
            page_fade: [Fader::default(), Fader::with_delay(8)],
            sub_icons: subcube::icons(&ma.icons),
        };
        m.calc_cube_mtx();
        m
    }

    /// GameCoob: the Controls page is waiting for a key or button to
    /// bind; the app's own keys (reset, ...) stay out of it until then.
    pub fn capturing(&self) -> bool {
        self.state == St::Page && ((self.page == Page::Controls && self.controls.capturing()) || (self.page == Page::Firmware && self.fwsetup.typing()))
    }

    /// GameCoob: app n of the Apps page (volume id, path).
    pub fn app(&self, n: usize) -> Option<(String, String)> {
        self.apps.apps.get(n).map(|a| (a.vol.clone(), a.path.clone()))
    }

    /// Show a short note in the current submenu (e.g. a firmware error).
    pub fn notify(&mut self, msg: String) {
        self.message = Some((msg, self.frame));
    }

    /// Menu_HandleInput (0x81311868): turning between faces and entering
    /// submenus.
    fn handle_input(&mut self, p: &Pad) {
        use St::*;
        // GameCoob: B on a sub-menu's front, or pressing toward the side
        // it rolled in from (up on Memory, down on Game, right on
        // Settings), rolls the cube back to the main menu's front.
        let toward_main = match self.level {
            Level::Memory => p.up,
            Level::Game => p.down,
            Level::Settings => p.right,
            Level::Main => false,
        };
        if self.level != Level::Main && self.state == Top && self.w.at_front() && (p.b || toward_main) {
            sound::play(se::FACE_BACK);
            self.roll_back();
            return;
        }
        let w = &self.w;
        if p.up {
            match self.state {
                Top if w.at_front() => {
                    sound::play(se::FACE_SELECT);
                    self.next = GameFace;
                }
                CardFace if w.at_face_x(-0x4000) => {
                    sound::play(se::FACE_BACK);
                    self.next = Top;
                }
                _ => {}
            }
        }
        if p.down {
            match self.state {
                Top if w.at_front() => {
                    sound::play(se::FACE_SELECT);
                    self.next = CardFace;
                }
                GameFace if w.at_face_x(0x4000) => {
                    sound::play(se::FACE_BACK);
                    self.next = Top;
                }
                _ => {}
            }
        }
        if p.left {
            match self.state {
                Top if w.at_front() => {
                    sound::play(se::FACE_SELECT);
                    self.next = OptionFace;
                }
                ClockFace if w.at_face_y(-0x4000) => {
                    sound::play(se::FACE_BACK);
                    self.next = Top;
                }
                _ => {}
            }
        }
        if p.right {
            match self.state {
                Top if w.at_front() => {
                    sound::play(se::FACE_SELECT);
                    self.next = ClockFace;
                }
                OptionFace if w.at_face_y(0x4000) => {
                    sound::play(se::FACE_BACK);
                    self.next = Top;
                }
                _ => {}
            }
        }
        if p.a {
            let at = match self.state {
                CardFace => w.at_face_x(-0x4000),
                GameFace => w.at_face_x(0x4000),
                ClockFace => w.at_face_y(-0x4000),
                OptionFace => w.at_face_y(0x4000),
                _ => false,
            };
            // GameCoob: what a side opens depends on the cube.
            let target = self.level.target(self.state).filter(|_| at);
            if target.is_some() {
                sound::play(se::ENTER);
            }
            match target {
                Some(Target::Screen(st)) => self.next = st,
                // turned to on the main cube: the roll already did it
                Some(Target::Cube(_)) => {}
                Some(Target::Page(pg)) => {
                    self.page = pg;
                    if pg == subcube::Page::Firmware {
                        self.fwsetup.info = self.info.system.clone();
                        self.fwsetup.enter();
                    }
                    if pg == subcube::Page::Controls {
                        self.controls.enter();
                    }
                    if pg == subcube::Page::BootNow {
                        self.boot.enter();
                    }
                    if pg == subcube::Page::Apps {
                        self.apps.enter(&mut *self.vols);
                    }
                    if pg == subcube::Page::Drives {
                        self.drives.enter(&mut *self.vols);
                    }
                    self.next = St::Page;
                }
                None => {}
            }
        }
        if p.b {
            let back = match self.state {
                CardFace => w.at_face_x(-0x4000),
                GameFace => w.at_face_x(0x4000),
                ClockFace => w.at_face_y(-0x4000),
                OptionFace => w.at_face_y(0x4000),
                _ => false,
            };
            if back {
                sound::play(se::FACE_BACK);
                self.next = Top;
            }
        }
    }

    /// GameCoob: switch minimal mode. Turning it on from a sub-menu puts
    /// the main menu back (behind the dialog), on its front.
    fn set_minimal(&mut self, on: bool) {
        set_minimal(on);
        if on && self.level != Level::Main {
            self.level = Level::Main;
            self.w.rot_x = 0;
            self.w.rot_y = 0;
            self.state = St::Top;
            self.next = St::Top;
        }
    }

    /// GameCoob: the cube has turned all the way to a main-menu side that
    /// is a sub-menu: that side is the sub-menu's front now. The glass
    /// cube looks the same from every side, so the turn is undone and the
    /// level swapped without a visible jump.
    fn roll_in(&mut self) {
        let Some(Target::Cube(l)) = self.level.target(self.state) else { return };
        self.level = l;
        self.w.rot_x = 0;
        self.w.rot_y = 0;
        self.state = St::Top;
        self.next = St::Top;
    }

    /// GameCoob: back from a sub-menu's front: the main menu's side it
    /// rolled in from is put in front again, and the cube turns back to
    /// the main front.
    fn roll_back(&mut self) {
        let face = self.level.home_face();
        let (rx, ry) = face_rot(face);
        self.level = Level::Main;
        self.w.rot_x = rx;
        self.w.rot_y = ry;
        self.state = face;
        self.next = St::Top;
    }

    /// Menu_CalcCubeMtx (0x81311D50): rotation, idle wobble, then the zoom
    /// push. The big cube's model matrix (scale 1.1) is set where it is
    /// drawn.
    fn calc_cube_mtx(&mut self) {
        let w = &self.w;
        let rot = mtx::rot_trans(w.rot_x as i32, w.rot_y as i32, 0, [0.0; 3]);
        let mut m = psmtx::concat(&rot, &psmtx::IDENTITY);
        m = psmtx::concat(&w.wobble_mtx(w.wobble_frame), &m);
        self.cube = m;
        // Zooming into a submenu pushes the cube back by
        // zoomDepth * (1 - cos(zoom)).
        if w.zoom != 0 {
            let z = w.zoom_depth * (1.0 - cos_s(w.zoom as i32));
            let m = mtx::rot_trans(0, 0, to_s16(w.zoom as f32 * w.zoom_spin) as i32, [0.0, 0.0, z]);
            self.cube = psmtx::concat(&m, &self.cube);
        }
    }

    /// Menu_UpdateDiscFaders (0x81312044): banner, "no disc" or "unknown
    /// disc" on the Game Play face.
    fn update_disc_faders(&mut self) {
        if self.drive.banner().is_some() {
            self.disc_banner.step_if(true);
            self.disc_none.step_if(false);
            self.disc_unknown.step_if(false);
            return;
        }
        self.disc_banner.step_if(false);
        if self.drive.state() == DiscState::NoDisc {
            self.disc_none.step_if(true);
            self.disc_unknown.step_if(false);
            return;
        }
        self.disc_none.step_if(false);
        self.disc_unknown.step_if(true);
    }

    /// Menu_UpdateRotation (0x813120F0): turn the cube towards the face of
    /// `gMenuNextState`.
    fn update_rotation(&mut self) {
        let w = &mut self.w;
        let step = w.rot_step;
        match self.next {
            St::CardFace | St::Card => {
                w.rot_x = w.rot_x.wrapping_sub(step);
                toward_zero(&mut w.rot_y, step);
                if w.rot_x < -0x4000 {
                    w.rot_x = -0x4000;
                }
            }
            St::GameFace | St::Game => {
                w.rot_x = w.rot_x.wrapping_add(step);
                toward_zero(&mut w.rot_y, step);
                if w.rot_x > 0x4000 {
                    w.rot_x = 0x4000;
                }
            }
            St::ClockFace | St::Clock => {
                toward_zero(&mut w.rot_x, step);
                w.rot_y = w.rot_y.wrapping_sub(step);
                if w.rot_y < -0x4000 {
                    w.rot_y = -0x4000;
                }
            }
            St::OptionFace | St::Option => {
                toward_zero(&mut w.rot_x, step);
                w.rot_y = w.rot_y.wrapping_add(step);
                if w.rot_y > 0x4000 {
                    w.rot_y = 0x4000;
                }
            }
            St::Top => {
                toward_zero(&mut w.rot_x, step);
                toward_zero(&mut w.rot_y, step);
            }
            // GameCoob: a page holds the face it left from.
            St::Page => {}
        }
    }

    /// Menu_UpdateIcons (0x813123B0): face, enter or hide for each
    /// submenu's icon cube, then their matrices. It runs before
    /// Menu_AnimCube, so the icons sit in last frame's cube matrix.
    fn update_icons(&mut self, d: &icons::IconData, view: &Mtx) {
        let level = self.level;
        let phase = |face: St, sub: St| match self.state {
            // GameCoob: a sub-cube shows only the icon of the screen it
            // kept from the main cube.
            _ if !level.shows_icon(face) => icons::Phase::Hide,
            st if st == face => icons::Phase::Face,
            st if st == sub => icons::Phase::Enter,
            _ => icons::Phase::Hide,
        };
        let p = phase(St::CardFace, St::Card);
        self.card_icon.update(p);
        let p = phase(St::GameFace, St::Game);
        self.game_icon.update(p);
        let p = phase(St::OptionFace, St::Option);
        self.option_icon.update(p, d);
        let p = phase(St::ClockFace, St::Clock);
        self.clock_icon.update(p, &self.info.time);
        // GameCoob: the new sides' icons, shown on their own cube only.
        let (level, state, page) = (self.level, self.state, self.page);
        for (l, face, icon) in self.sub_icons.iter_mut() {
            let p = if *l != level {
                icons::Phase::Hide
            } else if state == *face {
                icons::Phase::Face
            } else if state == St::Page && page.face() == *face {
                icons::Phase::Enter
            } else {
                icons::Phase::Hide
            };
            icon.update(p);
            icon.calc_mtx(d, &self.cube, view);
        }
        self.card_icon.calc_mtx(d, &self.cube, view);
        self.game_icon.calc_mtx(d, &self.cube, view);
        self.option_icon.calc_mtx(d, &self.cube, view);
        self.clock_icon.calc_mtx(d, &self.cube, view);
    }

    /// Menu_UpdateSlotGlow (0x8131247C): a slot's picture on the card face
    /// glows while a card is ready.
    fn update_slot_glow(&mut self) {
        for i in 0..2 {
            let d = if self.cards.state(i) == SlotState::Ready {
                let user = self.cards.total_blocks(i).max(1) as i32;
                self.slot_fill[i] = 0xFF - self.cards.free_blocks(i) as i32 * 0xFF / user;
                4
            } else {
                -4
            };
            self.slot_glow[i] += d;
            if self.slot_glow[i] > 0xFF {
                self.slot_glow[i] = 0xFF;
            }
            if self.slot_glow[i] < 60 {
                self.slot_glow[i] = 60;
            }
        }
    }

    /// Menu_UpdateGuide (0x81312580): which labels and glyph groups show.
    /// Faders a state doesn't mention keep their direction (`None`).
    fn update_guide(&mut self) {
        // Text faders: 0 Menu Selection, 1 Cancel, 2 Confirm, 3 Select,
        // 4 Change, 5 Cancel, 6 Finish, 7 Confirm.
        let (o, i) = (Some(false), Some(true));
        // GameCoob: a main-menu side that is a sub-menu is only rolled
        // through; the guide stays as on a front.
        let rolling = self.level == Level::Main && matches!(self.level.target(self.state), Some(Target::Cube(_)));
        let text: [Option<bool>; 8] = match self.state {
            St::Top => [i, o, o, o, o, o, o, o],
            _ if rolling => [i, o, o, o, o, o, o, o],
            St::GameFace | St::CardFace | St::OptionFace | St::ClockFace => [o, i, i, o, o, o, o, o],
            // While the boot list is up (GameCoob's addition) it reads
            // like a list: Select, Cancel, Confirm.
            St::Game if self.game.starting() => [o, o, o, i, o, i, o, i],
            St::Game => [o, o, o, o, o, Some(!self.game.fatal()), o, o],
            St::Option | St::Clock => {
                // Option_IsTop, Clock_IsTop.
                let top = if self.state == St::Option { self.options.is_top() } else { self.calendar.is_top() };
                [o, o, o, Some(top), Some(!top), Some(!top), Some(top), i]
            }
            St::Card => {
                let browsing = self.card.browsing();
                [o, o, o, i, None, Some(!browsing), Some(browsing), i]
            }
            // Card Files draws its own help line.
            St::Page if self.page == Page::Files => [o; 8],
            St::Page if matches!(self.page, Page::BootNow | Page::Firmware | Page::Controls) => [o, o, o, i, o, i, o, i],
            St::Page => [o, o, o, o, o, i, o, o],
        };
        // Glyph groups: 0..2 inside submenus, 3 the stick on the front
        // face, 4..5 B and A on a selected face.
        let icons: [bool; 6] = match self.state {
            St::Top => [false, false, false, true, false, false],
            _ if rolling => [false, false, false, true, false, false],
            St::Game if self.game.starting() => [true, true, true, false, false, false],
            St::Game => [false, !self.game.fatal(), false, false, false, false],
            St::GameFace | St::CardFace | St::OptionFace | St::ClockFace => [false, false, false, false, true, true],
            St::Card | St::Option | St::Clock => [true, true, true, false, false, false],
            St::Page if self.page == Page::Files => [false; 6],
            St::Page if matches!(self.page, Page::BootNow | Page::Firmware | Page::Controls) => [true, true, true, false, false, false],
            St::Page => [false, true, false, false, false, false],
        };
        for (f, on) in self.guide_text.iter_mut().zip(text) {
            if let Some(on) = on {
                f.step_if(on);
            }
        }
        for (f, on) in self.guide_icon.iter_mut().zip(icons) {
            f.step_if(on);
        }
        for i in 0..LANGS {
            self.lang_guide[i].step_if(i == self.guide_lang);
        }
    }

    /// Menu_UpdateSubFaders (0x81312A94).
    fn update_sub_faders(&mut self) {
        for i in 0..3 {
            self.sub[SUB_CARD][i].step_if(self.state == St::Card);
            self.sub[SUB_GAME][i].step_if(self.state == St::Game);
            self.sub[SUB_OPTION][i].step_if(self.state == St::Option);
            self.sub[SUB_CLOCK][i].step_if(self.state == St::Clock);
        }
        // A page waits for its icon to collapse, as BS2's submenus do.
        let face = self.page.face();
        let settled = self.sub_icons.iter().any(|(l, f, i)| *l == self.level && *f == face && i.settled());
        for f in self.page_fade.iter_mut() {
            f.step_if(self.state == St::Page && settled);
        }
    }

    /// Menu_UpdateCube (0x81312B9C): zoom back out of a submenu, then the
    /// face input.
    fn update_cube(&mut self, p: &Pad) {
        let step = self.w.zoom_out_step;
        if self.w.zoom > step {
            self.w.zoom -= step;
        }
        if self.w.zoom <= step {
            self.w.zoom = 0;
        }
        self.handle_input(p);
    }

    /// Menu_ZoomIn.
    fn zoom_in(&mut self) {
        let step = self.w.zoom_in_step;
        if self.w.zoom < 0x7FFF - step {
            self.w.zoom += step;
        }
        if self.w.zoom >= 0x7FFF - step {
            self.w.zoom = 0x7FFF;
        }
    }

    /// Menu_AnimCube: the wobble clock and the cube matrix (the big
    /// cube's joints are calculated where it is drawn).
    fn anim_cube(&mut self) {
        self.w.wobble_frame = self.w.wobble_frame.wrapping_add(7);
        self.calc_cube_mtx();
    }

    /// One menu frame: Menu_Update (Scene state 5), plus GameCoob's own
    /// keys and dialog first. `view` is the camera's (`Camera_GetView`).
    /// Returns an action for the firmware.
    pub fn update(&mut self, ma: &MenuAssets, view: &Mtx, pad: &Pad) -> core::option::Option<Action> {
        // GameCoob: the fake drive's tray, the fake card slots and the
        // system dialog, which takes the input while it is up. The card
        // and drive backends stand in for the card thread and the DVD
        // state machine, which run beside Menu_Update on the console.
        self.frame += 1;
        // GameCoob: Auto boot counts down until any button; that press
        // only stops it.
        if let Some((num, _, left)) = &mut self.auto_boot {
            let any = pad.a || pad.b || pad.start || pad.up || pad.down || pad.left || pad.right;
            if any || pad.system || pad.eject || pad.slot != [false; 2] || pad.key.is_some() || pad.pad_press != 0 || pad.gc_press != 0 {
                self.auto_boot = None;
                sound::play(se::CANCEL);
                return None;
            }
            if *left == 0 {
                let num = *num;
                self.auto_boot = None;
                return Some(Action::Boot(num));
            }
            *left -= 1;
        }
        if pad.eject {
            self.drive.toggle_tray();
        }
        for k in 0..2 {
            if pad.slot[k] {
                self.cards.cycle(k);
            }
        }
        if pad.system {
            self.sys.toggle();
        }
        let none = Pad::default();
        let sys_action = if self.sys.visible() { self.sys.update(pad, minimal()) } else { None };
        match sys_action {
            Some(Action::SetMinimal(on)) => self.set_minimal(on),
            // Shown from the next intro (the reset switch or the next boot).
            Some(Action::SetCoobLogo(on)) => crate::bs2::wordmark::set_coob(on),
            // Used from the next boot.
            Some(Action::SetIntroDelay(s)) => crate::bs2::intro_delay::set_setting(s),
            // Played from the next intro.
            Some(Action::SetJingle(j)) => crate::bs2::cube::Jingle::set_setting(crate::bs2::cube::Jingle::from_u8(j)),
            _ => {}
        }
        let busy = self.sys.visible() || self.explorer.visible();
        let ep = if self.sys.visible() { &none } else { pad };
        self.explorer.drive_image = self.drive.image().map(String::from);
        self.explorer.update(ep, &mut *self.vols, &mut self.cards);
        if let Some(img) = self.explorer.insert.take() {
            if !self.drive.insert_image(img) {
                self.explorer.note(String::from("This disc drive takes no disc images."));
            }
        }
        let p = if busy { &none } else { pad };
        self.drive.update();
        self.cards.update();
        self.save_cards();
        self.remember_slots();

        // The SRAM-lost flag and the fatal disc error (SCENE_FATAL_ERROR,
        // sErrorMsg) don't happen with the dummy backends. disp->menuFlag
        // is cleared by the scene (Intro::update).
        self.update_rotation();
        // GameCoob: a main-menu side that is a sub-menu becomes that
        // sub-menu's front once the cube has turned all the way to it.
        if self.level == Level::Main
            && self.state != St::Top
            && self.next == self.state
            && (self.w.rot_x, self.w.rot_y) == face_rot(self.state)
            && matches!(self.level.target(self.state), Some(Target::Cube(_)))
        {
            self.roll_in();
        }
        self.update_icons(&ma.icons, view);
        self.update_slot_glow();
        self.update_guide();
        self.update_sub_faders();

        // One-shot actions on state changes.
        if self.state == St::CardFace && self.next == St::Card {
            // Card_Enter, CardUi_Reset, CardIcon_ResetFiles.
            self.card.enter();
        }
        if self.state == St::GameFace && self.next == St::Game {
            self.game.enter();
            // Game_Enter
            let env = self.fx_env();
            self.fx.game_update(&ma.fx, env, self.game.starting(), game::Game::fx_message(&*self.drive) as i16);
        }
        if self.state == St::Game && self.next == St::GameFace {
            self.disc_banner.reset();
            self.disc_none.reset();
            self.disc_unknown.reset();
        }
        // GameCoob: Options opens on its top row; a note belongs to the
        // submenu it was shown in.
        if self.state == St::OptionFace && self.next == St::Option {
            self.options.enter();
        }
        if self.state != self.next {
            self.message = None;
        }

        self.state = self.next;

        let mut action = None;
        if self.state.on_cube() {
            self.update_cube(p);
            self.anim_cube();
            self.update_disc_faders();
            self.fx.clear();
        } else {
            // Inside a submenu the cube zooms away and the submenu decides
            // the next state.
            self.zoom_in();
            self.anim_cube();
            let (next, act) = self.update_sub(p);
            self.next = next;
            action = act;
        }

        // GameCoob: the highlight pulse 50..120 at 2 per frame.
        self.highlight += if self.highlight_up { 2 } else { -2 };
        if self.highlight >= 120 {
            self.highlight_up = false;
        } else if self.highlight <= 50 {
            self.highlight_up = true;
        }
        sys_action.or(action)
    }

    /// The submenus' input; returns the next menu state and any action.
    fn update_sub(&mut self, p: &Pad) -> (St, core::option::Option<Action>) {
        if self.state == St::Game {
            let c = game::Ctx { icon_settled: self.game_icon.settled(), fx_ready: self.fx.is_ready(0), zoomed_in: self.w.zoomed_in() };
            return self.game.update(p, &c, &*self.drive, &self.info);
        }
        if self.state == St::Card {
            let fade_done = self.sub[SUB_CARD].iter().all(|f| f.alpha() > 172);
            let next = self.card.update(p, &mut *self.cards, &self.w, self.card_icon.settled(), self.w.zoomed_in(), fade_done);
            return (next, None);
        }
        if self.state == St::Option {
            let mut note = None;
            let mut c = options::Ctx {
                fx_ready: self.fx.is_ready(0),
                zoomed_in: self.w.zoomed_in(),
                lang: &mut self.lang,
                guide_lang: &mut self.guide_lang,
                timeout: &mut self.info.timeout,
                note: &mut note,
            };
            let r = self.options.update(p, &mut c);
            if let Some(n) = note {
                self.notify(n);
            }
            return r;
        }
        if self.state == St::Clock {
            let mut note = None;
            let mut c = calendar::Ctx {
                fx_ready: self.fx.is_ready(0),
                zoomed_in: self.w.zoomed_in(),
                now: &mut self.info.time,
                note: &mut note,
            };
            let r = self.calendar.update(p, &mut c);
            if let Some(n) = note {
                self.notify(n);
            }
            return r;
        }
        if self.state == St::Page {
            if !self.w.zoomed_in() {
                return (St::Page, None);
            }
            // Files is the Card Files explorer: it opens once the cube
            // has zoomed in, and closing it (B at its drive list) goes
            // back to the side.
            if self.page == Page::Files {
                if !self.explorer.open {
                    if self.files_open {
                        self.files_open = false;
                        return (self.page.face(), None);
                    }
                    self.explorer.show(&mut *self.vols, &mut self.cards);
                    self.files_open = true;
                }
                return (St::Page, None);
            }
            // Firmware is the firmware's own setup options: its lists
            // take B themselves until the top one.
            if self.page == Page::Firmware {
                let o = self.fwsetup.update(p, &mut *self.fw, &mut *self.vols, self.info.time);
                if o.system {
                    self.sys.toggle();
                }
                if let Some(n) = o.note {
                    self.notify(n);
                }
                if o.leave {
                    return (self.page.face(), None);
                }
                return (St::Page, None);
            }
            if self.page == Page::Controls {
                let mut note = None;
                let r = self.controls.update(p, &mut self.info.controls, &mut note);
                if let Some(n) = note {
                    self.notify(n);
                }
                return match r {
                    controls::Upd::Stay => (St::Page, None),
                    controls::Upd::Back => (self.page.face(), None),
                    controls::Upd::Changed => (St::Page, Some(Action::SetControls)),
                };
            }
            if self.page == Page::BootNow {
                let mut note = None;
                let r = self.boot.update(p, &mut self.info.boot, self.info.boot_current, self.info.auto_boot, &mut note);
                if let Some(n) = note {
                    self.notify(n);
                }
                return match r {
                    boot::Upd::Stay => (St::Page, None),
                    boot::Upd::Back => (self.page.face(), None),
                    boot::Upd::Boot(num) => (St::Page, Some(Action::Boot(num))),
                    boot::Upd::Order => (St::Page, Some(Action::SetBootOrder)),
                    boot::Upd::AutoBoot(s) => {
                        self.info.auto_boot = s;
                        (St::Page, Some(Action::SetAutoBoot(s)))
                    }
                    boot::Upd::Active(num, on) => {
                        if let Some(r) = self.info.boot.iter_mut().find(|r| r.num == num) {
                            r.active = on;
                        }
                        (St::Page, Some(Action::SetBootActive(num, on)))
                    }
                };
            }
            if self.page == Page::Drives {
                return if self.drives.update(p) { (self.page.face(), None) } else { (St::Page, None) };
            }
            if self.page == Page::Apps {
                return match self.apps.update(p) {
                    apps::Upd::Stay => (St::Page, None),
                    apps::Upd::Back => (self.page.face(), None),
                    apps::Upd::Start(i) => (St::Page, Some(Action::StartApp(i as u16))),
                };
            }
            if p.b {
                return (self.page.face(), None);
            }
            return (St::Page, None);
        }
        (self.state, None)
    }

    // -----------------------------------------------------------------
    // Drawing
    // -----------------------------------------------------------------

    /// Scene_Draw2DSpinOut's face: the front layout on the spinning cube.
    pub fn draw_spin_out_face<'a>(gx: &mut Gx<'a>, ma: &'a MenuAssets, view: &View, cube: &Mtx, alpha: u8) {
        let mut ui = Ui { gx, view, mv: psmtx::IDENTITY };
        draw_front(&mut ui, ma, 0, view, cube, alpha);
    }

    /// Scene_Draw2DMenu (0x8130E5C0) + Menu_Draw2D.
    pub fn draw<'a>(&'a self, gx: &mut Gx<'a>, a: &'a Assets, ma: &'a MenuAssets, view: &View) {
        // The glass cube fades out to bgMinAlpha as it zooms away.
        let w = &self.w;
        let bg = (w.bg_min_alpha as i32 + (255 - w.bg_min_alpha as i32) * (0x7FFF - w.zoom as i32) / 0x7FFF) as u8;
        // Menu_CalcCubeMtx's model and view, then Menu_AnimCube's joints.
        let mut cube = Instance::new(&a.big_cube.model);
        gmr::set_model_mtx(&mut cube, &self.cube, [1.1; 3]);
        gmr::set_view_mtx(&mut cube, &view.view);
        gmr::calc_joints(&a.big_cube.model, &mut cube);
        cube.alpha = bg;
        // The glass cube's back faces, the icon cubes inside it, then its
        // front faces, each glass pass between Scene_SetAmbDark and
        // Scene_SetAmbFull.
        let glass = |gx: &mut Gx<'a>, cube: &mut Instance, packet: u16| {
            if cube.alpha > 0 {
                gx.set_chan_amb_color(GX_COLOR0A0, [0x28, 0x28, 0x28, 0xFF]);
                gmr::draw_packet(gx, &a.big_cube, cube, packet);
                gx.set_chan_amb_color(GX_COLOR0A0, [0xFF; 4]);
            }
        };
        glass(gx, &mut cube, BIG_CUBE_BACK);
        self.card_icon.draw(gx, &ma.icons);
        self.game_icon.draw(gx, &ma.icons);
        self.option_icon.draw(gx, &ma.icons);
        self.clock_icon.draw(gx, &ma.icons);
        for (_, _, icon) in &self.sub_icons {
            icon.draw(gx, &ma.icons);
        }
        glass(gx, &mut cube, BIG_CUBE_FRONT);
        let mut ui = Ui { gx, view, mv: psmtx::IDENTITY };
        self.draw_faces(&mut ui, ma, view, bg);
        let mut v2 = View::intro(0.0, false);
        v2.vp = view.vp;
        let mut ui = Ui { gx: ui.gx, view: &v2, mv: screen_2d() };
        self.draw_submenus(&mut ui, ma);
        self.draw_page(&mut ui, ma);
        self.draw_guide(&mut ui, ma, 255);
        if let Some((_, desc, left)) = &self.auto_boot {
            let secs = left.div_ceil(LOGIC_FPS).max(1);
            // between the cube and the button guide
            let s = cp1252(&format!("Starting {desc} in {secs}. Any button stays here."));
            let s = fit(&ma.font, &s, 520.0, 16.0);
            ui.label(&ma.font, 294.0, 360.0, 16.0, &s, SHADOW, 0);
            ui.label(&ma.font, 292.0, 358.0, 16.0, &s, [1.0, 0.93, 0.6, 1.0], 0);
        }
        let pulse = (self.highlight - 50) as f32 / 70.0;
        self.explorer.draw(&mut ui, ma, pulse);
        self.sys.draw(&mut ui, ma, self.lang, pulse);
    }

    /// Write changed card images back to their files; the first write of
    /// a file this boot keeps the old one as `<name>.bak`.
    fn save_cards(&mut self) {
        for slot in 0..2 {
            let Some((h, bytes)) = self.cards.take_changed(slot) else { continue };
            let (id, path) = volumes::split_handle(&h);
            if !self.backed_up.contains(&h) {
                if let Ok(old) = self.vols.read(id, path) {
                    if let Err(e) = self.vols.write(id, &alloc::format!("{path}.bak"), &old) {
                        self.explorer_note(alloc::format!("Card not saved: no backup ({e})"));
                        continue;
                    }
                }
                self.backed_up.push(h.clone());
            }
            if let Err(e) = self.vols.write(id, path, &bytes) {
                self.explorer_note(alloc::format!("Card not saved ({e})"));
            }
        }
    }

    /// Keep which image sits in each slot, so the next boot puts it back.
    fn remember_slots(&mut self) {
        let Some(ic) = self.cards.images() else { return };
        let now = [0, 1].map(|s| ic.name(s).map(String::from));
        for (s, now) in now.into_iter().enumerate() {
            if now != self.slot_seen[s] {
                if let Err(e) = self.vols.set_slot_memory(s, now.as_deref().unwrap_or("")) {
                    self.explorer_note(alloc::format!("Slot {} not remembered ({e})", ["A", "B"][s]));
                }
                self.slot_seen[s] = now;
            }
        }
    }

    fn explorer_note(&mut self, s: String) {
        self.explorer.note(s);
    }

    fn face_mtx(&self, view: &View, rot: (i32, i32), t: [f32; 3]) -> Mtx {
        face_mtx(view, &self.cube, rot, t)
    }

    /// Menu_DrawFaces.
    fn draw_faces<'a>(&'a self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, view: &View, alpha: u8) {
        let clampf = |r: i16| (r as i32).abs().min(FACE_FADE);
        let (ax, ay) = (clampf(self.w.rot_x), clampf(self.w.rot_y));
        let front = if ax != ay { Some(ax.max(ay)) } else if ax == 0 { Some(0) } else { None };
        if let Some(m) = front {
            // Menu_DrawTopFace ignores the menu alpha.
            let fa = (255 - m * 255 / FACE_FADE) as u8;
            if self.level == Level::Main {
                draw_front(ui, ma, self.lang, view, &self.cube, fa);
            } else {
                let mv = self.face_mtx(view, (0, 0), [-FACE_HALF, FACE_HALF, FACE_HALF]);
                subcube::draw_front(ui, ma, self.level, &mv, fa);
            }
        }
        let face_a = |r: i16| ((alpha as i32) * (255 - (0x4000 - (r as i32).abs()) * 255 / FACE_FADE) / 255).clamp(0, 255) as f32 / 255.0;
        let l = self.lang;
        let bank = &ma.bank[..];
        // GameCoob: a sub-menu's new sides, and on the main menu the sides
        // that are sub-menus, drawn as that sub-menu's front (what the
        // cube shows once it has rolled there).
        let plain = |ui: &mut Ui<'a, '_>, face: St, a: f32| -> bool {
            if self.level == Level::Main {
                if let Some(Target::Cube(sub)) = self.level.target(face) {
                    let mv = ui.mv;
                    subcube::draw_front(ui, ma, sub, &mv, (a * 255.0) as u8);
                    return true;
                }
            }
            match self.level.plain_face(face) {
                Some((t, lines)) => {
                    subcube::draw_plain_face(ui, ma, l, t, lines, a);
                    true
                }
                None => false,
            }
        };
        // Bottom: Memory Card.
        if self.w.rot_x <= -FACE_SHOW {
            let a = face_a(self.w.rot_x);
            ui.mv = self.face_mtx(view, (0x4000, 0), [-FACE_HALF, -FACE_HALF, FACE_HALF]);
            if plain(ui, St::CardFace, a) {
                return;
            }
            let g = &ma.card_face[l];
            let c = with_a(WHITE, a * a);
            for f in g.frame(tag(b"fram")) {
                ui.frame(f, bank, c);
            }
            if self.level == Level::Main && !minimal() {
                // GameCoob: the main cube's side is the Memory cube now.
                if let Some(t) = g.pic(tag(b"titl")).next() {
                    subcube::word_label(ui, ma, t.x, t.y, t.w / 200.0, MEMORY_LABEL, c);
                }
            } else {
                pics(ui, g, b"titl", bank, c);
            }
            for slot in 0..2u8 {
                self.draw_slot(ui, g, bank, slot, a);
            }
        }
        // Top: Game Play.
        if self.w.rot_x >= FACE_SHOW {
            let a = face_a(self.w.rot_x);
            ui.mv = self.face_mtx(view, (-0x4000, 0), [-FACE_HALF, FACE_HALF, -FACE_HALF]);
            if !plain(ui, St::GameFace, a) {
                self.draw_game_face(ui, ma, a);
            }
        }
        // Right: Calendar.
        if self.w.rot_y <= -FACE_SHOW {
            let a = face_a(self.w.rot_y);
            ui.mv = self.face_mtx(view, (0, 0x4000), [FACE_HALF, FACE_HALF, FACE_HALF]);
            if !plain(ui, St::ClockFace, a) {
                self.draw_clock_face(ui, ma, a);
            }
        }
        // Left: Options.
        if self.w.rot_y >= FACE_SHOW {
            let a = face_a(self.w.rot_y);
            ui.mv = self.face_mtx(view, (0, -0x4000), [-FACE_HALF, FACE_HALF, -FACE_HALF]);
            if !plain(ui, St::OptionFace, a) {
                self.draw_option_face(ui, ma, a);
            }
        }
    }

    /// Menu_DrawSlot: label, glowing frame and a bottom-anchored fill bar.
    fn draw_slot<'a>(&'a self, ui: &mut Ui<'a, '_>, g: &Layout, bank: &'a [FastTex], slot: u8, a: f32) {
        pics(ui, g, &[b't', b'e', b'x', b'a' + slot], bank, with_a(WHITE, a));
        let glow = self.slot_glow[slot as usize] as i32;
        let c = with_a(WHITE, a * glow as f32 / 255.0);
        for f in g.frame(tag(&[b'm', b'c', b'a' + slot, b'1'])) {
            ui.frame(f, bank, c);
        }
        let fill = self.slot_fill[slot as usize] * (glow - 60) / 195;
        if fill <= 0 {
            return;
        }
        for f in g.frame(tag(&[b'm', b'c', b'a' + slot, b'2'])) {
            let h = fill as f32 * f.inner_h / 255.0;
            let (x, y) = (f.x - f.inner_w / 2.0, f.y - f.inner_h / 2.0 + f.inner_h - h);
            ui.frame_rect(f, bank, c, x, y, f.inner_w, h);
        }
    }

    /// Menu_DrawGameFace + Menu_DrawBannerInfo.
    fn draw_game_face<'a>(&'a self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, a: f32) {
        let g = &ma.game_face[self.lang];
        let bank = &ma.bank[..];
        let white = with_a(WHITE, a * a);
        let shadow = with_a(SHADOW, a);
        for f in g.frame(tag(b"fram")) {
            ui.frame(f, bank, white);
        }
        pics(ui, g, b"titl", bank, white);
        for (fd, z, w) in [(&self.disc_none, b"zodi", b"nodi"), (&self.disc_unknown, b"zust", b"qust")] {
            let k = fd.alpha() as f32 / 255.0;
            if k > 0.0 {
                pics(ui, g, z, bank, with_a(shadow, k));
                pics(ui, g, w, bank, with_a(white, k));
            }
        }
        let ba = self.disc_banner.alpha() as f32 / 255.0 * a;
        let Some(b) = self.drive.banner() else { return };
        if ba <= 0.0 {
            return;
        }
        for p in g.pic(tag(b"bana")) {
            ui.pic_tex(p, &b.image, with_a(WHITE, ba));
        }
        let name = fit(&ma.font, &cp1252(&b.short_name), 192.0, 18.0);
        let maker = fit(&ma.font, &cp1252(&b.short_maker), 192.0, 18.0);
        for (t, s, c) in [(b"zame", &name, SHADOW), (b"game", &name, WHITE), (b"zakr", &maker, SHADOW), (b"makr", &maker, WHITE)] {
            if let Some(p) = g.text(tag(t)) {
                ui.text(&ma.font, p, s, with_a(c, ba), 0.0, 0.0);
            }
        }
    }

    fn draw_clock_face<'a>(&'a self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, a: f32) {
        let g = &ma.clock_face[self.lang];
        let bank = &ma.bank[..];
        let white = with_a(WHITE, a * a);
        let shadow = with_a(SHADOW, a);
        for f in g.frame(tag(b"fram")) {
            ui.frame(f, bank, white);
        }
        let [y, mo, d, h, mi, sec] = self.info.time;
        let wd = weekday(y, mo, d);
        let dg = |n: i32| &ma.digits[(n.rem_euclid(10)) as usize];
        for pass in 0..2 {
            let c = if pass == 0 { shadow } else { white };
            let z = |t: &[u8; 4]| -> [u8; 4] { if pass == 0 { [b'z', t[1], t[2], t[3]] } else { *t } };
            for t in [b"colo", b"slas", b"pare", b"titl"] {
                pics(ui, g, &z(t), bank, c);
            }
            let digits: [(&[u8; 4], i32); 14] = [
                (b"cal1", 2),
                (b"cal2", y / 100),
                (b"cal3", y / 10),
                (b"cal4", y),
                (b"cal5", mo / 10),
                (b"cal6", mo),
                (b"cal7", d / 10),
                (b"cal8", d),
                (b"tim1", h / 10),
                (b"tim2", h),
                (b"tim3", mi / 10),
                (b"tim4", mi),
                (b"tim5", sec / 10),
                (b"tim6", sec),
            ];
            for (t, n) in digits {
                for p in g.pic(tag(&z(t))) {
                    ui.pic_tex(p, dg(n), c);
                }
            }
            for p in g.pic(tag(&z(b"week"))) {
                ui.pic_tex(p, &ma.weekday[self.lang][wd], c);
            }
        }
    }

    fn draw_option_face<'a>(&'a self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, a: f32) {
        let g = &ma.option_face[self.lang];
        let bank = &ma.bank[..];
        let white = with_a(WHITE, a);
        let shadow = with_a(SHADOW, a);
        for f in g.frame(tag(b"fram")) {
            ui.frame(f, bank, white);
        }
        pics(ui, g, b"zitl", bank, shadow);
        pics(ui, g, b"titl", bank, white);
        // Rows 1 and 2 hold our settings instead of sound and screen
        // position: label left, value right, in the ROM font.
        let rows = [
            (b"txt1", b"sond", cp1252("Timeout"), cp1252(&format!("{} s", self.info.timeout))),
            (b"txt2", b"num1", cp1252("Boot entries"), cp1252(&format!("{}", self.info.entries.len()))),
        ];
        for (lt, vt, label, value) in rows.iter() {
            if let (Some(lp), Some(vp)) = (g.pic(tag(lt)).next(), g.pic(tag(vt)).next()) {
                for (c, d) in [(shadow, 2.0), (white, 0.0)] {
                    ui.label(&ma.font, lp.x - lp.w / 2.0 + d, lp.y - 9.0 + d, 18.0, label, c, 2);
                    let vx = if *vt == b"num1" { vp.x + 8.0 } else { vp.x };
                    ui.label(&ma.font, vx + d, vp.y - 11.0 + d, 22.0, value, c, 0);
                }
            }
        }
        for t in [b"zxt3", b"zang"] {
            pics(ui, g, t, bank, shadow);
        }
        for t in [b"txt3", b"lang"] {
            pics(ui, g, t, bank, white);
        }
    }

    /// Menu_DrawSubmenus: each is drawn while its first fader is above 0.
    fn draw_submenus<'a>(&'a self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets) {
        for k in [SUB_CARD, SUB_GAME, SUB_OPTION, SUB_CLOCK] {
            let f = &self.sub[k];
            let al = [f[0].alpha(), f[1].alpha(), f[2].alpha()].map(|v| v as f32 / 255.0);
            if al[0] <= 0.0 {
                continue;
            }
            let fx_alpha = f[0].alpha() as u8;
            match k {
                SUB_GAME => self.game.draw_back(ui, ma, &self.w, &*self.drive, [0, 1, 2].map(|i| f[i].alpha())),
                SUB_CARD => self.card.draw(ui, ma, &self.w, &*self.cards, self.lang, al),
                SUB_OPTION => {
                    draw_backdrop(ui, ma, &self.w, al[1]);
                    self.options.draw_text(ui, ma, f[2].alpha());
                }
                _ => {
                    draw_backdrop(ui, ma, &self.w, al[1]);
                    self.calendar.draw_text(ui, ma, self.lang, f[2].alpha());
                }
            }
            let settled = match k {
                SUB_GAME => self.game_icon.settled(),
                SUB_OPTION => self.option_icon.settled(),
                SUB_CLOCK => self.clock_icon.settled(),
                _ => false,
            };
            if settled {
                self.fx.draw(ui.gx, &ma.fx, ui.view, fx_alpha);
            }
            if k == SUB_GAME {
                self.game.draw_text(ui, ma, &self.info, self.lang, f[2].alpha());
            }
            self.draw_message(ui, ma, al[2]);
        }
    }

    /// GameCoob: a sub-cube page over the backdrop.
    fn draw_page<'a>(&'a self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets) {
        let [b, t] = self.page_fade.map(|f| f.alpha() as f32 / 255.0);
        if b <= 0.0 {
            return;
        }
        draw_backdrop(ui, ma, &self.w, b);
        self.page_fx.draw(ui.gx, &ma.fx, ui.view, (b * 255.0) as u8);
        let age = self.page_fx.age();
        if self.page == Page::Files {
            // Card Files draws itself over everything.
            return;
        }
        if self.page == Page::Firmware {
            self.fwsetup.draw(ui, ma, age, t);
            self.draw_message(ui, ma, t);
            return;
        }
        if self.page == Page::Controls {
            self.controls.draw(ui, ma, &self.info.controls, age, t);
            self.draw_message(ui, ma, t);
            return;
        }
        if self.page == Page::Drives {
            self.drives.draw(ui, ma, age, t);
            self.draw_message(ui, ma, t);
            return;
        }
        if self.page == Page::Apps {
            self.apps.draw(ui, ma, age, t);
            self.draw_message(ui, ma, t);
            return;
        }
        if self.page == Page::BootNow {
            self.boot.draw(ui, ma, &self.info.boot, self.info.boot_current, self.info.auto_boot, age, t);
            self.draw_message(ui, ma, t);
            return;
        }
        let lines = self.page.lines();
        subcube::draw_page(ui, ma, self.page.title(), &lines, None, t);
        self.draw_message(ui, ma, t);
    }

    fn draw_message<'a>(&'a self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, a: f32) {
        if let Some((msg, at)) = &self.message {
            let age = self.frame.saturating_sub(*at) as f32;
            let k = (1.0 - (age - 180.0) / 30.0).clamp(0.0, 1.0) * a;
            ui.label(&ma.font, 292.0, 372.0, 18.0, &cp1252(msg), [1.0, 0.93, 0.6, k], 0);
        }
    }

    /// Menu_DrawGuide: the button guide along the bottom.
    fn draw_guide<'a>(&'a self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, alpha: u8) {
        let gl = &ma.guide;
        let bank = &ma.bank[..];
        let blink = self.guide_blink as i32;
        let g: [i32; 6] = self.guide_icon.map(|f| f.alpha());
        let pulse = if blink % 256 > 127 { 100 + (blink % 128) * 155 / 127 } else { 255 - (blink % 128) * 155 / 127 };
        let base = pulse * alpha as i32 / 255;
        let col = |rgb: [u8; 3], a: i32| [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, a as f32 / 255.0];
        for i in 0..2u8 {
            let k = i as usize * 3;
            pics(ui, gl, &[b'b', b'a', b'c', b'1' + i * 3], bank, col([150, 150, 150], base * g[k] / 255));
            pics(ui, gl, &[b'b', b'a', b'c', b'2' + i * 3], bank, col(self.w.guide_color_b.map(|c| c as u8), base * g[k + 1] / 255));
            pics(ui, gl, &[b'b', b'a', b'c', b'3' + i * 3], bank, col(self.w.guide_color_a.map(|c| c as u8), base * g[k + 2] / 255));
        }
        // The stick cross-fades between neutral and a tilted sprite.
        let k = (blink / 128) % 8;
        let f = if k % 2 == 0 { (blink % 128) * 255 / 127 } else { 255 - (blink % 128) * 255 / 127 };
        let fa = f * alpha as i32 / 255;
        for i in 0..2u8 {
            let gi = g[i as usize * 3];
            let tilt = b'0' + i * 5 + (((k + 1) / 2 + 3) % 4 + 1) as u8;
            pics(ui, gl, &[b's', b't', b'k', tilt], bank, with_a(WHITE, ((255 - fa) * gi / 255) as f32 / 255.0));
            pics(ui, gl, &[b's', b't', b'k', b'0' + i * 5], bank, with_a(WHITE, (fa * gi / 255) as f32 / 255.0));
        }
        let fa = (alpha as i32 * self.guide_alpha as i32 / 255) as f32 / 255.0;
        for (t, d, gi) in [(b"butb", b"dot2", 1), (b"butc", b"dot5", 4), (b"buta", b"dot3", 2), (b"butd", b"dot6", 5)] {
            let c = with_a(WHITE, fa * g[gi] as f32 / 255.0);
            pics(ui, gl, t, bank, c);
            pics(ui, gl, d, bank, c);
        }
        pics(ui, gl, b"dot1", bank, with_a(WHITE, fa * g[0] as f32 / 255.0));
        pics(ui, gl, b"dot4", bank, with_a(WHITE, fa * g[3] as f32 / 255.0));
        // Labels, once per language for the cross-fade.
        const IDS: [usize; 8] = [0, 1, 2, 4, 13, 8, 11, 6];
        for lang in 0..LANGS {
            let la = self.lang_guide[lang].alpha() as f32 / 255.0 * alpha as f32 / 255.0;
            if la <= 0.0 {
                continue;
            }
            for (i, f) in self.guide_text.iter().enumerate() {
                let a = f.alpha() as f32 / 255.0 * la;
                if a <= 0.0 {
                    continue;
                }
                let Some(st) = ma.guide_str[lang].get(IDS[i]) else { continue };
                if let Some(p) = gl.texts.get(st.pane as usize) {
                    ui.text(&ma.font, p, &st.text, with_a(WHITE, a), 0.0, 0.0);
                }
            }
        }
    }

    /// What the mosaic reads from the menu: the languages, the Options
    /// language rows and the calendar time.
    fn fx_env(&self) -> fx::Env {
        let mut now = self.info.time;
        now[1] -= 1;
        fx::Env {
            lang: self.lang,
            opt_lang: self.options.lang,
            lang_y: self.options.lang_y,
            now,
        }
    }

    /// The mosaic's frame: the submenus' Fx*_Update (Fx_Update is part of
    /// the draw). Call once per frame after [`Menu::update`].
    pub fn update_fx(&mut self, ma: &MenuAssets) {
        let env = self.fx_env();
        match self.state {
            St::Game if self.game_icon.settled() => {
                let msg = game::Game::fx_message(&*self.drive) as i16;
                self.fx.game_update(&ma.fx, env, self.game.starting(), msg);
            }
            St::Option if self.option_icon.settled() => {
                let o = &self.options;
                self.fx.option_update(&ma.fx, env, o.prev_sub, o.row, o.offset, o.sound);
            }
            St::Clock if self.clock_icon.settled() => {
                let k = &self.calendar;
                self.fx.clock_update(&ma.fx, env, k.shown_sub, k.row, k.date_field, k.time_field, k.value);
            }
            _ => {}
        }
        // GameCoob: a page's mosaic title flies in once the page fades
        // in, and back out when it closes.
        let titled = matches!(self.page, Page::BootNow | Page::Apps | Page::Drives | Page::Firmware | Page::Controls);
        let open = self.state == St::Page && titled && self.page_fade[0].alpha() > 0;
        if open && !self.page_fx_on {
            let tint = match self.level {
                Level::Game => page_fx::Tint::Game,
                Level::Memory => page_fx::Tint::Memory,
                _ => page_fx::Tint::Settings,
            };
            self.page_fx.start(&self.page.title().to_uppercase(), tint);
            self.page_fx_on = true;
        } else if !open && self.page_fx_on {
            self.page_fx.leave();
            self.page_fx_on = false;
        }
        self.page_fx.update();
    }

    /// CardIcon_IsSettled: the card browser waits for this before it
    /// animates the save tiles in.
    #[allow(dead_code)]
    pub fn card_icon_settled(&self) -> bool {
        self.card_icon.settled()
    }

    /// Per-frame bookkeeping of Menu_DrawGuide (it advances its own clocks).
    pub fn tick_guide(&mut self) {
        self.guide_alpha = (self.guide_alpha + 4).min(255);
        self.guide_blink = self.guide_blink.wrapping_add(1);
    }
}

/// `sBigCube`'s packets: the faces behind the icons (`packets + 0x78`) and
/// in front of them (`packets + 0x168`).
const BIG_CUBE_BACK: u16 = 0x78 / 0x18;
const BIG_CUBE_FRONT: u16 = 0x168 / 0x18;

/// The 2D screen of Setup2DView: 584 x 448 layout units, y down, at z 0
/// in front of a camera 224 / tan(fovy / 2) away.
pub fn screen_2d() -> Mtx {
    camera::setup_2d_view(bs2main::disp_settings())
}

/// `view · cube · SRT` of a face layout (scale (1, -1, 1)).
fn face_mtx(view: &View, cube: &Mtx, rot: (i32, i32), t: [f32; 3]) -> Mtx {
    let srt = psmtx::concat(&mtx::rot_trans(rot.0, rot.1, 0, t), &psmtx::scale(1.0, -1.0, 1.0));
    psmtx::concat(&psmtx::concat(&view.view, cube), &srt)
}

/// The front face (Menu_DrawTopFace / Menu_DrawSpinOutFace); its alpha is
/// applied twice.
fn draw_front<'a>(ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, lang: usize, view: &View, cube: &Mtx, alpha: u8) {
    if alpha == 0 {
        return;
    }
    let a = alpha as f32 / 255.0;
    ui.mv = face_mtx(view, cube, (0, 0), [-FACE_HALF, FACE_HALF, FACE_HALF]);
    let g = &ma.front[lang];
    for p in g.pics.iter() {
        // GameCoob: the Memory Card side leads to the Memory cube, so it
        // is labelled "Memory", cut from the "Memory Card" picture.
        if p.tag == tag(b"titm") && !minimal() {
            subcube::word_label(ui, ma, p.x, p.y, subcube::FRONT_SCALE, MEMORY_LABEL, with_a(WHITE, a * a));
            continue;
        }
        if let Some(t) = ma.bank.get(p.tex as usize) {
            ui.pic(p, t, with_a(WHITE, a * a), 0.0, 0.0);
        }
    }
}

/// The cube's turn (rot_x, rot_y) that shows a side.
fn face_rot(face: St) -> (i16, i16) {
    match face {
        St::CardFace => (-0x4000, 0),
        St::GameFace => (0x4000, 0),
        St::OptionFace => (0, 0x4000),
        St::ClockFace => (0, -0x4000),
        _ => (0, 0),
    }
}

/// The main cube's Memory Card side, now the way into the Memory cube.
pub(crate) const MEMORY_LABEL: &str = "Memory";

/// Backdrop_Draw, simplified: the 8x8 grid tile repeated over the screen,
/// lit by a soft spot from the centre instead of the GX spot light.
/// The 2D plane's matrices with its normal matrix, as the submenus load
/// them before `Backdrop_Draw`.
fn load_backdrop_mtx(ui: &mut Ui) {
    ui.load();
    let nrm = mtx::inverse33(&ui.mv).unwrap_or(psmtx::IDENTITY);
    ui.gx.load_nrm_mtx_imm(&nrm, GX_PNMTX0);
}

/// `Backdrop_Draw` on the 2D plane at fader alpha `a` (0..1).
fn draw_backdrop<'a>(ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, w: &Work, a: f32) {
    load_backdrop_mtx(ui);
    backdrop::draw(ui.gx, w, &ma.backdrop, &ui.mv, (a * 255.0 + 0.5) as u8);
}

/// `Backdrop_DrawSpots` on the 2D plane at fader alpha `a` (0..1).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_backdrop_spots<'a>(ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, w: &Work, a: f32, pos: [[f32; 3]; 2], alpha: [u8; 2], spot_alpha: u8) {
    load_backdrop_mtx(ui);
    backdrop::draw_spots(ui.gx, w, &ma.backdrop, &ui.mv, (a * 255.0 + 0.5) as u8, pos[0], pos[1], alpha[0], alpha[1], spot_alpha);
}

fn pics<'a>(ui: &mut Ui<'a, '_>, g: &Layout, t: &[u8; 4], bank: &'a [FastTex], c: Rgba) {
    if c[3] <= 0.0 {
        return;
    }
    for p in g.pic(tag(t)) {
        if let Some(tex) = bank.get(p.tex as usize) {
            ui.pic(p, tex, c, 0.0, 0.0);
        }
    }
}

fn with_a(c: Rgba, a: f32) -> Rgba {
    ui::with_alpha(c, a)
}

fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    ui::rgba8([r, g, b, 255])
}

/// Cut `s` with "..." so it fits `w` at glyph size `size`.
/// Menu logic frames per second (BS2's PAL VI rate).
const LOGIC_FPS: u32 = 50;

/// Auto boot's entry: the first one that is on, other than the entry
/// GameCoob itself started from; with the frames to wait.
fn auto_boot_target(info: &SysInfo) -> Option<(u16, String, u32)> {
    if info.auto_boot == 0 {
        return None;
    }
    let r = info.boot.iter().find(|r| r.active && Some(r.num) != info.boot_current)?;
    Some((r.num, r.desc.clone(), info.auto_boot as u32 * LOGIC_FPS))
}

fn fit(font: &UiFont, s: &[u8], w: f32, size: f32) -> Vec<u8> {
    if font.width(s, size, 0.0) <= w {
        return s.to_vec();
    }
    let mut v: Vec<u8> = s.to_vec();
    while !v.is_empty() && font.width(&v, size, 0.0) + font.width(b"...", size, 0.0) > w {
        v.pop();
    }
    v.extend_from_slice(b"...");
    v
}

/// Day of the week, 0 = Sunday (Sakamoto).
pub fn weekday(y: i32, m: i32, d: i32) -> usize {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let m = (m - 1).clamp(0, 11) as usize;
    ((y + y / 4 - y / 100 + y / 400 + T[m] + d).rem_euclid(7)) as usize
}
