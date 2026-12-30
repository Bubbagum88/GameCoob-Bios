//! GameCoob's Drives page (Memory cube, right): the PC's disks as the
//! firmware sees them, with their partitions, sizes and file systems,
//! like a BIOS's storage page. Read only. Not in BS2.
//!
//! The list comes from [`Volumes::disks`] each time the page opens (a USB
//! stick may have come or gone). Every row can be selected so the list
//! scrolls; the line under it says more about the selected row.

use super::page_fx::row_in;
use super::volumes::Volumes;
use super::{fit, with_a, MenuAssets, Pad, SHADOW, WHITE};
use super::super::sound::{self, se};
use super::super::ui::{cp1252, Rgba, Ui};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Rows on screen at once.
const VISIBLE: usize = 8;

/// One disk (a whole device, not a partition).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Disk {
    /// The model, from the drive itself when the firmware can ask it.
    pub model: String,
    /// "NVMe", "SATA", "USB", "SD card", "Optical"...
    pub bus: String,
    /// Bytes (0 with no media).
    pub size: u64,
    pub removable: bool,
    /// Media in the drive (always, for fixed disks).
    pub present: bool,
    /// GameCoob was started from this disk.
    pub boot: bool,
    pub parts: Vec<Part>,
}

/// One partition.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// The GPT partition name, if it has one.
    pub name: String,
    /// What the partition type says it is ("EFI System", "Linux"...).
    pub kind: String,
    pub size: u64,
    /// A file system the firmware can read: (volume label, free bytes).
    pub fs: Option<(String, u64)>,
}

/// One line of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub help: String,
    /// A disk (partitions are indented under it).
    pub head: bool,
}

/// Bytes the way drive makers count them (1 GB = 10^9 bytes).
pub fn size(b: u64) -> String {
    const K: u64 = 1000;
    let units = [(K * K * K * K, "TB"), (K * K * K, "GB"), (K * K, "MB"), (K, "KB")];
    for (u, name) in units {
        if b >= u {
            let tenths = b * 10 / u;
            return if tenths >= 100 { format!("{} {name}", (b + u / 2) / u) } else { format!("{}.{} {name}", tenths / 10, tenths % 10) };
        }
    }
    format!("{b} B")
}

/// The page's lines for `disks`.
pub fn rows(disks: &[Disk]) -> Vec<Row> {
    let mut v = Vec::new();
    for (i, d) in disks.iter().enumerate() {
        let name = if d.model.is_empty() { d.bus.clone() } else { format!("{} {}", d.bus, d.model) };
        let mut tags = Vec::new();
        if d.removable {
            tags.push("removable");
        }
        if d.boot {
            tags.push("GameCoob's drive");
        }
        let tags = if tags.is_empty() { String::new() } else { format!(" ({})", tags.join(", ")) };
        let (value, help) = if d.present {
            let n = d.parts.len();
            let parts = match n {
                0 => String::from("no partitions"),
                1 => String::from("1 partition"),
                n => format!("{n} partitions"),
            };
            (size(d.size), format!("Disk {}: {name}, {}, {parts}{tags}.", i + 1, size(d.size)))
        } else {
            (String::from("no media"), format!("Disk {}: {name}, nothing in the drive{tags}.", i + 1))
        };
        v.push(Row { label: format!("{}  {name}", i + 1), value, help, head: true });
        for p in &d.parts {
            let label = match (p.name.trim().is_empty(), p.kind.is_empty()) {
                (false, _) => String::from(p.name.trim()),
                (true, false) => p.kind.clone(),
                (true, true) => String::from("Partition"),
            };
            let mut help = format!("{}, {}", if p.kind.is_empty() { "Unknown type" } else { &p.kind }, size(p.size));
            match &p.fs {
                Some((l, free)) => {
                    let l = if l.is_empty() { String::new() } else { format!(" \"{l}\"") };
                    help.push_str(&format!(", FAT{l}, {} free", size(*free)));
                }
                None => help.push_str(", not readable by the firmware"),
            }
            v.push(Row { label, value: size(p.size), help: help + ".", head: false });
        }
    }
    v
}

pub struct DrivesPage {
    rows: Vec<Row>,
    sel: usize,
    top: usize,
}

impl DrivesPage {
    pub fn new() -> DrivesPage {
        DrivesPage { rows: Vec::new(), sel: 0, top: 0 }
    }

    /// Opening the page: ask the firmware again.
    pub fn enter(&mut self, vols: &mut dyn Volumes) {
        *self = DrivesPage { rows: rows(&vols.disks()), sel: 0, top: 0 };
    }

    /// One frame; true on B (back to the cube).
    pub fn update(&mut self, p: &Pad) -> bool {
        if p.b {
            return true;
        }
        let n = self.rows.len();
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
        false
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
        const X1: f32 = 530.0;
        let y0 = 104.0;
        if self.rows.is_empty() {
            text(ui, X, y0 + 32.0, 440.0, "The firmware shows no drives.", white, 2);
            return;
        }
        let step = 26.0;
        for (vis, i) in (self.top..self.rows.len().min(self.top + VISIBLE)).enumerate() {
            let r = &self.rows[i];
            let y = y0 + vis as f32 * step;
            let (dx, k) = row_in(age, vis);
            let text = |ui: &mut Ui<'a, '_>, x: f32, y: f32, w: f32, s: &str, c: Rgba, align| text(ui, x + dx, y, w, s, with_a(c, c[3] * k), align);
            let on = i == self.sel;
            let base = if r.head { white } else { dim };
            let c = if on { gold } else { base };
            if on {
                text(ui, X - 18.0, y, 20.0, ">", c, 2);
            }
            let x = if r.head { X } else { X + 24.0 };
            text(ui, x, y, 330.0 - (x - X), &r.label, c, 2);
            text(ui, X1, y, 110.0, &r.value, c, 1);
        }
        if self.top > 0 {
            text(ui, X - 18.0, y0 - 14.0, 20.0, "^", dim, 2);
        }
        if self.top + VISIBLE < self.rows.len() {
            text(ui, X - 18.0, y0 + (VISIBLE as f32 - 0.4) * step, 20.0, "v", dim, 2);
        }
        if let Some(r) = self.rows.get(self.sel) {
            let help = fit(&ma.font, &cp1252(&r.help), 520.0, 15.0);
            ui.label(&ma.font, 292.0, 324.0, 15.0, &help, dim, 0);
        }
        text(ui, 292.0, 346.0, 500.0, "B: back", dim, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_like_drive_makers() {
        assert_eq!(size(500_107_862_016), "500 GB");
        assert_eq!(size(2_000_398_934_016), "2.0 TB");
        assert_eq!(size(272_629_760), "273 MB");
        assert_eq!(size(16_000_000), "16 MB");
        assert_eq!(size(1_500_000), "1.5 MB");
        assert_eq!(size(512), "512 B");
    }

    #[test]
    fn disk_rows() {
        let d = [
            Disk {
                model: String::from("Samsung 970"),
                bus: String::from("NVMe"),
                size: 500_107_862_016,
                present: true,
                boot: true,
                parts: alloc::vec![
                    Part { name: String::from("EFI system partition"), kind: String::from("EFI System"), size: 272_629_760, fs: Some((String::from("ESP"), 200_000_000)) },
                    Part { name: String::new(), kind: String::from("Linux"), size: 499_000_000_000, fs: None },
                ],
                ..Disk::default()
            },
            Disk { bus: String::from("USB"), removable: true, ..Disk::default() },
        ];
        let r = rows(&d);
        assert_eq!(r.len(), 4);
        assert_eq!((r[0].label.as_str(), r[0].value.as_str(), r[0].head), ("1  NVMe Samsung 970", "500 GB", true));
        assert_eq!(r[0].help, "Disk 1: NVMe Samsung 970, 500 GB, 2 partitions (GameCoob's drive).");
        assert_eq!(r[1].help, "EFI System, 273 MB, FAT \"ESP\", 200 MB free.");
        assert_eq!((r[2].label.as_str(), r[2].head), ("Linux", false));
        assert_eq!((r[3].value.as_str(), r[3].help.as_str()), ("no media", "Disk 2: USB, nothing in the drive (removable)."));
    }
}
