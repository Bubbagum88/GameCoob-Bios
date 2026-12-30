//! The firmware's file systems for the Card Files explorer and the card
//! write-back: every handle with SimpleFileSystem (FAT partitions, USB
//! sticks; firmware reads no NTFS or ext4), named by its device path.

use crate::bs2::menu::drives::{Disk, Part};
use crate::bs2::menu::volumes::{Entry, Volume, Volumes};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use uefi::boot::{self, ScopedProtocol};
use uefi::fs::FileSystem;
use uefi::proto::device_path::text::{AllowShortcuts, DisplayOnly};
use uefi::proto::device_path::DevicePath;
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::media::file::{File, FileSystemInfo};
use uefi::proto::media::fs::SimpleFileSystem;
use uefi::runtime::{self, VariableAttributes, VariableVendor};
use uefi::{cstr16, guid, CStr16, CString16, Handle};

/// GameCoob's own UEFI variables.
const VENDOR: VariableVendor = VariableVendor(guid!("edc5e45c-31db-47a4-8969-2fe623cc0605"));
/// The card image left in each slot, as a UTF-8 volume handle (one 0
/// byte: left empty).
const SLOT_VARS: [&CStr16; 2] = [cstr16!("CardSlotA"), cstr16!("CardSlotB")];

pub struct UefiVolumes;

fn device_id(h: Handle) -> Option<String> {
    let dp = boot::open_protocol_exclusive::<DevicePath>(h).ok()?;
    dp.to_string16(DisplayOnly(false), AllowShortcuts(false)).ok().map(|s| s.to_string())
}

/// The file system handle GameCoob was loaded from.
fn boot_handle() -> Option<Handle> {
    let li = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle()).ok()?;
    let dev = li.device()?;
    let dp = boot::open_protocol_exclusive::<DevicePath>(dev).ok()?;
    boot::locate_device_path::<SimpleFileSystem>(&mut &*dp).ok()
}

fn handles() -> Vec<Handle> {
    let mut v = boot::find_handles::<SimpleFileSystem>().unwrap_or_default();
    if let Some(b) = boot_handle() {
        if let Some(i) = v.iter().position(|&h| h == b) {
            v.remove(i);
            v.insert(0, b);
        }
    }
    v
}

fn open(id: &str) -> Result<FileSystem, String> {
    let h = handles().into_iter().find(|&h| device_id(h).as_deref() == Some(id)).ok_or("drive is gone")?;
    let sfs: ScopedProtocol<SimpleFileSystem> = boot::open_protocol_exclusive(h).map_err(|e| format!("{:?}", e.status()))?;
    Ok(FileSystem::new(sfs))
}

fn path16(p: &str) -> Result<CString16, String> {
    CString16::try_from(p).map_err(|_| String::from("bad name"))
}

fn err(e: uefi::fs::Error) -> String {
    match e {
        uefi::fs::Error::Io(io) => format!("{:?}", io.uefi_error.status()),
        e => format!("{e:?}"),
    }
}

/// Fill `buf` from `offset` in a file, without reading the rest.
pub fn read_file_at(id: &str, path: &str, offset: u64, buf: &mut [u8]) -> Result<(), String> {
    use uefi::proto::media::file::{FileAttribute, FileMode};
    let h = handles().into_iter().find(|&h| device_id(h).as_deref() == Some(id)).ok_or("drive is gone")?;
    let mut sfs = boot::open_protocol_exclusive::<SimpleFileSystem>(h).map_err(|e| format!("{:?}", e.status()))?;
    let mut root = sfs.open_volume().map_err(|e| format!("{:?}", e.status()))?;
    let f = root.open(&path16(path)?, FileMode::Read, FileAttribute::empty()).map_err(|e| format!("{:?}", e.status()))?;
    let mut f = f.into_regular_file().ok_or("not a file")?;
    f.set_position(offset).map_err(|e| format!("{:?}", e.status()))?;
    let mut done = 0;
    while done < buf.len() {
        // Some firmware reads at most a few MiB per call.
        let end = (done + (4 << 20)).min(buf.len());
        match f.read(&mut buf[done..end]) {
            Ok(0) => return Err(String::from("past the end")),
            Ok(n) => done += n,
            Err(e) => return Err(format!("{:?}", e.status())),
        }
    }
    Ok(())
}

impl UefiVolumes {
    /// The boot volume's id, for the card images loaded at boot.
    pub fn boot_id() -> Option<String> {
        boot_handle().and_then(device_id)
    }
}

impl Volumes for UefiVolumes {
    fn volumes(&mut self) -> Vec<Volume> {
        let boot = boot_handle();
        let mut out = Vec::new();
        for h in handles() {
            let Some(id) = device_id(h) else { continue };
            let Ok(mut sfs) = boot::open_protocol_exclusive::<SimpleFileSystem>(h) else { continue };
            let Ok(mut root) = sfs.open_volume() else { continue };
            let (label, size, free) = match root.get_boxed_info::<FileSystemInfo>() {
                Ok(i) => (i.volume_label().to_string(), i.volume_size(), i.free_space()),
                Err(_) => (String::new(), 0, 0),
            };
            out.push(Volume { id, label: label.trim().to_string(), size, free, boot: Some(h) == boot });
        }
        out
    }

    fn list(&mut self, id: &str, path: &str) -> Result<Vec<Entry>, String> {
        let mut fs = open(id)?;
        let p = path16(path)?;
        let mut out = Vec::new();
        for e in fs.read_dir(p.as_ref()).map_err(err)? {
            let Ok(e) = e else { continue };
            let name = e.file_name().to_string();
            if name == "." || name == ".." {
                continue;
            }
            out.push(Entry { name, dir: e.is_directory(), size: e.file_size() });
        }
        Ok(out)
    }

    fn read(&mut self, id: &str, path: &str) -> Result<Vec<u8>, String> {
        open(id)?.read(path16(path)?.as_ref()).map_err(err)
    }

    fn read_at(&mut self, id: &str, path: &str, offset: u64, buf: &mut [u8]) -> Result<(), String> {
        read_file_at(id, path, offset, buf)
    }

    fn disks(&mut self) -> Vec<Disk> {
        disks()
    }

    fn write(&mut self, id: &str, path: &str, bytes: &[u8]) -> Result<(), String> {
        open(id)?.write(path16(path)?.as_ref(), bytes).map_err(err)
    }

    fn mkdir(&mut self, id: &str, path: &str) -> Result<(), String> {
        let mut fs = open(id)?;
        let p = path16(path)?;
        if fs.try_exists(p.as_ref()).unwrap_or(false) {
            return Ok(());
        }
        fs.create_dir(p.as_ref()).map_err(err)
    }

    fn slot_memory(&mut self, slot: usize) -> Option<String> {
        let (b, _) = runtime::get_variable_boxed(SLOT_VARS[slot & 1], &VENDOR).ok()?;
        let b = b.into_vec();
        if b == [0] {
            return Some(String::new());
        }
        String::from_utf8(b).ok()
    }

    fn set_slot_memory(&mut self, slot: usize, handle: &str) -> Result<(), String> {
        let attrs = VariableAttributes::NON_VOLATILE | VariableAttributes::BOOTSERVICE_ACCESS;
        // A zero-size write would delete the variable, so empty is one 0.
        let data = if handle.is_empty() { &[0u8][..] } else { handle.as_bytes() };
        runtime::set_variable(SLOT_VARS[slot & 1], &VENDOR, attrs, data).map_err(|e| format!("{:?}", e.status()))
    }
}

/// Load and run the UEFI application at `path` on volume `id` (the Apps
/// page), from its full device path so it knows where it was started
/// from (the UEFI Shell finds its drive that way). Returns once the
/// application exits, with its exit status.
pub fn start_app(id: &str, path: &str) -> Result<uefi::Status, String> {
    use uefi::boot::LoadImageSource;
    use uefi::proto::device_path::build::{self, DevicePathBuilder};
    use uefi::proto::BootPolicy;
    let h = handles().into_iter().find(|&h| device_id(h).as_deref() == Some(id)).ok_or("drive is gone")?;
    let mut v = Vec::new();
    let full = {
        let dp = boot::open_protocol_exclusive::<DevicePath>(h).map_err(|e| format!("{:?}", e.status()))?;
        let mut b = DevicePathBuilder::with_vec(&mut v);
        for node in dp.node_iter() {
            b = b.push(&node).map_err(|e| format!("{e:?}"))?;
        }
        let p = path16(path)?;
        b.push(&build::media::FilePath { path_name: &p }).and_then(|b| b.finalize()).map_err(|e| format!("{e:?}"))?
    };
    let src = LoadImageSource::FromDevicePath { device_path: full, boot_policy: BootPolicy::ExactMatch };
    let img = boot::load_image(boot::image_handle(), src).map_err(|e| match e.status() {
        uefi::Status::SECURITY_VIOLATION | uefi::Status::ACCESS_DENIED => String::from("Secure Boot refused this app."),
        uefi::Status::LOAD_ERROR | uefi::Status::UNSUPPORTED => String::from("Not a UEFI app for this PC."),
        s => format!("Could not load the app: {s:?}"),
    })?;
    log::info!("starting {path}");
    match boot::start_image(img) {
        Ok(()) => Ok(uefi::Status::SUCCESS),
        Err(e) => Ok(e.status()),
    }
}

/// A handle's device path bytes without the end node.
fn dp_bytes(h: Handle) -> Option<Vec<u8>> {
    let dp = peek::<DevicePath>(h)?;
    let b = dp.as_bytes();
    Some(b[..b.len().saturating_sub(4)].to_vec())
}

/// Open a protocol only to read it (other owners keep theirs).
fn peek<P: uefi::proto::ProtocolPointer + ?Sized>(h: Handle) -> Option<ScopedProtocol<P>> {
    let params = boot::OpenProtocolParams { handle: h, agent: boot::image_handle(), controller: None };
    // SAFETY: only read while the menu builds the list, never kept.
    unsafe { boot::open_protocol::<P>(params, boot::OpenProtocolAttributes::GetProtocol) }.ok()
}

/// The bus, from the device path's text.
fn bus(text: &str) -> &'static str {
    let t = text.to_ascii_lowercase();
    if t.contains("/nvme(") {
        "NVMe"
    } else if t.contains("/usb(") || t.contains("/usbclass(") || t.contains("/usbwwid(") {
        "USB"
    } else if t.contains("/sd(") {
        "SD card"
    } else if t.contains("/emmc(") {
        "eMMC"
    } else if t.contains("/cdrom(") {
        "Optical"
    } else if t.contains("/sata(") {
        "SATA"
    } else if t.contains("/ata(") {
        "ATA"
    } else if t.contains("/scsi(") {
        "SCSI"
    } else if t.contains("ramdisk") || t.contains("virtualdisk") || t.contains("virtualcd") {
        "RAM disk"
    } else {
        "Disk"
    }
}

/// The model the drive reports through DiskInfo: ATA IDENTIFY words
/// 27..46 (bytes swapped in pairs), NVMe Identify Controller bytes 24..64,
/// SCSI/USB INQUIRY vendor and product (bytes 8..32).
fn model(h: Handle) -> String {
    use uefi::proto::media::disk_info::{DiskInfo, DiskInfoInterface};
    let Some(di) = peek::<DiskInfo>(h) else { return String::new() };
    let clean = |b: &[u8]| -> String {
        let s: String = b.iter().map(|&c| if (0x20..0x7F).contains(&c) { c as char } else { ' ' }).collect();
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let mut buf = [0u8; 4096];
    match di.interface() {
        DiskInfoInterface::IDE | DiskInfoInterface::AHCI => match di.identify(&mut buf) {
            Ok(n) if n >= 94 => {
                let mut m = [0u8; 40];
                for (i, pair) in buf[54..94].chunks_exact(2).enumerate() {
                    m[i * 2] = pair[1];
                    m[i * 2 + 1] = pair[0];
                }
                clean(&m)
            }
            _ => String::new(),
        },
        DiskInfoInterface::NVME => match di.identify(&mut buf) {
            Ok(n) if n >= 64 => clean(&buf[24..64]),
            _ => String::new(),
        },
        _ => match di.inquiry(&mut buf) {
            Ok(n) if n >= 32 => clean(&buf[8..32]),
            _ => String::new(),
        },
    }
}

/// A partition type's name: well-known GPT type GUIDs and MBR type bytes.
fn part_kind(h: Handle) -> String {
    use uefi::proto::media::partition::PartitionInfo;
    let Some(pi) = peek::<PartitionInfo>(h) else { return String::new() };
    if let Some(g) = pi.gpt_partition_entry() {
        let t = { g.partition_type_guid }.0.to_string();
        let name = match t.as_str() {
            "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" => "EFI System",
            "e3c9e316-0b5c-4db8-817d-f92df00215ae" => "Microsoft reserved",
            "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7" => "Basic data (Windows)",
            "de94bba4-06d1-4d40-a16a-bfd50179d6ac" => "Windows recovery",
            "0fc63daf-8483-4772-8e79-3d69d8477de4" => "Linux",
            "4f68bce3-e8cd-4db1-96e7-fbcaf984b709" => "Linux root",
            "933ac7e1-2eb4-4f13-b844-0e14e2aef915" => "Linux home",
            "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f" => "Linux swap",
            "e6d6d379-f507-44c2-a23c-238f2a3df928" => "Linux LVM",
            "a19d880f-05fc-4d3b-a006-743f0f84911e" => "Linux RAID",
            "bc13c2ff-59e6-4262-a352-b275fd6f7172" => "Linux boot",
            "21686148-6449-6e6f-744e-656564454649" => "BIOS boot",
            "7c3457ef-0000-11aa-aa11-00306543ecac" => "Apple APFS",
            "48465300-0000-11aa-aa11-00306543ecac" => "Apple HFS+",
            "516e7cb4-6ecf-11d6-8ff8-00022d09712b" => "FreeBSD",
            _ => "",
        };
        if !name.is_empty() {
            return String::from(name);
        }
        return format!("Type {}", &t[..8]);
    }
    if let Some(m) = pi.mbr_partition_record() {
        return String::from(match m.os_type.0 {
            0x01 | 0x04 | 0x06 | 0x0E => "FAT",
            0x0B | 0x0C => "FAT32",
            0x07 => "NTFS / exFAT",
            0x27 => "Windows recovery",
            0x82 => "Linux swap",
            0x83 => "Linux",
            0x8E => "Linux LVM",
            0xEF => "EFI System",
            0xEE => "GPT protective",
            0x05 | 0x0F => "Extended",
            _ => "MBR partition",
        });
    }
    String::new()
}

fn gpt_name(h: Handle) -> String {
    use uefi::proto::media::partition::PartitionInfo;
    let Some(pi) = peek::<PartitionInfo>(h) else { return String::new() };
    let Some(g) = pi.gpt_partition_entry() else { return String::new() };
    let raw = { g.partition_name };
    let u: Vec<u16> = raw.iter().map(|&c| u16::from(c)).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&u)
}

/// Every disk the firmware has a BlockIO for, its partitions under it.
pub fn disks() -> Vec<Disk> {
    use uefi::proto::media::block::BlockIO;
    let boot_dp = boot_handle().and_then(dp_bytes);
    let all = boot::find_handles::<BlockIO>().unwrap_or_default();
    let mut whole = Vec::new();
    let mut parts = Vec::new();
    for h in all {
        let Some(bio) = peek::<BlockIO>(h) else { continue };
        let m = bio.media();
        let size = if m.is_media_present() { (m.last_block() + 1) * u64::from(m.block_size()) } else { 0 };
        let info = (h, size, m.is_removable_media(), m.is_media_present());
        if m.is_logical_partition() {
            parts.push(info);
        } else {
            whole.push(info);
        }
    }
    let mut out = Vec::new();
    for (h, size, removable, present) in whole {
        let Some(dp) = dp_bytes(h) else { continue };
        // Not `device_id`: an exclusive open of a disk's DevicePath
        // disconnects the partition driver, and its partitions with it.
        let text = peek::<DevicePath>(h).and_then(|dp| dp.to_string16(DisplayOnly(false), AllowShortcuts(false)).ok()).map(|s| s.to_string()).unwrap_or_default();
        let mut d = Disk {
            model: model(h),
            bus: String::from(bus(&text)),
            size,
            removable,
            present,
            boot: boot_dp.as_ref().is_some_and(|b| b.starts_with(&dp)),
            parts: Vec::new(),
        };
        for &(ph, psize, _, _) in &parts {
            let Some(pdp) = dp_bytes(ph) else { continue };
            // a partition's path is the disk's plus one media node; skip
            // nested ones (an El Torito image inside a partition)
            if !pdp.starts_with(&dp) || pdp.len() == dp.len() {
                continue;
            }
            let fs = peek::<SimpleFileSystem>(ph).and_then(|mut sfs| {
                let mut root = sfs.open_volume().ok()?;
                let i = root.get_boxed_info::<FileSystemInfo>().ok()?;
                Some((i.volume_label().to_string().trim().to_string(), i.free_space()))
            });
            d.parts.push(Part { name: gpt_name(ph), kind: part_kind(ph), size: psize, fs });
        }
        out.push(d);
    }
    // fixed disks first, then removable ones, each in firmware order
    out.sort_by_key(|d| d.removable);
    out
}
