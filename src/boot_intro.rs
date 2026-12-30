//! Plays the real GameCube intro, rebuilt from BS2, when the user's own
//! `ipl.bin` is on the boot partition, and runs on into the rebuilt cube
//! menu. Without a usable dump, `main` explains where to put it.

use crate::bs2::bs2main::{Bs2Main, FrameInput, LOGIC_HZ};
use crate::bs2::menu::backend::{DiscStart, FakeCards, FakeDrive, MemCards};
use crate::bs2::menu::card_image::ImageCards;
use crate::bs2::menu::volumes::{self, Volumes};
use crate::fs::UefiVolumes;
use crate::bs2::menu::{Action, MenuAssets, SysInfo};
use alloc::boxed::Box;
use crate::bs2::{Assets, raster::{Job, Target, Work}, render};
use crate::bs2::pad::{PAD_ERR_NONE, PAD_TRIGGER_Z, PadStatus};
use crate::gamepad::Gamepads;
use crate::gamepad::report::Pad;
use crate::input::{self, AppAction, KeyCode, Keyboard};
use crate::clock::Clock;
use crate::gfx::{Canvas, ResScale};
use crate::ipl::Ipl;
use crate::audio::{Engine, data::SoundArchive};
use crate::bs2::sound::{self, SoundCmd};
use crate::hda::Hda;
use alloc::string::{String, ToString};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use uefi::boot::{self, EventType, ScopedProtocol, Tpl};
use uefi::proto::pi::mp::MpServices;
use uefi::{Event, Handle};
use uefi::fs::FileSystem;
use uefi::proto::console::gop::GraphicsOutput;
use uefi::proto::console::text::{Key, ScanCode};
use uefi::system;

/// Reads the dump from the partition GameCoob booted from: `[boot] ipl`
/// in the paths file (default `\\EFI\\GameCoob\\ipl.bin`), else `\\ipl.bin`.
fn read_dump(boot_paths: &crate::launch::Boot) -> Option<Vec<u8>> {
    let sfs = boot::get_image_file_system(boot::image_handle()).ok()?;
    let mut fs = FileSystem::new(sfs);
    [boot_paths.ipl.as_str(), "\\ipl.bin"]
        .iter()
        .filter_map(|p| uefi::CString16::try_from(*p).ok())
        .find_map(|p| fs.read(p.as_ref()).ok())
}

/// Default card image names for slots A and B, in `[boot] cards` (default
/// `\\EFI\\GameCoob\\cards`) on the partition GameCoob booted from. The
/// first name found per slot is used.
const CARD_NAMES: [[&str; 3]; 2] = [["slot-a.raw", "slot-a.mcp", "slot-a.gcp"], ["slot-b.raw", "slot-b.mcp", "slot-b.gcp"]];

/// Each slot gets the image it held at the end of the last boot (Card
/// Files remembers it), else the default image on the boot partition.
/// A slot left empty stays empty. Real cards if any slot was set this way,
/// else the made-up stand-ins. Changed cards are written back by the menu.
fn load_cards(boot_paths: &crate::launch::Boot) -> Box<dyn MemCards> {
    let mut real = false;
    let mut cards = ImageCards::new();
    let id = UefiVolumes::boot_id().unwrap_or_default();
    let mut vols = UefiVolumes;
    for (slot, names) in CARD_NAMES.iter().enumerate() {
        let name = ["A", "B"][slot];
        match vols.slot_memory(slot) {
            Some(h) if h.is_empty() => {
                real = true;
                continue;
            }
            Some(h) => {
                let (vid, path) = volumes::split_handle(&h);
                if let Ok(b) = vols.read(vid, path) {
                    log::info!("memory card in slot {name}: {path} (remembered)");
                    cards.insert(slot, h.clone(), b);
                    real = true;
                    continue;
                }
                log::warn!("slot {name}: remembered card {path} not found, using the default");
            }
            None => {}
        }
        for n in names {
            let p = volumes::join(&boot_paths.cards, n);
            if let Ok(b) = vols.read(&id, &p) {
                log::info!("memory card in slot {name}: {p}");
                cards.insert(slot, volumes::handle(&id, &p), b);
                real = true;
                break;
            }
        }
    }
    if real { Box::new(cards) } else { Box::new(FakeCards::new()) }
}

/// Load the dump and its intro and menu assets, if present and valid, and
/// its sound archive if found.
pub fn load() -> Option<(Assets, MenuAssets, Option<SoundArchive>)> {
    let rom = read_dump(&crate::launcher::boot_paths())?;
    let ipl = match Ipl::parse(&rom) {
        Ok(i) => i,
        Err(e) => {
            log::warn!("ipl.bin found but not usable: {e:?}");
            return None;
        }
    };
    let Some(a) = Assets::load(&ipl) else {
        log::warn!("ipl.bin parsed but the intro assets are missing");
        return None;
    };
    let Some(m) = MenuAssets::load(&ipl) else {
        log::warn!("ipl.bin parsed but the menu assets are missing");
        return None;
    };
    let snd = SoundArchive::find(ipl.bs2());
    if snd.is_none() {
        log::warn!("ipl.bin parsed but no sound archive was found: no sound");
    }
    Some((a, m, snd))
}

/// The sound engine and the sound card it plays on, when both exist.
struct Audio {
    engine: Engine,
    out: Option<Hda>,
}

impl Audio {
    fn open(arc: Option<SoundArchive>) -> Option<Audio> {
        let engine = Engine::new(arc?, crate::hda::RATE);
        let out = Hda::open();
        if out.is_none() {
            log::warn!("no usable HD Audio controller: no sound");
        }
        Some(Audio { engine, out })
    }

    /// Hand BS2's sound calls to the engine and keep the card fed.
    fn update(&mut self) {
        let e = &mut self.engine;
        sound::drain(|c| match c {
            SoundCmd::Play(id) => e.sound_play(id),
            SoundCmd::Spin(mode, level) => e.update_spin(mode, level),
            SoundCmd::StartAmbient(id) => e.start_ambient(id),
            SoundCmd::StopAmbient => e.stop_ambient(),
            SoundCmd::OutputMode(m) => e.set_output_mode(m),
            SoundCmd::Reset => e.reset(),
        });
        if let Some(o) = &mut self.out {
            let e = &mut self.engine;
            o.pump(&mut |buf| e.render(buf));
        }
    }

    /// Seconds of sound the card has played (0 with no card).
    fn played(&self) -> f64 {
        self.out.as_ref().map_or(0.0, |o| o.played() as f64 / crate::hda::RATE as f64)
    }

    /// Stop the card before control leaves GameCoob (booting an entry).
    fn close(&mut self) {
        if let Some(mut o) = self.out.take() {
            o.close();
        }
    }
}

/// What the menu shows about this PC.
fn sys_info(games: Vec<crate::bs2::menu::GameRow>, controls: &input::Bindings, screen: (usize, usize)) -> SysInfo {
    SysInfo {
        time: now_time(),
        entries: crate::vars::boot_entries().into_iter().map(|e| (e.num, e.desc)).collect(),
        boot: boot_rows(),
        boot_current: crate::vars::boot_current(),
        auto_boot: crate::vars::auto_boot(),
        system: crate::sysinfo::collect(screen),
        timeout: crate::vars::timeout().unwrap_or(5).min(crate::firmware::MAX_TIMEOUT),
        vendor: system::firmware_vendor().to_string(),
        fw_ui: crate::vars::firmware_ui_supported(),
        games,
        controls: controls.clone(),
    }
}

fn boot_rows() -> Vec<crate::bs2::menu::BootRow> {
    let rows = crate::vars::boot_list().into_iter();
    rows.map(|e| crate::bs2::menu::BootRow { num: e.num, desc: e.desc, active: e.active }).collect()
}

fn now_time() -> [i32; 6] {
    match uefi::runtime::get_time() {
        Ok(t) => [t.year() as i32, t.month() as i32, t.day() as i32, t.hour() as i32, t.minute() as i32, t.second() as i32],
        Err(_) => [2001, 9, 14, 0, 0, 0],
    }
}

/// Carry out a menu action; the ones that reset only come back on failure.
fn perform(a: Action, launcher: &crate::launcher::Launcher) -> Option<String> {
    use crate::firmware;
    match a {
        Action::Boot(n) => Some(firmware::boot_entry(n)),
        Action::Launch(i) => Some(launcher.launch(i as usize)),
        // Needs the drive: carried out by the menu loop.
        Action::StartDisc => None,
        Action::SetTimeout(s) => firmware::save_timeout(s).err(),
        // Saved by the caller, which has the menu's list.
        Action::SetBootOrder => None,
        Action::SetBootActive(n, on) => firmware::save_boot_active(n, on).err(),
        Action::SetAutoBoot(s) => firmware::save_auto_boot(s).err(),
        // Carried out by the menu loop, which owns the screen.
        Action::StartApp(_) => None,
        Action::SetMinimal(on) => firmware::save_minimal(on).err(),
        Action::SetCoobLogo(on) => firmware::save_coob_logo(on).err(),
        Action::SetIntroDelay(s) => firmware::save_intro_delay(s).err(),
        Action::SetJingle(j) => firmware::save_jingle(j).err(),
        Action::SetTime(t) => firmware::set_time(t).err(),
        // Saved by the caller, which owns the bindings.
        Action::SetControls => None,
        Action::FirmwareSetup => Some(firmware::firmware_setup()),
        Action::Restart => firmware::restart(),
        Action::PowerOff => firmware::power_off(),
    }
}

/// The other processors, used to rasterize bands of each frame in parallel.
/// They only run pure computation on memory the frame owns: no firmware calls
/// and no allocation happen on them.
///
/// They are started once and then wait for work by watching `GEN`, rather
/// than being started again for every frame: waking a processor through the
/// firmware costs interrupts, which are slow in a VM.
struct Cores {
    aps: u32,
    // Kept alive while the processors run; they never return.
    _mp: ScopedProtocol<MpServices>,
    _done: Event,
}

/// Bumped once per frame to hand `JOB` to the waiting processors.
static GEN: AtomicU32 = AtomicU32::new(0);
/// The current work, a `*const &dyn Work`, valid while `BUSY` is nonzero.
static JOB: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
/// Processors still working on the current frame.
static BUSY: AtomicU32 = AtomicU32::new(0);
/// Pieces of the current work the other processors did.
static AP_DID: AtomicU32 = AtomicU32::new(0);

extern "efiapi" fn ap_loop(_: *mut c_void) {
    let mut seen = 0;
    loop {
        let g = GEN.load(Ordering::Acquire);
        if g == seen {
            core::hint::spin_loop();
            continue;
        }
        seen = g;
        // SAFETY: the BSP keeps the work alive until `BUSY` drops to zero.
        let w = unsafe { *(JOB.load(Ordering::Acquire) as *const &dyn Work) };
        AP_DID.fetch_add(w.work() as u32, Ordering::Relaxed);
        BUSY.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Cores {
    fn open() -> Option<Cores> {
        let h = boot::get_handle_for_protocol::<MpServices>().ok()?;
        let mp = boot::open_protocol_exclusive::<MpServices>(h).ok()?;
        let n = mp.get_number_of_processors().ok()?;
        if n.enabled < 2 {
            return None;
        }
        // SAFETY: a plain event with no notification function.
        let done = unsafe { boot::create_event(EventType::empty(), Tpl::CALLBACK, None, None) }.ok()?;
        // SAFETY: the event handle stays owned by `Cores`.
        let ev = unsafe { done.unsafe_clone() };
        // Non-blocking (an event is given), so the loops keep running.
        mp.startup_all_aps(false, ap_loop, core::ptr::null_mut(), Some(ev), None).ok()?;
        Some(Cores { aps: n.enabled as u32 - 1, _mp: mp, _done: done })
    }

    /// Run `w` on every processor; returns once all are idle again, with
    /// how many pieces the others did.
    fn run(&self, w: &dyn Work) -> u32 {
        AP_DID.store(0, Ordering::Relaxed);
        BUSY.store(self.aps, Ordering::Release);
        JOB.store(&w as *const &dyn Work as *mut c_void, Ordering::Release);
        GEN.fetch_add(1, Ordering::AcqRel);
        let _ = w.work();
        while BUSY.load(Ordering::Acquire) != 0 {
            core::hint::spin_loop();
        }
        AP_DID.load(Ordering::Relaxed)
    }
}

/// Run [`Bs2Main`] at [`LOGIC_HZ`] logic frames per second (50, the PAL
/// IPL's VI rate): the intro, then the cube
/// menu. Never returns: the menu's actions boot or reset.
///
/// Keys go through [`input::DEFAULT_KEYS`]: the arrows are the d-pad, Enter
/// or A is A (hold to spin the cube), Escape or Backspace is B, Space or S is
/// START, X / Y / Q / E are X, Y, L and R, and z (shift-Z: all four
/// controllers) held at boot picks an easter-egg jingle. Escape also skips
/// the intro. F10 opens the system dialog (firmware setup, restart, power
/// off); D opens and closes the stand-in disc drive's tray, 1 / 2 pull,
/// format-break and re-insert the stand-in memory cards (or pull and put
/// back the card images), R is the
/// console's reset switch and F3 shows frame timings.
///
/// USB gamepads ([`crate::gamepad`]) play alongside: GameCube controllers
/// on an adapter as themselves, other pads through
/// [`input::DEFAULT_PAD`].
///
/// Those are the defaults: the Controls page (Settings, down) remaps keys
/// and gamepad buttons, saved in `GameCoobControls`.
pub fn play(gop_handle: Handle, mut gop: ScopedProtocol<GraphicsOutput>, cv: &mut Canvas, clock: &Clock, assets: &Assets, ma: &MenuAssets, snd: Option<SoundArchive>) -> ! {
    // Before the clocks start: connecting USB can take a moment.
    crate::gamepad::start_usb();
    let mut audio = Audio::open(snd);
    crate::bs2::menu::set_minimal(crate::vars::minimal());
    crate::bs2::wordmark::set_coob(crate::vars::coob_logo());
    crate::bs2::cube::Jingle::set_setting(crate::bs2::cube::Jingle::from_u8(crate::vars::jingle()));
    let boot_paths = crate::launcher::boot_paths();
    crate::bs2::menu::explorer::set_export_dir(boot_paths.saves.clone());
    // The PC's optical drive; without one, the stand-in disc (F-key tray).
    // Disc images from Card Files go in on top of either.
    let drive: Box<dyn crate::bs2::menu::backend::DiscDrive> = match crate::drive::OpticalDrive::find(*clock) {
        Some(d) => Box::new(d),
        None => Box::new(FakeDrive::new()),
    };
    let drive = Box::new(crate::bs2::menu::backend::ImageDrive::new(drive));
    let mut bs2 = Bs2Main::new(assets, drive, load_cards(&boot_paths), Box::new(UefiVolumes), Box::new(crate::setup::UefiSetup));
    let launcher = crate::launcher::Launcher::load();
    let cores = Cores::open();
    let screen = gop.current_mode_info().resolution();
    // Rendered at the screen's resolution, adjusted to keep up with the logic.
    let mut res = ResScale::new(cv);
    let mut stats = Stats::default();
    // Frame timings go to the first serial port: always under OVMF (QEMU),
    // after F3 elsewhere.
    let log_stats = system::firmware_vendor().to_string().contains("EDK II");
    let mut show_stats = false;
    let mut target = Target::new(render::EFB_W, render::EFB_H);
    // The logic clock. With a sound card it follows the card's play
    // position, so the intro stays on its music whatever the CPU clock
    // says; the CPU clock covers stalls the card's ring cannot (and runs
    // it with no card).
    let mut now = 0.0f32;
    let mut last_tsc = clock.now();
    let mut last_played = audio.as_ref().map_or(0.0, |a| a.played());
    let mut stuck = 0.0f32;
    let mut done_frames = 0u32;
    let mut binds = crate::vars::controls().and_then(|b| input::Bindings::decode(&b)).unwrap_or_default();
    let mut keys = Keyboard::new(&binds.keys);
    // Raw presses for the Controls page: keys in order, gamepad buttons
    // newly pressed since the last logic frame.
    let mut raw_keys: VecDeque<KeyCode> = VecDeque::new();
    let mut raw_pad = 0u32;
    let mut raw_gc = 0u16;
    let mut gamepads = Gamepads::new();
    gamepads.strength = input::rumble_strength(binds.rumble);
    let mut clock_at = 0.0;

    loop {
        if let Some(a) = &mut audio {
            a.update();
        }
        let tsc = clock.now();
        let played = audio.as_ref().map_or(0.0, |a| a.played());
        let (dt, da) = (tsc - last_tsc, (played - last_played) as f32);
        last_tsc = tsc;
        last_played = played;
        // A card that stops moving (or was just reopened) or a pass long
        // enough to wrap its ring falls back to the CPU clock.
        let card = audio.as_ref().is_some_and(|a| a.out.is_some());
        let dt = dt.max(0.0);
        if card && da > 0.0 {
            stuck = 0.0;
            now += if dt < 0.5 { da } else { dt };
        } else {
            stuck += dt;
            if !card || stuck > 0.2 {
                now += dt;
            }
        }
        while let Ok(Some(key)) = system::with_stdin(|i| i.read_key()) {
            let Some(k) = key_code(key) else { continue };
            keys.press(k, now);
            if raw_keys.len() < 8 {
                raw_keys.push_back(k);
            }
            // The easter eggs: Z pressed while the cube falls stays held
            // until the menu, so the jingle can see it.
            if keys.binds(k, PAD_TRIGGER_Z) && bs2.menu.is_none() && bs2.intro.frame < 30 {
                keys.latch(k);
            }
        }
        // Catch logic up to real time, drawing only the latest frame.
        let due = (now * LOGIC_HZ) as u32;
        // The gamepads, read when logic frames are due: their buttons hold
        // for each of those frames, their actions fire once.
        let mut gp = [PadStatus::NONE; 4];
        let mut gp_actions = Vec::new();
        let mut sticks = [None; 4];
        if done_frames < due {
            for (k, p) in gamepads.poll(now).iter().enumerate() {
                let new = input::pad_buttons(&p.pad) & !p.prev;
                match p.pad {
                    Pad::Native(_) => raw_gc |= new as u16,
                    Pad::Mapped(_) => raw_pad |= new,
                }
                if k < sticks.len() {
                    sticks[k] = Some(input::stick_sample(&binds, p));
                }
                input::add_pad(&mut gp, &mut gp_actions, &binds, p);
            }
        }
        let mut stepped = false;
        while done_frames < due {
            done_frames += 1;
            stepped = true;
            let mut pads = keys.pads(now);
            for (p, g) in pads.iter_mut().zip(&gp) {
                if g.err == PAD_ERR_NONE {
                    input::merge(p, g);
                }
            }
            let mut input = FrameInput {
                pads,
                key: raw_keys.pop_front(),
                pad_press: core::mem::take(&mut raw_pad),
                gc_press: core::mem::take(&mut raw_gc),
                sticks,
                ..FrameInput::default()
            };
            // A pad's A press counts once, on the first frame.
            sticks = sticks.map(|s| s.map(|s| input::StickSample { a: false, ..s }));
            let mut actions = keys.take_actions();
            actions.append(&mut gp_actions);
            // While the Controls page waits for a key, that key is only
            // the new binding (R must not reset, F10 not open the dialog).
            if bs2.capturing() {
                actions.clear();
            }
            for a in actions {
                match a {
                    AppAction::System => input.system = true,
                    AppAction::Eject => input.eject = true,
                    AppAction::Slot(s) => input.slot[s as usize & 1] = true,
                    AppAction::Reset => input.reset = true,
                    AppAction::SkipIntro if bs2.menu.is_none() => bs2.skip_intro(),
                    AppAction::SkipIntro => {}
                    AppAction::Stats => show_stats = !show_stats,
                }
            }
            if let Some(act) = bs2.update(assets, ma, &input, || sys_info(launcher.rows(), &binds, screen)) {
                if let (Action::SetControls, Some(m)) = (act, &mut bs2.menu) {
                    let rumble_was = binds.rumble;
                    binds = m.info.controls.clone();
                    keys = Keyboard::new(&binds.keys);
                    // A new rumble setting: feel it.
                    gamepads.strength = input::rumble_strength(binds.rumble);
                    if binds.rumble != rumble_was {
                        gamepads.pulse_all();
                    }
                    if let Err(e) = crate::firmware::save_controls(&binds.encode()) {
                        m.notify(e);
                    }
                }
                if let (Action::SetBootOrder, Some(m)) = (act, &mut bs2.menu) {
                    let order: Vec<u16> = m.info.boot.iter().map(|r| r.num).collect();
                    if let Err(e) = crate::firmware::save_boot_order(&order) {
                        m.notify(e);
                    }
                }
                if let Action::StartApp(n) = act {
                    let app = bs2.menu.as_ref().and_then(|m| m.app(n as usize));
                    if let Some((vol, path)) = app {
                        if let Some(a) = &mut audio {
                            a.close();
                        }
                        // The other processors keep waiting in `ap_loop`
                        // meanwhile: waking them a second time through
                        // MpServices crashes them on OVMF, so an app that
                        // wants more processors finds them busy.
                        let mode = gop.current_mode_info();
                        // Hand the screen back to the firmware's console
                        // so the app can draw (and print) on it.
                        drop(gop);
                        let _ = boot::connect_controller(gop_handle, &[], None, true);
                        let _ = system::with_stdout(|o| o.clear());
                        let r = crate::fs::start_app(&vol, &path);
                        gop = match boot::open_protocol_exclusive::<GraphicsOutput>(gop_handle) {
                            Ok(g) => g,
                            Err(_) => crate::firmware::restart(),
                        };
                        restore_mode(&mut gop, &mode);
                        cv.redraw_border();
                        if let Some(a) = &mut audio {
                            a.out = Hda::open();
                        }
                        // Keys pressed in the app stay there.
                        while let Ok(Some(_)) = system::with_stdin(|i| i.read_key()) {}
                        last_tsc = clock.now();
                        last_played = audio.as_ref().map_or(0.0, |a| a.played());
                        let note = match r {
                            Ok(s) if s.is_success() => alloc::format!("Back from {path}."),
                            Ok(s) => alloc::format!("The app ended with {s:?}."),
                            Err(e) => e,
                        };
                        if let Some(m) = &mut bs2.menu {
                            m.notify(note);
                        }
                    }
                }
                let leaves = matches!(act, Action::Boot(_) | Action::Launch(_) | Action::StartDisc);
                if let (true, Some(a)) = (leaves, &mut audio) {
                    a.close();
                }
                let failed = match act {
                    Action::StartDisc => bs2.menu.as_mut().map(|m| match m.drive.start() {
                        DiscStart::Game(code) => launcher.launch_code(&code),
                        DiscStart::BootImage { handle, size } => {
                            let (vol, path) = crate::bs2::menu::volumes::split_handle(&handle);
                            crate::ramdisk::boot_iso(vol, path, size)
                        }
                        DiscStart::Failed(why) => why,
                    }),
                    act => perform(act, &launcher),
                };
                if let (true, Some(a)) = (leaves, &mut audio) {
                    a.out = Hda::open();
                }
                if let Some(msg) = failed {
                    if let Some(m) = &mut bs2.menu {
                        m.notify(msg);
                    }
                }
                // Show what the firmware really has now, written or not.
                if let (Action::SetBootOrder | Action::SetBootActive(..), Some(m)) = (act, &mut bs2.menu) {
                    m.info.boot = boot_rows();
                    m.info.entries = crate::vars::boot_entries().into_iter().map(|e| (e.num, e.desc)).collect();
                }
            }
            if bs2.menu.is_some() {
                keys.unlatch();
            }
        }
        if let Some(a) = &mut audio {
            a.update();
        } else {
            sound::drain(|_| {});
        }
        if let Some(m) = &mut bs2.menu {
            if now - clock_at > 0.25 {
                clock_at = now;
                m.info.time = now_time();
            }
        }
        if !stepped {
            continue;
        }
        let run = |w: &dyn Work| match &cores {
            Some(c) => c.run(w),
            None => {
                let _ = w.work();
                0
            }
        };
        let par = |job: &Job| stats.ap_bands.set(stats.ap_bands.get() + run(job));
        let (w, h) = res.size(cv);
        if (w, h) != (target.w, target.h) {
            target = Target::new(w, h);
        }
        let d0 = clock.now();
        bs2.render(&mut target, assets, ma, &par);
        let d1 = clock.now();
        cv.blit_frame(&target.color, target.w, target.h, &|w| {
            run(w);
        });
        let d2 = clock.now();
        cv.present(&mut gop);
        let d3 = clock.now();
        res.frame(d3 - d0);
        if stats.add(d3, [d1 - d0, d2 - d1, d3 - d2]) && (log_stats || show_stats) {
            stats.report(&target, cv, cores.as_ref().map_or(1, |c| c.aps + 1));
        }
    }
}


/// Put the screen back in the mode GameCoob had before an app changed it.
fn restore_mode(gop: &mut GraphicsOutput, was: &uefi::proto::console::gop::ModeInfo) {
    if gop.current_mode_info().resolution() == was.resolution() {
        return;
    }
    let m = gop.modes().find(|m| m.info().resolution() == was.resolution() && m.info().pixel_format() == was.pixel_format());
    if let Some(m) = m {
        let _ = gop.set_mode(&m);
    }
}

/// The firmware's key as a [`KeyCode`].
fn key_code(key: Key) -> Option<KeyCode> {
    Some(match key {
        Key::Printable(c) => KeyCode::Char(char::from(c)),
        Key::Special(ScanCode::UP) => KeyCode::Up,
        Key::Special(ScanCode::DOWN) => KeyCode::Down,
        Key::Special(ScanCode::LEFT) => KeyCode::Left,
        Key::Special(ScanCode::RIGHT) => KeyCode::Right,
        Key::Special(ScanCode::ESCAPE) => KeyCode::Esc,
        Key::Special(s) if (ScanCode::FUNCTION_1.0..=ScanCode::FUNCTION_10.0).contains(&s.0) => {
            KeyCode::F((s.0 - ScanCode::FUNCTION_1.0 + 1) as u8)
        }
        Key::Special(ScanCode::FUNCTION_11) => KeyCode::F(11),
        Key::Special(ScanCode::FUNCTION_12) => KeyCode::F(12),
        _ => return None,
    })
}

/// Average frame timings, reported every couple of seconds.
#[derive(Default)]
struct Stats {
    since: f32,
    now: f32,
    frames: u32,
    sum: [f32; 3],
    /// Raster bands the other processors did.
    ap_bands: core::cell::Cell<u32>,
}

impl Stats {
    /// Add one frame's (render, scale, present) seconds; true when a
    /// report is due.
    fn add(&mut self, now: f32, t: [f32; 3]) -> bool {
        for (s, t) in self.sum.iter_mut().zip(t) {
            *s += t;
        }
        self.frames += 1;
        self.now = now;
        now - self.since >= 2.0
    }

    fn report(&mut self, t: &Target, cv: &Canvas, cpus: u32) {
        let n = self.frames.max(1) as f32;
        // Share of the frame's bands (16 rows each) the other processors did.
        let bands = n * t.h.div_ceil(16) as f32;
        let others = self.ap_bands.get() as f32 * 100.0 / bands;
        let ms = |s: f32| s / n * 1000.0;
        let line = alloc::format!(
            "GameCoob: {:.1} fps, render {}x{} {:.1} ms, scale to {}x{} {:.1} ms, present {:.1} ms (screen {}x{}), {} CPUs, {:.0}% of rows on the others\r\n",
            n / (self.now - self.since),
            t.w,
            t.h,
            ms(self.sum[0]),
            cv.pw,
            cv.ph,
            ms(self.sum[1]),
            ms(self.sum[2]),
            cv.w,
            cv.h,
            cpus,
            others,
        );
        crate::firmware::serial_write(&line);
        *self = Stats { since: self.now, ..Stats::default() };
    }
}
