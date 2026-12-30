//! GameCoob's Apps page (Game Play cube, right): UEFI applications on the
//! PC's drives (the UEFI Shell, memory testers, firmware flashers, other
//! boot loaders), started straight from the menu. Not in BS2.
//!
//! Every drive the firmware can read is searched each time the page
//! opens: the root, `\EFI\GameCoob\Apps` first, then two levels under
//! `\EFI`. GameCoob itself is left out. A starts the app; when it exits
//! (the Shell's `exit`, a tester finishing), the menu comes back.

use super::page_fx::row_in;
use super::volumes::{join, Volume, Volumes};
use super::{fit, with_a, MenuAssets, Pad, SHADOW, WHITE};
use super::super::sound::{self, se};
use super::super::ui::{cp1252, Rgba, Ui};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Rows on screen at once.
const VISIBLE: usize = 8;
/// Apps listed at most.
const MAX_APPS: usize = 64;
/// Folders read at most per search, so a drive full of folders under
/// `\EFI` can't stall the menu.
const MAX_DIRS: usize = 96;
/// Where to put apps so they come first.
pub const APPS_DIR: &str = "\\EFI\\GameCoob\\Apps";

/// One app found on a drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub title: String,
    /// The volume's id ([`Volume::id`]) and the file's path on it.
    pub vol: String,
    pub path: String,
    /// The drive as shown: its label, or "Boot drive", or "Drive n".
    pub drive: String,
}

/// What a frame of the page did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Upd {
    Stay,
    Back,
    /// Start app n of [`AppsPage::apps`].
    Start(usize),
}

pub struct AppsPage {
    pub apps: Vec<App>,
    sel: usize,
    top: usize,
}

/// A friendly name for well-known file names, else the name without
/// `.efi`.
fn title(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let stem = &name[..name.len() - 4];
    let known = [
        ("shellx64.efi", "UEFI Shell"),
        ("shell.efi", "UEFI Shell"),
        ("bootmgfw.efi", "Windows Boot Manager"),
        ("grubx64.efi", "GRUB"),
        ("shimx64.efi", "shim (Secure Boot loader)"),
        ("mmx64.efi", "MOK Manager"),
        ("systemd-bootx64.efi", "systemd-boot"),
        ("refind_x64.efi", "rEFInd"),
        ("memtest.efi", "Windows Memory Diagnostic"),
    ];
    if let Some((_, t)) = known.iter().find(|(n, _)| *n == lower) {
        return String::from(*t);
    }
    if lower.starts_with("memtest") {
        return format!("MemTest ({stem})");
    }
    String::from(stem)
}

fn is_efi(name: &str) -> bool {
    name.len() > 4 && name.to_ascii_lowercase().ends_with(".efi")
}

/// GameCoob itself: the fallback loader on the drive it booted from, or
/// any file named like it.
fn is_self(v: &Volume, path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    (v.boot && p == "\\efi\\boot\\bootx64.efi") || p.rsplit('\\').next().is_some_and(|n| n.starts_with("gamecoob"))
}

/// Search every volume for apps.
pub fn scan(vols: &mut dyn Volumes) -> Vec<App> {
    let mut out: Vec<App> = Vec::new();
    let mut dirs_read = 0;
    for (i, v) in vols.volumes().into_iter().enumerate() {
        let drive = if !v.label.is_empty() {
            v.label.clone()
        } else if v.boot {
            String::from("Boot drive")
        } else {
            format!("Drive {}", i + 1)
        };
        // Folders to read, in order; subfolders of `\EFI\*` are added as
        // they turn up.
        let mut todo: Vec<(String, u8)> = Vec::from([(String::from(APPS_DIR), 9), (String::from("\\"), 9), (String::from("\\EFI"), 0)]);
        let mut k = 0;
        while k < todo.len() && dirs_read < MAX_DIRS && out.len() < MAX_APPS {
            let (dir, depth) = todo[k].clone();
            k += 1;
            dirs_read += 1;
            let Ok(mut entries) = vols.list(&v.id, &dir) else { continue };
            entries.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
            for e in entries {
                let path = join(&dir, &e.name);
                if e.dir {
                    // \EFI\x and \EFI\x\y; the apps folder is read first
                    if depth < 2 && !path.eq_ignore_ascii_case(APPS_DIR) {
                        todo.push((path, depth + 1));
                    }
                    continue;
                }
                if !is_efi(&e.name) || is_self(&v, &path) || out.iter().any(|a| a.vol == v.id && a.path.eq_ignore_ascii_case(&path)) {
                    continue;
                }
                out.push(App { title: title(&e.name), vol: v.id.clone(), path, drive: drive.clone() });
                if out.len() >= MAX_APPS {
                    break;
                }
            }
        }
    }
    out
}

impl AppsPage {
    pub fn new() -> AppsPage {
        AppsPage { apps: Vec::new(), sel: 0, top: 0 }
    }

    /// Opening the page: search the drives again (a USB stick may have
    /// come or gone).
    pub fn enter(&mut self, vols: &mut dyn Volumes) {
        let sel = self.sel;
        *self = AppsPage { apps: scan(vols), sel, top: 0 };
        self.scroll();
    }

    fn scroll(&mut self) {
        let n = self.apps.len();
        self.sel = self.sel.min(n.saturating_sub(1));
        if self.sel < self.top {
            self.top = self.sel;
        }
        if self.sel >= self.top + VISIBLE {
            self.top = self.sel + 1 - VISIBLE;
        }
    }

    pub fn update(&mut self, p: &Pad) -> Upd {
        if p.b {
            return Upd::Back;
        }
        let n = self.apps.len();
        if p.up && self.sel > 0 {
            self.sel -= 1;
            sound::play(se::CURSOR);
        }
        if p.down && self.sel + 1 < n {
            self.sel += 1;
            sound::play(se::CURSOR);
        }
        self.scroll();
        if (p.a || p.start) && n > 0 {
            sound::play(se::GAME_START);
            return Upd::Start(self.sel);
        }
        Upd::Stay
    }

    pub fn draw<'a>(&self, ui: &mut Ui<'a, '_>, ma: &'a MenuAssets, age: i32, a: f32) {
        let white = with_a(WHITE, a);
        let dim = with_a([0.75, 0.8, 0.9, 1.0], a);
        let gold = with_a([1.0, 0.93, 0.6, 1.0], a);
        const SIZE: f32 = 18.0;
        let text = |ui: &mut Ui<'a, '_>, x: f32, y: f32, w: f32, s: &str, c: Rgba, align| {
            let s = fit(&ma.font, &cp1252(s), w, SIZE);
            ui.label(&ma.font, x + 2.0, y + 2.0, SIZE, &s, with_a(SHADOW, c[3]), align);
            ui.label(&ma.font, x, y, SIZE, &s, c, align);
        };
        const X: f32 = 78.0;
        let y0 = 104.0;
        if self.apps.is_empty() {
            let lines = ["No UEFI apps found.", "", "Put .efi apps (the UEFI Shell, memory", "testers, flashers) in", APPS_DIR, "on any drive."];
            for (i, l) in lines.iter().enumerate() {
                text(ui, X, y0 + 32.0 + i as f32 * 28.0, 440.0, l, if i == 0 { white } else { dim }, 2);
            }
        } else {
            text(ui, X, y0, 300.0, "Start which app?", dim, 2);
        }
        let step = 28.0;
        for (vis, i) in (self.top..self.apps.len().min(self.top + VISIBLE)).enumerate() {
            let app = &self.apps[i];
            let y = y0 + 32.0 + vis as f32 * step;
            let (dx, k) = row_in(age, vis);
            let text = |ui: &mut Ui<'a, '_>, x: f32, y: f32, w: f32, s: &str, c: Rgba, align| text(ui, x + dx, y, w, s, with_a(c, c[3] * k), align);
            let on = i == self.sel;
            let c = if on { gold } else { white };
            if on {
                text(ui, X - 18.0, y, 20.0, ">", c, 2);
            }
            text(ui, X, y, 250.0, &app.title, c, 2);
            text(ui, 530.0, y, 190.0, &app.drive, if on { gold } else { dim }, 1);
        }
        if self.top > 0 {
            text(ui, X - 18.0, y0 + 32.0 - 14.0, 20.0, "^", dim, 2);
        }
        if self.top + VISIBLE < self.apps.len() {
            text(ui, X - 18.0, y0 + 32.0 + (VISIBLE as f32 - 0.4) * step, 20.0, "v", dim, 2);
        }
        if let Some(app) = self.apps.get(self.sel) {
            text(ui, 292.0, 324.0, 500.0, &app.path, dim, 0);
            text(ui, 292.0, 346.0, 500.0, "A: start   B: back", dim, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::volumes::Entry;
    use alloc::string::ToString;

    /// Volumes from (volume id, boot, [paths]); folders are implied.
    struct Fake(Vec<(String, bool, Vec<String>)>);

    impl Volumes for Fake {
        fn volumes(&mut self) -> Vec<Volume> {
            self.0.iter().map(|(id, boot, _)| Volume { id: id.clone(), label: String::new(), size: 0, free: 0, boot: *boot }).collect()
        }
        fn list(&mut self, id: &str, path: &str) -> Result<Vec<Entry>, String> {
            let (_, _, files) = self.0.iter().find(|v| v.0 == id).ok_or("no")?;
            let pre = if path == "\\" { String::from("\\") } else { format!("{path}\\") };
            let mut out: Vec<Entry> = Vec::new();
            for f in files {
                let Some(rest) = f.strip_prefix(&pre) else { continue };
                let (name, dir) = match rest.split_once('\\') {
                    Some((d, _)) => (d, true),
                    None => (rest, false),
                };
                if !out.iter().any(|e| e.name == name) {
                    out.push(Entry { name: name.to_string(), dir, size: 0 });
                }
            }
            if out.is_empty() { Err(String::from("not found")) } else { Ok(out) }
        }
        fn read(&mut self, _: &str, _: &str) -> Result<Vec<u8>, String> {
            Err(String::new())
        }
        fn write(&mut self, _: &str, _: &str, _: &[u8]) -> Result<(), String> {
            Ok(())
        }
        fn mkdir(&mut self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn finds_apps_and_skips_gamecoob() {
        let esp = [
            "\\EFI\\BOOT\\BOOTX64.EFI",
            "\\EFI\\GameCoob\\ipl.bin",
            "\\EFI\\GameCoob\\Apps\\Shell.efi",
            "\\EFI\\Microsoft\\Boot\\bootmgfw.efi",
            "\\EFI\\Microsoft\\Boot\\Fonts\\deep\\x.efi",
            "\\EFI\\stray.efi",
            "\\memtest86.efi",
        ];
        let usb = ["\\EFI\\BOOT\\BOOTX64.EFI", "\\tool.EFI", "\\readme.txt"];
        let mut f = Fake(Vec::from([
            (String::from("esp"), true, esp.iter().map(|s| s.to_string()).collect()),
            (String::from("usb"), false, usb.iter().map(|s| s.to_string()).collect()),
        ]));
        let apps = scan(&mut f);
        let got: Vec<(&str, &str, &str)> = apps.iter().map(|a| (a.vol.as_str(), a.path.as_str(), a.title.as_str())).collect();
        assert_eq!(
            got,
            [
                ("esp", "\\EFI\\GameCoob\\Apps\\Shell.efi", "UEFI Shell"),
                ("esp", "\\memtest86.efi", "MemTest (memtest86)"),
                ("esp", "\\EFI\\stray.efi", "stray"),
                ("esp", "\\EFI\\Microsoft\\Boot\\bootmgfw.efi", "Windows Boot Manager"),
                ("usb", "\\tool.EFI", "tool"),
                ("usb", "\\EFI\\BOOT\\BOOTX64.EFI", "BOOTX64"),
            ]
        );
    }
}
