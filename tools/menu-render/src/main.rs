//! menu-render: run the rebuilt BS2 intro into the rebuilt cube menu on the
//! host, with scripted pad input, and write chosen frames to PNG for
//! side-by-side checks against a capture of the real IPL.
//!
//! Usage: menu-render <ipl.bin> <out-dir> <script> [frame...]
//!
//! The script has one `frame button` pair per line (frames count from boot,
//! like a Dolphin frame dump): button is one of up, down, left, right, a, b,
//! start, x, y, z, system (F10), eject (D), slot1, slot2, reset (R). Pad
//! buttons are held on controller 1 for that one frame and go through BS2's
//! pad code, so the same button on back-to-back frames is one long press.
//! `key:NAME` and `pad:NAME` are raw key / gamepad button presses for the
//! Controls page (see the script loop). Lines starting with `#` are ignored. Without frames, every 10th
//! frame up to the last scripted frame + 200 is written.
//! Env: THREADS=n rasterizes on n threads; SKIP=1 skips the intro;
//! CUBE=1 draws the console's intro logo ("GAMECUBE", default GAMECOOB);
//! PADTRACE=1 prints the pad code's new presses;
//! RES=WxH renders at that size instead of 640x448;
//! VOLS=dir,dir lists folders as drives for the Card Files explorer (F10);
//! CARDS=a,b sets each slot to saves, none or a blank card of N blocks, or
//! to a card image file (.raw/.mcp/.gcp) loaded as a real card (both slots then);
//! HII=dir shows the hii.bin and config.txt in dir (the Firmware page's
//! export) on Settings > Firmware; saves are printed, not applied;
//! DUMP=layout:N, strings:N, model:N or raw:N prints that resource and exits
//! (raw writes the decompressed bytes to stdout).

extern crate alloc;

#[path = "../../../src/ipl/mod.rs"]
#[allow(dead_code)]
mod ipl;

#[path = "../../../src/sdk/mod.rs"]
#[allow(dead_code)]
mod sdk;

#[path = "../../../src/card/mod.rs"]
#[allow(dead_code)]
mod card;

// The disc identification the disc drive and Card Files use.
#[path = "../../../src/launch/mod.rs"]
#[allow(dead_code)]
mod launch;

#[path = "../../../src/hii/mod.rs"]
#[allow(dead_code)]
mod hii;

#[path = "../../../src/bs2/mod.rs"]
#[allow(dead_code)]
mod bs2;

// The gamepad reports and the input bindings, for their tests.
#[path = "../../../src/gamepad/report.rs"]
#[allow(dead_code)]
mod gamepad_report;
mod gamepad {
    pub(crate) use super::gamepad_report as report;
}

#[path = "../../../src/input.rs"]
#[allow(dead_code)]
mod input;

mod png;

use bs2::menu::backend::{FakeCards, FakeDrive};
use bs2::bs2main::{Bs2Main, FrameInput};
use bs2::menu::{BootRow, GameRow, MenuAssets, SysInfo};
use bs2::pad;
use std::collections::HashMap;
use sdk::mtx as psmtx;
use std::path::PathBuf;

fn info(frame: u32) -> SysInfo {
    // 2024-05-17 13:37:00, ticking at 50 frames per second.
    let s = 13 * 3600 + 37 * 60 + frame / 50;
    SysInfo {
        time: [2024, 5, 17, (s / 3600) as i32 % 24, (s / 60 % 60) as i32, (s % 60) as i32],
        entries: vec![
            (0x0001, "Windows Boot Manager".into()),
            (0x0003, "UEFI: Fedora Linux".into()),
            (0x0000, "UEFI Shell".into()),
            (0x0004, "EFI Network".into()),
        ],
        boot: [(0x0001, "Windows Boot Manager", true), (0x0003, "UEFI: Fedora Linux", true), (0x0000, "UEFI Shell", true), (0x0002, "UEFI PXEv4", false), (0x0004, "EFI Network", true)]
            .into_iter()
            .map(|(num, desc, active)| BootRow { num, desc: desc.into(), active })
            .collect(),
        boot_current: Some(0x0001),
        auto_boot: 0,
        system: Vec::new(),
        timeout: 5,
        vendor: "EDK II".into(),
        fw_ui: true,
        games: vec![
            GameRow { title: "Made-Up Racer".into(), detail: "Dolphin, windows".into() },
            GameRow { title: "Pretend Quest".into(), detail: "Dolphin, arch".into() },
        ],
        controls: input::Bindings::default(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: {} <ipl.bin> <out-dir> <script> [frame...]", args[0]);
        std::process::exit(2);
    }
    let rom = std::fs::read(&args[1]).expect("read ipl.bin");
    let out = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).unwrap();
    let mut script: HashMap<u32, Vec<String>> = HashMap::new();
    for line in std::fs::read_to_string(&args[3]).expect("read script").lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        let (Some(f), Some(k)) = (it.next(), it.next()) else { continue };
        script.entry(f.parse().expect("frame number")).or_default().push(k.to_lowercase());
    }
    let ipl = ipl::Ipl::parse(&rom).expect("parse ipl");
    // DUMP=layout:N or DUMP=strings:N prints a resource and exits.
    if let Ok(d) = std::env::var("DUMP") {
        let (kind, id) = d.split_once(':').expect("DUMP=kind:id");
        let r = ipl.resource(id.parse().expect("id")).expect("resource");
        match kind {
            "model" => {
                let m = ipl::j3d::Model::parse(&r).expect("model");
                for (i, t) in m.textures.iter().enumerate() {
                    println!("tex {i}: {:?} fmt {} {}x{} wrap {} {}", t.name, t.format, t.width, t.height, t.wrap_s, t.wrap_t);
                    png::write_rgba(&out.join(format!("tex{i}.png")), t.width as usize, t.height as usize, &t.rgba).unwrap();
                }
                for (i, d) in m.draws.iter().enumerate() {
                    let sh = &m.shapes[d.shape as usize];
                    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
                    for v in &sh.vertices {
                        let p = ipl::j3d::Model::joint_world(&m, v.joint);
                        let q = psmtx::mult_vec(&p, v.pos);
                        for k in 0..3 {
                            lo[k] = lo[k].min(q[k]);
                            hi[k] = hi[k].max(q[k]);
                        }
                    }
                    let mt = &m.materials[d.material as usize];
                    if std::env::var("VERTS").is_ok() { for v in sh.vertices.iter() { println!("  v {:?} n {:?} j {}", v.pos, v.normal, v.joint); } }
                    if std::env::var("MATS").is_ok() { let mut c = mt.clone(); c.raw.clear(); println!("{c:#?}"); }
                    println!("draw {i}: shape {} mat {} {:?} flag {} colors {:?} tex {:?} bbox {lo:?}..{hi:?}", d.shape, d.material, mt.name, mt.flag, mt.mat_colors, mt.tex_gens.len());
                    if std::env::var("VERBOSE").is_ok() {
                        let mut m2 = mt.clone();
                        m2.raw.clear();
                        println!("{m2:#?}");
                        println!("verts {:?}", sh.vertices.iter().map(|v| (v.pos, v.uv, v.color, v.normal)).collect::<Vec<_>>());
                    }
                    println!("draw {i}: shape {} mat {} {:?} flag {} colors {:?} tev {:?} maps {:?} stages {} tex {:?} bbox {lo:?}..{hi:?}", d.shape, d.material, mt.name, mt.flag, mt.mat_colors, mt.tev_colors, mt.textures, mt.tev_stages.len(), mt.tex_gens.len());
                }
            }
            "inf1" => {
                let b = &r[..];
                let be32 = |o: usize| u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize;
                let mut s = 0x20;
                while &b[s..s + 4] != b"INF1" { s += be32(s + 4); }
                let mut p = s + be32(s + 0x14);
                let mut n = 0;
                let mut depth = 0;
                loop {
                    let ty = u16::from_be_bytes([b[p], b[p + 1]]);
                    let i = u16::from_be_bytes([b[p + 2], b[p + 3]]);
                    p += 4;
                    match ty {
                        0 => break,
                        1 => depth += 1,
                        2 => depth -= 1,
                        _ => { println!("node {n:2} (+{:4}) {}{ty:#x} {i}", n * 24, "  ".repeat(depth)); n += 1; }
                    }
                }
            }
            "layout" => println!("{:#?}", ipl::glh::Layout::parse(&r).expect("layout")),
            "raw" => {
                use std::io::Write;
                std::io::stdout().write_all(&r).unwrap();
            }
            _ => {
                for (i, s) in ipl::glh::Strings::parse(&r).expect("strings").0.iter().enumerate() {
                    println!("{i:3} pane {:2} {:?}", s.pane, String::from_utf8_lossy(&s.text));
                }
            }
        }
        return;
    }
    let assets = bs2::Assets::load(&ipl).expect("load intro assets");
    let ma = MenuAssets::load(&ipl).expect("load menu assets");
    let last_input = script.keys().copied().max().unwrap_or(0);
    let frames: Vec<u32> =
        if args.len() > 4 { args[4..].iter().map(|s| s.parse().unwrap()).collect() } else { (0..last_input + 200).step_by(10).collect() };
    let last = *frames.iter().max().unwrap();
    let threads: usize = std::env::var("THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);

    // CARDS=a,b sets each slot to `saves`, `none` or a blank card of N blocks,
    // or (for both slots then) a card image file loaded as a real card.
    let spec: Vec<String> = std::env::var("CARDS").map(|v| v.split(',').map(String::from).collect()).unwrap_or_default();
    let cards: Box<dyn bs2::menu::backend::MemCards> = if spec.iter().any(|c| std::path::Path::new(c).is_file()) {
        let mut cards = bs2::menu::card_image::ImageCards::new();
        for (i, c) in spec.iter().enumerate().take(2) {
            if c != "none" {
                cards.insert(i, bs2::menu::volumes::handle("", c), std::fs::read(c).expect("read card image"));
            }
        }
        Box::new(cards)
    } else {
        let mut cards = FakeCards::new();
        for (i, c) in spec.iter().enumerate().take(2) {
            match c.as_str() {
                "saves" => {}
                "none" => cards.set_blank(i, None),
                n => cards.set_blank(i, Some(n.parse().expect("CARDS=saves|none|blocks|image file"))),
            }
        }
        Box::new(cards)
    };
    // VOLS=dir,dir... are the drives the Card Files explorer browses.
    let roots: Vec<PathBuf> = std::env::var("VOLS").map(|v| v.split(',').map(PathBuf::from).collect()).unwrap_or_default();
    let mut bs = Bs2Main::new(&assets, Box::new(FakeDrive::new()), cards, Box::new(HostVolumes { roots }), host_firmware());
    // MINIMAL=1: minimal mode (no sub-cubes, the console's labels).
    bs2::menu::set_minimal(std::env::var("MINIMAL").is_ok());
    // CUBE=1: the console's intro logo ("GAMECUBE") instead of GameCoob's.
    bs2::wordmark::set_coob(std::env::var("CUBE").is_err());
    if std::env::var("SKIP").is_ok() {
        bs.skip_intro();
    }
    // RES=WxH renders at another size, as the app does on a bigger screen.
    let (rw, rh) = std::env::var("RES")
        .ok()
        .and_then(|r| r.split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap())))
        .unwrap_or((bs2::render::EFB_W, bs2::render::EFB_H));
    let mut target = bs2::raster::Target::new(rw, rh);
    let mut sticks: Option<input::StickSample> = None;
    for f in 1..=last {
        let keys = script.get(&f).cloned().unwrap_or_default();
        let has = |k: &str| keys.iter().any(|x| x == k);
        if let Some(m) = &mut bs.menu {
            m.info.time = info(f).time;
        }
        // Script keys hold their button on controller 1 for one frame.
        let mut input = FrameInput { system: has("system"), eject: has("eject"), slot: [has("slot1"), has("slot2")], reset: has("reset"), ..FrameInput::default() };
        for (k, b) in [
            ("a", pad::PAD_BUTTON_A),
            ("b", pad::PAD_BUTTON_B),
            ("start", pad::PAD_BUTTON_START),
            ("up", pad::PAD_BUTTON_UP),
            ("down", pad::PAD_BUTTON_DOWN),
            ("left", pad::PAD_BUTTON_LEFT),
            ("right", pad::PAD_BUTTON_RIGHT),
            ("x", pad::PAD_BUTTON_X),
            ("y", pad::PAD_BUTTON_Y),
            ("z", pad::PAD_TRIGGER_Z),
        ] {
            if has(k) {
                input.pads[0].button |= b;
            }
        }
        // key:NAME is a raw key press (a letter, enter, esc, space, f1..f12,
        // up/down/left/right), pad:NAME a gamepad button press (south,
        // east, west, north, l1, r1, l2, r2, select, start, guide), both
        // for the Controls page to bind.
        for k in &keys {
            if let Some(n) = k.strip_prefix("key:") {
                use input::KeyCode::*;
                input.key = Some(match n {
                    "enter" => Char('\r'),
                    "esc" => Esc,
                    "space" => Char(' '),
                    "backspace" => Char('\u{8}'),
                    "up" => Up,
                    "down" => Down,
                    "left" => Left,
                    "right" => Right,
                    f if f.len() > 1 && f.starts_with('f') => F(f[1..].parse().expect("f-key")),
                    c => Char(c.chars().next().expect("key")),
                });
            }
            if let Some(n) = k.strip_prefix("pad:") {
                use gamepad::report::btn;
                input.pad_press |= match n {
                    "south" => btn::SOUTH,
                    "east" => btn::EAST,
                    "west" => btn::WEST,
                    "north" => btn::NORTH,
                    "l1" => btn::L1,
                    "r1" => btn::R1,
                    "l2" => btn::L2,
                    "r2" => btn::R2,
                    "select" => btn::SELECT,
                    "start" => btn::START,
                    "guide" => btn::GUIDE,
                    _ => panic!("pad button {n}"),
                };
            }
            // gc:NAME is a GameCube controller button press on an adapter
            // (a, b, x, y, z, l, r, start).
            if let Some(n) = k.strip_prefix("gc:") {
                input.gc_press |= match n {
                    "a" => pad::PAD_BUTTON_A,
                    "b" => pad::PAD_BUTTON_B,
                    "x" => pad::PAD_BUTTON_X,
                    "y" => pad::PAD_BUTTON_Y,
                    "z" => pad::PAD_TRIGGER_Z,
                    "l" => pad::PAD_TRIGGER_L,
                    "r" => pad::PAD_TRIGGER_R,
                    "start" => pad::PAD_BUTTON_START,
                    _ => panic!("gc button {n}"),
                };
            }
            // stick:LX,LY,RX,RY (raw, -32768..32767) puts pad 1's sticks
            // there from this frame on, for calibrating; stick:...,a also
            // presses its A.
            if let Some(n) = k.strip_prefix("stick:") {
                let v: Vec<&str> = n.split(',').collect();
                let raw = [0, 1, 2, 3].map(|i| v[i].parse::<i16>().expect("stick value"));
                sticks = Some(input::StickSample { dev: Default::default(), raw, a: v.get(4) == Some(&"a") });
            }
        }
        input.sticks[0] = sticks;
        if let Some(s) = &mut sticks {
            s.a = false;
        }
        let in_menu = bs.menu.is_some();
        if std::env::var("PADTRACE").is_ok() && (bs.pads.menu.dirs_new | bs.pads.menu.button_down) != 0 {
            println!("pad f{} dirs_new {:#06x} down {:#06x}", f - 1, bs.pads.menu.dirs_new, bs.pads.menu.button_down);
        }
        if let Some(act) = bs.update(&assets, &ma, &input, || info(f)) {
            println!("frame {f}: action {act:?}");
        }
        if !in_menu {
            if std::env::var("TRACE").is_ok() {
                let (intro, sc) = (&bs.intro, &bs.intro.scene);
                println!(
                    "trace f{f} state={:?} spin={} speed={:.3} accel={:.3} wph={} wamp={} t={} mwob={} land={} drop={}",
                    intro.state, sc.spin, sc.spin_speed, sc.spin_accel, sc.wobble_phase, sc.wobble_amp, sc.out_frame, intro.menu.wobble_frame, sc.land_impulse, sc.drop_impulse
                );
            }
            if bs.menu.is_some() {
                println!("frame {f}: menu starts");
            }
        } else if bs.menu.is_none() {
            println!("frame {f}: reset, intro again");
        }
        if frames.contains(&f) {
            let t0 = std::time::Instant::now();
            bs.render(&mut target, &assets, &ma, &|job| {
                std::thread::scope(|sc| {
                    for _ in 1..threads {
                        sc.spawn(|| job.work());
                    }
                    job.work();
                });
            });
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            let rgba: Vec<u8> = target
                .color
                .iter()
                .flat_map(|c| [c[0], c[1], c[2]].map(|x| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8).into_iter().chain([255]))
                .collect();
            png::write_rgba(&out.join(format!("f{f:04}.png")), target.w, target.h, &rgba).unwrap();
            let st = bs.menu.as_ref().map(|m| format!("{:?}", m.state)).unwrap_or_else(|| format!("intro {:?}", bs.intro.state));
            println!("frame {f}: {st} ({ms:.1} ms)");
        }
    }
}

/// Folders standing in for the PC's drives (the first is the boot drive);
/// a volume's id is its folder.
/// HII=dir: a firmware's setup forms from the Firmware page's export.
struct HostFirmware {
    dir: PathBuf,
}

fn host_firmware() -> Box<dyn hii::Firmware> {
    match std::env::var("HII") {
        Ok(d) => Box::new(HostFirmware { dir: PathBuf::from(d) }),
        Err(_) => Box::new(hii::NoFirmware),
    }
}

impl hii::Firmware for HostFirmware {
    fn hii_export(&mut self) -> Result<Vec<u8>, String> {
        std::fs::read(self.dir.join("hii.bin")).map_err(|e| e.to_string())
    }
    fn config_export(&mut self) -> Result<String, String> {
        std::fs::read_to_string(self.dir.join("config.txt")).map_err(|e| e.to_string())
    }
    fn variable(&mut self, _name: &str, _guid: &[u8; 16]) -> Option<Vec<u8>> {
        None
    }
    fn route_config(&mut self, cfg: &str) -> Result<(), String> {
        eprintln!("RouteConfig {cfg}");
        Ok(())
    }
}

struct HostVolumes {
    roots: Vec<PathBuf>,
}

impl HostVolumes {
    fn path(&self, id: &str, p: &str) -> PathBuf {
        let mut out = if id.is_empty() { PathBuf::new() } else { PathBuf::from(id) };
        for part in p.split('\\').filter(|s| !s.is_empty()) {
            out.push(part);
        }
        if id.is_empty() { PathBuf::from(p) } else { out }
    }
}

impl bs2::menu::volumes::Volumes for HostVolumes {
    fn volumes(&mut self) -> Vec<bs2::menu::volumes::Volume> {
        self.roots
            .iter()
            .enumerate()
            .map(|(i, r)| bs2::menu::volumes::Volume {
                id: r.to_string_lossy().into(),
                label: r.file_name().map(|n| n.to_string_lossy().to_uppercase()).unwrap_or_default(),
                size: 8 << 30,
                free: 5 << 30,
                boot: i == 0,
            })
            .collect()
    }
    fn list(&mut self, id: &str, p: &str) -> Result<Vec<bs2::menu::volumes::Entry>, String> {
        let rd = std::fs::read_dir(self.path(id, p)).map_err(|e| e.to_string())?;
        Ok(rd
            .flatten()
            .map(|e| {
                let m = e.metadata().ok();
                bs2::menu::volumes::Entry {
                    name: e.file_name().to_string_lossy().into(),
                    dir: m.as_ref().is_some_and(|m| m.is_dir()),
                    size: m.map_or(0, |m| m.len()),
                }
            })
            .collect())
    }
    fn read(&mut self, id: &str, p: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.path(id, p)).map_err(|e| e.to_string())
    }
    fn write(&mut self, id: &str, p: &str, b: &[u8]) -> Result<(), String> {
        std::fs::write(self.path(id, p), b).map_err(|e| e.to_string())
    }
    fn mkdir(&mut self, id: &str, p: &str) -> Result<(), String> {
        std::fs::create_dir_all(self.path(id, p)).map_err(|e| e.to_string())
    }
}
